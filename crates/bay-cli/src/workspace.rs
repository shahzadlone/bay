pub(crate) mod adoption;
mod options;
mod picker;
use crate::{
    Result,
    config::{self, Config, Workspace},
    store,
};
use clap::Parser;
use serde::Serialize;
use std::{
    fs::File,
    io::{self, IsTerminal, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "bay enroll",
    about = "Create a Draft or explicitly edit the original with --live. Includes ignored and untracked files."
)]
struct Enroll {
    name: String,
    #[arg(long, requires = "quiesced", conflicts_with = "empty")]
    from: Option<PathBuf>,
    #[arg(long, required_unless_present = "from")]
    empty: bool,
    /// Confirm that other writers are paused while Bay captures the original.
    #[arg(long)]
    quiesced: bool,
    #[arg(long)]
    bind: Option<PathBuf>,
    /// Permit reviewed Apply and Absorb between this Draft and its source; never auto-sync.
    #[arg(long, requires = "from")]
    allow_exchange: bool,
    #[arg(long,requires="from",conflicts_with_all=["allow_exchange","bind","oci","barrier"])]
    live: bool,
    #[arg(long,value_parser=["process","container","gvisor"])]
    barrier: Option<String>,
    #[arg(long)]
    profile: Vec<String>,
    #[arg(long)]
    network: Option<String>,
    #[arg(
        long,
        help = "Run an imported OCI manifest digest with a private, offline /usr"
    )]
    oci: Option<String>,
    #[arg(long)]
    entry: Option<String>,
    /// Start the explicit entry in an existing project:/ directory, without changing the workspace root.
    #[arg(long, requires = "entry")]
    cwd: Option<String>,
    #[arg(long)]
    omp_binary: Option<PathBuf>,
    #[arg(long)]
    pi_binary: Option<PathBuf>,
    #[arg(long)]
    gents_binary: Option<PathBuf>,
    #[arg(long)]
    yes: bool,
    #[arg(short = 'n', long, conflicts_with = "yes")]
    dry_run: bool,
    #[arg(long, requires_all = ["from", "dry_run"], conflicts_with_all = ["yes", "confirm", "empty"],
        help = "List escaped source paths, types, modes and sizes on stdout during preview")]
    inventory: bool,
    #[arg(long, conflicts_with_all = ["dry_run", "yes"], help = "Create only the reviewed enrollment; repeat all source and settings flags")]
    confirm: Option<String>,
    #[arg(last = true, requires = "entry")]
    argv: Vec<String>,
}

pub(crate) fn path(root: &Path, p: &Path) -> Result<PathBuf> {
    let abs = p.canonicalize()?;
    bay_reconcile::check_host_path(&abs)?;
    require!(
        abs.is_dir()
            && !abs.starts_with(root)
            && !root.starts_with(&abs)
            && abs.parent().is_some()
            && crate::vault::backing(root).is_none_or(|cipher| !abs.starts_with(cipher)),
        "project and Bay state must be separate directories"
    );
    if let Some(home) = std::env::var_os("HOME") {
        require!(
            !Path::new(&home).starts_with(&abs),
            "cannot enroll the host home or its ancestor"
        );
    }
    Ok(abs)
}

