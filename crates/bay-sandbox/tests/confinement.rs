use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use bay_sandbox::{Error, Result, command, preflight};
use tempfile::TempDir;

fn scratch() -> Result<TempDir> {
    let ws = TempDir::new_in("/tmp")?;
    fs::set_permissions(ws.path(), Permissions::from_mode(0o700))?;
    fs::create_dir_all(ws.path().join("project/nested"))?;
    fs::create_dir(ws.path().join("home"))?;
    Ok(ws)
}

fn supported() -> Result<bool> {
    match preflight() {
        Ok(()) => Ok(true),
        Err(error @ (Error::Version | Error::Unsupported | Error::Runtime { .. })) => {
            eprintln!("skipping unsupported host: {error}");
            Ok(false)
        }
        Err(Error::Preflight { message, .. })
            if message.contains("No permissions to create a new namespace") =>
        {
            eprintln!("skipping host without user namespaces: {message}");
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn success(mut cmd: Command) -> Result<Vec<u8>> {
    let output = cmd.output()?;
    assert!(
        output.status.success(),
        "{}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

#[test]
fn shell_descendants_see_only_private_writable_state() -> Result<()> {
    if !supported()? {
        return Ok(());
    }
    let ws = scratch()?;
    fs::write(ws.path().join("canary"), "untouched")?;
    fs::create_dir(ws.path().join("sibling"))?;
    fs::write(ws.path().join("sibling/secret"), "synthetic")?;
    let argv = [
        "sh".into(),
        "-ec".into(),
        r#"
        test "$PWD" = /work/repo/nested
        test "$HOME" = /home/dev
        test "$(id -un)" = dev
        test -z "${FAKE_HOST_SECRET-}${BAY_BROKER_URL-}"
        test ! -e /run/bay/model.sock
        test ! -e /etc/shadow
        test ! -e /sys
        test ! -w /usr/bin
        test ! -w /
        test ! -e "$1/sibling/secret"
        /bin/sh -ec '
            ! cat "$1/canary" 2>/dev/null
            ! touch "$1/canary" 2>/dev/null
            printf stored > "$HOME/kept"
            printf child > result
            printf ephemeral > /tmp/marker
        ' nested "$1"
        git init -q
        git add result
        git -c user.name=test -c user.email=test@example.invalid commit -qm first
        git status --porcelain=v2 --branch >/tmp/git-status
        grep -q '^# branch.oid ' /tmp/git-status
        git show HEAD:result
    "#
        .into(),
        "test".into(),
        ws.path().display().to_string(),
    ];
    let mut cmd = command(ws.path(), &argv, "/work/repo/nested", None)?;
    cmd.env("FAKE_HOST_SECRET", "synthetic");
    assert_eq!(success(cmd)?, b"child");
    assert_eq!(fs::read(ws.path().join("canary"))?, b"untouched");
    assert_eq!(fs::read(ws.path().join("project/nested/result"))?, b"child");
    let again = [
        "/bin/sh".into(),
        "-ec".into(),
        "test ! -e /tmp/marker; cat ~/kept".into(),
    ];
    assert_eq!(
        success(command(ws.path(), &again, "/work/repo", None)?)?,
        b"stored"
    );
    Ok(())
}

#[test]
fn observation_reads_git_without_granting_writes_or_private_state() -> Result<()> {
    if !supported()? {
        return Ok(());
    }
    let ws = scratch()?;
    let init = ["git".into(), "init".into(), "-q".into()];
    success(command(ws.path(), &init, "/work/repo", None)?)?;
    fs::write(ws.path().join("project/changed"), "original")?;
    fs::write(ws.path().join("home/private"), "synthetic")?;
    fs::create_dir(ws.path().join("tools"))?;
    symlink("/usr/bin/printf", ws.path().join("tools/omp"))?;
    let argv = [
        "sh".into(),
        "-ec".into(),
        r#"
        test "$PWD" = /work/repo
        test ! -e ~/private
        test ! -e /opt/bay/bin/omp
        test ! -e /run/bay/model.sock
        test ! -w changed
        ! rm changed 2>/dev/null
        ! touch .git/index.lock 2>/dev/null
        touch ~/transient
        git -c core.fsmonitor=false status --porcelain=v2 --branch
    "#
        .into(),
    ];
    let report = success(bay_sandbox::observe(ws.path(), &argv)?)?;
    assert!(report.ends_with(b"? changed\n"));
    assert_eq!(fs::read(ws.path().join("project/changed"))?, b"original");
    assert!(!ws.path().join("project/.git/index.lock").exists());
    assert!(!ws.path().join("home/transient").exists());
    Ok(())
}

#[test]
fn filtered_child_cannot_use_non_ip_families_or_host_loopback() -> Result<()> {
    if !supported()? || !Path::new("/usr/bin/python3").exists() {
        return Ok(());
    }
    let ws = scratch()?;
    let host = std::net::TcpListener::bind("127.0.0.1:0")?;
    let argv = [
        "/bin/sh".into(),
        "-ec".into(),
        "python3 -ISB -c \"$1\" \"$2\"; exit 37".into(),
        "test".into(),
        r#"import errno, socket, sys, threading
for family in [socket.AF_NETLINK, socket.AF_VSOCK]:
    try:
        socket.socket(family, socket.SOCK_STREAM)
    except OSError as e:
        assert e.errno == errno.EPERM, e
    else:
        raise AssertionError('unexpected socket family available')
with socket.socket() as s:
    s.settimeout(1)
    assert s.connect_ex(('127.0.0.1', int(sys.argv[1]))) == errno.ECONNREFUSED
worker = threading.Thread(target=lambda: print('thread'))
worker.start()
worker.join()
"#
        .into(),
        host.local_addr()?.port().to_string(),
    ];
    let result = command(ws.path(), &argv, "/work/repo", None)?.output()?;
    assert_eq!(
        result.status.code(),
        Some(37),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, b"thread\n");
    Ok(())
}

#[test]
fn invalid_mounts_and_cwd_do_not_run_the_payload() -> Result<()> {
    if !supported()? {
        return Ok(());
    }
    let ws = scratch()?;
    let argv = ["touch".into(), "/work/repo/unexpected".into()];
    symlink("/tmp", ws.path().join("project/link"))?;
    for cwd in [
        "/work/repo2",
        "relative",
        "/work/repo/../repo",
        "/work/repo/link",
        "/work/repo/lost",
    ] {
        assert!(matches!(
            command(ws.path(), &argv, cwd, None),
            Err(Error::Cwd)
        ));
    }
    let socket = ws.path().join("not-a-socket");
    fs::write(&socket, "not a socket")?;
    assert!(matches!(
        command(ws.path(), &argv, "/work/repo", Some(&socket)),
        Err(Error::Broker)
    ));
    fs::create_dir(ws.path().join("tools"))?;
    symlink("/usr/bin/true", ws.path().join("tools/omp"))?;
    assert!(command(ws.path(), &argv, "/work/repo", None).is_err());
    fs::remove_file(ws.path().join("tools/omp"))?;
    let mut pending = command(ws.path(), &argv, "/work/repo", None)?;
    fs::remove_dir(ws.path().join("home"))?;
    symlink("/tmp", ws.path().join("home"))?;
    assert!(command(ws.path(), &argv, "/work/repo", None).is_err());
    assert!(!pending.output()?.status.success());
    assert!(!ws.path().join("project/unexpected").exists());
    Ok(())
}

#[test]
fn staged_executable_is_read_only_and_receives_literal_arguments() -> Result<()> {
    if !supported()? {
        return Ok(());
    }
    let ws = scratch()?;
    fs::create_dir(ws.path().join("tools"))?;
    let tool = ws.path().join("tools/omp");
    fs::copy("/usr/bin/printf", &tool)?;
    fs::set_permissions(&tool, Permissions::from_mode(0o500))?;
    let argv = [
        "omp".into(),
        "%s".into(),
        "$(touch injected) --share-net ' ;".into(),
    ];
    assert_eq!(
        success(command(ws.path(), &argv, "/work/repo", None)?)?,
        argv[2].as_bytes()
    );
    let argv = [
        "sh".into(),
        "-ec".into(),
        "! chmod u+w \"$(command -v omp)\" 2>/dev/null; test ! -e injected".into(),
    ];
    success(command(ws.path(), &argv, "/work/repo", None)?)?;
    assert_eq!(fs::metadata(&tool)?.permissions().mode() & 0o777, 0o500);
    Ok(())
}

#[test]
fn broker_is_the_only_host_socket_and_uses_private_loopback() -> Result<()> {
    if !supported()? || !Path::new("/usr/bin/socat").exists() {
        return Ok(());
    }
    let ws = scratch()?;
    let socket = ws.path().join("lease.sock");
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, Permissions::from_mode(0o600))?;
    let _other = UnixListener::bind(ws.path().join("other.sock"))?;
    let argv = [
        "bash".into(),
        "-ec".into(),
        r#"
        test -S /run/bay/model.sock
        test ! -e /run/bay/other.sock
        test "$BAY_BROKER_URL" = http://127.0.0.1:48891
        exec 3<>/dev/tcp/127.0.0.1/48891
        printf 'hello' >&3
        read -t 3 -r reply <&3
        printf '%s' "$reply"
    "#
        .into(),
    ];
    listener.set_nonblocking(true)?;
    let mut child = command(ws.path(), &argv, "/work/repo", Some(&socket))?
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let start = std::time::Instant::now();
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut buf = [0; 5];
                if stream.read(&mut buf[..1])? == 0 {
                    continue;
                }
                stream.read_exact(&mut buf[1..])?;
                assert_eq!(&buf, b"hello");
                stream.write_all(b"reply\n")?;
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if child.try_wait()?.is_some() {
                    break;
                }
                if start.elapsed() > Duration::from_secs(5) {
                    child.kill()?;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error.into()),
        }
    }
    let output = child.wait_with_output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"reply");
    drop(listener);
    let unexpected = ["touch".into(), "unexpected".into()];
    let result = command(ws.path(), &unexpected, "/work/repo", Some(&socket))?.output()?;
    assert!(!result.status.success());
    assert!(!ws.path().join("project/unexpected").exists());
    Ok(())
}

#[test]
fn terminal_handshake_distinguishes_missing_commands_from_entry_on_a_fresh_pty() -> Result<()> {
    use std::fs::File;
    use std::os::fd::FromRawFd;
    use std::os::unix::process::CommandExt;
    use std::ptr::{null, null_mut};

    if !supported()? {
        return Ok(());
    }
    let ws = scratch()?;
    fs::write(ws.path().join("project/plain"), b"not executable")?;
    for (executable, ready) in [
        ("/bin/bash", true),
        ("/missing", false),
        ("/work/repo/plain", false),
        ("/work/repo/nested", false),
    ] {
        let argv = [
            executable.into(),
            "-ic".into(),
            "test -t 0 && printf ok >/dev/tty".into(),
        ];
        let (mut cmd, mut reader) =
            bay_sandbox::terminal_ready(ws.path(), &argv, "/work/repo", None)?;
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: openpty initializes both descriptors on success; each is
        // then owned by a single File. No caller's tty is involved.
        let (_master, slave) = unsafe {
            if libc::openpty(&mut master, &mut slave, null_mut(), null(), null()) != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            (File::from_raw_fd(master), File::from_raw_fd(slave))
        };
        cmd.stdin(slave.try_clone()?)
            .stdout(slave.try_clone()?)
            .stderr(slave);
        // SAFETY: attach only the newly allocated PTY, using syscalls after fork.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        drop(cmd);
        let mut marker = Vec::new();
        reader.read_to_end(&mut marker)?;
        assert_eq!(marker, if ready { b"1" } else { b"0" });
        assert_eq!(child.wait()?.success(), ready);
    }
    Ok(())
}

#[test]
fn normal_exit_and_controller_loss_end_detached_children() -> Result<()> {
    use std::os::unix::process::ExitStatusExt;
    if !supported()? {
        return Ok(());
    }
    let ws = scratch()?;
    let argv = [
        "bash".into(),
        "-ec".into(),
        r#"
        mkfifo /tmp/ready
        setsid sh -c 'echo ready >/tmp/ready; sleep 1; touch survived' &
        read -r line </tmp/ready
    "#
        .into(),
    ];
    success(command(ws.path(), &argv, "/work/repo", None)?)?;
    assert!(!ws.path().join("project/survived").exists());

    // Linux binds PDEATHSIG to the spawning thread, not the process as a
    // whole. End that thread only once a detached child is actually running.
    let child = std::thread::scope(|scope| {
        scope
            .spawn(|| -> Result<std::process::Child> {
                let argv = [
                    "bash".into(),
                    "-ec".into(),
                    "setsid sh -c 'printf R; sleep 1; touch survived' & wait".into(),
                ];
                let mut child = command(ws.path(), &argv, "/work/repo", None)?
                    .stdin(Stdio::null())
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
    let output = child.wait_with_output()?;
    assert_eq!(output.status.signal(), Some(libc::SIGKILL));
    assert!(!ws.path().join("project/survived").exists());
    Ok(())
}
