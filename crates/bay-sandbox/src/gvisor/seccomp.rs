use serde_json::{Value, json};

use crate::filter::{DENY, NAMESPACES, TTY_OPS, UNSUPPORTED};

// Apply the payload policy inside the Sentry, not to the trusted OCI runtime
// which needs to create its own namespaces. runsc also filters its host calls.
pub(super) fn profile() -> Value {
    let mut rules = vec![
        json!({"names": DENY, "action":"SCMP_ACT_ERRNO", "errnoRet":libc::EPERM}),
        json!({"names": UNSUPPORTED, "action":"SCMP_ACT_ERRNO", "errnoRet":libc::ENOSYS}),
    ];
    for &flag in NAMESPACES {
        rules.push(masked("clone", 0, flag as u64, flag as u64));
    }
    for &op in TTY_OPS {
        rules.push(masked("ioctl", 1, u32::MAX.into(), op));
    }
    for family in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6] {
        rules.push(json!({
            "names":["socket", "socketpair"], "action":"SCMP_ACT_ALLOW",
            "args":[{"index":0, "op":"SCMP_CMP_EQ", "value":family}]
        }));
    }
    rules.push(json!({"names":["socket", "socketpair"], "action":"SCMP_ACT_ERRNO", "errnoRet":libc::EPERM}));
    json!({"defaultAction":"SCMP_ACT_ALLOW", "architectures":["SCMP_ARCH_X86_64"], "syscalls":rules})
}

fn masked(name: &str, index: usize, mask: u64, value: u64) -> Value {
    json!({
        "names":[name], "action":"SCMP_ACT_ERRNO", "errnoRet":libc::EPERM,
        "args":[{"index":index, "op":"SCMP_CMP_MASKED_EQ", "value":mask, "valueTwo":value}]
    })
}
