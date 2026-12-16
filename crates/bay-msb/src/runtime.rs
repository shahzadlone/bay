pub mod draft;
mod provision;
mod transfer;

use crate::{
    Result, admission, disk,
    inspect::{self, State},
    registry::{absent, exclusive, private},
    require,
};
use bay_core::{Msb, Project, msb_control};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, IsTerminal, Read},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command},
};

const GUEST: &str = "/usr/local/bin/bay-guest";
const ADMIN_LIMIT: usize = 4 << 20;

pub(super) trait Machine {
    fn state(&self, project: &Project) -> Result<State>;
    fn start(&self, project: &Project) -> Result<()>;
    fn stop(&self, project: &Project) -> Result<()>;
    fn guest(&self, project: &Project, args: &[&str], input: &[u8]) -> Result<Vec<u8>>;
    fn git(&self, project: &Project) -> Option<bay_core::git::Report>;
}

pub(super) struct Native<'a> {
    root: &'a Path,
    msb: Msb,
    base: PathBuf,
    home: PathBuf,
    tmp: PathBuf,
    short: PathBuf,
}

fn short_alias(root: &Path, base: &Path) -> Result<PathBuf> {
    let mut hash = Sha256::new();
    hash.update(format!("{}:", rustix::process::geteuid().as_raw()));
    hash.update(root.as_os_str().as_bytes());
    let digest = format!("{:x}", hash.finalize());
    let dir = Path::new("/tmp").join(format!("b{}", &digest[..16]));
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        other => other?,
    }
    private(&dir)?;
    let link = dir.join("m");
    match symlink(base, &link) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            require(
                fs::read_link(&link)?.as_os_str() == base.as_os_str(),
                "unexpected MSB_HOME alias target",
            )?;
        }
        other => other?,
    }
    Ok(link)
}

fn check_database(base: &Path) -> Result<()> {
    let db = base.join("db");
    disk::directory(&db)?;
    let file = db.join("msb.db");
    let stat = disk::regular(&file)?;
    require(stat.nlink() == 1, "untrusted native database link")?;
    let mut header = [0; 16];
    File::open(file)?.read_exact(&mut header)?;
    require(&header == b"SQLite format 3\0", "invalid native database")?;
    for name in ["msb.db-shm", "msb.db-wal", "msb.db-journal"] {
        let path = db.join(name);
        if !absent(&path)? {
            let stat = fs::symlink_metadata(&path)?;
            require(
                stat.is_file() && stat.nlink() == 1 && crate::registry::owned(&stat),
                "unsafe database sidecar",
            )?;
        }
    }
    Ok(())
}

impl<'a> Native<'a> {
    pub(super) fn setup(root: &'a Path, initialize: bool) -> Result<Self> {
        require(
            !rustix::process::geteuid().is_root()
                && rustix::process::getuid() == rustix::process::geteuid(),
            "run microVMs as an ordinary operator",
        )?;
        let msb = Msb::open()?;
        let base = root.join("runtime");
        if initialize && absent(&base)? {
            Self::bootstrap(root, &base, &msb)?;
        }
        let home = base.join("home");
        let tmp = base.join("tmp");
        let lib = base.join("lib");
        for path in [&base, &home, &tmp, &lib, &base.join("images")] {
            private(path)?;
        }
        require(
            absent(&base.join("config.json"))?,
            "unexpected local microsandbox overrides",
        )?;
        require(
            fs::read_link(lib.join("libkrunfw.so"))? == Path::new("libkrunfw.so.5")
                && lib.join("libkrunfw.so.5").canonicalize()? == msb.firmware(),
            "runtime firmware differs from pinned release",
        )?;
        check_database(&base)?;
        let short = short_alias(root, &base)?;
        Ok(Self {
            root,
            msb,
            base,
            home,
            tmp,
            short,
        })
    }

    // Do not expose a half-created database as an existing VM registry when
    // the native storage checks (for example unsafe parent paths) fail.
    fn bootstrap(root: &Path, base: &Path, msb: &Msb) -> Result<()> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        let stage = tempfile::Builder::new()
            .prefix(".runtime-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(root)?;
        let path = stage.path();
        for dir in ["lib", "home", "tmp", "images", "db"] {
            fs::DirBuilder::new().mode(0o700).create(path.join(dir))?;
        }
        symlink(msb.firmware(), path.join("lib/libkrunfw.so.5"))?;
        symlink("libkrunfw.so.5", path.join("lib/libkrunfw.so"))?;
        let mut cmd = Self::command(msb, &path.join("home"), path, &path.join("tmp"));
        cmd.args(["--local", "list", "--format", "json"]);
        msb_control(
            cmd,
            "initialize local registry (requires protected ancestors)",
            &[],
            ADMIN_LIMIT,
        )?;
        check_database(path)?;
        renameat_with(CWD, path, CWD, base, RenameFlags::NOREPLACE)?;
        File::open(root)?.sync_all()?;
        Ok(())
    }