fn prompt(label: &str) -> Result<String> {
    require!(
        io::stdin().is_terminal() && io::stderr().is_terminal(),
        "interactive terminal required"
    );
    eprint!("{label}");
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn approval(label: &str) -> Result<String> {
    Ok(bay_terminal::approval(io::stderr(), label)?)
}

fn folder_label(folder: &Path) -> String {
    let mut name = String::new();
    for byte in folder.file_name().unwrap_or_default().as_encoded_bytes() {
        let c = byte.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || b"._-".contains(&c) {
            name.push(char::from(c));
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let stem = name.trim_matches(['.', '-', '_']);
    let mut label = if stem.is_empty() {
        "project".to_owned()
    } else if stem.as_bytes()[0].is_ascii_digit() || Uuid::parse_str(stem).is_ok() {
        format!("project-{stem}")
    } else {
        stem.to_owned()
    };
    label.truncate(64);
    label
}

fn suggested_name(root: &Path, folder: &Path) -> Result<String> {
    let mut used = std::collections::HashSet::new();
    for ws in store::workspaces(root)? {
        used.insert(config::load(root, &ws)?.name);
    }
    let projects = root.join("projects");
    let stem = folder_label(folder);
    let mut label = stem.clone();
    let mut next = 2u64;
    while used.contains(&label) || projects.join(format!("{label}.json")).try_exists()? {
        let suffix = format!("-{next}");
        label.clear();
        label.push_str(&stem[..stem.len().min(64 - suffix.len())]);
        label.push_str(&suffix);
        next += 1;
    }
    Ok(label)
}

pub(crate) fn wizard(root: &Path) -> Result<()> {
    let Some(id) = guided_folder(root, false)? else {
        return Ok(());
    };
    crate::dispatch(
        root,
        vec!["open".into(), "--id".into(), id.to_string()],
        false,
    )
}

/// Review and register only. The console must not launch the configured
/// command merely because an operator approved copying a folder.
pub(crate) fn guided_folder(root: &Path, console: bool) -> Result<Option<Uuid>> {
    require!(
        root.join("workspaces").try_exists()?,
        "workspace storage unavailable; check the registry before creating a Draft"
    );
    let folder = std::env::current_dir()?;
    let suggestion = suggested_name(root, &folder)?;
    if let Some(mut ui) = picker::Picker::begin(!console)? {
        let Some(name) = ui.name(root, Some(&folder), suggestion)? else {
            return Ok(None);
        };
        let Some(mode) = ui.mode()? else {
            return Ok(None);
        };
        let mut opt = Enroll::try_parse_from(["enroll", &name, "--from", ".", "--quiesced"])?;
        opt.live = mode == picker::Mode::Live;
        opt.allow_exchange = mode == picker::Mode::Exchange;
        if ui.customize && !options::configure(root, &mut opt, Some(&ui))? {
            return Ok(None);
        }
        return create(root, opt, true, Some(ui));
    }
    let kind = if console { "workspace" } else { "Draft" };
    let name = prompt(&format!(
        "Unbound folder {folder:?} · review a new {kind}\nType . for {suggestion}, a name or :options to customize (blank cancels)\nName: "
    ))?;
    let customize = name == ":options";
    let name = if customize {
        prompt("Name (. for suggestion): ")?
    } else {
        name
    };
    if name.is_empty() {
        return Ok(None);
    }
    let name = if name == "." { suggestion } else { name };
    let mut args = vec![
        "enroll".into(),
        name,
        "--from".into(),
        ".".into(),
        "--quiesced".into(),
    ];
    if console || customize {
        let choice = prompt(
            "Stop external writers. Beginning includes .git, ignored and untracked files.\n\
             copy      Draft Mode - Copy Workspace. No host exchange.\n\
             exchange  Draft Mode - Copy Workspace. Review Apply and Absorb separately.\n\
             live      Live Mode - Original Workspace. Edits and deletions immediately affect the host. Offline only.\n\
             Choose copy, exchange or live (blank cancels): ",
        )?;
        match choice.as_str() {
            "copy" => (),
            "exchange" => args.push("--allow-exchange".into()),
            "live" => args.push("--live".into()),
            _ => return Ok(None),
        }
    } else if prompt(
        "Copy this folder including .git, ignored and untracked files? Stop all external writers first. Type copy: ",
    )? != "copy"
    {
        return Ok(None);
    }
    let mut opt = Enroll::try_parse_from(args)?;
    if customize && !options::configure(root, &mut opt, None)? {
        return Ok(None);
    }
    create(root, opt, true, None)
}

pub(crate) fn guided_empty(root: &Path) -> Result<Option<Uuid>> {
    if let Some(mut ui) = picker::Picker::begin(false)? {
        let Some(name) = ui.name(root, None, suggested_name(root, Path::new("project"))?)? else {
            return Ok(None);
        };
        let mut opt = Enroll::try_parse_from(["enroll", &name, "--empty"])?;
        if ui.customize && !options::configure(root, &mut opt, Some(&ui))? {
            return Ok(None);
        }
        return create(root, opt, false, Some(ui));
    }
    let name = prompt(
        "Empty Draft · no folder copied or bound. Open by name or UUID. Type :options to customize.\nName (blank cancels): ",
    )?;
    let customize = name == ":options";
    let name = if customize {
        prompt("Name (blank cancels): ")?
    } else {
        name
    };
    if name.is_empty() {
        return Ok(None);
    }
    let mut opt = Enroll::try_parse_from(["enroll", &name, "--empty"])?;
    if customize && !options::configure(root, &mut opt, None)? {
        return Ok(None);
    }
    create(root, opt, false, None)
}

struct ReviewedTool {
    name: &'static str,
    path: PathBuf,
    input: File,
    digest: String,
}

impl ReviewedTool {
    fn stage(self, root: &Path, ws: &Path) -> Result<()> {
        let held = self.input.metadata()?;
        let current = self.path.symlink_metadata()?;
        require!(
            held.dev() == current.dev() && held.ino() == current.ino(),
            "executable replaced during enrollment; review again"
        );
        let tools = ws.join("tools");
        store::dir(&tools)?;
        let objects = root.join("tool-store");
        store::dir(&objects)?;
        bay_sandbox::tools::stage(&objects, &tools, self.name, self.input, &self.digest)?;
        File::open(tools)?.sync_all()?;
        Ok(())
    }
}

pub(crate) fn unique(root: &Path, name: &str, except: Option<Uuid>) -> Result<()> {
    require!(
        !root
            .join("projects")
            .join(format!("{name}.json"))
            .try_exists()?,
        "name already belongs to a VM"
    );
    for ws in store::workspaces(root)? {
        let config = config::load(root, &ws)?;
        require!(
            config.name != name || Some(config.id) == except,
            "workspace name already in use"
        );
    }
    Ok(())
}

#[derive(Serialize)]
struct Request<'a> {
    schema: u32,
    id: Uuid,
    name: String,
    profiles: Option<Vec<String>>,
    network: Option<config::Network>,
    barrier: Option<config::Barrier>,
    entry: Option<config::Entry>,
    workspace: &'a Workspace,
}

pub(crate) fn check_overlap(
    root: &Path,
    workspace: &Workspace,
    except: Option<Uuid>,
) -> Result<()> {
    let Some(src) = workspace.source.as_deref() else {
        return Ok(());
    };
    let source = std::cell::LazyCell::new(|| crate::group::WriterRoot::new(src));
    for other in store::workspaces(root)? {
        let cfg = config::load(root, &other)?;
        if Some(cfg.id) == except {
            continue;
        }
        let existing = cfg.workspace;
        if let Some(target) = existing.source.as_deref() {
            require!(
                (workspace.original().is_none() && existing.original().is_none())
                    || !source.overlaps(&crate::group::WriterRoot::new(target)),
                "source overlaps a Live workspace; use a separate directory"
            );
        }
    }
    Ok(())
}

pub(crate) fn enroll(root: &Path, args: &[String]) -> Result<Option<Uuid>> {
    create(root, Enroll::try_parse_from(args)?, false, None)
}

fn private_input(leaf: &str) -> bool {
    if leaf.rsplit_once('.').is_some_and(|(_, ext)| {
        ["pem", "key", "p12", "pfx", "kdbx"]
            .iter()
            .any(|candidate| ext.eq_ignore_ascii_case(candidate))
    }) {
        return true;
    }
    if leaf.starts_with('.') {
        return leaf
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(".env."))
            || [
                ".env",
                ".netrc",
                ".npmrc",
                ".pypirc",
                ".git-credentials",
                ".ssh",
                ".aws",
                ".gnupg",
                ".kube",
                ".credentials.json",
                ".claude.json",
                ".docker",
                ".password-store",
            ]
            .iter()
            .any(|candidate| leaf.eq_ignore_ascii_case(candidate));
    }
    [
        "id_rsa",
        "id_ed25519",
        "id_ecdsa",
        "id_ed25519_sk",
        "id_ecdsa_sk",
        "credentials.json",
        "auth.json",
        "auth.db",
        "application_default_credentials.json",
    ]
    .iter()
    .any(|candidate| leaf.eq_ignore_ascii_case(candidate))
}

fn review_source(
    src: &Path,
    inventory: bool,
    out: &mut dyn Write,
) -> Result<bay_history::SeedReview> {
    let mut hints = Vec::new();
    const LIMIT: usize = 8;
    let mut count = 0;
    let mut nested = 0;
    let mut automation = crate::portable::AutomationHints::default();
    let mut list = inventory.then(|| io::BufWriter::new(io::stdout().lock()));
    let seed = bay_history::review_seed(
        src,
        list.as_mut().map(|out| out as &mut dyn Write),
        &mut |path| {
            if let Some(below_root) = crate::portable::project_input(path) {
                nested += usize::from(below_root);
                if !below_root || nested <= LIMIT {
                    hints.push(format!(
                        "Inspect project input: {} (not trusted Bay policy; tools may load it)",
                        path.escape_default()
                    ));
                }
            } else {
                automation.observe(path);
            }
            let leaf = path.rsplit('/').next().unwrap();
            if private_input(leaf) {
                count += 1;
                if count <= LIMIT {
                    hints.push(format!(
                        "Check possible private input: {}",
                        path.escape_default()
                    ));
                }
            }
        },
    )?;
    for hint in hints {
        writeln!(out, "{hint}")?;
    }
    for path in automation.paths {
        writeln!(
            out,
            "Inspect project automation: {path} (tools may load it)"
        )?;
    }
    if automation.omitted > 0 {
        writeln!(
            out,
            "Additional automation inputs: {}. Review the full inventory.",
            automation.omitted
        )?;
    }
    if nested > LIMIT {
        writeln!(
            out,
            "{} more nested project inputs. Review the full inventory.",
            nested - LIMIT
        )?;
    }
    if count > LIMIT {
        writeln!(
            out,
            "{} more possible private inputs. Review the full inventory.",
            count - LIMIT
        )?;
    }
    writeln!(
        out,
        "Remove private data first: files and Git history are visible to the agent and retained in Beginning. Name hints cannot detect embedded secrets."
    )?;
    Ok(seed)
}

fn approve_source(source: Option<(&Path, &bay_history::SeedReview)>) -> Result<bool> {
    if source.is_some() {
        eprintln!("Type files to list all paths before approval. Blank cancels.");
    }
    loop {
        let answer = approval("Type create to approve: ")?;
        match (answer.as_str(), source) {
            ("files", Some((path, reviewed))) => {
                eprintln!("Kind · mode · logical bytes · escaped path");
                let mut output = io::BufWriter::new(io::stderr().lock());
                let listed = bay_history::review_seed(path, Some(&mut output), &mut |_| {})?;
                require!(
                    &listed == reviewed,
                    "source changed during enrollment; review again"
                );
            }
            ("create", _) => return Ok(true),
            _ => return Ok(false),
        }
    }
}

pub(crate) fn enrollment_id(confirmation: Option<&str>) -> Result<Uuid> {
    let Some(value) = confirmation else {
        return Ok(Uuid::new_v4());
    };
    let id = value
        .split_once(':')
        .and_then(|(id, _)| Uuid::parse_str(id).ok())
        .ok_or_else(|| crate::Error::Refused("invalid enrollment review; run -n again".into()))?;
    require!(id.get_version_num() == 4, "invalid enrollment identity");
    Ok(id)
}

#[derive(PartialEq, Serialize)]
struct EnrollmentDirectory(u64, u64, Option<std::time::SystemTime>);

impl EnrollmentDirectory {
    fn read(path: &Path) -> Result<Self> {
        store::private(path)?;
        let meta = path.symlink_metadata()?;
        require!(meta.is_dir(), "enrollment storage unavailable");
        Ok(Self(meta.dev(), meta.ino(), meta.created().ok()))
    }
}

#[derive(PartialEq, Serialize)]
pub(crate) struct EnrollmentStorage {
    registry: EnrollmentDirectory,
    workspaces: EnrollmentDirectory,
    registrations: Option<EnrollmentDirectory>,
}

impl EnrollmentStorage {
    pub(crate) fn read(root: &Path) -> Result<Self> {
        let records = root.join("registrations");
        Ok(Self {
            registry: EnrollmentDirectory::read(root)?,
            workspaces: EnrollmentDirectory::read(&root.join("workspaces"))?,
            registrations: present(&records)?
                .then(|| EnrollmentDirectory::read(&records))
                .transpose()?,
        })
    }

    pub(crate) fn verify(&self, root: &Path) -> Result<()> {
        require!(
            *self == Self::read(root)?,
            "workspace storage changed during enrollment; review again"
        );
        Ok(())
    }

    pub(crate) fn check(&self, root: &Path, id: Uuid) -> Result<()> {
        self.verify(root)?;
        require!(
            !present(&root.join("registrations").join(id.to_string()))?,
            "enrollment already used; inspect the original UUID"
        );
        Ok(())
    }
}

// Copying Beginning and staging executables can take much longer than the
// initial settings review. The registry lock does not prevent host edits.
fn check_enrollment_policy(root: &Path, owner: &str, defaults: Option<&str>) -> Result<()> {
    let current = config::read_defaults(root)?;
    require!(
        current.as_deref().map(config::digest_source).as_deref() == defaults
            && store::owner(root)? == owner,
        "registry owner or defaults changed during enrollment; review again"
    );
    Ok(())
}

#[test]
fn late_enrollment_policy_changes_leave_the_workspace_unpublished() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let (owner, _lock) = store::init_held(&root)?;
    let base = root.join("workspaces");
    let storage = File::open(&base)?;
    let stage = root.join("stage");
    store::dir(&stage)?;
    let id = Uuid::new_v4();
    let defaults = root.join("defaults.toml");
    let text = "[network]\nmode='off'\n";
    let digest = config::digest_source(text);
    let publish = |revision: Option<&str>| {
        store::publish_workspace_checked(&root, &stage, &storage, id, &|| {
            check_enrollment_policy(&root, &owner, revision)
        })
    };
    store::put(&defaults, text.as_bytes())?;
    assert!(publish(None).is_err());
    store::put(&defaults, format!("{text}# edited\n").as_bytes())?;
    assert!(publish(Some(&digest)).is_err());
    std::fs::remove_file(&defaults)?;
    assert!(publish(Some(&digest)).is_err());
    store::put(&defaults, text.as_bytes())?;
    store::put(
        &root.join("owner"),
        Uuid::new_v4().simple().to_string().as_bytes(),
    )?;
    assert!(publish(Some(&digest)).is_err());
    assert!(stage.is_dir() && !base.join(id.to_string()).exists());
    assert!(!root.join("registrations").join(id.to_string()).exists());
    store::put(&root.join("owner"), owner.as_bytes())?;
    publish(Some(&digest))?;
    assert!(base.join(id.to_string()).is_dir());
    Ok(())
}

