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
    let open = |review: &Review| -> Result<Custody<'_>> {
        let key = Input::inspect(root, &registry, &review.key)?;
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
        let opts = Create::try_parse_from(&args[1..])?;
        open(&opts.review)?.create(&opts)
    } else {
        let opts = Restore::try_parse_from(args)?;
        open(&opts.review)?.restore(&opts)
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

    fn create(&self, opts: &Create) -> Result<()> {
        let cfg = self.cfg;
        let ws = self.ws;
        let paired = opts.scope == "paired";
        require!(
            opts.quiesced || (!paired && cfg.workspace.original().is_none()),
            "stop external writers and pass --quiesced for host reads"
        );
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
        let review = bay_history::review_session(ws, host)?;
        let retention = bay_history::next_save(ws, cfg.checkpoints.limit())?;
        let folder = ws.join("history");
        let space = bay_history::capacity(&folder)?;
        space.check_write(data.len() as u64)?;
        let checksum: [u8; 32] = Sha256::digest(&data).into();
        let hash = actions::review_id(
            cfg,
            "session-save-v1",
            (
                &review,
                base,
                host,
                &opts.name,
                &id,
                checksum,
                &self.key.stamp,
                &retention,
                space.low(),
            ),
        )?;
        self.check(&opts.review)?;
        let Some(approval) = &opts.review.confirm else {
            return actions::output(
                &json!({"plan_id":hash,"workspace":cfg.id,"scope":opts.scope,"name":opts.name,"host":host,"comparison":base,"capture":review,"retention":retention,
                "session":{"adapter":kind,"id":id,"bytes":data.len(),"cwd":cwd,"inventory":bay_entry::snapshot_summary(&data)?},
                "storage":{"low":space.low(),"available_bytes":space.available_bytes,"available_inodes":space.available_inodes},
                "effect":"Save project files plus the selected private conversation. Transcripts can contain secrets. Only the conversation component is encrypted. Keep the key separately. Confirming accepts any low-space warning."}),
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
        let encrypted = bay_transfer::seal_session(&opts.review.key, &context, &data)?;
        require!(
            bay_transfer::open_session(&opts.review.key, &context, &encrypted)? == data,
            "encrypted session verification failed"
        );
        require!(
            bay_entry::snapshot(ws, kind, &id, &cwd)? == data,
            "conversation changed during capture"
        );
        self.check(&opts.review)?;
        if space.low() {
            actions::warn_space(&folder, space);
        }
        let point = bay_history::save_session(
            ws,
            host,
            &review,
            &operation,
            opts.name.as_deref(),
            cfg.checkpoints.limit(),
            &encrypted,
        )?;
        println!("{point}");
        actions::after_save(&folder);
        Ok(())
    }

    fn restore(&self, opts: &Restore) -> Result<()> {
        let cfg = self.cfg;
        let ws = self.ws;
        let old = opts
            .ancestry
            .then(|| crate::fork::ancestor(ws))
            .transpose()?;
        let source = old.as_deref().unwrap_or(ws);
        // The archived entry supplies only format and working directory. Never
        // adopt the source's command, selection, identity or permissions.
        #[derive(serde::Deserialize)]
        struct Archived {
            entry: config::Entry,
        }
        let archived;
        let entry = if opts.ancestry {
            archived = toml::from_str::<Archived>(&store::read(&source.join("bay.lock"))?)?;
            &archived.entry
        } else {
            &cfg.entry
        };
        let kind = &entry.kind;
        let cwd = entry.path()?;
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
