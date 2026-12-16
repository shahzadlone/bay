# bay-wasm

Optional Linux helper for [bounded tasks](../../docs/design/portable-workspaces.md#bounded-tasks). One process, one pinned core Wasm binary, one explicit UTF-8 input, one data result. This is **not** a workspace provider, a shell or a policy engine. It has a separate Cargo workspace and lockfile; the ordinary Bay build does not need Wasmtime.

## Build and try it

From the checkout root, use Rust 1.97 or later (the example uses the same project-local nightly as the Vera helper). No global install is needed.

```sh
export CARGO_TARGET_DIR="$PWD/.build/bay-wasm/target" CARGO_BUILD_JOBS=1
cargo +nightly-2026-08-20 build --locked --manifest-path tools/bay-wasm/Cargo.toml
cargo +nightly-2026-08-20 test --locked --manifest-path tools/bay-wasm/Cargo.toml --test protocol -- --test-threads=1
```

This synthetic task returns the input byte count. Its reviewed binary and **independent** SHA-256 pin are literals so the example needs no Wasm compiler:

```sh
python3 - "$CARGO_TARGET_DIR/debug/bay-wasm" <<'PY'
import subprocess, sys
module = bytes.fromhex('0061736d0100000001060160017f017e030201000503010001'
                       '071802066d656d6f727902000b6261795f7461736b5f76310000'
                       '0a070105002000ad0b')
pin = bytes.fromhex('f45890493668d6db2322cd5088d3660dbb4b258747599b1bb018bf5184886f43')
request = pin + len(module).to_bytes(4, 'big') + module + b'hello'
result = subprocess.run([sys.argv[1], 'task-v1'], input=request, env={},
                        capture_output=True, timeout=10, check=True)
assert result.stdout == b'5'
print(result.stdout.decode('ascii'))
PY
```

## Protocol v1

Invoke `bay-wasm task-v1` or `bay-wasm transform-v1` with no other arguments. Send on stdin, in order:

1. The expected SHA-256 digest of the module (32 **raw** bytes, not hex).
2. Module length (unsigned 32-bit big-endian, 1 to 1,048,576 bytes).
3. Exactly that many bytes of binary core WebAssembly. No WAT, component, native code or precompiled artifact. The helper hashes and compiles the same buffer.
4. UTF-8 input (0 to 65,536 bytes), then EOF. No trimming, terminator or implicit newline.

The module must have **no imports** and export a wasm32 linear memory named `memory` with at least one 64 KiB page available when instantiation finishes. The helper copies the input to offset 0 after any start function runs, overwriting that prefix. Reserve the first page for the data buffer. The mode selects the exact required export:

| Mode | Core Wasm signature | Success stdout |
| --- | --- | --- |
| `task-v1` | `bay_task_v1(i32 input_bytes) -> i64` | Signed result as canonical decimal ASCII, no newline (at most 20 bytes). |
| `transform-v1` | `bay_transform_v1(i32 input_bytes) -> i32` | Exactly the returned byte count from offset 0, validated as UTF-8. Negative counts or counts over 65,536 fail. |

For example, a transform that copies its input unchanged:

```wat
(module
  (memory (export "memory") 1)
  (func (export "bay_transform_v1") (param i32) (result i32)
    local.get 0))
```

Only exit status zero with a complete, valid stdout is success. Discard **all** bytes on any error, signal, incomplete exchange or timeout. Never treat stderr as a result, retry under a different mode, or fall back to native execution.

## Limits and trust boundary

- Wasmtime 51.0.1, fresh store, one instance, one memory (4 MiB), at most one table (4,096 elements), 256 KiB Wasm stack, 5,000,000 fuel shared by start and entrypoint. Failed growth traps. NaNs are canonicalized; SIMD, memory64, multi-memory and threads are disabled. No cache, WASI, host functions, guest stdio, clocks, random sources, filesystem, network, environment or credentials.
- Five seconds wall time including pipes and compilation, enforced independently of fuel by terminating the one-shot helper. Linux address space capped at 512 MiB including the compiler, core dumps disabled. A stricter inherited limit remains in force. Treat the watchdog as a hard failure, not a deterministic fuel meter.
- The controller must pin the helper and interface, obtain the module digest from operator approval (not from the workload), authorize the exact requester and input, restrict the helper's environment and inherited descriptors, bound concurrency, supervise pipes and enforce an outer deadline. Wasmtime and the OS are trusted; the helper does not provide a separate VM or defend against a compromised native runtime.
- Both result types can encode any data given to the module. Independently validate and authorize destinations and release. Text can contain NULs, terminal controls or paths: never evaluate it, install it as startup code, or interpret a result as a grant. The helper cannot approve sharing, deletion, migration or other workspace actions.