fn enrollment_review(
    locked: &Config,
    releases: &[(&str, serde_json::Value)],
    storage: &EnrollmentStorage,
    seed: Option<&bay_history::SeedReview>,
    shortcut: Option<&crate::portable::RemapTarget<'_>>,
    tools: &[ReviewedTool],
    low: bool,
) -> Result<String> {
    let binaries: Vec<_> = tools
        .iter()
        .map(|tool| (tool.name, &tool.path, &tool.digest))
        .collect();
    let hash = config::digest(&(
        "enroll-v9",
        storage,
        locked,
        seed,
        shortcut
            .map(crate::portable::RemapTarget::identity)
            .transpose()?,
        binaries,
        low,
    ))?;
    let hash = bind_releases(hash, releases)?;
    Ok(format!("{}:{hash}", locked.id))
}

fn review_access(root: &Path, cfg: &Config, out: &mut dyn Write) -> Result<()> {
    let project = if cfg.workspace.original().is_some() {
        "original folder; writes immediately affect the host"
    } else if cfg.workspace.exchange {
        "private copy; Apply requires separate host approval"
    } else if cfg.workspace.source.is_some() {
        "private copy; host exchange disabled"
    } else {
        "empty private project; host exchange disabled"
    };
    writeln!(
        out,
        "Writable: /work/repo ({project}), /home/dev (private), /tmp (temporary)"
    )?;
    if let Some(image) = &cfg.barrier.image {
        writeln!(out, "Image: {image}")?;
    }
    if cfg.network.mode == "restricted" {
        writeln!(
            out,
            "Network: Restricted starts without routes. Review each credential-free endpoint; model prompts can disclose code. No direct Internet or brokered push."
        )?;
    } else if cfg.network.mode == "balanced" {
        writeln!(
            out,
            "Network: Balanced starts without service grants. No direct Internet access."
        )?;
    } else {
        writeln!(out, "Network: Off. No external routes.")?;
    }
    if let Some(routes) = cfg.network.required.as_ref().filter(|r| !r.is_empty()) {
        writeln!(
            out,
            "Required before launch (not granted): {}",
            routes.join(", ")
        )?;
    }
    writeln!(
        out,
        "Recovery: Bay verifies Beginning before publishing. Project checkpoints do not back up the private home."
    )?;
    if !cfg.pins.is_empty() {
        writeln!(
            out,
            "Profile files readable by the workload (seed = initial copy; managed = checked on cold start):"
        )?;
        bay_profiles::review_home(root, &cfg.pins, out)?;
    }
    Ok(())
}

