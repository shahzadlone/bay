use std::fs::File;

use libseccomp::{ScmpAction, ScmpArgCompare, ScmpCompareOp, ScmpFilterContext, ScmpSyscall};

use crate::{Result, data_file};

/// Supplement namespace and mount isolation. Only the native ABI is admitted;
/// libseccomp also emits the x32 ABI check on x86-64.
pub(super) fn program() -> Result<File> {
    let mut filter = ScmpFilterContext::new(ScmpAction::Allow)?;
    filter.set_act_badarch(ScmpAction::KillProcess)?;
    let deny = ScmpAction::Errno(libc::EPERM);
    for name in [
        "add_key",
        "request_key",
        "keyctl",
        "bpf",
        "perf_event_open",
        "userfaultfd",
        "ptrace",
        "process_vm_readv",
        "process_vm_writev",
        "pidfd_getfd",
        "kcmp",
        "unshare",
        "setns",
        "mount",
        "umount2",
        "pivot_root",
        "chroot",
        "open_tree",
        "move_mount",
        "fsopen",
        "fsconfig",
        "fsmount",
        "fspick",
        "mount_setattr",
        "open_by_handle_at",
        "name_to_handle_at",
        "init_module",
        "finit_module",
        "delete_module",
        "kexec_load",
        "kexec_file_load",
        "reboot",
        "swapon",
        "swapoff",
        "iopl",
        "ioperm",
        "syslog",
        "fanotify_init",
        "quotactl",
    ] {
        filter.add_rule(deny, ScmpSyscall::from_name(name)?)?;
    }
    // clone3 hides its flags behind a pointer. ENOSYS preserves libc's normal
    // fork/thread fallback. io_uring can perform operations outside this filter.
    for name in [
        "clone3",
        "io_uring_setup",
        "io_uring_enter",
        "io_uring_register",
    ] {
        filter.add_rule(
            ScmpAction::Errno(libc::ENOSYS),
            ScmpSyscall::from_name(name)?,
        )?;
    }
    let clone = ScmpSyscall::from_name("clone")?;
    for flag in [
        libc::CLONE_NEWUSER,
        libc::CLONE_NEWNET,
        libc::CLONE_NEWNS,
        libc::CLONE_NEWPID,
        libc::CLONE_NEWIPC,
        libc::CLONE_NEWUTS,
        libc::CLONE_NEWCGROUP,
    ] {
        let mask = flag as u64;
        filter.add_rule_conditional(
            deny,
            clone,
            &[ScmpArgCompare::new(
                0,
                ScmpCompareOp::MaskedEqual(mask),
                mask,
            )],
        )?;
    }
    // Only AF_UNIX, AF_INET and AF_INET6 can create sockets; in particular,
    // never bridge a private network namespace via host VSOCK or other families.
    for name in ["socket", "socketpair"] {
        let syscall = ScmpSyscall::from_name(name)?;
        filter.add_rule_conditional(
            deny,
            syscall,
            &[ScmpArgCompare::new(
                0,
                ScmpCompareOp::Greater,
                libc::AF_INET6 as u64,
            )],
        )?;
        for family in 0..libc::AF_INET6 {
            if family != libc::AF_UNIX && family != libc::AF_INET {
                filter.add_rule_conditional(
                    deny,
                    syscall,
                    &[ScmpArgCompare::new(0, ScmpCompareOp::Equal, family as u64)],
                )?;
            }
        }
    }
    // ioctl commands are unsigned int even on a 64-bit ABI. Do not let
    // terminal input injection or console operations cross the tty boundary.
    for op in [libc::TIOCSTI, libc::TIOCLINUX, libc::TIOCVHANGUP] {
        filter.add_rule_conditional(
            deny,
            ScmpSyscall::from_name("ioctl")?,
            &[ScmpArgCompare::new(
                1,
                ScmpCompareOp::MaskedEqual(u32::MAX.into()),
                op,
            )],
        )?;
    }
    let file = data_file()?;
    filter.export_bpf(&file)?;
    Ok(file)
}
