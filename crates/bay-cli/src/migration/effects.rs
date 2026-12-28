//! Optional historical projection. Incomplete evidence must not prevent a
//! rollback check or be interpreted as a loss-free switch.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, fmt::Write};

#[derive(Serialize)]
pub(super) struct Summary {
    workspace: &'static str,
    previous_access: Access,
    exchange: bool,
    pre_switch_save: Option<Exposure>,
}

#[derive(Serialize, Deserialize)]
struct Access {
    network: String,
    exchange: bool,
    required_routes: usize,
}

#[derive(Serialize)]
struct Exposure {
    expiring: usize,
    expiring_sessions: usize,
    byte_budget: Option<u64>,
}

fn ids(value: &Value) -> Option<BTreeSet<&str>> {
    let entries = value.as_array()?;
    let ids = entries
        .iter()
        .map(Value::as_str)
        .collect::<Option<BTreeSet<_>>>()?;
    (ids.len() == entries.len() && !ids.contains("")).then_some(ids)
}

impl Summary {
    pub(super) fn read(action: &str, value: &Value) -> Option<Self> {
        const LIVE: &str = "Live Mode — Original Workspace";
        const DRAFT: &str = "Draft Mode — Copy Workspace";
        let previous_access = Access::deserialize(value.get("previous_access")?).ok()?;
        let workspace = match action {
            "migrate" if value["mode"] == "copy" && value.get("approve_live").is_none() => "draft",
            "mode"
                if value["source"] == DRAFT
                    && value["target"] == LIVE
                    && value["approve_live"]
                        .as_str()
                        .is_some_and(bay_core::valid_digest) =>
            {
                "live"
            }
            "mode"
                if value["source"] == LIVE
                    && value["target"] == DRAFT
                    && value.get("approve_live")?.is_null()
                    && previous_access.network == "off"
                    && !previous_access.exchange =>
            {
                "draft"
            }
            _ => return None,
        };
        let exchange = value["exchange"].as_bool()?;
        if value["network"] != "off"
            || (previous_access.network == "off" && previous_access.required_routes != 0)
            || (exchange && (workspace == "live" || action == "migrate"))
            || !matches!(
                previous_access.network.as_str(),
                "balanced" | "restricted" | "off"
            )
        {
            return None;
        }
        let retention = value.get("retention")?;
        let pre_switch_save = match value["before_save"].as_bool()? {
            false if retention.is_null() => None,
            false => return None,
            true => {
                let points = ids(&retention["expiring"])?;
                // NextSave omits the empty session subset.
                let sessions = match retention.get("expiring_sessions") {
                    None => 0,
                    Some(list) => {
                        let selected = ids(list)?;
                        if !selected.is_subset(&points) {
                            return None;
                        }
                        selected.len()
                    }
                };
                Some(Exposure {
                    expiring: points.len(),
                    expiring_sessions: sessions,
                    byte_budget: Option::<u64>::deserialize(retention.get("byte_budget")?).ok()?,
                })
            }
        };
        Some(Self {
            workspace,
            previous_access,
            exchange,
            pre_switch_save,
        })
    }

    pub(super) fn describe(&self, out: &mut String) {
        out.push_str(if self.workspace == "live" {
            "  Live: original (direct host writes)\n"
        } else {
            "  Draft: copy\n"
        });
        let old = &self.previous_access;
        let flag = |enabled| if enabled { "on" } else { "off" };
        writeln!(
            out,
            "  Network: {} -> off\n  Required routes cleared: {}\n  Exchange: {} -> {}",
            old.network,
            old.required_routes,
            flag(old.exchange),
            flag(self.exchange)
        )
        .unwrap();
        if let Some(save) = &self.pre_switch_save {
            writeln!(
                out,
                "  Rolling-limit estimate: {}\n  With conversations: {}",
                save.expiring, save.expiring_sessions
            )
            .unwrap();
            if let Some(limit) = save.byte_budget {
                writeln!(out, "  Byte budget ({limit}) could expire more points.").unwrap();
            }
        } else {
            out.push_str("  No pre-switch save requested.\n");
        }
    }
}

#[test]
fn historical_effects_never_print_untrusted_labels_or_infer_missing_evidence() {
    use serde_json::json;
    let mut receipt = json!({"mode":"copy", "previous_access":{"network":"balanced","exchange":true,"required_routes":2},"network":"off","exchange":false,"before_save":true,"retention":{"byte_budget":null,"expiring":["one","private-point"],"expiring_sessions":["private-point"]}});
    let mut output = String::new();
    Summary::read("migrate", &receipt)
        .unwrap()
        .describe(&mut output);
    assert!(output.contains("Rolling-limit estimate: 2\n  With conversations: 1"));
    assert!(!output.contains("private-point"));
    for invalid in [json!(["other"]), json!(["one", "one"]), json!(null)] {
        receipt["retention"]["expiring_sessions"] = invalid;
        assert!(Summary::read("migrate", &receipt).is_none());
    }
    receipt["retention"] = json!({"expiring":[],"byte_budget":1048576});
    let summary = Summary::read("migrate", &receipt).unwrap();
    assert_eq!(json!(summary)["pre_switch_save"]["byte_budget"], 1048576);
    output.clear();
    summary.describe(&mut output);
    assert!(output.contains("Rolling-limit estimate: 0") && output.contains("could expire more"));
    receipt["retention"] = Value::Null;
    assert!(Summary::read("migrate", &receipt).is_none());
    receipt["before_save"] = false.into();
    assert!(
        Summary::read("migrate", &receipt)
            .unwrap()
            .pre_switch_save
            .is_none()
    );
    receipt["previous_access"]["network"] = "private-route".into();
    assert!(Summary::read("migrate", &receipt).is_none());
    assert!(Summary::read("migrate", &json!({"mode":"copy"})).is_none());
}

#[test]
fn conflicting_mode_receipts_do_not_claim_a_destination() {
    use serde_json::json;
    let live = "Live Mode — Original Workspace";
    let draft = "Draft Mode — Copy Workspace";
    for (from, to, approval) in [
        (draft, live, json!("a".repeat(64))),
        (live, draft, Value::Null),
    ] {
        let mut receipt = json!({"source":from,"target":to,"approve_live":approval,
            "previous_access":{"network":"off","exchange":false,"required_routes":0},
            "network":"off","exchange":false,"before_save":false,"retention":null});
        assert!(Summary::read("mode", &receipt).is_some());
        receipt["target"] = from.into();
        assert!(Summary::read("mode", &receipt).is_none());
        receipt["target"] = to.into();
        receipt["previous_access"]["required_routes"] = 1.into();
        assert!(Summary::read("mode", &receipt).is_none());
        receipt["previous_access"]["required_routes"] = 0.into();
        receipt["approve_live"] = "invalid".into();
        assert!(Summary::read("mode", &receipt).is_none());
    }
}
