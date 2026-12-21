//! A stopped native conversation is a private component, never project data.
use super::source::Input;
use crate::{
    Error, Result, actions,
    config::{self, Config},
    runtime, store,
};
use clap::Parser;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(name = "bay checkpoint create")]
struct Create {
    #[arg(long, required = true)]
    include_session: bool,
    #[arg(long, default_value="workspace", value_parser=["workspace", "paired"])]
    scope: String,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    quiesced: bool,
    #[command(flatten)]
    review: Review,
}

#[derive(Parser)]
#[command(name = "bay checkpoint reset")]
struct Reset {
    #[arg(long, required = true)]
    include_session: bool,
    #[arg(long, required = true)]
    quiesced: bool,
    #[command(flatten)]
    review: Review,
}

#[derive(clap::Args)]
struct Review {
    #[arg(long)]
    key: PathBuf,
    #[arg(short = 'n', long, conflicts_with = "confirm")]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Parser)]
#[command(name = "bay checkpoint verify")]
struct Verify {
    #[arg(required_unless_present = "all", conflicts_with = "all")]
    point: Option<String>,
    #[arg(long)]
    all: bool,
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    ancestry: bool,
    #[arg(long, requires = "cwd", value_parser = ["omp", "pi"])]
    adapter: Option<String>,
    #[arg(long, requires = "adapter")]
    cwd: Option<String>,
}

#[derive(Parser)]
#[command(name = "bay restore")]
struct Restore {
    point: String,
    #[arg(
        long,
        required_unless_present = "include_session",
        conflicts_with = "include_session"
    )]
    session_only: bool,
    #[arg(long, requires = "session_only")]
    ancestry: bool,
    #[arg(long, requires_all = ["session_only", "cwd"], value_parser = ["omp", "pi"])]
    adapter: Option<String>,
    #[arg(long, requires = "adapter")]
    cwd: Option<String>,
    #[arg(long)]
    include_session: bool,
    #[command(flatten)]
    review: Review,
}

struct Custody<'a> {
    ws: &'a Path,
    cfg: &'a Config,
    key: Input,
    lease: File,
}

pub(crate) fn run(root: &Path, ws: &Path, args: &[String]) -> Result<()> {
    let registry = store::lock(root)?;
    let _guard = runtime::offline(ws)?;
    let cfg = config::load(root, ws)?;
    require!(
        !cfg.barrier.private_kernel(),
        "guest conversations require a native guest adapter"
    );
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    let open = |path: &Path| -> Result<Custody<'_>> {
        let key = Input::inspect(root, &registry, path)?;
        require!(key.stamp.len == 32, "expected a 32-byte Bay recovery key");
        let lease = key.reader()?;
        Ok(Custody {
            ws,
            cfg: &cfg,
            key,
            lease,
        })
    };
    if args[0] == "checkpoint" {
        if args[1] == "verify" {
            let opts = Verify::try_parse_from(&args[1..])?;
            open(&opts.key)?.verify(&opts)
        } else if args[1] == "reset" {
            let opts = Reset::try_parse_from(&args[1..])?;
            let paired = cfg.workspace.source.is_some() && cfg.workspace.original().is_none();
            open(&opts.review.key)?.capture(&opts.review, paired, None, true)
        } else {
            let opts = Create::try_parse_from(&args[1..])?;
            let paired = opts.scope == "paired";
            require!(
                opts.quiesced || (!paired && cfg.workspace.original().is_none()),
                "stop external writers and pass --quiesced for host reads"
            );
            open(&opts.review.key)?.capture(&opts.review, paired, opts.name.as_deref(), false)
        }
    } else {
        let opts = Restore::try_parse_from(args)?;
        open(&opts.review.key)?.restore(&opts)
    }
}

