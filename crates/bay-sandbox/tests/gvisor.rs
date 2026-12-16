//! Run with BAY_RUNSC pointing at the pinned release and its sibling gvisor-bin.

use std::fs::{self, File, Permissions};
use std::io::{self, Read};
use std::net::TcpListener;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};

use bay_sandbox::{Error, Result, gvisor};
use tempfile::TempDir;

// Build a small merged /usr fixture from trusted system executables only. No
// image service, registry, network access or user-provided command is involved.
fn scratch() -> Result<TempDir> {
    let ws = TempDir::new_in("/tmp")?;
    let root = ws.path();
    fs::set_permissions(root, Permissions::from_mode(0o700))?;
    for dir in ["project/nested", "home", "tools", "usr/bin"] {
        fs::create_dir_all(root.join(dir))?;
    }
    for exe in [
        "/usr/bin/bash",
        "/usr/bin/true",
        "/usr/bin/printf",
        "/usr/bin/git",
    ] {
        fs::copy(exe, root.join(&exe[1..]))?;
        let libs = Command::new("/usr/bin/ldd")
            .env_clear()
            .current_dir("/")
            .arg(exe)
            .output()?;
        assert!(libs.status.success(), "ldd {exe}");
        for path in String::from_utf8_lossy(&libs.stdout)
            .split_ascii_whitespace()
            .filter(|s| s.starts_with('/'))
        {
            let dest = root
                .join("usr")
                .join(path.strip_prefix("/usr/").unwrap_or(&path[1..]));
            if !dest.exists() {
                fs::create_dir_all(dest.parent().unwrap())?;
                fs::copy(path, dest)?;
            }
        }
    }
    Ok(ws)
}

