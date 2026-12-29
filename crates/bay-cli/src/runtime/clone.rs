//! Populate an empty Draft only after a pinned checkout has succeeded in isolation.
use super::{Config, File, Path, Result, Scope, Stdio, batch, config, durability, fs};
use crate::{actions, store, trial};
use bay_broker::GitFetch;
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// Portable intent, never authentication, a workspace ID or a launch command.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Seed {
    version: u8,
    url: String,
    commit: String,
}

#[derive(Parser)]
#[command(name = "bay clone", no_binary_name = true)]
struct Options {
    #[arg(long, required_unless_present_any = ["verify","wip"])]
    route: Option<String>,
    #[arg(long, requires="save", conflicts_with_all=["verify","recipe","route"])]
    wip: Option<uuid::Uuid>,
    #[arg(long, requires = "wip")]
    save: Option<String>,
    #[arg(long, conflicts_with_all = ["route", "dry_run", "confirm"])]
    verify: bool,
    #[arg(long, required_unless_present = "recipe")]
    commit: Option<String>,
    #[arg(long, conflicts_with_all = ["commit", "verify"], requires = "route")]
    recipe: Option<PathBuf>,
    #[arg(
        short = 'n',
        long,
        conflicts_with = "confirm",
        required_unless_present_any = ["confirm", "verify"]
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

// No shell interpolation of reviewed inputs. The disposable home contains
// neither settings nor helpers. Do not check out even one file before pinning.
const CHECKOUT: &str = r#"
set -eu
export GIT_TERMINAL_PROMPT=0 GIT_CONFIG_GLOBAL=/dev/null GIT_ALLOW_PROTOCOL=http
advertised=$(/usr/bin/git ls-remote --symref -- "$1" HEAD)
advertised=$(printf '%s\n' "$advertised" | /usr/bin/awk -F '\t' 'NF == 2 && $2 == "HEAD"')
/usr/bin/git -c fetch.fsckObjects=true clone --no-local --no-checkout --no-tags --single-branch --no-recurse-submodules --template= -- "$1" .
branch=$(/usr/bin/git symbolic-ref -q HEAD)
case "$branch" in refs/heads/*) ;; *) exit 1 ;; esac
test "$advertised" = "$(printf 'ref: %s\tHEAD\n%s\tHEAD' "$branch" "$2")"
remote="refs/remotes/origin/${branch#refs/heads/}"
test "$(/usr/bin/git symbolic-ref -q refs/remotes/origin/HEAD)" = "$remote"
test "$(/usr/bin/git rev-parse --verify "$remote^{commit}")" = "$2"
test "$(/usr/bin/git rev-parse --verify HEAD^{commit})" = "$2"
/usr/bin/git fsck --strict --no-dangling
"#;

// Import objects, never a remote, the source's index, config or hooks.
// Only a synthetic single-parent commit matching the reviewed tree qualifies.
const RECOVER: &str = r#"
set -eu
export GIT_ALLOW_PROTOCOL= GIT_NO_REPLACE_OBJECTS=1 GIT_NO_LAZY_FETCH=1 GIT_CONFIG_GLOBAL=/dev/null
format=sha1
if test "${#1}" = 64; then format=sha256; fi
/usr/bin/git init --template= -q -b main --object-format="$format" .
/usr/bin/git bundle unbundle /home/dev/save.bundle >/dev/null
test "$(/usr/bin/git rev-list --parents -1 "$1")" = "$1 $3"
test "$(/usr/bin/git rev-parse --verify "$1^{tree}")" = "$2"
/usr/bin/git update-ref refs/heads/main "$1"
# fsck reports unreachable objects on stdout with a successful exit code.
/usr/bin/git fsck --strict --no-reflogs --unreachable "$1" >/tmp/unreachable
test ! -s /tmp/unreachable
"#;

// Git can report a successful reset when two paths share one directory
// entry. Compare actual names, including parent directories, inside the
// disposable environment before allowing either checkout to be installed.
const MATERIALIZE: &str = include_str!("materialize.sh");

fn empty(root: &Path, ws: &Path, cfg: &Config) -> Result<(u64, u64, i64, i64)> {
    super::require_custody(ws)?;
    require!(
        &config::load(root, ws)? == cfg,
        "workspace changed; review again"
    );
    let project = ws.join("project");
    store::private(&project)?;
    let m = project.symlink_metadata()?;
    require!(
        fs::read_dir(project)?.next().is_none(),
        "clone requires an empty project; existing files were not changed"
    );
    Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

enum Source {
    Local(crate::wip::Recovery),
    Remote(Box<GitFetch>),
}

fn checkout(
    ws: &Path,
    cfg: &Config,
    stage: &Path,
    source: Source,
    commit: &str,
) -> Result<Option<bay_broker::Broker>> {
    let mut argv = vec!["/bin/sh".into(), "-c".into()];
    let broker = match source {
        Source::Local(bundle) => {
            let [tree, parent] = bundle.prepare(stage)?;
            argv.extend([
                format!("{RECOVER}{MATERIALIZE}"),
                "bay-recover".into(),
                commit.into(),
                tree,
                parent,
            ]);
            None
        }
        Source::Remote(fetch) => {
            argv.extend([
                format!("{CHECKOUT}{MATERIALIZE}"),
                "bay-clone".into(),
                fetch.local_url()?,
                commit.into(),
            ]);
            Some(fetch.start(stage)?)
        }
    };
    super::require_routes(cfg, broker.as_ref())?;
    let scope = Scope::create(ws)?;
    let mut cmd = bay_sandbox::command(
        stage,
        &argv,
        "/work/repo",
        broker.as_ref().map(|b| b.socket()),
    )?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    scope.join(&mut cmd)?;
    let stop = batch::Stop::bind(ws, cfg)?;
    let mut child = cmd.spawn()?;
    let interrupted = stop.wait(&child, &scope);
    scope.clear()?;
    let status = child.wait()?;
    require!(!interrupted?, "clone stopped before publication");
    if broker.is_none() {
        require!(
            status.success(),
            "offline Git recovery failed verification or checkout. Project unchanged."
        );
    } else {
        require!(
            status.success(),
            "clone failed; check Git fetch access and the exact default-branch commit. Project unchanged."
        );
    }
    Ok(broker)
}

pub(crate) fn run(root: &Path, ws: &Path, cfg: &Config, args: &[String]) -> Result<()> {
    let options = Options::try_parse_from(args)?;
    let install = options.confirm.is_some();
    // Release both workspaces, staging and the fetch broker before any
    // potentially blocking output to the host.
    let report = transact(root, ws, cfg, options)?;
    if install {
        actions::committed(
            &report,
            "Git checkout installed but output failed. Do not repeat. Check bay clone --verify --id ID --commit FULL_OID offline.",
        )
    } else {
        actions::output(&report)
    }
}

fn transact(root: &Path, ws: &Path, cfg: &Config, options: Options) -> Result<serde_json::Value> {
    let seed = options
        .recipe
        .as_ref()
        .map(|path| -> Result<Seed> { Ok(toml::from_str(&store::read(path)?)?) })
        .transpose()?;
    let commit = match &seed {
        Some(seed) => seed.commit.as_str(),
        None => options
            .commit
            .as_deref()
            .expect("clap requires --commit or --recipe"),
    };
    require!(
        matches!(commit.len(), 40 | 64)
            && commit
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "expected a full lowercase Git commit ID"
    );
    require!(
        cfg.workspace.mode == "copy"
            && cfg.workspace.seed == "empty"
            && !cfg.workspace.exchange
            && cfg.barrier.kind == "process",
        "clone requires a stopped Process Draft enrolled with --empty"
    );
    let _lock = super::exchange(ws)?;
    if options.verify {
        require!(
            &config::load(root, ws)? == cfg,
            "workspace changed; review again"
        );
        let report = crate::git::observe(ws, None)?;
        require!(
            report.matches_head(commit) == Some(true),
            "local HEAD differs or is unavailable; inspect bay status --git before retrying"
        );
        return Ok(json!({"workspace":cfg.id,"commit":options.commit,
            "phase":"local_head_matches","git":report.label(),"remote_checked":false}));
    };
    let target = empty(root, ws, cfg)?;
    let (source, review) = if let Some(source) = options.wip {
        super::require_routes(cfg, None)?;
        require!(
            source != cfg.id,
            "select a different empty Draft for Git recovery"
        );
        let save =
            crate::wip::Recovery::open(root, source, options.save.as_deref().unwrap(), commit)?;
        let review = json!({"action":"recover-wip","workspace":cfg.id,"name":cfg.name,"generation":cfg.generation,
            "save":save.review(),"commit":commit,
            "effect":"Copy this saved commit and reachable Git history into the empty private project as main. No remote, network, launch or checkpoint. Review destination access before opening."});
        (Source::Local(save), review)
    } else {
        let route = options.route.as_deref().unwrap();
        let fetch = GitFetch::review(ws, cfg.generation, route)?;
        if let Some(seed) = &seed {
            require!(
                seed.version == 1 && seed.url == fetch.upstream(),
                "clone recipe version or upstream does not match the approved Git fetch"
            );
        }
        for spec in cfg.network.required.iter().flatten() {
            require!(
                spec.split_once(':') == Some((route, "git.fetch")),
                "clone admits only the selected Git fetch; required route {spec} cannot be provided. Review workspace network settings before cloning."
            );
        }
        let recipe = toml::to_string(&Seed {
            version: 1,
            url: fetch.upstream().into(),
            commit: commit.into(),
        })?;
        let review = json!({"action":"clone","workspace":cfg.id,"name":cfg.name,"generation":cfg.generation,"fetch":fetch,"commit":commit,"recipe_toml":recipe,
        "effect":"Replace only the empty private project with the verified default branch. No submodules, host checkout, launch or checkpoint. Review the files and revoke the grant before opening."});
        (Source::Remote(Box::new(fetch)), review)
    };
    let plan = config::digest(&(&review, target, &cfg.owner))?;
    let Some(approval) = &options.confirm else {
        return Ok(json!({"plan_id":plan,"review":review}));
    };
    require!(*approval == plan, "clone review changed; preview again");
    bay_history::verify_settled(ws)?;
    bay_sandbox::preflight()?;
    let scratch = trial::Scratch::create(root, cfg.id)?;
    let stage = scratch.payload();
    store::dir(&stage.join("project"))?;
    store::dir(&stage.join("home"))?;
    let broker = checkout(ws, cfg, &stage, source, commit)?;
    if let Some(broker) = &broker {
        require!(
            broker.admits(options.route.as_deref().unwrap(), "git.fetch"),
            "fetch approval changed before checkout finished"
        );
    }
    super::retired(ws)?;
    let staged = stage.join("project");
    let tree = bay_history::fingerprint(&staged)?;
    let dir = File::open(&stage)?;
    durability::persist(&dir, "project")?;
    require!(
        empty(root, ws, cfg)? == target,
        "empty project changed; clone not installed"
    );
    // Linux directory rename cannot replace a nonempty destination. Do not
    // remove it first: a competing writer must win over this installation.
    if let Some(broker) = &broker {
        require!(
            broker.admits(options.route.as_deref().unwrap(), "git.fetch"),
            "fetch approval changed before installation; project unchanged"
        );
    }
    fs::rename(&staged, ws.join("project"))?;
    File::open(ws).and_then(|dest| dest.sync_all()).and_then(|()| dir.sync_all())
        .map_err(|_| crate::Error::Refused(
            "Git checkout installed but durability uncertain. Check storage and bay clone --verify --id ID --commit FULL_OID before use. Do not repeat.".into(),
        ))?;
    Ok(
        json!({"workspace":cfg.id,"commit":commit,"tree_sha256":tree,"plan_id":plan,"phase":"installed","checkpoint_created":false}),
    )
}