fn create(
    root: &Path,
    opt: Enroll,
    first_open: bool,
    ui: Option<picker::Picker>,
) -> Result<Option<Uuid>> {
    let base = root.join("workspaces");
    let reviewed_storage = EnrollmentStorage::read(root)?;
    let storage = File::open(&base)?;
    let endpoint = storage.metadata()?;
    require!(
        (endpoint.dev(), endpoint.ino())
            == (reviewed_storage.workspaces.0, reviewed_storage.workspaces.1),
        "workspace storage changed during enrollment; review again"
    );
    let source = opt.from.as_ref().map(|p| path(root, p)).transpose()?;
    if source.is_some() && !opt.live {
        check_copy_tool()?;
    }
    let binding = opt
        .bind
        .as_ref()
        .map(|p| path(root, p))
        .transpose()?
        .or_else(|| source.clone());
    let workspace = Workspace {
        mode: if opt.live { "original" } else { "copy" }.into(),
        seed: if opt.live {
            "original"
        } else if source.is_some() {
            "copy"
        } else {
            "empty"
        }
        .into(),
        source,
        binding,
        exchange: opt.allow_exchange,
    };
    let shortcut = workspace
        .binding
        .as_deref()
        .filter(|binding| Some(*binding) != workspace.source.as_deref())
        .map(crate::portable::RemapTarget::open)
        .transpose()?;
    let barrier = opt
        .barrier
        .or_else(|| opt.oci.as_ref().map(|_| "container".into()));
    require!(
        barrier.as_deref().is_some_and(|kind| kind != "process") == opt.oci.is_some(),
        "container and gvisor require --oci; process takes no image"
    );
    let id = enrollment_id(opt.confirm.as_deref())?;
    let text = toml::to_string_pretty(&Request {
        schema: 1,
        id,
        name: opt.name,
        profiles: (!opt.profile.is_empty()).then_some(opt.profile),
        network: opt
            .network
            .or_else(|| (opt.live || opt.oci.is_some()).then(|| "off".into()))
            .map(|mode| config::Network {
                required: (mode == "off").then(Vec::new),
                mode,
            }),
        barrier: barrier.map(|kind| config::Barrier {
            kind,
            image: opt.oci,
            inventory: None,
        }),
        entry: opt.entry.map(|kind| config::Entry {
            kind,
            argv: opt.argv,
            cwd: opt.cwd.unwrap_or_else(|| "project:/".into()),
            on_exit: None,
            when: None,
        }),
        workspace: &workspace,
    })?;
    let mut locked = config::resolve(root, &text, 1)?;
    require!(
        !locked.barrier.private_kernel(),
        "create a Draft and review bay migrate --barrier microvm before activating a private disk"
    );
    let nested = locked.entry.cwd != "project:/";
    if nested {
        let src = workspace.source.as_deref().ok_or_else(|| crate::Error::Refused(
            "an empty project has no entry subdirectory; use --entry shell at project:/ or enroll from an existing folder".into()
        ))?;
        bay_sandbox::check_project_cwd(&File::open(src)?, &locked.entry.path()?)?;
    }
    let origins = locked.origins.take().unwrap();
    let mut summary = Vec::new();
    let mut details = Vec::new();
    let mut stderr = io::stderr();
    let out: &mut dyn Write = if ui.is_some() {
        &mut summary
    } else {
        &mut stderr
    };
    if ui.is_some() {
        writeln!(
            out,
            "{}  /  {}",
            workspace.label().replace('—', "-"),
            locked.barrier.kind
        )?;
        writeln!(out, "Name: {}", locked.name)?;
        if let Some(path) = &workspace.source {
            writeln!(out, "Folder: {path:?}")?;
        }
    } else {
        writeln!(out, "{} · {}", workspace.label(), locked.barrier.kind)?;
    }
    let info: &mut dyn Write = if ui.is_some() {
        &mut details
    } else {
        &mut *out
    };
    writeln!(info, "{}", toml::to_string_pretty(&locked)?)?;
    if locked.entry.cold_exec() {
        writeln!(
            out,
            "Repeats on first Open each run after exit 0. Start and reconnect never repeat it."
        )?;
    }
    if locked.entry.on_exit == Some(config::OnExit::HoldOutput) {
        writeln!(
            out,
            "After exit: show status and wait for Enter in the attached client"
        )?;
    }
    if locked.entry.on_exit == Some(config::OnExit::Shell) {
        writeln!(
            out,
            "After successful exit with a writer: open a sandboxed {} shell",
            locked.lifecycle.shell().label()
        )?;
    }
    if ui.is_some() {
        writeln!(
            out,
            "Entry command: {:?}  /  cwd {:?}",
            locked.entry.projected_command(&locked)?,
            locked.entry.path()?
        )?;
        let policy = &locked.checkpoints;
        writeln!(
            out,
            "History: {}  /  keep {} rolling  /  save on Stop: {}",
            policy.frequency,
            policy
                .limit()
                .map_or_else(|| "all".into(), |n| n.to_string()),
            policy.stop()
        )?;
        if matches!(locked.entry.kind.as_str(), "omp" | "pi") {
            writeln!(
                out,
                "Encrypted conversations: {}  /  attachments: {}  /  private notes: {}",
                policy.include_session,
                policy.include_session && policy.include_attachments,
                policy.include_session && policy.include_private_notes
            )?;
        }
        writeln!(
            details,
            "{}",
            locked.checkpoint_summary().to_string().replace('·', "|")
        )?;
    } else {
        writeln!(out, "{}", locked.checkpoint_summary())?;
        writeln!(
            out,
            "Entry command: {:?} · cwd {:?}",
            locked.entry.projected_command(&locked)?,
            locked.entry.path()?
        )?;
    }
    if nested {
        writeln!(
            out,
            "Starting directory only. Access and Beginning cover the whole project."
        )?;
    }
    let policy = &locked.checkpoints;
    if policy.limit().is_some() {
        writeln!(out, "Expiry: New saves can retire older manual saves.")?;
        if policy.open() {
            if locked.barrier.private_kernel() {
                writeln!(
                    out,
                    "A cold open can use a rolling slot. Reattaching cannot."
                )?;
            } else {
                writeln!(out, "Opening or reattaching can use a rolling slot.")?;
            }
        }
    } else {
        writeln!(out, "No count expiry. Storage can still fill up.")?;
    }
    if !policy.allow_pinning {
        writeln!(out, "Protected point is separate. New pins disabled.")?;
    } else if policy.limit().is_some() {
        writeln!(out, "Protected and pinned points do not use slots.")?;
    }
    let info: &mut dyn Write = if ui.is_some() {
        &mut details
    } else {
        &mut *out
    };
    writeln!(
        info,
        "Policy sources (bay.toml = new private preferences, not project files):"
    )?;
    if let Some(revision) = &locked.defaults_sha256 {
        writeln!(info, "  defaults.toml SHA-256: {revision}")?;
    }
    for (field, source) in Config::display_origins(&origins) {
        writeln!(info, "  {field}: {source}")?;
    }
    locked.origins = Some(origins);
    let releases = followed_releases(root, &locked)?;
    for (pin, signer) in &releases {
        explain_release(info, pin, signer)?;
    }
    review_access(root, &locked, out)?;
    if let Some(original) = workspace.original() {
        writeln!(
            out,
            "Edits and deletions immediately change {original:?}. Keep all external writers stopped while Bay owns it."
        )?;
        bay_history::check_original(root, original)?;
    }
    check_overlap(root, &workspace, None)?;
    let seed = if let Some(src) = &workspace.source {
        let seed = review_source(src, opt.inventory, out)?;
        writeln!(
            out,
            "{} files/links | {} logical file bytes | includes ignored files and Git metadata\nSource SHA-256: {}",
            seed.files, seed.bytes, seed.digest
        )?;
        Some(seed)
    } else {
        None
    };
    let capacity = bay_history::capacity(&base)?;
    let low = capacity.low();
    let working = if opt.live {
        0
    } else {
        seed.as_ref().map_or(0, |review| review.bytes)
    };
    writeln!(
        out,
        "Registry {base:?}: {} bytes available. New working copy: {working} logical bytes before sharing.",
        capacity.available_bytes
    )?;
    writeln!(
        out,
        "Beginning is a local checkpoint, not an independent backup. History, tools and metadata need additional space."
    )?;
    if low {
        if ui.is_some() {
            writeln!(
                out,
                "Low checkpoint space. Available inodes: {}",
                capacity
                    .available_inodes
                    .map_or_else(|| "unknown".into(), |v| v.to_string())
            )?;
        } else {
            crate::actions::warn_space(&base, capacity);
        }
    }
    capacity.check_write(1)?;
    let binaries = [
        ("omp", opt.omp_binary),
        ("pi", opt.pi_binary),
        ("gents", opt.gents_binary),
    ];
    let mut tools = Vec::new();
    for (name, binary) in binaries {
        if let Some(path) = binary {
            let (input, digest) = crate::recipe::inspect(&path)?;
            eprintln!("Stage executable {name}: {path:?}\nSHA-256: {digest}");
            tools.push(ReviewedTool {
                name,
                path,
                input,
                digest,
            });
        }
    }
    let review = || {
        enrollment_review(
            &locked,
            &releases,
            &reviewed_storage,
            seed.as_ref(),
            shortcut.as_ref(),
            &tools,
            low,
        )
    };
    if opt.dry_run {
        eprintln!("Enrollment review: {}", review()?);
        return Ok(None);
    }
    if let Some(mut picker) = ui {
        if !picker.approve(
            &summary,
            &details,
            workspace.source.as_deref().zip(seed.as_ref()),
            opt.live,
        )? {
            return Ok(None);
        }
    } else if let Some(token) = &opt.confirm {
        require!(
            *token == review()?,
            "enrollment changed; run -n and review again"
        );
    } else if !opt.yes && !approve_source(workspace.source.as_deref().zip(seed.as_ref()))? {
        return Ok(None);
    }
    let registry = store::lock(root)?;
    require!(
        reviewed_storage.workspaces == EnrollmentDirectory::read(&base)?,
        "workspace storage changed during enrollment; review again"
    );
    let available = bay_history::capacity(&base)?;
    available.check_write(1)?;
    require!(
        available.low() == low,
        "storage warning changed during enrollment; review again"
    );
    if !opt.yes {
        require!(
            config::resolve(root, &text, 1)? == locked,
            "settings changed during enrollment; review again"
        );
    }
    if first_open {
        // Another prompt can win while this operator is reviewing the seed.
        // Explicit enrollment, unlike first use, permits multiple bindings.
        let cwd = std::env::current_dir()?.canonicalize()?;
        let legacy = bay_core::list_locked(&registry)?;
        require!(
            workspace.binding.as_ref() == Some(&cwd)
                && select(root, None, false)?.is_none()
                && !legacy.iter().any(|p| {
                    !p.binding.is_empty() && p.phase != "retired" && cwd.starts_with(&p.binding)
                }),
            "binding changed during setup; reopen Bay to select the workspace"
        );
    }
    reviewed_storage.check(root, id)?;
    unique(root, &locked.name, None)?;
    crate::trial::available_identity(root, id)?;
    let staging = tempfile::Builder::new()
        .prefix(".enroll-")
        .tempdir_in(root)?;
    let ws = staging.path().join(id.to_string());
    store::dir(&ws)?;
    let project = ws.join("project");
    if !opt.live {
        store::dir(&project)?;
    }
    store::dir(&ws.join("home"))?;
    store::put(&ws.join("bay.toml"), text.as_bytes())?;
    store::put(
        &ws.join("bay.lock"),
        toml::to_string_pretty(&locked)?.as_bytes(),
    )?;
    check_overlap(root, &workspace, None)?;
    let original_lock = workspace
        .original()
        .map(store::lock_directory)
        .transpose()?;
    if let Some(src) = workspace.original() {
        require!(path(root, src)? == *src, "original moved during review");
        bay_history::bind_original(&ws, src)?;
        bay_history::save(&ws, "origin", None, locked.checkpoints.limit())?;
    } else if let Some(src) = &workspace.source {
        require!(path(root, src)? == *src, "source changed during review");
        copy_project(src, &project, std::process::Stdio::null())?;
        bay_history::save_origin_copy(&ws, src, locked.checkpoints.limit())?;
    } else {
        bay_history::save(&ws, "origin", None, locked.checkpoints.limit())?;
    }
    if let Some(seed) = &seed {
        seed.verify_beginning(&ws)?;
    } else {
        bay_history::verify_protected(&ws)?;
    }
    if nested {
        crate::runtime::check_entry_directory(&ws, &locked, &locked.entry)?;
    }
    if let Some(src) = workspace.source.as_deref().filter(|_| workspace.exchange) {
        bay_reconcile::seed(&ws, src)?;
    }
    for tool in tools {
        tool.stage(root, &ws)?;
    }
    // Take catalog custody only after the potentially slow Beginning copy.
    let selection = if locked.pins.is_empty() {
        None
    } else {
        let catalog = bay_profiles::SettingsReader::try_open(root)?;
        require!(
            followed_releases(root, &locked)? == releases,
            "profile release changed during enrollment; review again"
        );
        bay_profiles::install(root, &ws, &locked.pins, false)?;
        Some(catalog)
    };
    store::publish_workspace_checked(root, &ws, &storage, id, &|| {
        if let Some(target) = &shortcut {
            target.check()?;
        }
        if let Some((src, approved)) = workspace.source.as_deref().zip(seed.as_ref()) {
            require!(path(root, src)? == src, "source moved during enrollment");
            approved.verify_root(src)?;
        }
        check_enrollment_policy(root, &locked.owner, locked.defaults_sha256.as_deref())?;
        reviewed_storage.check(root, id)
    })?;
    drop((selection, original_lock, registry, staging));
    store::report_workspace(id)?;
    Ok(Some(id))
}

