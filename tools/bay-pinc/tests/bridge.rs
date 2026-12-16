use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::process::{Command, Output, Stdio};

fn run(seal: &[u8], ciphertext: &[u8]) -> Output {
    // Match the controller's fd-pinned invocation, with no inherited config.
    let binary = File::open(env!("CARGO_BIN_EXE_bay-pinc")).unwrap();
    let mut child = Command::new(format!("/proc/self/fd/{}", binary.as_raw_fd()))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .arg("reviewed-note-v1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(seal).unwrap();
    input.write_all(ciphertext).unwrap();
    drop(input);
    child.wait_with_output().unwrap()
}

#[test]
fn exact_binary_delivery_at_both_bounds() {
    for size in [17, 65_536 + 16] {
        let note: Vec<u8> = (0..=255).rev().cycle().take(size).collect();
        let output = run(&Sha256::digest(&note), &note);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, note);
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn refuses_wrong_seal_and_out_of_bounds_without_output() {
    let oversize = vec![0xaa; 65_536 + 17];
    for output in [
        run(&Sha256::digest(&oversize), &oversize),
        run(&Sha256::digest([0; 16]), &[0; 16]),
        run(&Sha256::digest([0; 17]), &[1; 17]),
        run(&[0; 31], &[]),
    ] {
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}
