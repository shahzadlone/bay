# Gents rc8 · private Bay executor

This is a Linux x86-64, local-only patch for [Gents v1.0.0-rc8](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8). It adds `--executor bay --scope dedicated` to the native host-driven runner. Gents still creates the trial identity and store, installs the subject, signs requests, runs stages, records evidence, grades and optimizes. Bay supplies one isolated Process Trial per dedicated node. The ordinary child, embedded and Docker modes remain separate. The stock executable can **serve** the node but does not contain the new executor switch.

Use only reviewed, disposable synthetic data on a private workstation. No personal Gents home, accounts, untrusted packs, public services or production deployments. The evaluator, the Bay registry and the operator are trusted. A digest pins bytes; it is not a signature. Review dependency licenses separately before any redistribution.

## Reproduce the provider test

From the Bay checkout, use the [Rust preview prerequisites](../../docs/reference/rust.md) and Python 3.12+, `patch`, a private Cargo cache and a local release build of Bay. Supply the pinned [source archive](https://codeload.github.com/gents-ai/gents/tar.gz/refs/tags/v1.0.0-rc8) as `node.tgz` and the approved unpacked `gents` release executable. Both inputs are checked by SHA-256. Do not run as root.

```sh
umask 077
lab=$PWD/.build/gents-lab
mkdir -p "$lab/home"
rc8=$PWD/.build/gents-rc8
checkout=$lab/pinned/gents-1.0.0-rc8
bounded() {
  systemd-run --user --quiet --scope -p MemoryMax=5G -p MemorySwapMax=0 \
    -p CPUQuota=300% -p TasksMax=512 env -i HOME="$lab/home" \
    PATH="$PWD/.build/rust/cargo/bin:/usr/bin:/bin" CARGO_HOME="$PWD/.build/rust/cargo" \
    RUSTUP_HOME="$PWD/.build/rust/rustup" RUSTUP_TOOLCHAIN=1.85.1 CARGO_BUILD_JOBS=3 "$@"
}
# Once, into a new directory. Does not change the original archive or installed CLI.
bounded python3 -I tools/gents/prepare.py "$rc8/node.tgz" "$lab/pinned"
qualify() {
  bounded python3 -I tools/gents/qualify.py --checkout "$checkout" \
    --bay "$PWD/target/release/bay" --gents "$rc8/gents" "$@"
}
qualify
qualify --model
```

`qualify` builds an offline, narrow Rust executable using the exact `NodeControl` trait and `ClusterError` enum from that checkout and the installed provider. It needs cached `async-trait`, `futures`, `serde`, `serde_json`, `thiserror` and `tokio` crates. It initializes a synthetic workspace with the public CLI, checks signed Agent queries across a forced crash and a graceful restart, drops a live controller, checks the cancellation receipt and disposal, then forces unsafe stage-out and verifies the stopped Trial survives for explicit discard. It is not a build of the full Gents binary or a full suite run.

`--model` uses Bay's guarded [local Qwen fixture](../../tests/e2e/lab.py), the same arithmetic prompt as [the CLI comparison](../../scripts/rust-inference.py), `utils debug request submit` and `response wait`. It requires terminal output and llama.cpp token-generation evidence. Correctness is reported separately. Alternatively pass `--model-port PORT --model-log ABS_PATH` for an **exclusive**, already guarded local llama.cpp fixture with alias `qwen`. The caller owns that server. Do not run hardware experiments concurrently.

To type-check the full native CLI, use the pinned Gents Rust 1.100.0 toolchain, its build prerequisites (including CMake and Protobuf) and the locked public dependencies. Do not give Git credentials to the build. This is separate from the bounded provider test. If CMake isn't installed, the [CMake 3.31.6 manylinux2014 x86-64 wheel](https://pypi.org/project/cmake/3.31.6/#files) can be extracted privately as below; omit those three commands if using a system CMake.

```sh
printf '%s  %s\n' 1c8b05df0602365da91ee6a3336fe57525b137706c4ab5675498f662ae1dbcec "$lab/cmake.whl" | sha256sum -c - || exit 1
bounded python3 -I -m zipfile -e "$lab/cmake.whl" "$lab/cmake-local"
chmod u+x "$lab/cmake-local/cmake/data/bin/"*
bounded env PATH="$lab/cmake-local/cmake/data/bin:$PWD/.build/rust/cargo/bin:/usr/bin:/bin" \
  RUSTUP_TOOLCHAIN=1.100.0 RUSTUP_AUTO_INSTALL=0 GIT_CONFIG_NOSYSTEM=1 \
  GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 CARGO_NET_RETRY=1 \
  CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$lab/full-check" \
  cargo check -j1 --locked --manifest-path "$checkout/Cargo.toml" -p gents-cli
```

## Exercise Gents' own grader

After the dependency check above, link the patched host runner. Leave `--gents` pointing to the stock approved binary that runs **inside** the Trial. The following command uses a new evaluator home and the checked-out rc8 read-only canary subject, not a personal account.

```sh
bounded env PATH="$lab/cmake-local/cmake/data/bin:$PWD/.build/rust/cargo/bin:/usr/bin:/bin" \
  RUSTUP_TOOLCHAIN=1.100.0 RUSTUP_AUTO_INSTALL=0 GIT_CONFIG_NOSYSTEM=1 \
  GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 CARGO_PROFILE_DEV_DEBUG=0 \
  CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$lab/full-check" \
  cargo build --offline -j1 --locked --manifest-path "$checkout/Cargo.toml" -p gents-cli --bin gents
qualify --model --runner "$lab/full-check/debug/gents"
```

The [single-case driver](evaluate.py) installs a synthetic definition on the evaluator, requires pooled execution to be refused, and calls `utils eval run --executor bay --scope dedicated` with one trial and no infrastructure retries. It reads the native `final_message_matches` verdict, checks actual token generation, and verifies a matching retired Bay Trial and no live attempt. A missing grade is not a model failure. The local run scored **10,000 basis points** for one correct answer, with zero unknown or non-evidence slots. This is a native evaluator integration check, not a benchmark of coding quality.

## Use the patched runner

Build the patched `gents-cli` in that private checkout following Gents' own build prerequisites. Keep the operator's synthetic Gents evaluation home and a short private `BAY_HOME` on the same filesystem. Initialize a Process Draft containing only an empty directory named `empty`, with `--gents-binary /absolute/path/to/gents`. For no inference, enroll offline and omit the model flags. For local inference enroll with `--network balanced`, then:

```sh
bay policy grant-model local --id "$parent" --model qwen --ttl 15m \
  --url "http://127.0.0.1:$port/v1/chat/completions"
bay trial create --id "$parent" --from latest --path empty --tool gents --ttl 600 --model local -n
```

Review the parent, point, empty input, executable digest and exact model route. In a private **host-only** JSON file, set `bay`, `registry` and `adapter` to absolute paths to Bay, `BAY_HOME` and this checkout's `scripts/rust-adapter.py`. Set `parent` to the parent UUID, `point` to `latest`, `ttl` to `600`, `approval` to the preview `plan_id`, `model` to `local` (omit offline) and `synthetic_pack` to the reviewed subject's full `sha256:…` Gents pack digest. The adapter file is executable host code. Never accept these settings from a case or place them beneath either guest root.

Set `GENTS_BAY_SPEC` to the absolute path of that file. Use the patched CLI's ordinary `utils eval run`, `batch` or `resume` syntax with `--executor bay --scope dedicated`, a trusted synthetic definition, local subject pack and a credential-free `llama-cpp` profile using `chat-completions` at `http://127.0.0.1:48891/local/v1`. The host must already have the reviewed material. Host bash, workspace overrides, host-loopback fixture servers, pooled and multi-node runs are not supported. The model name must match the grant; each server invocation is bounded to five minutes or the remaining lease, whichever is shorter.

Only the newly prepared, stopped node home and fixture workspace move into the Trial; the grader, suite, signing client and Bay pipes stay on the host. Private loopback GraphQL is relayed without rewriting signed HTTP traffic. No host-selected address is accepted from the guest. The runtime's own disposable node and store keys are not operator keys. Trial operation receipts are saved outside the guest as `bay-UUID.jsonl`. Normal closure returns the stopped roots, then disposes the Trial. On interrupted transfer or uncertain cleanup, keep both locations private. Use `bay trial list` and `bay trial inspect UUID`; confirm the node is stopped before recovering either tree, never follow guest links, and explicitly review `bay trial discard UUID -n` only when no needed data remains. No automated fallback runs a subject on the host.
