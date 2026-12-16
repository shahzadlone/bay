use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};

const HELPER: &str = env!("CARGO_BIN_EXE_bay-wasm");
const TASK: &str = "task-v1";
const TRANSFORM: &str = "transform-v1";
const DUAL: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "bay_task_v1") (param i32) (result i64)
        i64.const -1 local.get 0 i64.extend_i32_u i64.mul)
    (func (export "bay_transform_v1") (param i32) (result i32)
        i32.const 0 i32.const 88 i32.store8 local.get 0))"#;

fn invoke(mode: &str, header: &[u8], module: &[u8], input: &[u8]) -> Output {
    let mut child = Command::new(HELPER)
        .arg(mode)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut source = child.stdin.take().unwrap();
    source.write_all(header).unwrap();
    source.write_all(module).unwrap();
    source.write_all(input).unwrap();
    drop(source);
    child.wait_with_output().unwrap()
}

fn run(mode: &str, module: &[u8], input: &[u8]) -> Output {
    let mut header = [0; 36];
    header[..32].copy_from_slice(&Sha256::digest(module));
    header[32..].copy_from_slice(&(module.len() as u32).to_be_bytes());
    invoke(mode, &header, module, input)
}

fn success(result: Output, expected: &[u8]) {
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
    assert_eq!(result.stdout, expected);
}

fn denied(result: Output, why: &str) {
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty());
    assert_eq!(result.stderr, format!("bay-wasm: {why}\n").as_bytes());
}

#[test]
fn signed_task_and_in_place_text_preserve_byte_semantics() {
    let module = wat::parse_str(DUAL).unwrap();
    let input = "aé\0\n".as_bytes();
    success(run(TASK, &module, input), b"-5");
    success(run(TRANSFORM, &module, input), "Xé\0\n".as_bytes());
    success(run(TRANSFORM, &module, b""), b"");
    let mut page = vec![b'a'; 65_536];
    let result = run(TRANSFORM, &module, &page);
    page[0] = b'X';
    success(result, &page);
}

#[test]
fn rejects_bad_pins_framing_text_and_non_binary_modules() {
    let module = wat::parse_str(DUAL).unwrap();
    let mut header = [0; 36];
    header[32..].copy_from_slice(&(module.len() as u32).to_be_bytes());
    denied(invoke(TASK, &header, &module, &[]), "module pin mismatch");
    for length in [0u32, (1 << 20) + 1] {
        header[32..].copy_from_slice(&length.to_be_bytes());
        denied(invoke(TASK, &header, &[], &[]), "invalid module size");
    }
    denied(run(TASK, DUAL.as_bytes(), b""), "invalid core module");
    for input in [&[0xff][..], &[b'a'; 65_537][..]] {
        denied(run(TASK, &module, input), "invalid input text or size");
    }
    denied(
        invoke("task-v2", &[], &[], &[]),
        "usage: bay-wasm task-v1 | transform-v1",
    );
}

#[test]
fn denies_wasi_and_arbitrary_imports_even_when_unused() {
    for import in [
        r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#,
        r#"(import "bay" "authorize" (func (result i32)))"#,
        r#"(import "host" "data" (global i32))"#,
    ] {
        let source = DUAL.replacen("(module", &format!("(module {import}"), 1);
        let module = wat::parse_str(source).unwrap();
        denied(run(TASK, &module, b""), "imports forbidden");
    }
}

#[test]
fn rejects_missing_memory_incorrect_types_and_missing_exports() {
    for source in [
        DUAL.replace("(export \"memory\")", ""),
        DUAL.replace("bay_task_v1", "bay_task_v2"),
        DUAL.replace("bay_task_v1", "other")
            .replace("bay_transform_v1", "bay_task_v1"),
        DUAL.replace(") 1)", ") 0)"),
    ] {
        let module = wat::parse_str(source).unwrap();
        denied(run(TASK, &module, b""), "incompatible guest ABI");
    }
}

#[test]
fn invalid_results_never_publish_a_prefix() {
    for body in [
        "i32.const -1",
        "i32.const 65537",
        "i32.const 1 i32.const 255 i32.store8 i32.const 2",
    ] {
        let source = format!(
            r#"(module (memory (export "memory") 2)
            (func (export "bay_transform_v1") (param i32) (result i32) {body}))"#
        );
        let module = wat::parse_str(source).unwrap();
        denied(
            run(TRANSFORM, &module, b"permitted"),
            "invalid result text or size",
        );
    }
}

#[test]
fn enforces_initial_allocation_and_traps_growth_before_result() {
    for declaration in [
        r#"(memory (export "memory") 65)"#,
        r#"(memory (export "memory") 1) (table 4097 funcref)"#,
        r#"(memory (export "memory") 1)
            (func $init i32.const 64 memory.grow drop) (start $init)"#,
    ] {
        let source = format!(
            r#"(module {declaration}
            (func (export "bay_task_v1") (param i32) (result i64) i64.const 42))"#
        );
        let module = wat::parse_str(source).unwrap();
        denied(run(TASK, &module, b""), "guest trapped or exceeded limits");
    }
}

#[test]
fn fuel_stops_runaway_start_and_entrypoint() {
    for start in ["", "(start $spin)"] {
        let source = format!(
            r#"(module (memory (export "memory") 1)
            (func $spin (loop br 0)) {start}
            (func (export "bay_task_v1") (param i32) (result i64) call $spin i64.const 42))"#
        );
        let module = wat::parse_str(source).unwrap();
        denied(run(TASK, &module, b""), "guest exhausted fuel");
    }
}

#[test]
fn hard_timeout_also_bounds_waiting_for_input() {
    let mut child = Command::new(HELPER)
        .arg(TASK)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Release stdin on test timeout so a missing watchdog fails instead of hanging.
    let held_open = child.stdin.take().unwrap();
    let (sender, receiver) = mpsc::channel::<()>();
    let guard = thread::spawn(move || {
        let _ = receiver.recv_timeout(Duration::from_secs(12));
        drop(held_open);
    });
    let result = child.wait_with_output().unwrap();
    drop(sender);
    guard.join().unwrap();
    assert_eq!(result.status.signal(), Some(6), "{result:?}");
    assert!(!result.status.core_dumped());
    assert!(result.stdout.is_empty());
}