    fn local(&self) -> Command {
        let mut cmd = self.image_command();
        cmd.arg("--local");
        cmd
    }

    // v0.8.4 load and image inspect address the local image store directly
    // and reject the sandbox-only --local switch.
    fn image_command(&self) -> Command {
        Self::command(&self.msb, &self.home, &self.short, &self.tmp)
    }

    fn command(msb: &Msb, home: &Path, base: &Path, tmp: &Path) -> Command {
        let mut cmd = msb.command(home, base, tmp);
        // SAFETY: the child only calls async-signal-safe umask before exec.
        // Keep newly created database, sidecars and disk files operator-only.
        unsafe {
            cmd.pre_exec(|| {
                rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
                Ok(())
            });
        }
        cmd
    }

    fn admin(&self, operation: &'static str, args: &[&str]) -> Result<Vec<u8>> {
        let mut cmd = self.local();
        cmd.arg(operation).args(args);
        Ok(msb_control(cmd, operation, &[], ADMIN_LIMIT)?)
    }

    fn shutdown(&self, project: &Project) -> Result<()> {
        self.admin("stop", &["--quiet", "--timeout", "30", &project.vm])?;
        Ok(())
    }

    fn census(&self, project: &Project) -> Result<State> {
        let bytes = self.admin("list", &["--format", "json"])?;
        inspect::census(&bytes, project)
    }

    fn image_digest(&self, project: &Project) -> Result<String> {
        let receipt = self.base.join("images").join(&project.image);
        require(
            disk::regular(&receipt)?.len() == 71,
            "invalid native image receipt",
        )?;
        Ok(fs::read_to_string(receipt)?)
    }

    fn exec(&self, project: &Project, tty: bool) -> Command {
        let mut cmd = self.local();
        cmd.args(["exec", if tty { "--tty" } else { "--stream" }]);
        // Native --stream rejects a cooked terminal. Preserve redirected
        // bytes; an interactive caller explicitly selects a PTY with --tty.
        if !tty && io::stdin().is_terminal() {
            cmd.stdin(std::process::Stdio::null());
        }
        cmd.args([project.vm.as_str(), "--", GUEST]);
        cmd
    }

    pub(super) fn attach(&self, project: &Project) -> Result<Child> {
        Ok(self.exec(project, true).arg("attach").spawn()?)
    }

    pub(super) fn execute(&self, project: &Project, tty: bool, argv: &[String]) -> Result<Child> {
        Ok(self
            .exec(project, tty)
            .args(["exec", "--"])
            .args(argv)
            .spawn()?)
    }
}

impl Machine for Native<'_> {
    fn state(&self, project: &Project) -> Result<State> {
        let state = self.census(project)?;
        let digest = self.image_digest(project)?;
        let bytes = self.admin("inspect", &["--format", "json", &project.vm])?;
        inspect::verify(&bytes, project, state, &digest)?;
        disk::verify(&self.base, &self.short, project)?;
        Ok(state)
    }

    fn start(&self, project: &Project) -> Result<()> {
        let _admission = exclusive(&self.base.join("admission.lock"))?;
        require(
            self.state(project)? == State::Stopped,
            "VM no longer stopped at admission",
        )?;
        admission::snapshot(self.root, project).check()?;
        self.admin("start", &["--quiet", &project.vm])?;
        self.admin("ping", &[&project.vm])?;
        require(self.state(project)? == State::Running, "boot not confirmed")
    }

    fn stop(&self, project: &Project) -> Result<()> {
        self.shutdown(project)?;
        require(
            self.state(project)? == State::Stopped,
            "runtime did not confirm shutdown",
        )
    }

    fn git(&self, project: &Project) -> Option<bay_core::git::Report> {
        let mut cmd = self.exec(project, false);
        cmd.args(["exec", "--"]).args(bay_core::git::COMMAND);
        let bytes = msb_control(cmd, "git", &[], 1 << 20).ok()?;
        bay_core::git::parse(&bytes)
    }

    fn guest(&self, project: &Project, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut cmd = self.exec(project, false);
        cmd.args(args);
        Ok(msb_control(cmd, "guest", input, 32 << 10)?)
    }
}