const COPY_TOOL: &str = "/usr/bin/cp";

pub(crate) fn check_copy_tool() -> Result<()> {
    use rustix::fs::{Access, AtFlags, CWD, accessat};
    require!(
        Path::new(COPY_TOOL).is_file()
            && accessat(CWD, COPY_TOOL, Access::EXEC_OK, AtFlags::EACCESS).is_ok(),
        "Draft copy requires executable /usr/bin/cp on the host; install GNU coreutils"
    );
    Ok(())
}

pub(crate) fn copy_project(src: &Path, project: &Path, stdin: std::process::Stdio) -> Result<()> {
    let status = Command::new(COPY_TOOL)
        .stdin(stdin)
        .env_clear()
        .args(["--archive", "--one-file-system", "--reflink=auto", "--"])
        .arg(src.join("."))
        .arg(project)
        .status()
        .map_err(|e| {
            crate::Error::Refused(format!("Cannot run host {COPY_TOOL} for Draft copy: {e}"))
        })?;
    require!(
        status.success(),
        "Draft copy failed ({status}); check GNU coreutils at /usr/bin/cp, file permissions and free space"
    );
    Ok(())
}

pub(crate) fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn select(
    root: &Path,
    query: Option<&str>,
    opening: bool,
) -> Result<Option<(PathBuf, Config)>> {
    // UUIDs cannot be names. Recovery must not depend on readable siblings.
    if let Some(key) = query.filter(|q| Uuid::parse_str(q).is_ok_and(|id| id.to_string() == *q)) {
        let base = root.join("workspaces");
        let ws = base.join(key);
        if present(&base)? {
            store::private(&base)?;
            if present(&ws)? {
                store::private(&ws)?;
                let cfg = config::load(root, &ws)?;
                return Ok(Some((ws, cfg)));
            }
        }
        let records = root.join("registrations");
        if present(&records)? {
            store::private(&records)?;
            require!(
                !crate::trash::archived(root, key)?,
                "workspace in trash; review bay trash restore {key} -n"
            );
            require!(
                !crate::trash::purged(root, key)?,
                "workspace permanently purged"
            );
            require!(
                !present(&records.join(key))?,
                "registered workspace unavailable: {ws:?}; restore the original storage"
            );
        }
        return Ok(None);
    }
    let mut matches = matching(root, query)?;
    if opening && query.is_none() {
        crate::opening::choose(root, &mut matches)?;
    }
    require!(
        matches.len() <= 1,
        "ambiguous binding; select a workspace with --id"
    );
    Ok(matches.pop())
}

