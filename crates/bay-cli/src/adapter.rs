//! Private host pipe. Never mount the transport in the workspace.
use crate::{
    Result,
    config::{self, Config},
    runtime, store,
};
use bay_execution::{
    self as api, Action, Hello, Kind, Receipt, Reply, Request, State, Target, Task, Usage, Welcome,
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, BufRead, Write},
    os::unix::{fs::MetadataExt, process::ExitStatusExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn audit_sample(ws: &Path, cfg: &Config, monotonic_ms: u64) -> Option<api::audit::Observation> {
    use api::audit::Capacity;
    let report = bay_broker::audit_capacity(ws, cfg.id).ok()?;
    Some(api::audit::Observation {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        capacity: match report.state {
            "absent" => Capacity::Absent,
            "normal" => Capacity::Normal,
            "low" => Capacity::Low,
            "exhausted" => Capacity::Exhausted,
            _ => return None,
        },
        unknown_approvals: report.unknown_approvals.try_into().ok()?,
        unknown_requests: report.unknown_requests.try_into().ok()?,
    })
}

pub(crate) fn serve(root: &Path, owner: String, args: &[String]) -> Result<()> {
    let mut meter = None;
    let mut required_run = None;
    let mut required_window = None;
    let mut group_reader = None;
    let mut group_feature = None;
    let mut group_window = None;
    let mut repair = None;
    let step;
    let read_only;
    let (observer, advance) = match args {
        [] => (None, None),
        [cmd, id, options @ ..]
            if matches!(
                cmd.as_str(),
                "resources"
                    | "traffic"
                    | "terminals"
                    | "status"
                    | "trials"
                    | "history"
                    | "wip"
                    | "requirements"
                    | "tools"
                    | "deadlines"
                    | "audit"
                    | "peer-pause"
                    | "profile-updates"
            ) =>
        {
            let feature = match (cmd.as_str(), options) {
                ("resources", []) => api::resources::FEATURE,
                ("traffic", []) => api::traffic::FEATURE,
                ("terminals", []) => api::terminals::FEATURE,
                ("trials", []) => api::trials::FEATURE,
                ("trials", [flag]) if flag == "--recovery" => api::trials::RECOVERY,
                ("history", []) => api::history::FEATURE,
                ("history", [flag]) if flag == "--retention" => api::history::RETENTION,
                ("history", [flag]) if flag == "--storage" => api::history::STORAGE,
                ("history", [flag]) if flag == "--savings" => api::history::SAVINGS,
                ("wip", []) => api::wip::FEATURE,
                ("requirements", []) => api::requirements::FEATURE,
                ("requirements", [option, seconds]) if option == "--min-remaining" => {
                    required_window = Some(runtime::routes::minimum_seconds(seconds)?);
                    api::requirements::SAVED_WINDOW
                }
                ("requirements", [flag, epoch, rest @ ..]) if flag == "--run" => {
                    let id = Uuid::try_parse(epoch)
                        .ok()
                        .filter(|id| api::resources::valid_epoch(*id))
                        .ok_or_else(|| crate::Error::Refused("expected a run UUID".into()))?;
                    required_run = Some(id);
                    match rest {
                        [] => api::requirements::RUNTIME,
                        [option, seconds] if option == "--min-remaining" => {
                            required_window = Some(runtime::routes::minimum_seconds(seconds)?);
                            api::requirements::WINDOW
                        }
                        _ => {
                            return Err(crate::Error::Refused(
                                "expected --min-remaining SECONDS".into(),
                            ));
                        }
                    }
                }
                ("tools", []) => api::tools::FEATURE,
                ("deadlines", []) => api::deadlines::FEATURE,
                ("audit", []) => api::audit::FEATURE,
                ("peer-pause", []) => api::peer_pause::FEATURE,
                ("profile-updates", []) => api::profiles::FEATURE,
                ("status", []) => api::status::FEATURE,
                ("status", [flag]) if flag == "--git" => api::status::GIT_FEATURE,
                _ => {
                    return Err(crate::Error::Refused(
                        "unexpected observer arguments".into(),
                    ));
                }
            };
            let id = Uuid::parse_str(id)
                .map_err(|_| crate::Error::Refused("expected workspace UUID".into()))?;
            let ws = root.join("workspaces").join(id.to_string());
            store::private(&ws)?;
            let directory = std::fs::File::open(&ws)?;
            let cfg = config::load(root, &ws)?;
            if let Some(epoch) = required_run {
                require!(
                    crate::scope::Scope::recorded_epoch(&ws).ok() == Some(epoch),
                    "Requested run unavailable"
                );
            }
            meter = Some((ws, directory, cfg, [feature]));
            (None, None)
        }
        [cmd, id, flag, revision, options @ ..] if cmd == "group" && flag == "--revision" => {
            group_feature = match options {
                [] => None,
                [opt] if opt == "--closure" => Some(api::GROUP_WRITER_CLOSURE),
                [opt] if opt == "--tools" => Some(api::GROUP_TOOLS),
                [opt, seconds] if opt == "--min-remaining" => {
                    group_window = Some((
                        runtime::routes::minimum_seconds(seconds)?,
                        api::GROUP_CHECK_WINDOW,
                    ));
                    None
                }
                [model, opt, seconds] if model == "--require-model" && opt == "--min-remaining" => {
                    group_window = Some((
                        runtime::routes::minimum_seconds(seconds)?,
                        api::GROUP_CHECK_MODEL,
                    ));
                    None
                }
                _ => {
                    return Err(crate::Error::Refused(
                        "unexpected group reader arguments".into(),
                    ));
                }
            };
            group_reader = Some(crate::group::Reader::bind(root, id, revision)?);
            (None, None)
        }
        [cmd, ..] if cmd == "repair-preview" => {
            repair = Some(bay_transfer::RepairObserver::bind(args)?);
            (None, None)
        }
        [cmd, ..] if cmd == "transfer" => {
            read_only = bay_transfer::TransferObserver::bind(args)?;
            (Some(&read_only), None)
        }
        [cmd, ..] if cmd == "advance" => {
            step = bay_transfer::TransferStep::bind(args)?;
            (Some(step.observer()), Some(&step))
        }
        _ => {
            return Err(crate::Error::Refused(
                "expected adapter, adapter group UUID --revision N, adapter resources UUID, adapter traffic UUID, adapter terminals UUID, adapter trials UUID, adapter history UUID [--retention|--storage|--savings], adapter wip UUID, adapter requirements UUID, adapter tools UUID, adapter deadlines UUID, adapter audit UUID, adapter peer-pause UUID, adapter profile-updates UUID, adapter status UUID [--git], adapter transfer, adapter repair-preview or adapter advance"
                    .into(),
            ));
        }
    };
    let features: &[&str] = if let Some((_, _, _, features)) = &meter {
        features
    } else if let Some(feature) = group_feature.or(group_window.map(|(_, feature)| feature)) {
        &[api::GROUP_READER, api::GROUP_INVENTORY, feature]
    } else if group_reader.is_some() {
        &[
            api::GROUP_READER,
            api::GROUP_INVENTORY,
            api::GROUP_WRITERS,
            api::GROUP_CHECK,
            api::GROUP_EXPORTS,
        ]
    } else if let Some(step) = advance {
        use bay_transfer::TransferAuthority;
        match step.authority() {
            TransferAuthority::Advance => &[
                api::TRANSFER_INSPECT,
                api::TRANSFER_ADVANCE,
                api::TRANSFER_LIMITS,
                api::TRANSFER_AUTHORITY,
            ],
            TransferAuthority::Stage => &[
                api::TRANSFER_INSPECT,
                api::TRANSFER_STAGE,
                api::TRANSFER_LIMITS,
                api::TRANSFER_AUTHORITY,
            ],
            TransferAuthority::Publish => &[
                api::TRANSFER_INSPECT,
                api::TRANSFER_PUBLISH,
                api::TRANSFER_AUTHORITY,
            ],
        }
    } else if repair.is_some() {
        &[api::repair::FEATURE]
    } else if observer.is_some() {
        &[api::TRANSFER_INSPECT]
    } else {
        api::FEATURES
    };
    // Hold the original inode open so a detached client cannot follow a
    // restored copy at the same path, even if the copy has the same owner.
    let registry = std::fs::File::open(root)?;
    let original = registry.metadata()?;
    let current = || -> Result<bool> {
        let named = root.symlink_metadata()?;
        Ok(
            (named.dev(), named.ino()) == (original.dev(), original.ino())
                && store::owner(root)? == owner,
        )
    };
    let mut stale = false;
    let mut reader = io::stdin().lock();
    let mut writer = io::stdout().lock();
    let hello: Hello = api::read_json(&mut reader)?;
    let journal_required = (observer.is_some() || repair.is_some())
        && hello.required.iter().any(|f| f == api::TRANSFER_JOURNAL);
    let journal_feature = journal_required.then_some(api::TRANSFER_JOURNAL);
    let guest_attention = matches!(features, [api::status::FEATURE | api::status::GIT_FEATURE])
        && hello
            .required
            .iter()
            .any(|s| s == api::status::GUEST_ATTENTION);
    let features: &[&str] = if guest_attention {
        &[features[0], api::status::GUEST_ATTENTION]
    } else {
        features
    };
    require!(
        hello.major == 1
            && (advance.is_none() || hello.required.iter().any(|s| s == features[1]))
            && (!journal_required
                || advance.is_some()
                || hello.required.iter().any(|s| s == features[0]))
            && (meter.is_none() || hello.required.iter().any(|s| s == features[0]))
            && (repair.is_none() || hello.required.iter().any(|s| s == api::repair::FEATURE))
            && (group_reader.is_none() || hello.required.iter().any(|s| s == api::GROUP_READER))
            && group_window.is_none_or(|(_, feature)| hello.required.iter().any(|s| s == feature))
            && group_feature.is_none_or(|feature| hello.required.iter().any(|s| s == feature))
            && hello
                .required
                .iter()
                .all(|f| features.contains(&f.as_str()) || journal_feature == Some(f.as_str())),
        "unsupported protocol or required capability"
    );
    api::write_json(
        &mut writer,
        &Welcome {
            major: 1,
            features: features
                .iter()
                .copied()
                .chain(journal_feature)
                .map(str::to_owned)
                .collect(),
            owner: owner.clone(),
            max_data: api::MAX_DATA,
            max_ms: api::MAX_MS,
        },
    )?;
    writer.flush()?;
    while !reader.fill_buf()?.is_empty() {
        let req: Request = api::read_json(&mut reader)?;
        let bytes = Kind::Input.read(&mut reader)?;
        let mut response = Response::new(req.request);
        stale = stale || !current().unwrap_or(false);
        if stale {
            response.meta.state = State::Stale;
        } else if let Some((ws, directory, cfg, [feature])) = &meter {
            let valid = || -> Result<bool> {
                store::private(ws)?;
                let pinned = directory.metadata()?;
                let named = ws.symlink_metadata()?;
                Ok((pinned.dev(), pinned.ino()) == (named.dev(), named.ino())
                    && config::load(root, ws)? == *cfg
                    && required_run.is_none_or(|epoch| {
                        crate::scope::Scope::recorded_epoch(ws).ok() == Some(epoch)
                    }))
            };
            response.meta.state = match (*feature, req.action) {
                _ if !valid().unwrap_or(false) => {
                    stale = true;
                    State::Stale
                }
                (
                    api::traffic::FEATURE,
                    Action::Traffic {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::profiles::FEATURE,
                    Action::ProfileUpdates {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::peer_pause::FEATURE,
                    Action::PeerPause {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::audit::FEATURE,
                    Action::Audit {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::deadlines::FEATURE,
                    Action::Deadlines {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::tools::FEATURE,
                    Action::Tools {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::requirements::RUNTIME | api::requirements::WINDOW,
                    Action::RuntimeRequirements {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::requirements::FEATURE | api::requirements::SAVED_WINDOW,
                    Action::Requirements {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::wip::FEATURE,
                    Action::Wip {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::history::STORAGE | api::history::SAVINGS,
                    Action::HistoryStorage {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::history::RETENTION,
                    Action::Retention {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::history::FEATURE,
                    Action::History {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::trials::FEATURE | api::trials::RECOVERY,
                    Action::Trials {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::resources::FEATURE,
                    Action::Resources {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::terminals::FEATURE,
                    Action::Terminals {
                        owner,
                        workspace,
                        generation,
                    },
                )
                | (
                    api::status::FEATURE,
                    Action::Status {
                        owner,
                        workspace,
                        generation,
                        git: false,
                    },
                )
                | (
                    api::status::GIT_FEATURE,
                    Action::Status {
                        owner,
                        workspace,
                        generation,
                        git: true,
                    },
                ) if bytes.is_empty() => {
                    if owner != cfg.owner || workspace != cfg.id || generation != cfg.generation {
                        State::Stale
                    } else {
                        'sample: {
                            let mut started = matches!(
                                *feature,
                                api::status::FEATURE
                                    | api::status::GIT_FEATURE
                                    | api::trials::FEATURE
                                    | api::trials::RECOVERY
                                    | api::history::FEATURE
                                    | api::history::RETENTION
                                    | api::history::STORAGE
                                    | api::history::SAVINGS
                                    | api::wip::FEATURE
                                    | api::requirements::FEATURE
                                    | api::requirements::SAVED_WINDOW
                                    | api::tools::FEATURE
                                    | api::deadlines::FEATURE
                                    | api::audit::FEATURE
                                    | api::peer_pause::FEATURE
                                    | api::profiles::FEATURE
                            )
                            .then(api::resources::now_ms);
                            let reading = match *feature {
                                api::traffic::FEATURE => {
                                    let sample =
                                        crate::resource_view::traffic::Reading::read(ws, cfg)
                                            .observation();
                                    // A cached sample can already be nearly a second old.
                                    started = Some(sample.monotonic_ms);
                                    Some(serde_json::to_vec(&sample)?)
                                }
                                api::peer_pause::FEATURE => {
                                    use api::peer_pause::{Evidence, Observation};
                                    let evidence = match bay_peers::verify_pause(root, cfg.id) {
                                        Ok(bay_peers::PauseJournal::Absent) => {
                                            Evidence::PausedWithoutJournal
                                        }
                                        Ok(bay_peers::PauseJournal::Retired) => {
                                            Evidence::RetiredLocally
                                        }
                                        Err(bay_peers::Error::NotPaused) => Evidence::NotPaused,
                                        Err(bay_peers::Error::Busy) => {
                                            break 'sample State::Capacity;
                                        }
                                        Err(_) => break 'sample State::SetupFailed,
                                    };
                                    Some(serde_json::to_vec(&Observation {
                                        workspace,
                                        generation,
                                        monotonic_ms: started.unwrap(),
                                        evidence,
                                    })?)
                                }
                                api::audit::FEATURE => {
                                    let Some(sample) = audit_sample(ws, cfg, started.unwrap())
                                    else {
                                        break 'sample State::SetupFailed;
                                    };
                                    Some(serde_json::to_vec(&sample)?)
                                }
                                api::deadlines::FEATURE => {
                                    match runtime::routes::deadline_counts(
                                        ws,
                                        cfg,
                                        started.unwrap(),
                                    ) {
                                        Ok(sample) => Some(serde_json::to_vec(&sample)?),
                                        Err(_) => break 'sample State::SetupFailed,
                                    }
                                }
                                api::tools::FEATURE | api::profiles::FEATURE => {
                                    let sample = if *feature == api::profiles::FEATURE {
                                        crate::actions::profile_counts(
                                            root,
                                            ws,
                                            cfg,
                                            started.unwrap(),
                                        )
                                        .map(|sample| serde_json::to_vec(&sample))
                                    } else {
                                        crate::tools::counts(root, ws, cfg, started.unwrap())
                                            .map(|sample| serde_json::to_vec(&sample))
                                    };
                                    match sample {
                                        Ok(bytes) => Some(bytes?),
                                        Err(_)
                                            if !valid().unwrap_or(false)
                                                || !current().unwrap_or(false) =>
                                        {
                                            stale = true;
                                            break 'sample State::Stale;
                                        }
                                        Err(
                                            crate::Error::Busy(_)
                                            | crate::Error::History(bay_history::Error::Filesystem(
                                                rustix::io::Errno::AGAIN,
                                            )),
                                        ) => break 'sample State::Capacity,
                                        Err(_) => break 'sample State::SetupFailed,
                                    }
                                }
                                api::requirements::RUNTIME | api::requirements::WINDOW => {
                                    match runtime::routes::Reading::read_window(
                                        ws,
                                        cfg,
                                        required_window,
                                    ) {
                                        Ok(reading) => {
                                            let sample = reading.counts(cfg);
                                            if Some(sample.run_epoch) != required_run {
                                                stale = true;
                                                break 'sample State::Stale;
                                            }
                                            started = Some(sample.monotonic_ms);
                                            Some(match required_window {
                                                Some(seconds) => serde_json::to_vec(
                                                    &api::requirements::Window::new(
                                                        sample, seconds,
                                                    ),
                                                )?,
                                                None => serde_json::to_vec(&sample)?,
                                            })
                                        }
                                        Err(_)
                                            if !valid().unwrap_or(false)
                                                || !current().unwrap_or(false) =>
                                        {
                                            stale = true;
                                            break 'sample State::Stale;
                                        }
                                        Err(_) => break 'sample State::SetupFailed,
                                    }
                                }
                                api::requirements::FEATURE | api::requirements::SAVED_WINDOW => {
                                    match runtime::routes::counts(
                                        ws,
                                        cfg,
                                        started.unwrap(),
                                        required_window,
                                    ) {
                                        Ok(bytes) => Some(bytes),
                                        Err(
                                            crate::Error::Busy(_)
                                            | crate::Error::History(bay_history::Error::Filesystem(
                                                rustix::io::Errno::AGAIN,
                                            )),
                                        ) => break 'sample State::Capacity,
                                        Err(_) => break 'sample State::SetupFailed,
                                    }
                                }
                                api::wip::FEATURE => {
                                    let shelf = match crate::wip::snapshot(root, cfg) {
                                        Ok(shelf) => shelf,
                                        Err(crate::Error::Busy(_)) => {
                                            break 'sample State::Capacity;
                                        }
                                        Err(_) => break 'sample State::SetupFailed,
                                    };
                                    Some(serde_json::to_vec(&api::wip::Observation {
                                        workspace,
                                        generation,
                                        monotonic_ms: started.unwrap(),
                                        shelf,
                                    })?)
                                }
                                api::history::STORAGE | api::history::SAVINGS => {
                                    let (storage, savings) =
                                        match history_storage(ws, cfg, started.unwrap()) {
                                            Ok(value) => value,
                                            Err(state) => break 'sample state,
                                        };
                                    if *feature == api::history::STORAGE {
                                        Some(serde_json::to_vec(&storage)?)
                                    } else if let Some(data) = savings {
                                        Some(serde_json::to_vec(&api::history::Savings {
                                            storage,
                                            deduplication_bytes: data.deduplication_bytes,
                                            compression_bytes: data.compression_bytes,
                                            frame_header_bytes: data.frame_header_bytes,
                                            encoded_object_bytes: data.encoded_object_bytes,
                                        })?)
                                    } else {
                                        break 'sample State::SetupFailed;
                                    }
                                }
                                api::history::RETENTION => {
                                    let next = match bay_history::try_next_save(
                                        ws,
                                        cfg.checkpoints.limit(),
                                    ) {
                                        Ok(next) => next,
                                        Err(err) => break 'sample history_error(err),
                                    };
                                    Some(serde_json::to_vec(&api::history::Retention {
                                        workspace,
                                        generation,
                                        monotonic_ms: started.unwrap(),
                                        expiring: next.expiring.len(),
                                        expiring_sessions: next.expiring_sessions.len(),
                                        budget_active: next.byte_budget.is_some(),
                                    })?)
                                }
                                api::history::FEATURE => match recent(ws, cfg, started.unwrap()) {
                                    Ok(value) => Some(serde_json::to_vec(&value)?),
                                    Err(state) => break 'sample state,
                                },
                                api::trials::RECOVERY => {
                                    match crate::trial::recovery_snapshot(
                                        root,
                                        cfg,
                                        started.unwrap(),
                                    ) {
                                        Ok(value) => Some(serde_json::to_vec(&value)?),
                                        Err(crate::Error::Busy(_)) => {
                                            break 'sample State::Capacity;
                                        }
                                        Err(_) => break 'sample State::SetupFailed,
                                    }
                                }
                                api::trials::FEATURE => {
                                    match crate::trial::inventory(root, cfg, started.unwrap()) {
                                        Ok(value) => Some(serde_json::to_vec(&value)?),
                                        Err(crate::Error::Busy(_)) => {
                                            break 'sample State::Capacity;
                                        }
                                        Err(_) => None,
                                    }
                                }
                                api::terminals::FEATURE => {
                                    let sample = runtime::terminals(ws, cfg);
                                    started = Some(sample.monotonic_ms);
                                    Some(serde_json::to_vec(&sample)?)
                                }
                                api::resources::FEATURE => Some(serde_json::to_vec(
                                    &crate::resource_view::sample(ws, cfg),
                                )?),
                                _ => crate::dashboard::indicator_snapshot(
                                    root,
                                    ws,
                                    cfg,
                                    *feature == api::status::GIT_FEATURE,
                                    guest_attention,
                                )
                                .ok()
                                .map(|status| {
                                    serde_json::to_vec(&serde_json::json!({
                                        "monotonic_ms":started, "status":status
                                    }))
                                })
                                .transpose()?,
                            };
                            if let Some(reading) = reading
                                .filter(|_| valid().unwrap_or(false) && current().unwrap_or(false))
                            {
                                if started.is_some_and(|start| {
                                    api::resources::now_ms().saturating_sub(start)
                                        >= api::status::MAX_AGE_MS
                                }) {
                                    State::TimedOut
                                } else {
                                    response.out = reading;
                                    State::Ready
                                }
                            } else {
                                stale = true;
                                State::Stale
                            }
                        }
                    }
                }
                _ => State::PolicyDenied,
            };
        } else if let Action::TransferJournal {
            owner: expected,
            transfer,
            expected: pin,
        } = &req.action
        {
            response.meta.state = if !journal_required || !bytes.is_empty() {
                State::PolicyDenied
            } else if expected != &owner {
                State::Stale
            } else {
                let result = match (observer, repair.as_ref()) {
                    (Some(bound), _) => bound.bind_journal(root, *transfer, pin.as_deref()),
                    (_, Some(reader)) => reader.bind_journal(root, *transfer, pin.as_deref()),
                    _ => unreachable!("journal negotiation requires a transfer launcher"),
                };
                match result {
                    Ok(id) => {
                        response.out = serde_json::to_vec(
                            &serde_json::json!({"transfer_id":transfer,"journal_id":id}),
                        )?;
                        State::Ready
                    }
                    Err(bay_transfer::Error::ResumeChanged) => State::Stale,
                    Err(_) => State::SetupFailed,
                }
            };
            stale = response.meta.state != State::Ready;
        } else if let Some(bound) = &mut repair {
            response.meta.state = match req.action {
                Action::TransferRepairPreview {
                    owner: expected,
                    transfer,
                    cursor,
                } if bytes.is_empty() && (!journal_required || bound.journal_bound()) => {
                    if owner != expected {
                        State::Stale
                    } else {
                        match bound.page(root, transfer, cursor) {
                            Ok(page) => {
                                response.out = page;
                                State::Ready
                            }
                            Err(bay_transfer::Error::RepairChanged) => State::Stale,
                            Err(_) => State::SetupFailed,
                        }
                    }
                }
                _ => State::PolicyDenied,
            };
        } else if journal_required
            && observer.is_some_and(|reader| !reader.journal_bound())
            && (advance.is_none()
                || matches!(
                    req.action,
                    Action::TransferAdvance { .. }
                        | Action::TransferPublish { .. }
                        | Action::TransferStage { .. }
                ))
        {
            response.meta.state = State::PolicyDenied;
        } else if let Some(bound) = observer {
            response.meta.state = transfer_request(
                root,
                &owner,
                bound,
                advance,
                req.action,
                &bytes,
                &mut response.out,
            );
        } else if let Some(pin) = &group_reader {
            response.meta.state = match &req.action {
                Action::GroupInventory {
                    owner: who,
                    group,
                    revision,
                }
                | Action::GroupTools {
                    owner: who,
                    group,
                    revision,
                }
                | Action::GroupWriterClosure {
                    owner: who,
                    group,
                    revision,
                }
                | Action::GroupWriters {
                    owner: who,
                    group,
                    revision,
                }
                | Action::GroupCheck {
                    owner: who,
                    group,
                    revision,
                }
                | Action::GroupCheckWindow {
                    owner: who,
                    group,
                    revision,
                    ..
                }
                | Action::GroupCheckModel {
                    owner: who,
                    group,
                    revision,
                    ..
                }
                | Action::GroupExports {
                    owner: who,
                    group,
                    revision,
                    ..
                } if who == &owner
                    && *group == pin.id
                    && *revision == pin.revision
                    && match &req.action {
                        Action::GroupInventory { .. } => true,
                        Action::GroupWriterClosure { .. } => {
                            group_feature == Some(api::GROUP_WRITER_CLOSURE)
                        }
                        Action::GroupTools { .. } => group_feature == Some(api::GROUP_TOOLS),
                        Action::GroupCheckWindow {
                            minimum_remaining_seconds,
                            ..
                        } => {
                            group_window
                                == Some((*minimum_remaining_seconds, api::GROUP_CHECK_WINDOW))
                        }
                        Action::GroupCheckModel {
                            minimum_remaining_seconds,
                            ..
                        } => {
                            group_window
                                == Some((*minimum_remaining_seconds, api::GROUP_CHECK_MODEL))
                        }
                        _ => group_feature.is_none() && group_window.is_none(),
                    }
                    && bytes.is_empty() =>
                {
                    let state = match group_request(root, req.action, Some(pin), &mut response.out)
                    {
                        Ok(state) => state,
                        Err(crate::Error::Busy(_)) => State::Capacity,
                        Err(_) => State::SetupFailed,
                    };
                    if state == State::Stale || !current().unwrap_or(false) {
                        stale = true;
                        response.out.clear();
                        State::Stale
                    } else {
                        state
                    }
                }
                _ => State::PolicyDenied,
            };
        } else if dispatch(root, req.action, &bytes, &mut response).is_err() {
            response = Response::new(req.request);
        }
        api::write_json(&mut writer, &response.meta)?;
        Kind::Output.write(&mut writer, &response.out)?;
        Kind::Error.write(&mut writer, &response.err)?;
        writer.flush()?;
    }
    Ok(())
}

fn history_error(err: bay_history::Error) -> State {
    match err {
        bay_history::Error::Filesystem(rustix::io::Errno::AGAIN) => State::Capacity,
        _ => State::SetupFailed,
    }
}

fn history_storage(
    ws: &Path,
    cfg: &Config,
    monotonic_ms: u64,
) -> std::result::Result<(api::history::Storage, Option<bay_history::Savings>), State> {
    let _guard = runtime::history_reader(ws).map_err(|err| match err {
        crate::Error::Busy(_) => State::Capacity,
        _ => State::SetupFailed,
    })?;
    let usage = bay_history::try_usage(ws).map_err(history_error)?;
    let detail = usage.storage.ok_or(State::SetupFailed)?;
    let storage = api::history::Storage {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        logical_bytes: usage.logical_bytes,
        allocated_bytes: detail.allocated_bytes,
        charged_bytes: usage.charged_bytes,
        max_storage: usage.max_storage,
        protected_and_pinned_bytes: detail.protected_and_pinned_bytes,
        rolling_only_bytes: detail.rolling_only_bytes,
        undo_only_bytes: detail.undo_only_bytes,
        cleanup_pending: detail.cleanup_pending,
    };
    Ok((storage, detail.savings))
}

fn recent(
    ws: &Path,
    cfg: &Config,
    monotonic_ms: u64,
) -> std::result::Result<api::history::Observation, State> {
    let (retained, events) = bay_history::recent_events(ws).map_err(history_error)?;
    let value = api::history::Observation {
        workspace: cfg.id,
        generation: cfg.generation,
        monotonic_ms,
        retained,
        events: events
            .into_iter()
            .map(|e| api::history::Event {
                sequence: e.sequence,
                cause: e.cause,
                protected: e.protected,
                pinned: e.pinned,
                session: e.session,
                incomplete: e.incomplete,
            })
            .collect(),
    };
    if !value.valid_for(cfg.id, cfg.generation, monotonic_ms) {
        return Err(State::SetupFailed);
    }
    Ok(value)
}

fn transfer_request(
    root: &Path,
    owner: &str,
    bound: &bay_transfer::TransferObserver,
    advance: Option<&bay_transfer::TransferStep>,
    action: Action,
    input: &[u8],
    out: &mut Vec<u8>,
) -> State {
    if !input.is_empty() {
        return State::PolicyDenied;
    }
    use bay_transfer::TransferAuthority;
    let (expected, transfer, step) = match (action, advance) {
        (Action::TransferInspect { owner, transfer }, _) => (owner, transfer, None),
        (
            Action::TransferAuthority {
                owner: expected,
                transfer,
            },
            Some(step),
        ) => {
            if owner != expected || !bound.matches(transfer) {
                return State::Stale;
            }
            let authority = api::TransferAuthority {
                transfer_id: transfer,
                mode: match step.authority() {
                    TransferAuthority::Advance => api::TransferMode::Advance,
                    TransferAuthority::Stage => api::TransferMode::Stage,
                    TransferAuthority::Publish => api::TransferMode::Publish,
                },
                expect_resume: step.expect_resume().map(str::to_owned),
                through_chunk: step.through_chunk(),
                bytes_per_second: step.bytes_per_second(),
            };
            return match serde_json::to_vec(&authority) {
                Ok(bytes) => {
                    *out = bytes;
                    State::Ready
                }
                Err(_) => State::SetupFailed,
            };
        }
        (
            Action::TransferLimits {
                owner: expected,
                transfer,
            },
            Some(step),
        ) if step.authority() != TransferAuthority::Publish => {
            if owner != expected || !bound.matches(transfer) {
                return State::Stale;
            }
            let limits = api::TransferLimits {
                transfer_id: transfer,
                through_chunk: step.through_chunk(),
                bytes_per_second: step.bytes_per_second(),
            };
            return match serde_json::to_vec(&limits) {
                Ok(bytes) => {
                    *out = bytes;
                    State::Ready
                }
                Err(_) => State::SetupFailed,
            };
        }
        (
            Action::TransferAdvance {
                owner,
                transfer,
                verified_bytes,
            },
            Some(step),
        ) if step.authority() == TransferAuthority::Advance => {
            (owner, transfer, Some((step, verified_bytes)))
        }
        (
            Action::TransferStage {
                owner,
                transfer,
                verified_bytes,
            },
            Some(step),
        ) if step.authority() == TransferAuthority::Stage => {
            (owner, transfer, Some((step, verified_bytes)))
        }
        (
            Action::TransferPublish {
                owner,
                transfer,
                verified_bytes,
            },
            Some(step),
        ) if step.authority() == TransferAuthority::Publish => {
            (owner, transfer, Some((step, verified_bytes)))
        }
        _ => return State::PolicyDenied,
    };
    if !bound.matches(transfer) || owner != expected {
        return State::Stale;
    }
    let result = match step {
        Some((step, offset)) => step.advance(root, offset),
        None => bound.inspect(root).map(Some),
    };
    match result {
        Ok(Some(progress)) => {
            *out = progress;
            State::Ready
        }
        Ok(None) | Err(bay_transfer::Error::ResumeChanged) => State::Stale,
        Err(bay_transfer::Error::ProgressLimit) => State::PolicyDenied,
        Err(bay_transfer::Error::TransferPublished(_)) => State::Lost,
        Err(_) => State::SetupFailed,
    }
}

struct Response {
    meta: Reply,
    out: Vec<u8>,
    err: Vec<u8>,
}
impl Response {
    fn new(id: Uuid) -> Self {
        Self {
            meta: Reply::new(id, State::SetupFailed),
            out: vec![],
            err: vec![],
        }
    }
    fn collect(&mut self, bundle: api::Bundle, data: Vec<u8>, deadline: Option<api::Deadline>) {
        if deadline.is_some_and(api::Deadline::expired) {
            self.meta.state = State::PolicyDenied;
            return;
        }
        self.meta.bundle = Some(bundle);
        self.out = data;
        self.meta.state = State::Collected;
    }
    fn finish(&mut self, receipt: Receipt, replay: bool) {
        self.meta.state = receipt.state;
        self.meta.receipt = Some(receipt);
        self.meta.replay = replay;
    }
}
#[test]
fn expired_trial_download_withholds_manifest_and_contents() {
    let mut reply = Response::new(Uuid::new_v4());
    let bundle = api::Bundle {
        path: "output".into(),
        entries: vec![api::Entry::File {
            path: String::new(),
            mode: 0o600,
            bytes: 5,
            sha256: format!("{:x}", Sha256::digest(b"trial")),
        }],
    };
    reply.collect(
        bundle,
        b"trial".to_vec(),
        Some(api::Deadline {
            boot_ms: u64::MAX,
            unix_ms: Some(1),
        }),
    );
    assert_eq!(reply.meta.state, State::PolicyDenied);
    assert!(reply.meta.bundle.is_none() && reply.out.is_empty());
}

fn target(ws: &Path, cfg: &Config, access: Option<&crate::trial::Access>) -> Result<Target> {
    // Bind the approved tool set, not the bytes of a large executable on each call.
    // Old workspaces with inline ELFs need a full recipe review.
    let dir = ws.join("tools");
    let policy = if dir.try_exists()? {
        store::private(&dir)?;
        let mut pins = Vec::new();
        for name in bay_sandbox::tools::NAMES {
            let path = dir.join(name);
            if path.try_exists()? {
                if std::os::unix::fs::MetadataExt::mode(&path.symlink_metadata()?) & 0o7777 != 0o400
                {
                    pins.push((
                        name,
                        bay_sandbox::tools::installed_digest(ws, name)?.unwrap_or_default(),
                    ));
                } else {
                    pins.push((name, store::read(&path)?));
                }
            }
        }
        config::digest(&(cfg, pins))?
    } else {
        config::digest(cfg)?
    };
    let policy = match access.and_then(|a| a.model.as_ref()) {
        Some(model) => config::digest(&(&policy, model))?,
        None => policy,
    };
    Ok(Target {
        workspace: cfg.id,
        owner: cfg.owner.clone(),
        generation: cfg.generation,
        policy,
    })
}
pub(crate) fn verdict(
    ws: &Path,
    cfg: &Config,
    access: &crate::trial::Access,
    operation: Uuid,
) -> Result<bay_peers::Verdict> {
    use bay_peers::Verdict;
    let receipt = trial_receipt(ws, cfg, operation)?;
    require!(
        receipt.target == target(ws, cfg, Some(access))?,
        "Trial operation target changed"
    );
    require!(
        !receipt.stdout_truncated && !receipt.stderr_truncated,
        "Trial output truncated; no verdict"
    );
    match (receipt.state, receipt.code, receipt.signal) {
        (State::Exited, Some(0), None) => Ok(Verdict::Passed),
        (State::Exited, Some(1..=255), None) => Ok(Verdict::Failed),
        (State::Cancelled, _, _) => Ok(Verdict::Cancelled),
        _ => Err(crate::Error::Refused(
            "no definitive Trial exit verdict".into(),
        )),
    }
}

pub(crate) fn trial_receipt(ws: &Path, cfg: &Config, operation: Uuid) -> Result<Receipt> {
    let mut response = Response::new(Uuid::new_v4());
    observe(ws, cfg, operation, None, &mut response)?;
    response
        .meta
        .receipt
        .ok_or_else(|| crate::Error::Refused("missing Trial receipt".into()))
}

pub(crate) fn trial_operation(root: &Path, id: Uuid, operation: Uuid, cancel: bool) -> Result<()> {
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    let expected = if cancel {
        Some(target(&ws, &cfg, Some(&crate::trial::access(&ws, &cfg)?))?)
    } else {
        None
    };
    let mut response = Response::new(Uuid::new_v4());
    observe(&ws, &cfg, operation, expected, &mut response)?;
    if cancel {
        require!(
            response.meta.state != State::Stale,
            "Trial operation target changed"
        );
        return crate::actions::output(&serde_json::json!({
            "trial":id,"operation":operation,"state":response.meta.state,
            "requested":response.meta.state == State::CancelRequested
        }));
    }
    crate::actions::output(&response.meta.receipt)
}

fn trial_input() -> Result<Vec<u8>> {
    use std::io::{IsTerminal, Read};
    let source = io::stdin().lock();
    require!(
        !source.is_terminal(),
        "Trial --stdin needs a pipe or redirected file, not a terminal"
    );
    let mut bytes = Vec::new();
    source
        .take(api::MAX_DATA as u64 + 1)
        .read_to_end(&mut bytes)?;
    require!(
        bytes.len() <= api::MAX_DATA,
        "Trial input exceeds {} bytes",
        api::MAX_DATA
    );
    Ok(bytes)
}

pub(crate) fn trial_exec(
    root: &Path,
    id: Uuid,
    operation: Uuid,
    stdin: bool,
    task: Task,
) -> Result<()> {
    let ws = root.join("trials").join(id.to_string());
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    let target = target(&ws, &cfg, Some(&crate::trial::access(&ws, &cfg)?))?;
    // Do not hold a workspace lock while waiting for a producer. Dispatch
    // rechecks the target and remaining lease after EOF.
    let input = if stdin { trial_input()? } else { Vec::new() };
    let mut response = Response::new(Uuid::new_v4());
    dispatch(
        root,
        Action::Run {
            target,
            operation,
            task,
        },
        &input,
        &mut response,
    ).map_err(|error| crate::Error::Refused(format!(
        "Trial run outcome uncertain: {error}. Do not repeat. Check bay trial receipt {id} {operation} and inspect the Trial's private files."
    )))?;
    require!(
        !response.meta.replay,
        "Trial operation already recorded. No rerun or output replay. Inspect bay trial receipt {id} {operation}"
    );
    io::stdout()
        .write_all(&response.out)
        .and_then(|()| io::stdout().flush())
        .and_then(|()| io::stderr().write_all(&response.err))
        .map_err(|_| {
            crate::Error::Refused(format!(
                "Trial output failed. Check bay trial receipt {id} {operation} before retrying."
            ))
        })?;
    if response.meta.state == State::CleanupPending {
        let guidance = if response.meta.receipt.is_some() {
            format!("Check bay trial receipt {id} {operation}.")
        } else {
            "Submission blocked. Check the earlier interrupted run's receipt if known.".into()
        };
        return Err(crate::Error::Refused(format!(
            "Trial execution: CleanupPending. {guidance} Run bay trial recover {id} and compare results before submitting new work."
        )));
    }
    require!(
        response.meta.state == State::Exited,
        "Trial execution: {:?} (operation {operation})",
        response.meta.state
    );
    let receipt = response.meta.receipt.unwrap();
    require!(
        !receipt.stdout_truncated && !receipt.stderr_truncated,
        "Trial output truncated (operation {operation})"
    );
    match receipt.code {
        Some(0) => Ok(()),
        code => Err(crate::Error::Exit(code.unwrap_or(1) as u8)),
    }
}
fn group_request(
    root: &Path,
    action: Action,
    pin: Option<&crate::group::Reader>,
    out: &mut Vec<u8>,
) -> Result<State> {
    use crate::group::Observation;
    let (owner, group, revision, kind) = match action {
        Action::GroupInventory {
            owner,
            group,
            revision,
        } => (owner, group, revision, Observation::Inventory),
        Action::GroupWriters {
            owner,
            group,
            revision,
        } => (owner, group, revision, Observation::Writers),
        Action::GroupTools {
            owner,
            group,
            revision,
        } => (owner, group, revision, Observation::Tools),
        Action::GroupWriterClosure {
            owner,
            group,
            revision,
        } => (owner, group, revision, Observation::WriterClosure),
        Action::GroupCheck {
            owner,
            group,
            revision,
        } => (owner, group, revision, Observation::Check(None)),
        Action::GroupCheckWindow {
            owner,
            group,
            revision,
            minimum_remaining_seconds,
        } if minimum_remaining_seconds <= 86400 => (
            owner,
            group,
            revision,
            Observation::Check(Some(minimum_remaining_seconds)),
        ),
        Action::GroupCheckModel {
            owner,
            group,
            revision,
            minimum_remaining_seconds,
        } if minimum_remaining_seconds <= 86400 => (
            owner,
            group,
            revision,
            Observation::Model(minimum_remaining_seconds),
        ),
        Action::GroupExports {
            owner,
            group,
            revision,
            max_age_seconds,
        } => (
            owner,
            group,
            revision,
            Observation::Exports(max_age_seconds),
        ),
        _ => return Ok(State::PolicyDenied),
    };
    let Some(graph) = crate::group::observation(root, &owner, group, revision, kind, pin)? else {
        return Ok(State::Stale);
    };
    if graph.len() > api::MAX_DATA {
        return Ok(State::Capacity);
    }
    *out = graph;
    Ok(State::Ready)
}

fn dispatch(root: &Path, action: Action, input: &[u8], response: &mut Response) -> Result<()> {
    let id = match action {
        Action::Resources { .. }
        | Action::Traffic { .. }
        | Action::Terminals { .. }
        | Action::Trials { .. }
        | Action::History { .. }
        | Action::Retention { .. }
        | Action::HistoryStorage { .. }
        | Action::Wip { .. }
        | Action::Requirements { .. }
        | Action::RuntimeRequirements { .. }
        | Action::Tools { .. }
        | Action::Deadlines { .. }
        | Action::Audit { .. }
        | Action::PeerPause { .. }
        | Action::ProfileUpdates { .. }
        | Action::Status { .. }
        | Action::TransferInspect { .. }
        | Action::TransferRepairPreview { .. }
        | Action::GroupTools { .. }
        | Action::GroupWriterClosure { .. }
        | Action::GroupCheckModel { .. }
        | Action::TransferLimits { .. }
        | Action::TransferAuthority { .. }
        | Action::TransferJournal { .. }
        | Action::TransferStage { .. }
        | Action::TransferPublish { .. }
        | Action::TransferAdvance { .. } => {
            response.meta.state = State::Unsupported;
            return Ok(());
        }
        Action::GroupWriters { .. }
        | Action::GroupInventory { .. }
        | Action::GroupCheck { .. }
        | Action::GroupCheckWindow { .. }
        | Action::GroupExports { .. } => {
            response.meta.state = if input.is_empty() {
                group_request(root, action, None, &mut response.out)?
            } else {
                State::PolicyDenied
            };
            return Ok(());
        }
        Action::Provision(spec) => {
            require!(input.is_empty(), "unexpected lifecycle input");
            let workspace = spec.operation;
            crate::trial::provision(root, spec)?;
            return dispatch(root, Action::Inspect { workspace }, input, response);
        }
        Action::Dispose {
            operation,
            approval,
        } => {
            require!(input.is_empty(), "unexpected lifecycle input");
            crate::trial::dispose(root, operation, approval)?;
            response.meta.state = State::Collected;
            return Ok(());
        }
        Action::Inspect { workspace } | Action::Receipt { workspace, .. } => workspace,
        Action::Run { ref target, .. }
        | Action::RunWithProject { ref target, .. }
        | Action::DownloadWithProject { ref target, .. }
        | Action::RunAt { ref target, .. }
        | Action::DownloadAt { ref target, .. }
        | Action::Cancel { ref target, .. }
        | Action::Download { ref target, .. } => target.workspace,
    };
    let (action, entries) = match action {
        Action::RunWithProject {
            target,
            operation,
            task,
            manifest_sha256,
            entries,
        } => (
            Action::RunAt {
                target,
                operation,
                task,
                manifest_sha256,
            },
            Some(entries),
        ),
        Action::DownloadWithProject {
            target,
            path,
            manifest_sha256,
            entries,
        } => (
            Action::DownloadAt {
                target,
                path,
                manifest_sha256,
            },
            Some(entries),
        ),
        other => (other, None),
    };
    let (action, pin) = match action {
        Action::RunAt {
            target,
            operation,
            task,
            manifest_sha256,
        } => {
            if matches!(task, Task::Exec { .. }) {
                response.meta.state = State::Unsupported;
                return Ok(());
            }
            (
                Action::Run {
                    target,
                    operation,
                    task,
                },
                Some(manifest_sha256),
            )
        }
        Action::DownloadAt {
            target,
            path,
            manifest_sha256,
        } => (Action::Download { target, path }, Some(manifest_sha256)),
        other => (other, None),
    };
    let trial = root.join("trials").join(id.to_string());
    let normal = root.join("workspaces").join(id.to_string());
    let is_trial = trial.try_exists()?;
    let ws = if is_trial {
        store::private(&root.join("trials"))?;
        require!(!normal.try_exists()?, "ambiguous identity");
        trial
    } else {
        normal
    };
    store::private(&ws)?;
    let cfg = config::load(root, &ws)?;
    if !input.is_empty()
        && !matches!(
            action,
            Action::Run {
                task: Task::Exec { .. } | Task::Upload { .. },
                ..
            }
        )
    {
        response.meta.state = State::PolicyDenied;
        return Ok(());
    }
    match action {
        Action::Receipt { operation, .. } => return observe(&ws, &cfg, operation, None, response),
        Action::Cancel { target, operation } => {
            return observe(&ws, &cfg, operation, Some(target), response);
        }
        _ => (),
    }
    if cfg.barrier.kind != "process"
        || cfg.network.mode != "off"
        || cfg.workspace.original().is_some()
    {
        response.meta.state = State::Unsupported;
        return Ok(());
    }
    // Even a stale client can send these requests. Do not recover an old
    // supervisor or finish a host restore on the client's behalf.
    let _guard = match runtime::inspect_stopped(&ws) {
        Ok(lock) => lock,
        Err(error) => {
            response.meta.state = if matches!(error, crate::Error::Busy(_)) {
                State::Capacity
            } else {
                State::CleanupPending
            };
            return Ok(());
        }
    };
    let current = config::load(root, &ws)?;
    if current != cfg {
        response.meta.state = State::Stale;
        return Ok(());
    }
    if runtime::require_custody(&ws).is_err()
        || runtime::endpoints_present(&ws)?
        || crate::workspace::present(&ws.join("original.json"))?
        || (current.workspace.exchange && bay_reconcile::ensure_ready(&ws).is_err())
    {
        response.meta.state = State::CleanupPending;
        return Ok(());
    }
    let access = is_trial
        .then(|| crate::trial::access(&ws, &current))
        .transpose()?;
    let active = target(&ws, &current, access.as_ref())?;
    if access.as_ref().is_some_and(crate::trial::Access::expired) {
        response.meta.state = State::PolicyDenied;
        return Ok(());
    }
    match action {
        Action::Inspect { .. } => {
            response.meta.target = Some(active);
            response.meta.state = State::Ready;
        }
        Action::Download { target, path } if target == active => {
            if let Some(pin) = pin {
                if let Err(state) = check_head(&ws, &pin, entries.as_deref()) {
                    response.meta.state = state;
                    return Ok(());
                }
            }
            let (bundle, data) = api::download(&ws.join("project"), &path)?;
            response.collect(
                bundle,
                data,
                access.as_ref().map(crate::trial::Access::deadline),
            );
        }
        Action::Run {
            target,
            operation,
            task,
        } if target == active => {
            let job = Job {
                access: access.as_ref(),
                ws: &ws,
                cfg: &current,
                target,
                operation,
            };
            job.run(task, input, pin.as_deref(), entries.as_deref(), response)?;
        }
        _ => response.meta.state = State::Stale,
    }
    Ok(())
}

// The caller holds stopped workspace custody through the effect.
// Optionally require the entire working inventory in addition to the save.
fn check_head(
    ws: &Path,
    expected: &str,
    entries: Option<&[api::Entry]>,
) -> std::result::Result<(), State> {
    let point = bay_history::latest_point(ws).map_err(|err| match history_error(err) {
        State::Capacity => State::Capacity,
        _ => State::CleanupPending,
    })?;
    if point.manifest_sha256 != expected {
        return Err(State::Stale);
    }
    if let Some(entries) = entries {
        if !api::project_matches(&ws.join("project"), entries).map_err(|_| State::SetupFailed)? {
            return Err(State::Stale);
        }
    }
    Ok(())
}

fn journal(ws: &Path, operation: Uuid) -> PathBuf {
    ws.join("operations").join(operation.to_string())
}
fn abandoned(ws: &Path, dir: &Path) -> Result<State> {
    let current = match crate::scope::Scope::recorded_epoch(ws) {
        Err(crate::Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(State::Lost),
        result => result?,
    };
    let binding = dir.join("scope-epoch");
    if crate::workspace::present(&binding)? {
        let saved = store::read(&binding)?;
        require!(
            Uuid::try_parse(&saved)
                .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == saved),
            "invalid operation scope epoch"
        );
        if saved != current.to_string() {
            return Ok(State::Lost);
        }
    }
    // Older receipts and interruptions during setup have no epoch.
    Ok(State::CleanupPending)
}

fn observe(
    ws: &Path,
    cfg: &Config,
    op: Uuid,
    cancel: Option<Target>,
    response: &mut Response,
) -> Result<()> {
    let dir = journal(ws, op);
    store::private(&dir)?;
    let read = || -> Result<Receipt> {
        let receipt: Receipt = serde_json::from_str(&store::read(&dir.join("receipt"))?)?;
        require!(
            receipt.target.workspace == cfg.id
                && receipt.target.owner == cfg.owner
                && receipt.operation == op,
            "wrong operation owner"
        );
        Ok(receipt)
    };
    let mut receipt = read()?;
    if receipt.state == State::Running {
        match store::DirectoryLock::Shared.acquire(&dir) {
            Ok(_guard) => {
                // Other observers can share this lock. Only a writer
                // holds it exclusively while an operation is in flight.
                receipt = read()?;
                if receipt.state == State::Running {
                    receipt.state = abandoned(ws, &dir)?;
                }
            }
            Err(crate::Error::Busy(_)) => {
                if let Some(expected) = cancel {
                    if expected != receipt.target {
                        response.meta.state = State::Stale;
                        return Ok(());
                    }
                    store::put(&dir.join("cancel"), b"")?;
                    response.meta.state = State::CancelRequested;
                    return Ok(());
                }
            }
            Err(error) => return Err(error),
        }
    }
    response.finish(receipt, true);
    Ok(())
}
struct Job<'a> {
    access: Option<&'a crate::trial::Access>,
    ws: &'a Path,
    cfg: &'a Config,
    target: Target,
    operation: Uuid,
}
impl Job<'_> {
    fn run(
        &self,
        task: Task,
        input: &[u8],
        pin: Option<&str>,
        entries: Option<&[api::Entry]>,
        response: &mut Response,
    ) -> Result<()> {
        let dir = journal(self.ws, self.operation);
        store::dir(dir.parent().unwrap())?;
        // A committed checkpoint advances its own head. Reconcile an
        // existing operation by its full request digest, never re-execute.
        let existing = crate::workspace::present(&dir)?;
        if let Some(pin) = pin.filter(|_| !existing) {
            if let Err(state) = check_head(self.ws, pin, entries) {
                response.meta.state = state;
                return Ok(());
            }
        }
        store::dir(&dir)?;
        let _lease = store::lock(&dir)?;
        let path = dir.join("receipt");
        let input_hash = Sha256::digest(input);
        let request = (&self.target, &task, input_hash.as_slice());
        let digest = match (pin, entries) {
            (Some(pin), Some(files)) => config::digest(&("project_guard_v1", pin, files, request))?,
            (Some(pin), None) => config::digest(&("checkpoint_guard_v1", pin, request))?,
            (None, _) => config::digest(&request)?,
        };
        if existing {
            let mut receipt: Receipt = serde_json::from_str(&store::read(&path)?)?;
            if receipt.digest != digest || receipt.operation != self.operation {
                response.meta.state = State::Stale;
                return Ok(());
            }
            if receipt.state == State::Running {
                receipt.state = State::Lost;
            }
            response.finish(receipt, true);
            return Ok(());
        }
        let mut receipt = Receipt {
            operation: self.operation,
            target: self.target.clone(),
            digest,
            state: State::Running,
            code: None,
            signal: None,
            checkpoint: None,
            stdout_truncated: false,
            stderr_truncated: false,
            usage: Usage {
                input_bytes: input.len(),
                ..Usage::default()
            },
        };
        let start = api::resources::now_ms();
        store::put(&path, &serde_json::to_vec(&receipt)?)?;
        let result = if self.access.is_some_and(crate::trial::Access::expired) {
            receipt.state = State::TimedOut;
            Ok(())
        } else {
            self.perform(start, task, input, &mut receipt, response)
        };
        if result.is_err() && receipt.state != State::CleanupPending {
            receipt.state =
                if self.ws.join("scope").try_exists()? || runtime::endpoints_present(self.ws)? {
                    State::CleanupPending
                } else if receipt.state == State::Running {
                    State::SetupFailed
                } else {
                    State::Lost
                };
        }
        receipt.usage.elapsed_ms = api::resources::now_ms().saturating_sub(start);
        receipt.usage.stdout_bytes = response.out.len();
        receipt.usage.stderr_bytes = response.err.len();
        store::put(&path, &serde_json::to_vec(&receipt)?)?;
        response.finish(receipt, false);
        Ok(())
    }
    fn perform(
        &self,
        start: u64,
        task: Task,
        input: &[u8],
        record: &mut Receipt,
        response: &mut Response,
    ) -> Result<()> {
        match task {
            Task::Checkpoint {} => {
                let report =
                    crate::sealed::automatic::interactive(self.ws, self.cfg, "manual", None);
                crate::sealed::automatic::warn_omission(report.omission);
                record.checkpoint = Some(report.result?);
                record.state = State::Collected;
            }
            Task::Upload { bundle } => {
                let deadline = self.access.map(crate::trial::Access::deadline);
                record.state = if api::upload(&self.ws.join("project"), &bundle, input, deadline)? {
                    State::Collected
                } else {
                    State::TimedOut
                };
            }
            Task::Exec {
                argv,
                timeout_ms,
                limit,
            } => {
                if !(1..=api::MAX_MS).contains(&timeout_ms)
                    || limit > api::MAX_DATA
                    || argv.is_empty()
                {
                    record.state = State::PolicyDenied;
                    return Ok(());
                }
                let mut deadline = api::Deadline {
                    boot_ms: start + timeout_ms,
                    unix_ms: None,
                };
                if let Some(access) = self.access {
                    let lease = access.deadline();
                    deadline.boot_ms = deadline.boot_ms.min(lease.boot_ms);
                    deadline.unix_ms = lease.unix_ms;
                }
                if deadline.expired() {
                    record.state = State::TimedOut;
                    return Ok(());
                }
                let exec = Batch {
                    argv,
                    input,
                    deadline,
                    limit,
                };
                self.execute(exec, record, response)?;
            }
        }
        Ok(())
    }
    fn execute(
        &self,
        exec: Batch<'_>,
        record: &mut Receipt,
        response: &mut Response,
    ) -> Result<()> {
        let root = self.ws.parent().unwrap().parent().unwrap();
        let spawn_guard = if let Some(access) = self.access {
            // The child lock alone cannot exclude a change to its parent.
            let guard = store::DirectoryLock::Shared.acquire(root)?;
            if !access.permits_start(root) {
                record.state = State::PolicyDenied;
                return Ok(());
            }
            Some(guard)
        } else {
            None
        };
        let (scope, broker) =
            match runtime::prepare(self.ws, self.cfg, crate::operator::Start::Unattended) {
                Err(crate::Error::OperatorRequired) => {
                    record.state = State::PolicyDenied;
                    return Ok(());
                }
                other => other?,
            };
        store::put(
            &journal(self.ws, self.operation).join("scope-epoch"),
            scope.epoch.to_string().as_bytes(),
        )?;
        let broker = match self.access {
            Some(access) => access.broker(root, self.ws)?,
            None => broker,
        };
        let policy = &self.cfg.checkpoints;
        if policy.open() {
            runtime::batch_capture(self.ws, self.cfg, "open")?;
        }
        let (mut command, mut ready) = bay_sandbox::batch_ready(
            self.ws,
            &exec.argv,
            &self.cfg.entry.path()?,
            broker.as_ref().map(bay_broker::Broker::socket),
        )?;
        scope.join(&mut command)?;
        let cancel = journal(self.ws, self.operation).join("cancel");
        let stop = runtime::batch::Stop::bind(self.ws, self.cfg)?;
        let emergency = std::cell::Cell::new(false);
        let control = api::Control {
            spawn_guard,
            deadline: exec.deadline,
            limit: exec.limit,
            cancelled: &|| {
                emergency.set(stop.requested(&scope).unwrap_or(true));
                emergency.get() || cancel.try_exists().unwrap_or(true)
            },
            clear: &|| scope.clear().map_err(io::Error::other),
        };
        let output = if exec.deadline.expired() {
            drop(control);
            record.state = State::TimedOut;
            None
        } else if (control.cancelled)() {
            drop(control);
            record.state = State::Cancelled;
            None
        } else {
            record.state = State::Lost;
            runtime::require_routes(self.cfg, broker.as_ref())?;
            match api::run(&mut command, exec.input, control) {
                Err(api::Error::Expired) => {
                    record.state = State::TimedOut;
                    None
                }
                result => Some(result?),
            }
        };
        // A child may exit between the pump's cancellation polls.
        if output.is_some() && !emergency.get() {
            emergency.set(stop.emergency()?);
        }
        drop(stop);
        drop(command);
        drop(broker);
        scope.account(&mut record.usage);
        drop(scope);
        // A failed directory sync remains uncertain even when the scope
        // marker disappeared. Never infer clean retirement from absence.
        if runtime::retired(self.ws).is_err() {
            record.state = State::CleanupPending;
            return Ok(());
        }
        // Stale sockets block reuse, but not the stopped workload's
        // normal project flush or configured checkpoint.
        if !matches!(runtime::endpoints_present(self.ws), Ok(false)) {
            record.state = State::CleanupPending;
        }
        let Some(output) = output else {
            return Ok(());
        };
        let mut marker = [0];
        let admitted = io::Read::read(&mut ready, &mut marker)? == 1 && marker == *b"1";
        record.code = output.status.code();
        record.signal = output.status.signal();
        record.stdout_truncated = output.stdout_truncated;
        record.stderr_truncated = output.stderr_truncated;
        response.out = output.stdout;
        response.err = output.stderr;
        if !emergency.get() {
            record.checkpoint = runtime::finish(self.ws, self.cfg)?;
        }
        if record.state == State::CleanupPending {
            return Ok(());
        }
        record.state = if output.cancelled || emergency.get() {
            State::Cancelled
        } else if output.timed_out {
            State::TimedOut
        } else if !admitted {
            State::SetupFailed
        } else {
            State::Exited
        };
        Ok(())
    }
}
struct Batch<'a> {
    argv: Vec<String>,
    input: &'a [u8],
    deadline: api::Deadline,
    limit: usize,
}
