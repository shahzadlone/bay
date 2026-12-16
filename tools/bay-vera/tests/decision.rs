use std::io::Write;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const REVIEW: &str = "b2222222-2222-4222-8222-222222222222";
const OTHER: &str = "c3333333-3333-4333-8333-333333333333";
const DIGEST: &str = "a8974eba53c1ea43185dc6ab8ed3dc94356c708af2b32f76402038794bad8c94";

fn approved() -> Value {
    json!({
        "type": "note.v1", "permission": "read", "actor": REVIEW,
        "audience": REVIEW, "digest": DIGEST,
        "grant": {"audience": REVIEW, "digest": DIGEST}
    })
}

fn invoke(input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bay-vera"))
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn decide(request: &Value, expected: &[u8]) {
    let output = invoke(&serde_json::to_vec(request).unwrap());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected, "{request}");
    assert!(output.stderr.is_empty());
}

#[test]
fn only_a_live_grant_can_supply_the_recipient_tuple() {
    let mut request = approved();
    request.as_object_mut().unwrap().remove("grant");
    decide(&request, b"deny\n");
    let mut request = approved();
    decide(&request, b"allow\n");
    request["grant"] = Value::Null;
    decide(&request, b"deny\n");
}

#[test]
fn vera_checks_both_principal_and_audience_scoped_object() {
    for (field, value) in [
        ("actor", OTHER),
        ("audience", OTHER),
        ("digest", &"f".repeat(64)),
    ] {
        let mut request = approved();
        request[field] = value.into();
        decide(&request, b"deny\n");
    }
}

#[test]
fn status_requires_the_current_recipient_and_exact_signed_body() {
    let mut request = approved();
    request["type"] = "status.v1".into();
    decide(&request, b"allow\n");
    for field in ["actor", "audience", "digest", "permission"] {
        let mut changed = request.clone();
        changed[field] = match field {
            "permission" => "apply".into(),
            "digest" => "f".repeat(64).into(),
            _ => OTHER.into(),
        };
        decide(&changed, b"deny\n");
    }
    request["grant"] = Value::Null;
    decide(&request, b"deny\n");
}

#[test]
fn no_admin_or_other_operation_even_for_the_recipient() {
    for permission in ["owner", "admin", "recipient", "update", "delete", "apply"] {
        let mut request = approved();
        request["permission"] = permission.into();
        decide(&request, b"deny\n");
    }
    let mut request = approved();
    request["type"] = "files.v1".into();
    decide(&request, b"deny\n");
}

#[test]
fn matching_malformed_identifiers_never_authorize_a_note() {
    for audience in ["*", "", "did:key:owner", &REVIEW.to_uppercase()] {
        let mut request = approved();
        request["actor"] = audience.into();
        request["audience"] = audience.into();
        request["grant"]["audience"] = audience.into();
        decide(&request, b"deny\n");
    }
    let mut request = approved();
    request["digest"] = "abc".into();
    request["grant"]["digest"] = "abc".into();
    decide(&request, b"deny\n");
}

#[test]
fn reject_unbounded_ambiguous_or_extensible_requests_without_output() {
    let valid = approved().to_string();
    for input in [
        format!("{valid}{}", " ".repeat(1024)),
        format!("{valid}{valid}"),
        format!("\x0c{valid}"),
        valid.replacen('{', "{\"actor\":\"*\",", 1),
        valid.replacen('{', "{\"policy\":\"custom\",", 1),
        valid.replace("\"grant\":{", "\"grant\":{\"admin\":true,"),
        json!([
            "note.v1",
            "read",
            REVIEW,
            REVIEW,
            DIGEST,
            approved()["grant"]
        ])
        .to_string(),
        {
            let mut request = approved();
            request["grant"] = json!([REVIEW, DIGEST]);
            request.to_string()
        },
    ] {
        let output = invoke(input.as_bytes());
        assert!(!output.status.success(), "{input}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }
}