pub(crate) fn matching(root: &Path, query: Option<&str>) -> Result<Vec<(PathBuf, Config)>> {
    store::select_from(root, query.is_none(), &|paths| {
        let mut matches = Vec::new();
        let mut depth = 0;
        // A host terminal can still refer to the former directory after a
        // tree replacement. Only implicit selection needs a physical cwd.
        let cwd = if query.is_none() {
            Some(std::env::current_dir()?.canonicalize()?)
        } else {
            None
        };
        for ws in paths {
            let state = config::load(root, ws)?;
            if let Some(q) = query {
                if q == state.name || q == state.id.to_string() {
                    matches.push((ws.clone(), state));
                }
            } else if let (Some(dir), Some(cwd)) = (&state.workspace.binding, &cwd) {
                if cwd.starts_with(dir) {
                    let n = dir.components().count();
                    if n > depth {
                        matches.clear();
                        depth = n;
                    }
                    if n == depth {
                        matches.push((ws.clone(), state));
                    }
                }
            }
        }
        Ok(matches)
    })
}

// Bare-hash updates can predate executable checks. Reconstruct the exact
// previously pinned image, never a new image or a new launch approval.
pub(crate) fn legacy_proposal(root: &Path, ws: &Path, cfg: &Config) -> Result<Config> {
    if !matches!(cfg.barrier.kind.as_str(), "container" | "gvisor") {
        return proposal(root, ws, cfg, None);
    }
    let id = cfg.barrier.image.as_deref().unwrap();
    let (_, checksum) = crate::image::verified_inventory(root, id)?;
    require!(
        Some(&checksum) == cfg.barrier.inventory.as_ref(),
        "image no longer matches approved lock"
    );
    let mut next = config::offline_lock(root, &store::read(&ws.join("bay.toml"))?, &cfg.barrier)?;
    next.generation = config::next_generation(cfg.generation)?;
    checked_proposal(cfg, next)
}