impl Custody<'_> {
    fn context(source: &str, kind: &str, cwd: &str, operation: &str) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(
            "bay-session-v1",
            source,
            kind,
            cwd,
            operation,
        ))?)
    }

    fn check(&self, review: &Review) -> Result<()> {
        self.key.check_reader(&self.lease)?;
        self.key.check(&review.key)
    }

    fn capture(
        &self,
        request: &Review,
        paired: bool,
        name: Option<&str>,
        reset: bool,
    ) -> Result<()> {
        let cfg = self.cfg;
        let ws = self.ws;
        let host = if paired {
            require!(
                cfg.workspace.exchange && cfg.workspace.original().is_none(),
                "paired capture needs an exchange-enabled Draft"
            );
            Some(
                cfg.workspace
                    .source
                    .as_deref()
                    .ok_or_else(|| Error::Refused("missing host source".into()))?,
            )
        } else {
            None
        };
        let pair = host
            .map(|path| bay_reconcile::comparison_base(ws, path))
            .transpose()?;
        let base = pair
            .as_ref()
            .map(|(_, generation, digest)| (generation, digest));
        let kind = &cfg.entry.kind;
        let cwd = cfg.entry.path()?;
        let id = bay_entry::selected(ws, kind)?.ok_or_else(|| {
            Error::Refused("select a saved conversation with bay entry select first".into())
        })?;
        let data = bay_entry::snapshot(ws, kind, &id, &cwd)?;
        let (review, retention, retiring) = if reset && request.confirm.is_some() {
            (bay_history::review_reset(ws, host)?, None, None)
        } else if reset {
            let impact = bay_history::reset_impact(ws, host)?;
            let retiring = json!({"points":impact.points,"changes":impact.changes,
                "host_matches":impact.host_matches,"retiring_bytes":impact.retiring_bytes,
                "preserved_receipts":impact.receipts});
            (impact.review, None, Some(retiring))
        } else {
            (
                bay_history::review_session(ws, host)?,
                Some(bay_history::next_save(ws, cfg.checkpoints.limit())?),
                None,
            )
        };
        let folder = ws.join("history");
        let space = bay_history::capacity(&folder)?;
        space.check_write(data.len() as u64)?;
        let checksum: [u8; 32] = Sha256::digest(&data).into();
        let hash = actions::review_id(
            cfg,
            if reset {
                "session-reset-v1"
            } else {
                "session-save-v1"
            },
            (
                &review,
                base,
                host,
                name,
                &id,
                checksum,
                &self.key.stamp,
                &retention,
                space.low(),
            ),
        )?;
        self.check(request)?;
        let Some(approval) = &request.confirm else {
            let scope = if paired { "paired" } else { "workspace" };
            let effect = if reset {
                "Discard ALL retained checkpoints, including previous encrypted sessions and the protected point. Back up first. Replace them with one protected Beginning from current files and the selected conversation. Only the conversation is encrypted. Keep the key separately. Confirming accepts any low-space warning."
            } else {
                "Save project files plus the selected private conversation. Transcripts can contain secrets. Only the conversation component is encrypted. Keep the key separately. Confirming accepts any low-space warning."
            };
            return actions::output(
                &json!({"plan_id":hash,"workspace":cfg.id,"scope":scope,"name":name,"host":host,"comparison":base,"capture":review,"retention":retention,"reset":retiring,
                "session":{"adapter":kind,"id":id,"bytes":data.len(),"cwd":cwd,"inventory":bay_entry::snapshot_summary(&data)?},
                "storage":{"low":space.low(),"available_bytes":space.available_bytes,"available_inodes":space.available_inodes},
                "effect":effect}),
            );
        };
        require!(
            approval == &hash,
            "session, key, project or history changed; preview again"
        );
        let operation = match base {
            Some((generation, digest)) => format!("session:paired:{generation}:{digest}:{hash}"),
            None => format!("session:workspace:{hash}"),
        };
        let context = Self::context(&cfg.id.to_string(), kind, &cwd, &operation)?;
        let encrypted = bay_transfer::seal_session(&request.key, &context, &data)?;
        require!(
            bay_transfer::open_session(&request.key, &context, &encrypted)? == data,
            "encrypted session verification failed"
        );
        require!(
            bay_entry::snapshot(ws, kind, &id, &cwd)? == data,
            "conversation changed during capture"
        );
        self.check(request)?;
        if space.low() {
            actions::warn_space(&folder, space);
        }
        if reset {
            bay_history::reset_with_session(ws, host, &review, &operation, &encrypted)?;
            println!("origin");
        } else {
            let point = bay_history::save_session(
                ws,
                host,
                &review,
                &operation,
                name,
                cfg.checkpoints.limit(),
                &encrypted,
            )?;
            println!("{point}");
        }
        actions::after_save(&folder);
        Ok(())
    }

    fn adapter(
        &self,
        old: Option<&Path>,
        adapter: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<(&'static str, String)> {
        // The archived entry supplies only format and working directory. Never
        // adopt the source's command, selection, identity or permissions.
        #[derive(serde::Deserialize)]
        struct Archived {
            entry: config::Entry,
        }
        // A shell migration can retire the original adapter. Operator-supplied
        // hints must authenticate against the saved context, never change it.
        let saved;
        let entry = if let (Some(kind), Some(cwd)) = (adapter, cwd) {
            saved = config::Entry {
                kind: kind.to_owned(),
                cwd: cwd.to_owned(),
                argv: Vec::new(),
            };
            &saved
        } else if let Some(source) = old {
            saved = toml::from_str::<Archived>(&store::read(&source.join("bay.lock"))?)?.entry;
            &saved
        } else {
            &self.cfg.entry
        };
        let kind = match entry.kind.as_str() {
            "omp" => "omp",
            "pi" => "pi",
            _ => {
                return Err(Error::Refused(
                    "supply the original --adapter omp|pi and --cwd project:/PATH".into(),
                ));
            }
        };
        Ok((kind, entry.path()?))
    }

    fn verify(&self, opts: &Verify) -> Result<()> {
        let old = opts
            .ancestry
            .then(|| crate::fork::ancestor(self.ws))
            .transpose()?;
        let source = old.as_deref().unwrap_or(self.ws);
        let (kind, cwd) =
            self.adapter(old.as_deref(), opts.adapter.as_deref(), opts.cwd.as_deref())?;
        let (points, sessions) = bay_history::verify_sessions(
            source,
            opts.point.as_deref(),
            &mut |workspace, operation, sealed| -> Result<()> {
                let context = Self::context(workspace, kind, &cwd, operation)?;
                let data = bay_transfer::open_session(&opts.key, &context, sealed)?;
                bay_entry::inspect_snapshot(&data, kind, &cwd)?;
                Ok(())
            },
        )?;
        self.key.check_reader(&self.lease)?;
        self.key.check(&opts.key)?;
        actions::output(
            &json!({"workspace": self.cfg.id, "source": source.file_name().unwrap().to_str(),
            "verified_points": points, "verified_sessions": sessions}),
        )
    }

    fn restore(&self, opts: &Restore) -> Result<()> {
        let cfg = self.cfg;
        let ws = self.ws;
        let old = opts
            .ancestry
            .then(|| crate::fork::ancestor(ws))
            .transpose()?;
        let source = old.as_deref().unwrap_or(ws);
        let (kind, cwd) =
            self.adapter(old.as_deref(), opts.adapter.as_deref(), opts.cwd.as_deref())?;
        let point = bay_history::list(source)?
            .into_iter()
            .find(|p| p.id == opts.point && p.session)
            .ok_or_else(|| Error::Refused("no retained conversation at this checkpoint".into()))?;
        let operation = point
            .operation
            .as_deref()
            .ok_or_else(|| Error::Refused("missing session provenance".into()))?;
        let ciphertext = bay_history::session_bytes(source, &point.id)?;
        let context = Self::context(&point.workspace, kind, &cwd, operation)?;
        let data = bay_transfer::open_session(&opts.review.key, &context, &ciphertext)?;
        let id = bay_entry::inspect_snapshot(&data, kind, &cwd)?;
        self.check(&opts.review)?;
        let files = opts
            .include_session
            .then(|| actions::RestoreReview::restore(ws, cfg, &point.id, None))
            .transpose()?;
        let current = bay_entry::selected(ws, kind)?;
        let hash = actions::review_id(
            cfg,
            "session-restore-v1",
            (
                &point.manifest_sha256,
                &self.key.stamp,
                &current,
                files.as_ref().map(|f| &f.plan_id),
            ),
        )?;
        // A repeated confirmation can never allocate a second conversation.
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&Sha256::digest(hash.as_bytes())[..16]);
        let new_id = uuid::Builder::from_random_bytes(bytes)
            .into_uuid()
            .to_string();
        let Some(approval) = &opts.review.confirm else {
            return actions::output(
                &json!({"plan_id":hash,"workspace":cfg.id,"point":point.id,"adapter":kind,"conversation":id,"bytes":data.len(),"new_id":new_id,"selected":current,
                "inventory":bay_entry::snapshot_summary(&data)?,"source":point.workspace,"cwd":cwd,
                "files":files.as_ref().map(|r| &r.changes),"before_save":files.as_ref().and_then(|r| r.before_save.as_ref()),"original":files.as_ref().and_then(|_|cfg.workspace.original()),
                "effect":"Import a new plaintext conversation into private home without selecting it. Existing conversations remain. If requested, restore files second; the new conversation remains if that restore fails."}),
            );
        };
        require!(
            approval == &hash,
            "session restore review changed; preview again"
        );
        bay_entry::import_snapshot(ws, &data, kind, &cwd, &new_id)?;
        if let Some(files) = files {
            eprintln!("Imported conversation {new_id}; restoring project files now");
            bay_history::restore_reviewed(
                ws,
                &point.id,
                &files.changes,
                actions::restore_policy(cfg),
            )?;
        }
        actions::output(
            &json!({"imported":new_id,"selected":current,"files_restored":opts.include_session}),
        )
    }
}