fn output(mut command: Command) -> Result<Vec<u8>> {
    let out = command.output()?;
    assert!(
        out.status.success(),
        "{}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out.stdout)
}

#[test]
#[ignore = "requires pinned gVisor and unprivileged Linux namespaces"]
fn private_mounts_survive_only_in_the_draft_and_loopback_is_private() -> Result<()> {
    let ws = scratch()?;
    let root = ws.path();
    let usr = root.join("usr");
    gvisor::preflight(&usr)?;
    fs::write(root.join("canary"), b"unchanged")?;
    let tool = root.join("tools/omp");
    fs::copy(usr.join("bin/printf"), &tool)?;
    fs::set_permissions(&tool, Permissions::from_mode(0o500))?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let argv = [
        "bash".into(),
        "-ec".into(),
        r#"
        [[ $PWD == /work/repo/nested && $HOME == /home/dev && $UID == 1000 ]]
        [[ -f /proc/gvisor/kernel_is_gvisor && ! -e /bay/runsc && ! -e /bundle/config.json ]]
        [[ ! -e /run/bay/model.sock && ! -e /etc/shadow && ! -e $1/canary ]]
        [[ -z ${BAY_BROKER_URL-}${SYNTHETIC_HOST_SECRET-} ]]
        if (echo unexpected > /usr/bin/true) 2>/dev/null; then exit 55; fi
        if (echo unexpected > /opt/bay/bin/omp) 2>/dev/null; then exit 56; fi
        if (echo unexpected > /dev/tcp/127.0.0.1/$2) 2>/dev/null; then exit 57; fi
        echo temporary > /tmp/transient
        echo kept > ~/kept
        /bin/bash -ec 'echo child > result'
        git init -q --template=
        git add result
        git -c user.name=Test -c user.email=test@example.invalid commit -qm initial
        omp '%s' "$3"
    "#
        .into(),
        "test".into(),
        root.display().to_string(),
        listener.local_addr()?.port().to_string(),
        "$(touch injected) --network=host".into(),
    ];
    let mut cmd = gvisor::command(root, &argv, "/work/repo/nested", &usr)?;
    cmd.env("SYNTHETIC_HOST_SECRET", "synthetic");
    assert_eq!(output(cmd)?, argv.last().unwrap().as_bytes());
    assert_eq!(fs::read(root.join("canary"))?, b"unchanged");
    assert_eq!(fs::read(root.join("project/nested/result"))?, b"child\n");
    assert_eq!(fs::read(root.join("home/kept"))?, b"kept\n");
    let again = [
        "/bin/bash".into(),
        "-ec".into(),
        "[[ ! -e /tmp/transient && $(< ~/kept) == kept ]]; printf %s \"$(< nested/result)\"".into(),
    ];
    assert_eq!(
        output(gvisor::command(root, &again, "/work/repo", &usr)?)?,
        b"child"
    );
    symlink("/tmp", root.join("project/alias"))?;
    assert!(matches!(
        gvisor::command(root, &again, "/work/repo/alias", &usr),
        Err(Error::Cwd)
    ));
    Ok(())
}

#[test]
#[ignore = "requires pinned gVisor and unprivileged Linux namespaces"]
fn terminal_only_signals_for_an_admitted_program_on_a_real_pty() -> Result<()> {
    let ws = scratch()?;
    let root = ws.path();
    for (exe, expected) in [("/bin/bash", true), ("/missing", false)] {
        let argv = [
            exe.into(),
            "-ic".into(),
            "test -t 0 && printf terminal >/dev/tty".into(),
        ];
        let (mut cmd, mut ready) = gvisor::terminal(root, &argv, "/work/repo", &root.join("usr"))?;
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: openpty initializes both descriptors; each File owns one.
        let (mut master, slave) = unsafe {
            if libc::openpty(&mut master, &mut slave, null_mut(), null(), null()) < 0 {
                return Err(io::Error::last_os_error().into());
            }
            (File::from_raw_fd(master), File::from_raw_fd(slave))
        };
        cmd.stdin(slave.try_clone()?)
            .stdout(slave.try_clone()?)
            .stderr(slave);
        // SAFETY: syscalls only, acquiring this test's newly allocated slave.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        drop(cmd);
        let mut marker = Vec::new();
        ready.read_to_end(&mut marker)?;
        let status = child.wait()?;
        let mut screen = Vec::new();
        if let Err(e) = master.read_to_end(&mut screen) {
            if e.raw_os_error() != Some(libc::EIO) {
                return Err(e.into());
            }
        }
        assert_eq!(
            status.success(),
            expected,
            "{}",
            String::from_utf8_lossy(&screen)
        );
        assert_eq!(marker, if expected { b"1".as_slice() } else { b"" });
        assert_eq!(screen.ends_with(b"terminal"), expected);
    }
    Ok(())
}

#[test]
#[ignore = "requires pinned gVisor and unprivileged Linux namespaces"]
fn controller_loss_tears_down_the_outer_pid_namespace() -> Result<()> {
    let ws = scratch()?;
    let root = ws.path();
    let mut child = std::thread::scope(|scope| {
        scope
            .spawn(|| -> Result<_> {
                let argv = [
                    "bash".into(),
                    "-ec".into(),
                    "exec 4<&0; (printf R; read -r input <&4; echo survived > survived) & wait"
                        .into(),
                ];
                let mut child = gvisor::command(root, &argv, "/work/repo", &root.join("usr"))?
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()?;
                let mut marker = [0];
                child.stdout.as_mut().unwrap().read_exact(&mut marker)?;
                assert_eq!(marker, [b'R']);
                Ok(child)
            })
            .join()
            .unwrap()
    })?;
    // Leave the child's stdin open. EOF on stdout must come from teardown,
    // not from unblocking the descendant by closing its input.
    let mut stdout = libc::pollfd {
        fd: child.stdout.as_ref().unwrap().as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll receives one live, initialized pollfd.
    assert_eq!(unsafe { libc::poll(&mut stdout, 1, 3000) }, 1);
    assert_ne!(stdout.revents & libc::POLLHUP, 0);
    assert_eq!(child.wait()?.signal(), Some(libc::SIGKILL));
    assert!(!root.join("project/survived").exists());
    Ok(())
}