#[derive(Clone, Copy)]
pub(crate) enum Absorb<'a> {
    Profile(&'a str),
    FollowerProfile(&'a str),
    File(&'a str),
    FollowerFile(&'a str),
}

pub(crate) fn proposal(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    profile: Option<Absorb<'_>>,
) -> Result<Config> {
    let next = match profile {
        Some(Absorb::FollowerFile(name)) => {
            let scoped = config::profile_candidate(root, ws, cfg, name, None)?;
            require!(
                scoped == config::refresh_candidate(root, ws, cfg)?,
                "another profile update needs individual review"
            );
            scoped
        }
        Some(Absorb::Profile(selection)) => {
            let (name, retained) = selection
                .split_once('@')
                .map_or((selection, None), |(name, _)| (name, Some(selection)));
            config::profile_candidate(root, ws, cfg, name, retained)?
        }
        Some(Absorb::File(name)) => config::profile_candidate(root, ws, cfg, name, None)?,
        // A batch may not silently ignore pending sibling revisions.
        Some(Absorb::FollowerProfile(_)) | None => config::refresh_candidate(root, ws, cfg)?,
    };
    checked_proposal(cfg, next)
}

fn checked_proposal(cfg: &Config, next: Config) -> Result<Config> {
    require!(
        cfg.id == next.id
            && cfg.workspace == next.workspace
            && cfg.name == next.name
            && cfg.barrier == next.barrier,
        "identity or workspace changes require rename or migration"
    );
    Ok(next)
}

fn settings_review(
    ws: &Path,
    cfg: &Config,
    next: &Config,
    explain: Option<&mut Vec<u8>>,
) -> Result<String> {
    let limit = next.checkpoints.limit();
    if limit.unwrap_or(usize::MAX) >= cfg.checkpoints.limit().unwrap_or(usize::MAX) {
        return config::digest(next);
    }
    let Some(out) = explain else {
        return config::digest(&(next, bay_history::next_save(ws, limit)?));
    };
    let review = bay_history::next_save_review(ws, limit)?;
    let impact = review.impact;
    writeln!(
        out,
        "Lower rolling limit: adoption deletes nothing. Next ordinary save would expire by count: {}",
        impact.expiring.len()
    )?;
    for id in &impact.expiring {
        let session = if impact.expiring_sessions.contains(id) {
            " + encrypted session"
        } else {
            ""
        };
        let loss = &review.details[id];
        writeln!(
            out,
            "  {id}{session} · {} / {}",
            loss.cause.escape_default(),
            loss.coverage
        )?;
        if let Some(label) = &loss.label {
            // Keep user text distinct from the machine-readable Review ID.
            writeln!(
                out,
                "    Label: {}",
                label.escape_default().to_string().replace(':', "\\x3a")
            )?;
        }
    }
    if !impact.expiring.is_empty() {
        let total = review.retiring_charge_bytes;
        let undo = review.retained_by_undo_bytes;
        writeln!(
            out,
            "Count expiry: {total} charged bytes, including {undo} still needed by Undo."
        )?;
        writeln!(
            out,
            "Up to {} encoded bytes could retire before new data. Not free disk space.",
            total - undo
        )?;
    }
    if let Some(bytes) = impact.byte_budget {
        writeln!(out, "The {bytes}-byte budget may expire more points.")?;
    }
    if cfg.checkpoints.allow_pinning {
        writeln!(out, "Cancel and pin important checkpoints before adopting.")?;
    } else {
        writeln!(
            out,
            "New pins disabled. Back up important checkpoints before adopting."
        )?;
    }
    config::digest(&(next, impact))
}

fn home_review(
    root: &Path,
    ws: &Path,
    next: &Config,
    hash: String,
    out: &mut dyn Write,
) -> Result<String> {
    seed_review(
        hash,
        bay_profiles::preview_install(root, ws, &next.pins, out)?.as_deref(),
    )
}

fn seed_review(hash: String, seeds: Option<&[String]>) -> Result<String> {
    match seeds {
        Some(paths) => config::digest(&("profile-seed-actions-v1", hash, paths)),
        None => Ok(hash),
    }
}

fn explain_release(out: &mut dyn Write, pin: &str, signer: &serde_json::Value) -> Result<()> {
    writeln!(
        out,
        "Verified release: {pin}\n  Ed25519 public key: {}\n  Sequence: {} (minimum {})",
        signer["public_key"]
            .as_str()
            .ok_or_else(|| crate::Error::Refused("missing profile signer".into()))?,
        signer["current_sequence"],
        signer["minimum_sequence"]
    )?;
    Ok(())
}

// A full refresh resolves every follower, not just the profiles whose
// content changed. Fixed pins authorize only bytes and need no live head.
fn followed_releases<'a>(
    root: &Path,
    next: &'a Config,
) -> Result<Vec<(&'a str, serde_json::Value)>> {
    let mut catalog = None;
    let mut approvals = Vec::new();
    for (reference, pin) in next.profiles.iter().zip(&next.pins) {
        let (_, _, follows) = bay_profiles::revision(reference, pin)
            .ok_or_else(|| crate::Error::Refused("invalid proposed profile revision".into()))?;
        if !follows {
            continue;
        }
        let reader = match &catalog {
            Some(reader) => reader,
            None => catalog.insert(bay_profiles::SettingsReader::try_open(root)?),
        };
        if let Some(signer) = reader.check_selection(pin, false)? {
            approvals.push((pin.as_str(), signer));
        }
    }
    Ok(approvals)
}

fn bind_releases(hash: String, approvals: &[(&str, serde_json::Value)]) -> Result<String> {
    if approvals.is_empty() {
        Ok(hash)
    } else {
        config::digest(&("signed-refresh-v1", hash, approvals))
    }
}

pub(crate) fn scoped_review(
    root: &Path,
    destination: Option<&adoption::ProfileDestination>,
    cfg: &Config,
    next: &Config,
    profile: Option<Absorb<'_>>,
    hash: String,
    report: Option<&mut Vec<u8>>,
) -> Result<String> {
    let hash = match destination {
        Some(destination) => config::digest(&("profile-destination-v1", hash, destination))?,
        None => hash,
    };
    match profile {
        Some(Absorb::Profile(reference) | Absorb::FollowerProfile(reference)) => {
            let (name, retained) = reference
                .split_once('@')
                .map_or((reference, false), |(n, _)| (n, true));
            let pin = next
                .pins
                .iter()
                .find(|p| p.split_once('@').is_some_and(|(n, _)| n == name))
                .ok_or_else(|| crate::Error::Refused("missing proposed profile".into()))?;
            require!(
                !retained || reference == pin,
                "profile selection changed; preview again"
            );
            let signer =
                bay_profiles::SettingsReader::try_open(root)?.check_selection(pin, retained)?;
            if let Some(out) = report {
                if let Some(status) = &signer {
                    explain_release(out, pin, status)?;
                } else if retained {
                    writeln!(
                        out,
                        "Retained revision: verify the digest independently. This is not proof of a signed release. The channel stays unchanged and followed; its current head may immediately be pending."
                    )?;
                }
            }
            let purpose = match profile {
                Some(Absorb::FollowerProfile(_)) => "absorb-follower-profile-v1",
                _ if retained => "absorb-retained-v1",
                _ => "absorb-profile-v2",
            };
            config::digest(&(purpose, cfg, reference, signer, hash))
        }
        Some(Absorb::File(name) | Absorb::FollowerFile(name)) => {
            let (old, new) = cfg
                .pins
                .iter()
                .zip(&next.pins)
                .find(|(a, b)| a != b)
                .ok_or_else(|| crate::Error::Refused("no file update".into()))?;
            let binding = bay_profiles::file_review(root, old, new)?;
            let purpose = match profile {
                Some(Absorb::FollowerFile(_)) => "absorb-follower-file-v1",
                _ => "absorb-file-v1",
            };
            config::digest(&(purpose, cfg, name, binding, hash))
        }
        None => {
            let releases = followed_releases(root, next)?;
            if let Some(out) = report {
                for (pin, signer) in &releases {
                    explain_release(out, pin, signer)?;
                }
            }
            bind_releases(hash, &releases)
        }
    }
}

fn confirmation(
    root: &Path,
    ws: &Path,
    destination: Option<&adoption::ProfileDestination>,
    cfg: &Config,
    next: &Config,
    profile: Option<Absorb<'_>>,
) -> Result<(String, Option<Vec<String>>)> {
    let hash = settings_review(ws, cfg, next, None)?;
    let seeds = bay_profiles::preview_install(root, ws, &next.pins, &mut io::sink())?;
    let id = scoped_review(
        root,
        destination,
        cfg,
        next,
        profile,
        seed_review(hash, seeds.as_deref())?,
        None,
    )?;
    Ok((id, seeds))
}

pub(crate) fn preview(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    guard: crate::runtime::Locks,
    profile: Option<Absorb<'_>>,
) -> Result<(Config, String)> {
    let next = proposal(root, ws, cfg, profile)?;
    let mut report = Vec::new();
    if let Some(scope) = profile {
        let (kind, name) = match scope {
            Absorb::Profile(name) | Absorb::FollowerProfile(name) => ("profile", name),
            Absorb::File(name) | Absorb::FollowerFile(name) => ("tracked file", name),
        };
        writeln!(
            report,
            "Absorb {kind} {name} only. Other revisions remain pinned for this update. No project files exchanged."
        )?;
    }
    let hash = settings_review(ws, cfg, &next, Some(&mut report))?;
    for line in cfg.checkpoints.trigger_changes(
        &next.checkpoints,
        cfg.barrier.private_kernel(),
        next.barrier.private_kernel(),
    ) {
        writeln!(report, "{line}")?;
    }
    if let Some(impact) = cfg.peer_impact() {
        writeln!(report, "{impact}")?;
    }
    if cfg.peers != next.peers {
        writeln!(
            report,
            "{}",
            cfg.peers
                .compare_policy(&next.peers, cfg.workspace.original().is_some())
        )?;
    }
    if cfg.network.mode != "off" || next.network.mode != "off" {
        config::network_changes(cfg, &next).explain(&mut report)?;
        writeln!(
            report,
            "{}",
            config::adoption_notice(
                next.network
                    .required
                    .as_ref()
                    .is_some_and(|r| !r.is_empty())
            )
        )?;
    }
    writeln!(
        report,
        "Active:\n{}\n{}\nProposed:\n{}\n{}",
        toml::to_string_pretty(cfg)?,
        cfg.checkpoint_summary(),
        toml::to_string_pretty(&next)?,
        next.checkpoint_summary()
    )?;
    let hash = scoped_review(
        root,
        adoption::ProfileDestination::read(ws, cfg, &next)?.as_ref(),
        cfg,
        &next,
        profile,
        home_review(root, ws, &next, hash, &mut report)?,
        Some(&mut report),
    )?;
    guard.check_settings_report(root, ws, cfg)?;
    crate::runtime::require_home_custody(ws)?;
    drop(guard);
    let mut out = io::stdout().lock();
    out.write_all(&report)?;
    writeln!(out, "Review ID: {hash}")?;
    out.flush()?;
    Ok((next, hash))
}

fn offer_lock(root: &Path, ws: &Path, cfg: &Config) -> Result<crate::runtime::Locks> {
    let guard = crate::runtime::settings(ws, false)?;
    require!(config::load(root, ws)? == *cfg, "workspace changed; reopen");
    if cfg.workspace.exchange {
        bay_reconcile::ensure_ready(ws)?;
    }
    Ok(guard)
}

pub(crate) fn offer(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    origin: crate::opening::Origin,
) -> Result<Option<Config>> {
    require!(
        !present(&ws.join("updating"))?,
        "configuration update incomplete; keep stopped and review bay config recover -n"
    );
    let pending = config::pending_candidate(root, ws, cfg);
    if let Err(
        error @ (crate::Error::MigrationRequired(_)
        | crate::Error::Profiles(bay_profiles::Error::Busy)),
    ) = pending
    {
        return Err(error);
    }
    // Warm Open already returned on its connected stream. A cold Open
    // can recover abandoned endpoints, so an unknown phase must not
    // suppress the pending-preferences prompt before that recovery.
    if !io::stderr().is_terminal()
        || !matches!(crate::runtime::state(ws).as_str(), "stopped" | "unknown")
    {
        return Ok(None);
    }
    for notice in bay_profiles::source_notices(root, &cfg.profiles) {
        eprintln!("{notice}");
    }
    let candidate = match pending {
        Ok(None) => return Ok(None),
        Err(_) => {
            eprintln!(
                "Preferences unavailable · using approved settings. Inspect with bay config refresh -n."
            );
            return Ok(None);
        }
        Ok(Some(candidate)) => candidate,
    };
    for name in config::profile_updates(root, cfg, &candidate) {
        eprintln!("One update: profile {name} (or file {name} for a tracked file).");
    }
    drop(candidate);
    let answer = approval(&format!(
        "{} · Preferences changed. Type review, cancel, or Enter for later: ",
        cfg.name
    ))?;
    drop(origin.recheck(root, ws, cfg)?);
    let scope = match answer.as_str() {
        "" => return Ok(None),
        "review" => None,
        selection => match selection.split_once(' ') {
            Some(("profile", name)) => Some(Absorb::Profile(name)),
            Some(("file", name)) => Some(Absorb::File(name)),
            _ => return Err(crate::Error::Refused("open cancelled".into())),
        },
    };
    let (next, hash) = preview(root, ws, cfg, offer_lock(root, ws, cfg)?, scope)?;
    let answer = approval("Type adopt to approve these settings, cancel, or Enter for later: ")?;
    drop(origin.recheck(root, ws, cfg)?);
    match answer.as_str() {
        "" => Ok(None),
        "adopt" => {
            let _guard = offer_lock(root, ws, cfg)?;
            adopt_from(root, ws, cfg, &hash, scope, origin)?;
            Ok(Some(next))
        }
        _ => Err(crate::Error::Refused("open cancelled".into())),
    }
}

pub(crate) fn adopt(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    id: &str,
    profile: Option<Absorb<'_>>,
) -> Result<()> {
    adopt_from(root, ws, cfg, id, profile, crate::opening::Origin::Explicit)
}

fn adopt_from(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    id: &str,
    profile: Option<Absorb<'_>>,
    origin: crate::opening::Origin,
) -> Result<()> {
    crate::runtime::require_custody(ws)?;
    require!(
        !present(&ws.join("updating"))?,
        "configuration update incomplete; keep stopped and review bay config recover -n"
    );
    let next = proposal(root, ws, cfg, profile)?;
    let destination = adoption::ProfileDestination::read(ws, cfg, &next)?;
    let (review, seeds) = confirmation(root, ws, destination.as_ref(), cfg, &next, profile)?;
    require!(review == id, "review expired; preview again");
    if crate::operator::settings(root, ws, cfg, "adopt", id)?.is_some() {
        crate::runtime::require_custody(ws)?;
        require!(
            proposal(root, ws, cfg, profile)? == next
                && confirmation(root, ws, destination.as_ref(), cfg, &next, profile)?.0 == id,
            "Preferences changed during signature review. Preview again."
        );
        if cfg.workspace.exchange {
            bay_reconcile::ensure_ready(ws)?;
        }
    }
    let _registry = origin.recheck(root, ws, cfg)?;
    // Keep the signer decision stable through the first durable adoption
    // intent. No catalog lock is held while prompting for consent.
    let full_selection = profile.is_none()
        && next.profiles.iter().zip(&next.pins).any(|(name, pin)| {
            bay_profiles::revision(name, pin).is_some_and(|(_, _, follows)| follows)
        });
    let _selection = if full_selection || profile.is_some() {
        let catalog = bay_profiles::SettingsReader::try_open(root)?;
        require!(
            confirmation(root, ws, destination.as_ref(), cfg, &next, profile)?.0 == id,
            "profile release changed; preview again"
        );
        Some(catalog)
    } else {
        None
    };
    adoption::commit(
        root,
        ws,
        cfg,
        &next,
        id,
        profile,
        adoption::Installation {
            seeds: seeds.as_deref(),
            destination,
        },
    )
}
