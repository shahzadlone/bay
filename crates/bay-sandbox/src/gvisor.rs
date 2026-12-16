//! Offline gVisor Drafts. The caller verifies the OCI /usr tree and supervises
//! the entire process tree in Bay's cgroup, just as for [`crate::container`].
//! Bubblewrap pins the mount sources and owns the outer PID namespace; no
//! project, image or home code runs there. Only the Sentry executes the payload.

mod release;
mod seccomp;

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use serde_json::json;

use crate::{Descriptors, ENV, Error, Result, accounts, data_file, launcher, sources};

/// Start the pinned runtime with empty, ephemeral mounts in this caller's
/// actual launch context. Never substitute a different platform or provider.
pub fn preflight(usr: &Path) -> Result<()> {
    let output = build(None, &["/usr/bin/true".into()], "/work/repo", usr, None)?.output()?;
    if !output.status.success() {
        return Err(Error::Preflight {
            status: output.status,
            message: format!(
                "gVisor runsc: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    Ok(())
}

/// As [`crate::container`], with an additional userspace kernel. No broker.
pub fn command(ws: &Path, argv: &[String], cwd: &str, usr: &Path) -> Result<Command> {
    build(Some(ws), argv, cwd, usr, None)
}

/// As [`crate::terminal_ready`]. The caller supplies a fresh controlling PTY.
pub fn terminal(ws: &Path, argv: &[String], cwd: &str, usr: &Path) -> Result<(Command, File)> {
    let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    let command = build(Some(ws), argv, cwd, usr, Some(write.into()))?;
    Ok((command, read.into()))
}

fn build(
    ws: Option<&Path>,
    argv: &[String],
    cwd: &str,
    usr: &Path,
    ready: Option<File>,
) -> Result<Command> {
    let (mut cmd, launcher) = launcher(argv)?;
    let mut fds = Descriptors::default();
    if ready.is_none() {
        cmd.arg("--new-session");
    }
    // Only the trusted launcher needs nested user namespaces. Its Bash guard
    // must use the host loader and libraries, never the image's interpreter.
    cmd.args([
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--ro-bind",
        "/usr/lib",
        "/usr/lib",
        "--ro-bind",
        "/usr/lib64",
        "/usr/lib64",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/lib64",
        "/lib64",
        "--dir",
        "/opt/bay/bin",
    ]);
    fds.bind(
        &mut cmd,
        "--ro-bind-fd",
        sources::system_tool("/usr/bin/bash")?,
        "/bay/init",
    );
    fds.bind(
        &mut cmd,
        "--ro-bind-fd",
        sources::directory(usr)?,
        "/image/usr",
    );
    if let Some(ws) = ws {
        sources::workspace(&mut cmd, &mut fds, ws, None, cwd, false)?;
    } else {
        cmd.args(["--tmpfs", "/work/repo", "--tmpfs", "/home/dev"]);
    }
    release::mount(&mut cmd, &mut fds)?;
    bundle(&mut cmd, &mut fds, argv, cwd, ready.is_some())?;
    let (guard, handshake) = fds.monitor(&mut cmd, launcher, ready)?;
    cmd.args([
        "--remount-ro",
        "/",
        "--chdir",
        "/",
        "--",
        "/bay/init",
        "--noprofile",
        "--norc",
        "-euc",
        concat!(include_str!("guard.sh"), "\nexec -- \"$@\""),
        "bay-runsc",
    ])
    .arg(guard.to_string())
    .args([
        "/bay/runsc",
        "--root=/tmp/state",
        "--platform=ptrace",
        "--directfs=false",
        "--network=none",
        "--gofer-network-namespace=new",
        "--host-uds=none",
        "--host-fifo=none",
        "--overlay2=none",
        "--gvisor-marker-file",
        "--oci-seccomp",
        // The host joins Bay's scope before exec; no cgroupfs is delegated to runsc.
        "--ignore-cgroups",
        "run",
        "--bundle=/bundle",
    ]);
    if handshake != -1 {
        cmd.arg(format!("--pass-fd={handshake}:3"));
    }
    cmd.arg("bay");
    Ok(cmd)
}

fn bundle(
    cmd: &mut Command,
    fds: &mut Descriptors,
    argv: &[String],
    cwd: &str,
    terminal: bool,
) -> Result<()> {
    // Pre-create Gofer mount points on the empty root before sealing it. The
    // OCI document has no operator paths, image hooks or project-supplied flags.
    cmd.args([
        "--dir",
        "/rootfs/usr",
        "--dir",
        "/rootfs/work/repo",
        "--dir",
        "/rootfs/home/dev",
        "--dir",
        "/rootfs/opt/bay/bin",
        "--symlink",
        "usr/bin",
        "/rootfs/bin",
        "--symlink",
        "usr/lib",
        "/rootfs/lib",
        "--symlink",
        "usr/lib64",
        "/rootfs/lib64",
        "--symlink",
        "/tmp",
        "/rootfs/var/tmp",
    ]);
    accounts(cmd, fds, "/rootfs")?;
    let args = [
        "/usr/bin/bash",
        "--noprofile",
        "--norc",
        "-euc",
        concat!(
            include_str!("gvisor/admit.sh"),
            "\n",
            include_str!("init.sh")
        ),
        "bay-init",
        if terminal { "3" } else { "-1" },
    ]
    .into_iter()
    .chain(argv.iter().map(String::as_str))
    .collect::<Vec<_>>();
    let env = ENV
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>();
    let spec = json!({
        "ociVersion":"1.2.1", "hostname":"bay", "root":{"path":"/rootfs", "readonly":true},
        "process": {"terminal":terminal, "args":args, "cwd":cwd, "env":env,
                    "user":{"uid":1000, "gid":1000}, "capabilities":{}, "noNewPrivileges":true},
        "mounts":[
            {"destination":"/usr", "source":"/image/usr", "type":"bind", "options":["bind","ro","nosuid"]},
            {"destination":"/opt/bay/bin", "source":"/opt/bay/bin", "type":"bind", "options":["rbind","ro","nosuid"]},
            {"destination":"/work/repo", "source":"/work/repo", "type":"bind", "options":["bind","rw","nosuid"]},
            {"destination":"/home/dev", "source":"/home/dev", "type":"bind", "options":["bind","rw","nosuid"]},
            {"destination":"/tmp", "type":"tmpfs", "source":"tmpfs", "options":["mode=1777"]},
            {"destination":"/run/user/1000", "type":"tmpfs", "source":"tmpfs", "options":["mode=0700","uid=1000","gid=1000"]}
        ],
        "linux":{
            "namespaces":[{"type":"user"},{"type":"mount"},{"type":"pid"},{"type":"network"},{"type":"ipc"},{"type":"uts"}],
            "uidMappings":[{"containerID":1000,"hostID":1000,"size":1}],
            "gidMappings":[{"containerID":1000,"hostID":1000,"size":1}],
            "seccomp":seccomp::profile()
        }
    });
    let mut file = data_file()?;
    let mut buf = io::BufWriter::new(&mut file);
    serde_json::to_writer(&mut buf, &spec).map_err(io::Error::other)?;
    buf.flush()?;
    drop(buf);
    fds.data(cmd, file, "/bundle/config.json")
}
