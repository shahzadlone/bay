# Can a workspace move from Git to Gents and back?

[Design](programmable-workspaces.md) · [Earlier ten pilots](programmable-workspace-lab.md) · [Resident JS prototype](../../tools/programmable/README.md) · [Rust support](../reference/rust.md)

**Yes for the tested application. Not as a generic conversion of arbitrary repositories.** Two Gents identities built and ran the same JavaScript source without an application checkout in either node. A separate DefraDB.rs instance carried the real source envelope. The recipient produced the same Git tree. Reconstructing a dirty repository required much more than that envelope. [Jump to the continuous demonstration](#12-one-end-to-end-source-network-demonstration).

These are **twelve research experiments**, not new product commands. The [eight resulting decisions and implementation gates](workspace-interoperability.md) are approved. Each study names what ran, where a disposable controller supplied missing behavior and what the experiment cannot establish.

| # | Question | What changed our recommendation |
|---|---|---|
| [1](#1-which-bay-projects-can-become-afterburner-packages) | Can Burn compile the project? | Qualify an exact compiler, target, runtime and dependencies, not a file extension. |
| [2](#2-what-gents-can-install-and-actually-execute) | Will Gents run an external artifact? | Compiled Burn JS ran in Gents; a source-only pack installed but failed to run. |
| [3](#3-git--bwf--git) | Does the experimental BWF preserve Git? | Source content round-tripped. History, index and executable mode did not travel. |
| [4](#4-git--defradb--git) | Can DefraDB carry a dirty repository? | Yes with explicit Git object, index and working-tree records. |
| [5](#5-database-native-development-without-a-checkout) | Is an application checkout required? | No for document-based JS authoring, testing and deployment. |
| [6](#6-acp-delegation) | Can a developer delegate and revoke rights? | Yes, but downstream grants had independent lifetimes. |
| [7](#7-authorized-code-search-versus-traditional-search) | Does database search improve code discovery? | Scoped search worked. Token-aware local search matched vector Hit@3 on this corpus. |
| [8](#8-cross-store-snapshot-consistency) | Does a valid checkpoint capture every store together? | Four points verified; only one met the requested combined consistency condition. |
| [9](#9-concurrent-agents-editing-the-same-document) | Can simultaneous writers edit safely? | Both valid proposals survived, but the merged row failed the test. |
| [10](#10-deployment-and-rollback) | Does restoring source roll back deployment? | No. A new local build and approved installation restored the old behavior. |
| [11](#11-offline-development-reconnect-and-reconciliation) | Do disconnected peers recover? | Explicit replay converged. Review was still necessary. |
| [12](#12-one-end-to-end-source-network-demonstration) | Do the parts work together? | A real, supervised handoff produced the right installed result and Git tree. |

## Setup and scope

Linux x86-64, Python 3.14.10, Bubblewrap 0.13.1 and Git 2.56.1. Only synthetic identities, projects and data. Workload execution used disposable homes, isolated processes and local fixtures; no existing account, user repository, running VM, Herdr session or paid inference. Separate scratch directories for Git and BWF plumbing. Setup tools and public releases are distinct from workload network access. All measurements are local observations; independent tests do not share clocks, identities or a transaction.

- For experiments 2, 5, 8, 10 and 12 use [Gents 1.0.0-rc8](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8), build `56699e38c91eed831fa471f03804641462c07bdf`, executable SHA-256 `edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72`. Use `gents init --node-name lab --model-name fixture --inference-url http://127.0.0.1:18333/v1 --openai-wire-api chat-completions --no-default-packs` **only in a private namespace**. For source calls use the [resident driver protocol](../../tools/programmable/README.md#what-runs-where) with P2P disabled, bash off, loopback only and deterministic chat-completions requests. No autonomous reasoning is measured.
- Bay Process Draft experiments used the local release host SHA-256 `0f4b28b123156ada81e067b3a6c50759789a9ee81af70b51af02450e2bf46d75`, independent temporary `BAY_HOME`, `--network off` and the [scoped host adapter](../../tools/programmable/host.py). Rust `bay-bwf` executable SHA-256 `c2c821611a42b7d912050b15c976333068c5c869de24ede4852972d4c7940891`, [closed plugin profile](../../tools/programmable/bwf/PROFILE.md). This is not BWF v1, a backup, or a Gents pack. Distinguish a Gents source digest, compiled artifact, enclosing archive, install approval, receipt and BWF envelope hash.
- Use the pinned DefraDB.rs libraries named in each study. The native driver, HTTP catalog fixture and PINC-enabled build are **not interchangeable**. Unless stated, replication, remote authorization and shared identity were not enabled. GraphQL failure can be an error in a successful HTTP response, or a mutation that affected no documents. Confirm the intended effect independently.
- This is a repeat protocol. The temporary harnesses, node homes, synthetic keys and raw transcripts are not repository assets. References to `config` tool requests are not standalone CLI commands; references to a controller mean experiment-specific host logic. All credential-like examples below are role names or synthetic data.

## How the results affect the design

```mermaid
flowchart TD
    Git[Git history, index and working tree] --> Source[Reviewed source revision]
    Docs[Gents source documents] --> Source
    Source --> Snapshot[Checkpoint with explicit coverage]
    Source --> Build[Target-specific build]
    Build --> Test[Check candidate behavior]
    Test --> Approval[Destination review]
    Approval --> Install[Install and verify invocation]
    Snapshot --> Replica[Peer proposals]
    Replica --> Review[Compare base, resolve and retest]
    Review --> Source
```

1. **Two authoring paths, one revision contract.** Keep normal Git/native development independent. Give managed documents their own checkout-free path. Support an explicit one-way export before promising automatic synchronization. A Git commit, a working change and an agent proposal are different objects.
2. **Treat a release as a choice, not a merged row.** Preserve independently addressed candidates with their base and complete test inputs. Review the exact combined tree, then publish against an expected previous revision. Don't install a converged projection by default.
3. **Keep grants local to the destination.** Ask Gents to own its application lifecycle, let DefraDB enforce native policy and use Bay for additional workspace scope and recovery. Never bundle the author's active permissions into BWF. Test revocation on the route the application actually uses.
4. **Require independent evidence for each stage.** Validate content, reproduce a build where necessary, check runtime behavior, record a local install receipt, and test rollback. No success at one layer implies success at another.

Still open: large real repositories and dependencies; independently authenticated agent calls and external Vera; an atomic multi-writer publication primitive; cross-device custody and interrupted durable replication; retrieval quality on a representative corpus; production data migrations and rollback. None of the research requires making a database, agent or managed runtime mandatory for the standalone CLI.

## 1. Which Bay projects can become Afterburner packages?

**A selected project can produce a real `.afb`. A workspace is not itself an executable target.** All eight accepted language families produced artifacts offline once their toolchains were available. They did **not** produce one interchangeable ABI. The same command can ship source, a command module, a linked UDF, or an interpreter bundle. Some successful builds did not run in the intended consumer. This study used the [Burn 0.3.4 CLI](https://github.com/afterburner-sh/afterburner/releases/tag/v0.3.4) and a separate WASI consumer, not a Gents installer.

### Inputs and controls

- Linux x86-64, Python 3.14.10, Bubblewrap 0.13.1. Verified the [GNU/Linux release archive](https://api.github.com/repos/afterburner-sh/afterburner/releases/tags/v0.3.4) SHA-256 `9b126fdb985fc0dcbde203878fde19174d11e28bd5bec6e5c4840e8ed7992b1b` and `burn` `83f55281a7dba585916a064fc01d20b3b5c195d4814e0bbc4d9c6836f4c79422`; `burn version` reported 0.3.4. Public downloads were preparation only. Builds and executions used `env -i`, private homes, disposable tmpfs, `bwrap --unshare-all`, read-only system tools and no registry, user accounts or network. The receiver had a new home, read-only artifacts, Burn and verifier, **no project directory, dependency tree, Javy or staged SDKs**. This checks same-host relocation, not another CPU/OS.
- Use `burn init DIR --namespace lab --name NAME --lang LANG`. For `ts`, `python`, `ruby`, `rust`, `go`, `c`, `cpp`, use `NAME=xLANG` (e.g. `xts`) and the generated entries unchanged. TS greets by name; the six other scaffolds compute 1 through 100 inclusive. For `js`, use `lab/double` and replace `source/main.js` with `module.exports = (input) => ({ n: input.n * 2 });` plus one LF (50 bytes, SHA-256 `6a0135e2f795b4a61d7bc2afb02f8651e6650c848d4bf6e5cbf81ae88cd83771`). The source-only JS `.afb` was **349 bytes**, SHA-256 `f6bfbb9e2bfc1b06c2c7c9b621acd7eed8d8906fcc51e039941c525fbf6c8e5e`. It contained normalized `afb.toml`, `manifold.json` and `source/main.js`, not the test, README or parent workspace. A plain directory with just `main.js` failed for missing `afb.toml`.
- Real Bay path: private `BAY_HOME`, Bay 0.1.0 Rust preview SHA-256 `0f4b28b123156ada81e067b3a6c50759789a9ee81af70b51af02450e2bf46d75`. `bay init`, `bay enroll matrix --from DIR --quiesced --network off --yes` on a 17-file, 2,471-byte synthetic tree. Use `bay exec matrix -- tar -cf - PATH...` to stream **15 explicitly named regular files**: manifest, manifold and entry for each of `double`, `ts`, `python`, `root`, `leaf` (below). Compare to the known inputs before building separately; only the test and an unrelated marker were absent. Both read sessions made normal stop points; beginning and both stops had the same `tree_sha256`; the last passed `bay checkpoint verify ID --id matrix`. The Process Draft was stopped, network off. This trusted fixture transfer is not a general archive importer or an atomic build from a pinned checkpoint.
- From the selected copy, all four source packages (`double`, `ts`, `python`, `root`) compared byte-for-byte equal to their direct controls. In the clean receiver the selected JS `compile`, TS `--wasm-only` and linked root `compile` returned both expected answers under WASI; compiled Python printed `5050` under Burn. SHA-256 prefixes respectively `2c2e5aea8170`, `891c70c4f98e`, `3194bd0cf5b8`, `7c37e0d66b25`. Other language rows below are independent direct build controls, not extra Bay exports.

### Packaging versus running

Run each command from the parent with a separate output and noninteractive stdin. Inspect the actual members, not just the exit status or file extension:

```sh
burn --sandbox package "$dir" -o source-or-default.afb </dev/null
burn --sandbox compile "$dir" -o compiled.afb </dev/null
burn --sandbox package --wasm-only "$dir" -o strict.afb </dev/null
tar --zstd -tvf compiled.afb
printf '%s\n' '{"n":2,"name":"Lab"}' | burn --sandbox run compiled.afb
```

Measured compressed bytes for the direct fixtures. **S** = separate source member, **W** = `precompiled/wasm32-wasip1/main.wasm`, **P** = `precompiled/emscripten-pyodide/` runtime and stdlib. All include metadata. W for sealed JS/TS also included batch and columnar variants; only the plain entry was executed.

| Input | `package` | `compile` | `package --wasm-only` | Artifact-only result |
| --- | ---: | ---: | ---: | --- |
| JS | 349 S | 411,963 S+W | 411,924 W | Both W forms doubled 2 and −3 via WASI; Burn CLI failed on all three forms |
| TS | 886 S (JS) | 414,175 S+W | 413,533 W | Both W forms greeted Lab and Alpha via WASI; same CLI failures as JS |
| Python | 378 S | 4,639,438 S+P | 4,639,325 P | First two printed `5050` via Burn; strict build exited 0 but run failed: missing `source/main.py` |
| Ruby | 358 S | 11,657,276 W | 11,657,425 W | All printed `5050` via Burn. Compiled entry packed in the virtual filesystem, no separate source member |
| Rust | 24,153 W | 24,289 S+W | 24,153 W | All printed `5050` via Burn |
| Go | 391,282 W | 391,460 S+W | 391,282 W | All exited 0 via Burn with no output. Independent W run: `proc_exit(0)`, `5050` on stderr; switching the sum to `fmt.Println` gave `5050` on Burn stdout |
| C | 33,527 W | 33,767 S+W | 33,572 W | All printed `5050` via Burn |
| C++ | 33,583 W | 33,781 S+W | 33,583 W | All printed `5050` via Burn |
| Prebuilt `.wasm` | rejected | rejected | not a language | `init --lang wasm` and a hand-set `language = "wasm"` with a known good W entry were rejected. Raw `burn run main.wasm` attempted text loading (invalid UTF-8); WASM is an output/engine here, not a generic input packer |

**Why a separate execution control matters.** With `burn --sandbox run FILE.afb`, JS/TS source packages lacked W. Both precompiled variants trapped with `unreachable` even when piping valid JSON; `thrust` on either JS archive tried to read UTF-8. The [tagged CLI runner](https://github.com/afterburner-sh/afterburner/blob/v0.3.4/crates/afterburner/src/cli/run.rs#L265-L325) selects the plain W member, constructs command options with argv, calls `run_command` with `None`, and forwards stdout. It is not the same call as a JSON UDF runner.

For an independent control, read the exact W member from the verified test archive into [Wasmtime Python 51.0.0](https://pypi.org/project/wasmtime/51.0.0/) (Linux x64 wheel SHA-256 `cb4a48bae3de3c0ca99a67e05debbe4bfe48bea7f25ac71ee42fb3fd681ef93c`). Use `Linker.define_wasi()`, fresh `Store` and `WasiConfig` per invocation, `argv=['main']`, separate stdin/stdout/stderr files, no preopens or inherited environment; instantiate and call `_start`. Inputs were LF-terminated `{"n":2,"name":"Lab"}` and `{"n":-3,"name":"Alpha"}`. JS returned `{"n":4}` and `{"n":-6}`; TS returned `{"hello":"Lab"}` and `{"hello":"Alpha"}`. Empty stdin reproduced a trap with `Eof at character 0`. Rust, C and C++ compiled W controls returned `5050` even on empty stdin. This establishes the input contract for these fixtures, not an implementation diagnosis for every trap.

The source path works too: extracting only `source/main.js` from the two source archives and piping the second input to `burn --sandbox --mode wasm thrust extracted.js` returned the same results. TS was **lowered to JS**, not a portable copy of the original typed tree. `thrust` directly on the typed file failed at `:`, while `run` with a JS driver requiring the TS entry and a scoped read grant worked. The JS `node:test` assertion for 2 → 4 failed to load its relative import when sealed; `burn --sandbox --permission --allow-fs-read /work/double test` from the package passed 1/1.

### Dependencies, capabilities and repeatability

- **Local graph:** following the [upstream path dependency example](https://github.com/afterburner-sh/afterburner/blob/v0.3.4/crates/afterburner/tests/compile_local_deps.rs#L43-L87), `lab/leaf` exported `(x) => x * 7`; `lab/root` declared `[dependencies]` with `"lab/leaf" = { path = "../leaf" }` and returned `{result: leaf(input.n)}` via `require("lab/leaf")`. The 395-byte source archive retained the path but not the sibling. Compiling with both projects produced 1,496,644 bytes; W alone gave 14 and −21 without the sibling. With just root, **`compile` and `package --compile` both exited 0 and silently at the status-code level degraded to the same 395-byte source package** (a note was printed). `--wasm-only` rejected the missing dependency.
- **npm-shaped local control:** declare `[npm]` with `labfixture = "1.0.0"`, provide a synthetic local `node_modules/labfixture` with matching `package.json`, `main=index.js` and the same times-seven export. A read-granted JS driver resolved it and printed 14; `thrust` could not resolve it. The 387-byte package retained the declaration only. `compile` (412,182 bytes) and even strict mode (412,130) succeeded, but both W entries failed on both vectors: `require is not defined`. This is not a test of online installation, real npm packages or a locked registry cache.
- **Python sibling:** `from helper import double` with `source/helper.py` and JSON output of `[sys.version.split()[0], double(2)]` returned `["3.13.2", 4]` from both source and compiled packages. Compiled Python is an interpreter bundle with source, not the application converted into a standalone WASI command. No third-party wheels tested. Conversely, unpacking the compiled Rust package and compiling it again failed for missing `Cargo.toml`, even though `source/main.rs` was present.
- **Capability variant:** same doubling code under `lab/cap`, scaffolded with `--allow-crypto`, produced a 1,469-byte compiled or 1,434-byte strict archive with `wasm32-wasip1-dyn`, not plain W. Both were rejected by the Burn command runner; the WASI-only linker lacked `afterburner-plugin-v1::cabi_realloc`. Declaring a grant can change the required host ABI even when the function does not use it.
- **Rebuild:** two consecutive `burn --sandbox compile double -o out/exact.afb` calls with identical inputs and output path gave SHA-256 prefixes `2c2e5aea8170` and `1fc9582b0b01`. Manifest, manifold, source, plain and columnar module hashes matched; the **batch module** differed. A separate rebuild also changed the plain module hash (`86a12a932dc4` → `319444353cd0`); both implementations passed the two vectors. Cause not isolated. Do not infer unique output bytes from source or semantic equivalence from two tests.

### Reproduction prerequisites and decision

The initial clean PATH failed for absent Javy, Rust and Go; system Clang alone was insufficient, and Ruby compilation attempted an unavailable `wasi-vfs` download. Staged tools were checked against the publishers' SHA-256 metadata, without running package installers. Use these prerequisites for the successful rows:

- [Javy 8.1.1](https://github.com/bytecodealliance/javy/releases/tag/v8.1.1), Linux x64 gzip SHA-256 `4bec224e1d51827808fd063541a2b4d94cf474744636b692be63e7a29bec83a6`; [wasi-vfs CLI 0.6.3](https://github.com/kateinoigakukun/wasi-vfs/releases/tag/v0.6.3), GNU/Linux x64 ZIP `c9ee8179f6f0882abc37024fbe0cd678311aa8a29083fa364915ed4d29a69485`. Place executables on the isolated PATH. Python needed no separate guest install.
- [Rust 1.85.0 component manifest](https://static.rust-lang.org/dist/channel-rust-1.85.0.toml): host `rustc` and `cargo`, `rust-std` for `wasm32-wasip1`, `CARGO_NET_OFFLINE=true`. Debian [Go 1.24.4](https://packages.debian.org/trixie/golang-1.24-go) with [matching source](https://packages.debian.org/trixie/golang-1.24-src), `GOPROXY=off`, `GOTOOLCHAIN=local`, `GOMAXPROCS=2`. Use the scaffolded Cargo and Go manifests. [Compiler dispatch](https://github.com/afterburner-sh/afterburner/blob/v0.3.4/crates/afterburner/src/compile/lang.rs#L418-L566).
- Clang/clang++ 23.1.5 and `wasm-ld`, isolated `WASI_SYSROOT` from Debian [wasi-libc](https://packages.debian.org/trixie/wasi-libc) `0.0~git20241209.574b88d-2` plus [compiler-rt](https://packages.debian.org/trixie/libclang-rt-19-dev-wasm32), [libc++](https://packages.debian.org/trixie/libc++-19-dev-wasm32) and [libc++abi](https://packages.debian.org/trixie/libc++abi-19-dev-wasm32) `19.1.7-3`. Within the private sysroot alias `include/wasm32-wasip1` and `lib/wasm32-wasip1` to their `wasm32-wasi` directories; set `CPLUS_INCLUDE_PATH` to the LLVM 19 `include/wasm32-wasi/c++/v1` tree. Expose the wasm32 builtins archive under Clang's private resource directory as `lib/wasm32-unknown-wasip1/libclang_rt.builtins.a`; set `WASI_SDK_PATH` to an absent path to skip bundled resolution. No host changes. [Upstream SDK selection](https://github.com/afterburner-sh/afterburner/blob/v0.3.4/crates/afterburner/src/compile/cc.rs#L52-L101). These tiny programs do not qualify arbitrary native dependencies or mixed toolchain ABIs.

**Decision:** keep the editable workspace, selected build inputs and derived deployment distinct. Require an explicit entry, dependency closure, toolchain and target, actual member inventory and hashes, capability policy, input/output contract and successful vectors in the intended consumer. Reject source fallback for a compiled target; require more than strict mode. Preserve a separate source/test receipt and exact artifact identity. Do not label arbitrary repositories, generic WASM files or all `.afb` packages as Gents-deployable. Review the [versioned license](https://github.com/afterburner-sh/afterburner/blob/v0.3.4/LICENSE) before embedding or distributing the engine.

## 2. What Gents can install and actually execute

**A successful pack check and installation were not proof of a runnable plugin.** In an empty, initialized Gents home, we tried four forms of the same JavaScript project. **Both independently compiled Burn variants and the Gents-built variant worked**; the source-only archive did not. This result concerns the exact packages tested, not all Burn compilers.

### Repeat the external package test

Use an offline Bubblewrap namespace with a private home, writable tmpfs work area, read-only Gents binary and the `lab/double` directory from experiment 1. Start with `gents init` as described in [the shared setup](#setup-and-scope), no server needed here. The input is CommonJS `module.exports = (input) => ({ n: input.n * 2 });` with a terminal LF, language `js`, entry `source/main.js`, version `0.1.0`, minimum runtime `0.1.0`, no requested filesystem, environment, crypto, child-process or network authority. Compare the source-only `lab-double-0.1.0.afb` produced by Burn with **two** outputs from `gents config pack plugin build double --out sealed.afb` and `--out second.afb`.

| Artifact | Bytes | SHA-256 prefix | Wrapped check / install | `plugin run lab/double --input '{"n":11}'` |
|---|---:|---|---|---|
| Source-only Burn package | 349 | `f6bfbb9e2bfc` | passed / installed | failed: missing `precompiled/wasm32-wasip1/main.wasm` |
| Burn `compile` with Javy | 411,963 | `2c2e5aea8170` | passed / installed | `{"n":22}` |
| Burn `package --wasm-only` with Javy | 411,931 | `4745ab99f102` | passed / installed | `{"n":22}` |
| Gents-built JS | 625 | `d05599e4e9ad` | passed / installed | `{"n":22}` |
| Second Gents build | 625 | `d05599e4e9ad` | not installed again | byte-identical to preceding build |

`gents config pack install /work/double/lab-double-0.1.0.afb --preview` rejected the raw file as an invalid pack (gzip header). `config pack plugin install` takes a registry coordinate; that is not the local file path interface. No registry upload, login or public fetch was attempted. Follow the [upstream plugin packaging shape](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-cli/src/commands/plugin/mod.rs#L56-L100): create `wrapped/plugins/double.afb`, copying each candidate unchanged in turn. Declare `wrapped/README.md` with Configuration and Usage sections and the following `wrapped/manifest.json`:

```json
{
  "manifest_version": 1, "name": "double", "namespace": "lab", "version": "0.1.0",
  "description": "Double a number", "authors": ["lab"], "tags": [],
  "assets": ["README.md", "plugins/double.afb"],
  "plugins": [{"name":"double", "language":"js", "description":"Double a number",
    "artifact":"plugins/double.afb", "input_schema":{"type":"object"},
    "manifold":{"fs":"None","net":"None","crypto":false,"child_process":false,
                "env":"None","allow_exit":false,"http_timeout_ms":null,"listen":"None"}}]
}
```

Run each case independently. The following commands illustrate the approved path, **only inside the disposable namespace**, with a separately reviewed preview digest. The wrong-digest control used `sha256:` followed by 64 zeros. All four installed-candidate tests rejected it and `plugin list` remained empty. Exact pack digests differ if README content changes; they are not the `.afb` hashes.

```sh
gents config pack check wrapped
gents config pack install /work/wrapped --home "$HOME/.gents" --preview
gents config pack install /work/wrapped --home "$HOME/.gents" --expect-digest "$reviewed_pack_digest"
gents config pack plugin run lab/double --input '{"n":11}'
gents config pack plugin remove lab/double
gents config pack plugin list
```

All four removals succeeded. A missing README declaration blocked packaging; a one-heading README failed `check` but permitted preview. Actual local asset/plugin installation required explicit `--home`. The preview alone was not an installation. Neither test wired the plugin to an agent.

**External compiler confirmation.** In a second clean namespace, add the pinned Burn and Javy from experiment 1. Run `burn --sandbox compile double -o compile.afb` and `burn --sandbox package double --wasm-only -o package.afb` with closed stdin. Wrap each output unchanged using the same manifest, check, preview, reject the wrong digest, install the previewed digest, invoke and remove it. The compiled package matched experiment 1’s digest prefix. The strict package was seven bytes larger than that independent build. Both returned 22 in Gents even though the standalone Burn command runner in experiment 1 failed on JS. **An actual external compiler → local Gents deployment path exists for this fixture**, without a registry. The enclosing pack and input contract matter.

### Target-specific compilation controls

Same isolated setup, fresh package names, same restrictions, explicit extension on each entry/import, same wrapping and approved install. No npm package resolver, downloaded runtime or real data. With rc8 the [Gents builder](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-client-ops/src/afterburner_build.rs#L55-L118) has its own embedded JS/TS route. An accepted language name is not sufficient evidence that all dependencies exist.

| Fixture | Build bytes | Actual result |
|---|---:|---|
| JS `require('./double.js')`, sibling exports `n=>n*2` | 739 | installed and returned 22 |
| TS `module.exports=(x:{n:number})=>({n:x.n*2});` | 637 | installed and returned 22 |
| TS named import `./double.ts`, typed `f`, default export | 905 | installed and returned 22 |
| JS `module.exports=x=>({;` | — | build rejected syntax |
| JS requires missing `./missing.js` | 630 | built and installed; runtime module load failed |
| JS `require('node:path').basename('a/b')` | 632 | installed and returned `b` |
| Python `print(22)` | — | offline runtime assets unavailable; not evidence of language incompatibility |

**Recommendation:** distinguish package, executable target, enclosing Gents pack, destination install, wiring and verified invocation. Record each digest and runtime requirement. Run a known input against the actual candidate on the destination before promotion, without expanding permissions to make an incompatible build work. A packaged application can be syntactically valid and still unusable.

## 3. Git → BWF → Git

**Exact two-file content, not repository preservation.** Used the real exported, installed-then-restored Gents source from experiment 10, its historical build references and the [experimental Rust profile](../../tools/programmable/bwf/PROFILE.md), not an arbitrary JSON inventory. Compared against a Git bundle and the independent database experiment below.

1. In a temporary Git SHA-1 repository on `main`, disable system Git config, isolate `HOME`, use `Lab <lab@example.invalid>` for both identities and `1700000000 +0000` for both dates. Use the exact two byte strings in experiment 5. Insert each via `git hash-object -w --stdin` and `git update-index --add --cacheinfo 100644,OID,PATH`. Use `git write-tree`, `git commit-tree TREE -m fixture`, `git update-ref HEAD OID` and lightweight tag `v1`. The tree was `10c7a18c19d31110a6d3a9d19474028d083cc288`; commit `d8d4595fa96ad5f445bf6479bb405ea06314ced7`.
2. `bay-bwf pack REPO REFS OUT` refused the `.git` directory. Make a separate two-file projection, not a recursive copy of user files. Use `bay-bwf pack PROJECTION REFS OUT` and `bay-bwf unpack OUT PIN NEW` with the external SHA-256 from pack. Use the same Git plumbing on the decoded files in a fresh repository. Check tree identity and `git for-each-ref` separately.
3. Repeat on fresh trees changing one property each. All refusals left the intended output absent. The original clean wire was 919 bytes, SHA-256 `32157e249270a852396c9c5e2929ec85dc2891568d3c96844be60a88d2b297cb`. This is an observation, **not** a golden pin: new issuers and receipt IDs change the envelope.

| Input | Observed result |
|---|---|
| Clean projection | Same envelope as the Gents export and same Git tree; no `.git`, branch, tag or history until explicitly created |
| Set JS mode to `0755` | Same envelope; unpacked as `0600`, executable semantics lost |
| Add `notes`, replace JS with `a NUL b`, or replace it with a symlink to the test | Three independent refusals: unexpected tree, invalid text and link respectively |
| Replace `*2` with `*5`, leave old build evidence unchanged | Accepted as new bytes with different pin and tree `c489ff97065cb0383154430c52281e0245562264`; the old references did not prove this program was tested |
| Git bundle control | `git bundle create ref.bundle --all` produced 567 bytes. Fresh local clone passed `git fsck --full --strict`, matched HEAD and `v1` but had no pending changes |

For the last control, stage `staged` in `src/main.js`, replace the working text with `unstaged`, and create untracked `local.txt`. Original status `MM src/main.js` and `?? local.txt`; clone clean. Byte counts across the two formats answer different questions, not a compression comparison.

**Recommendation:** offer distinct source export, history transfer and dirty workspace recovery. Never silently strip repository state or executable bits when preservation is requested. A source digest from a Gents receipt must be checked against the exported revision; a well-formed reference and a fresh envelope hash do not make an old build current. See [Git bundles](https://git-scm.com/docs/git-bundle) and [Git trees](https://git-scm.com/docs/git-write-tree).

## 4. Git → DefraDB → Git

**Result: exact for the selected Git and filesystem state, with a custom adapter.** The history-only reconstruction passed Git's integrity check but silently lost all nine dirty status entries. A second reconstruction preserving the index and worktree separately matched all nine comparison outputs. This was real Git object storage through a real DefraDB node, **not** a shipped Git bridge, Git remote helper, or native Git schema in Bay, Gents or DefraDB.

### Environment and fixture

Linux x86-64, Git 2.56.1, Python 3.14.10 (standard library), Bubblewrap 0.13.1. Used the existing [private catalog fixture](../../crates/bay-catalog/fixtures/private-defra.rs), executable SHA-256 `007a34a31f28580dad122df716360cccc8ddcb0f8745f01c84b4e3a47235269d`, whose build dependencies identified [DefraDB.rs 9c9d52a](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf). This is the [fixture build](../../crates/bay-catalog/fixtures/build-private-defra.sh), not the standalone Go release. No rebuild. Ran the driver with `env -i`, `GIT_CONFIG_NOSYSTEM=1`, `LC_ALL=C.UTF-8`, private `HOME` and `BAY_HOME` on tmpfs, `bwrap --unshare-all --die-with-parent --new-session`, read-only system tools and fixture mounted at `/node`. Only private loopback, ephemeral port from `ready`, synthetic identities, 120-second tokens. No remote repository or user config. The fixture was in-memory; storage here means a separate process acknowledged mutations and returned records to a separate read identity, not restart durability.

### Repeat protocol

1. `git init -q --object-format=sha1 -b main` in a new directory. Both Git identities `Lab <lab@example.invalid>`, both dates `1700000000 +0000`. For each commit run `git add -A`, `git write-tree`, `git commit-tree TREE` with one `-p` per parent in order and `-m` with the message below, then `git update-ref HEAD OID`. No archive or `.git` directory was copied.
2. Root message `root`. Files as byte literals: `.gitignore=ignored\n`, `note=base\n`, `remove=x`, `missing=y`, `old=move`, `empty` zero bytes, executable `run=#!/bin/sh\nexit 0\n`, `data=bytes(range(256))`, symlink `link → note`, and filename `b'raw-\xff\n'` containing `raw`. `git tag -a v1 -m one`; `git switch -qc side`, add `side=side`, commit `side` on root. Switch to `main`, change `note` to `head\n`, commit `main` on root. Add `side=side`; commit `merge` with parents main tip then side tip. This constructed a real two-parent commit, not a test of merge conflict resolution.
3. Stage `note=index\n`, delete `remove`, rename `old` to `new`, add `added=added`, `git add -A`. Without staging again, write `note=work\n`, unlink `missing`, clear executable bit on `run`, append `00 ff` to `data`, repoint `link` to `data`, create untracked `sub/u=outside` and ignored `ignored=excluded`. Capture comparison outputs and serialize the following records, then remove this synthetic source directory **before** starting the node.

| Records | Encoding used by the disposable driver |
|---|---|
| 1 refs | `["refs", symbolic_HEAD, [[oid,ref],…]]` from `git symbolic-ref HEAD` and `git show-ref` in output order. |
| 21 reachable objects + 2 index-only blobs | `["object", type, oid, base64(raw)]`. Sort unique `git rev-list --objects --no-object-names --all` IDs, then append sorted extra IDs from the index. `git cat-file -t OID`, then `git cat-file TYPE OID` (not pretty-printed trees). Totals: 14 blobs, 4 trees, 4 commits, 1 annotated tag. |
| 1 index | `["index", base64(bytes)]` of `git ls-files -sz`, 11 stage-zero entries. NUL framing matters for byte paths. |
| 12 path states | `["path", base64(path), mode, base64(body)]`, sorted unique byte paths from `git ls-files -z --cached --others --exclude-standard`. String mode `100644`, `100755`, `120000` (raw `readlink` bytes, not target file), or `deleted` (empty body). A staged deletion is absent from the index; an unstaged deletion is still indexed. |

4. Use compact JSON arrays, standard padded Base64, unique `event` values `git-0000` through `git-0036`, zero-padded `ordinal` strings, `workspace: "repo"`, `audience: "lab"`. This **ad hoc record format** used the fixture's existing immutable `BayObservation` fields directly via GraphQL, bypassing Bay's catalog application protocol. No custom DefraDB collection or schema migration. Hold an independent expected SHA-256 over compact JSON of the ordered list of **record strings**: `01d4be95fc2384f33f2ec0a7f7ffbf924a4820e96ff89ce1c01c707c16355185`. POST JSON `query` to `/api/v1/graphql`, `Host: bay-catalog.local`, fixture bearer identity `rebuild` for each single-row add, `query` for the ordered read. Example shape (the path example is illustrative, not an extra write):

```graphql
mutation { add_BayObservation(input: {event:"git-0032", workspace:"repo", audience:"lab", ordinal:"0032", record:"[\"path\",\"bm90ZQ==\",\"100644\",\"d29yawo=\"]"}) { event } }
query { BayObservation(filter:{workspace:{_eq:"repo"}}, order:{ordinal:ASC}) { ordinal record } }
```

5. Require the returned event on each mutation; discard input rows before querying. Stop the node after reading. Verify manifest before materialization. In two fresh SHA-1 repositories reinsert objects via `git hash-object -w -t TYPE --stdin`, requiring every resulting ID to match; restore refs via `git update-ref` and `git symbolic-ref HEAD`. Control: only refs and reachable objects, `git read-tree --reset -u HEAD`. Full: also restore index-only objects, pipe decoded index to `git update-index -z --index-info` in an empty checkout, then create only nondeleted paths from the returned records. Don't check out HEAD over them. See Git's [object output](https://git-scm.com/docs/git-cat-file), [index export](https://git-scm.com/docs/git-ls-files), [index import](https://git-scm.com/docs/git-update-index#_using_index_info), and [integrity checks](https://git-scm.com/docs/git-fsck).

### Measurements and failure controls

- **37/37** writes and reads. Object and worktree bodies combined: 2,961 bytes (including repeated data); compact `record` strings: 6,883 bytes total, excluding envelope, indexes and transport. One run: 632.3 ms for 37 serial HTTP adds with fresh connections, 13.0 ms for one ordered read including response decoding and record extraction. Not disk usage, throughput, or a scale test.
- Read identity attempting an add: `update-document` denied. Outsider attempting a read: `get-collection` denied. Writer reusing `git-0000` with changed payload `[]`: `UNIQUE_CONSTRAINT_VIOLATION`. All three returned **HTTP 200 with GraphQL errors**; checking HTTP status alone would falsely report success. The original ordered result remained intact. Separately, dropping the last record, reversing the result, or replacing the final record with `[]` each failed the driver's manifest check. That check was external to DefraDB; a digest supplied by the same untrusted writer would not authenticate a snapshot.
- Both reconstructions passed `git fsck --full --strict` and matched byte-for-byte on `symbolic-ref HEAD`, `show-ref --dereference`, `rev-list --all --parents` and `ls-tree -rz HEAD`. Merge HEAD `1b258dbd4f895a988a8b693b9bab78ea1165b2a4`; committed tree `49fdf5c2fb7b7283bb3775d1f920fc25b876a217`.
- **History-only: 4/9. Full: 9/9.** The other five outputs were `ls-files -sz`, `status --porcelain=v1 -zuall`, `diff --cached --binary`, `diff --binary`, and the independent re-enumeration of worktree path, Git mode and body using the same capture rules. Only full matched these. Index tree via `write-tree`: history-only equaled HEAD's tree; full matched source `841f65fc07a88f4f964d5d643c7f4a5458aa2f78`. `note` in HEAD/index/worktree was `head/head/head` versus `head/index/work` (all LF-terminated). Ignored file absent from both destinations by design. Full status below rendered for readability; actual comparisons were NUL-delimited, including both rename paths.

```text
A  added
 M data
 M link
 D missing
R  old -> new
MM note
D  remove
 M run
?? sub/u
```

**Decision:** expose separate operations for committed history and a reviewed dirty workspace checkpoint. Keep raw Git object identity and refs; don't infer staged state from visible files or treat DefraDB revisions as Git parents. For a bridge, deduplicate by object format and ID, bind the manifest to an authorized source and expected prior ref, publish it only after all referenced objects verify, and restore into a fresh confined directory with byte-path, symlink and size checks. The experiment trusted its own synthetic paths and used sequential writes, not atomic publication, concurrent editing, permission-safe export or adversarial import. Review **history** too: old blobs and author metadata survive even when absent from current files. Ignore rules alone are not redaction. No claim for reflogs, unreachable objects, local hooks/config, full POSIX metadata, split/sparse indexes, unmerged stages, detached HEAD, submodules, LFS payloads, SHA-256 repositories, cross-platform filename compatibility, replication or recovery after a crash.

## 5. Database-native development without a checkout

**Yes for this controlled JS workflow.** An agent tool could create source as documents, change it, build, test, preview, install, execute and restart without checking out an application tree. The controller supplied deterministic tool requests, not model-generated decisions. This is not a claim that the database, compiler or runtime never uses local storage.

Start a fresh offline Bay Process Draft using the [resident driver](../../tools/programmable/node.py). Only `node.py` was staged in the working directory. In a disposable copy of the driver add **one fixed observation**, not a general command relay: run `gents config pack plugin run node/bayapp --input '{"n":11}'` inside that namespace, report exit status, output and relative working-tree inventory. For authoring use the Gents agent's [source commands](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-tools/src/builtin/self_config/command/source/help.rs#L18-L38) through `config`, not a shell command called `gents config source`. The initial call was:

```json
{"argv":["source","build","bayapp"],"set":{"kind":"plugin","spec":{"language":"js"},"files":{"src/main.js":"module.exports = x => ({n:x.n*2});","tests/basic.json":"{\"input\":{\"n\":0},\"expect\":{\"n\":0}}"}}}
```

Both text values have **no trailing newline**. The deliberately weak zero case cannot distinguish doubling from tripling. The host supplied an independent, nonzero input, 11. Call `source get bayapp`, `source file read bayapp PATH` for both paths, `source run bayapp` with `options.input` equal to the JSON string `{"n":11}` and `source preview install bayapp`. For this synthetic plugin, review the expected permission-free operation, then submit that preview's `apply_with`. Read back the build, installed artifact and install receipt. Change the multiplier using `source file write bayapp src/main.js` with `set.text` and repeat as in experiment 10.

- Before installation the built source returned 22 in `source run`; the installed-plugin CLI correctly failed. After installation both returned 22. The working directory still listed only `node.py`, including after the edits and restart. The Gents home, including its database and installed plugin store, was separate from that directory.
- Close the managed process and reopen the same Bay node. It retained the issuer, final source digest, installation receipt and result. Only **after** this check did the host export the two files to a private directory for BWF. The guest received neither the export path nor access to a host repository.
- The [rc8 source workspace](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-tools/src/builtin/self_config/command/source/build.rs) supplied the application lifecycle. We did not change its internal collections, intercept every file access, provision a paid model, wire the plugin to other agents, or run an arbitrary project with host-specific build scripts.

**Recommendation:** make “no application checkout required” a supported target for compatible managed projects. Keep a separate, reviewed materialization path for Git and native tools. Don't promise “no filesystem used.”

## 6. ACP delegation

**Yes for distinct document rights; no automatic delegation tree.** A coding agent could change one Draft but not its test input. A reviewer could see the change but could not write. Removing the coding agent’s document grant stopped its next edit, without taking the reviewer offline. Removing a delegator’s ability to grant did **not** retract an existing downstream grant.

**Setup shared with §7.** Used [DefraDB.rs `9c9d52a`](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf) from the private fixture build, matching archive SHA-256 `8ddfceeb53706364eec404844d1681ab3e9340887ed1cbb1264a2c6438ea3212` and `defra-node` rlib SHA-256 `d686b593bda9bacc012bf36529b90561c03f87537932dd393589a7faeeba7e92`. No rebuild of DefraDB. Linked a disposable Rust driver with `rustc 1.100.0-nightly (f7d782a3b 2026-08-19) --edition 2024`, using the prebuilt `defra_node`, `query`, `identity`, `crypto` and `edge` crates. With this split-metadata build, pass each direct `--extern name=path` twice (matching `.rmeta` and `.rlib`); use `-L` for dependency outputs and `-L native=/usr/lib/aws-lc -l dylib=crypto-awslc` here. Library alone gave stub metadata, metadata alone lacked linkable code, and linking without AWS-LC left unresolved symbols. Ran in `bwrap --unshare-all --die-with-parent` with disposable HOME and BAY_HOME, stdin/stdout only, no HTTP, P2P, live services, or user accounts. Python 3.14.10 drove three fresh in-memory nodes sequentially (roles, protected search, search control); process launch through schema and initial node grants took 213–215 ms each in the timed run.

**Reproduction.** Generate eight independent `RawIdentity::from_private_key(crypto::generate_ed25519()?)` identities and derive their DIDs. Use `edge::testing::edge()`, `Node::builder().with_edge(edge.clone()).with_node_acp_owner(owner.as_str())`, then `build`. The trusted harness selects the DID in `QueryRequest::new(query).with_identity(Some(did))` for `execute_request`, and `node.with_identity(did)` for policy/relationship calls. This tests authorization given an identity, **not** authentication of a caller claiming that identity. Don’t expose that selector to an agent.

1. Owner calls `add_dac_policy` for resource `files`: relations `reader`, `writer`; permissions `read` with `expr: reader + writer`, `update` with `expr: writer`, `delete` without an expression. Attach it to `File` with `@policy(id: "…", resource: "files")` (fields below). Owner inserts `draft` (`v1`), `test` (`sample`), `guide` (`docs`) and `private` (`private`) with `add_File`, retaining `_docID`.
2. Use `add_nac_actor_relationship(permission.as_str(), did)` for node access control (NAC). Except the owner and initially unprivileged recipient, all principals start with `CollectionGet` and `DocumentRead`. Only coder additionally gets `DocumentUpdate`; only delegator additionally gets `NacRelationAdd` and `NacRelationDelete`. For document access control (DAC), owner calls `add_dac_actor_relationship("File", doc_id, relation, did)`. Remove grants with the corresponding `delete_*` calls. Check `{ File { path body } }` under each identity, not just the boolean returned by the relationship API.

| Principal | Initial DAC grants | Observed rows and operations |
|---|---|---|
| Developer / owner | Created all four | All four; independently read back mutations by ID |
| Coder | writer on draft, reader on test | Draft and test; edited draft to `v2`; test edit refused, still `sample`; could not grant the application draft access (`add-dac-relation` denied) |
| Reviewer | reader on draft and guide | Both, including `v2`; edit refused (`update-document`), still `v2` |
| Test application | reader on test | Test only, also after failed grant |
| Researcher | reader on guide | Guide only |
| Delegator / unassigned node reader | None | Zero rows each, not query errors |
| Recipient | None initially | `get-collection` error, also after granting just DAC draft reader |

**Two independent revocation controls.** Execute `mutation { update_File(docID: "…", input: {body: "v3"}) { body } }` after removing coder’s draft writer. Response: **`update_File: []`, not a GraphQL error**. Owner still saw `v2`, coder saw only test, reviewer still saw draft and guide. Regrant enabled `v4`. Remove only node `DocumentUpdate`: `v5` returned a permission error, coder could still read `v4`. Regrant enabled `v6`. The read-only test edit above instead reported “document not found or not authorized”. Require the intended affected ID/count and revision or digest, not merely absence of errors. Also, with node update restored the coder successfully **created a new document** via `add_File` and could read it. A generic document writer is not an “edit only this existing Draft” interface.

**Delegating a node grant.** Give the recipient DAC reader on the draft. The delegator could add `CollectionGet` and `DocumentRead` to that recipient but not unheld `DocumentUpdate` or its own administrative `NacRelationAdd`. Owner removed only the delegator’s `NacRelationAdd`: recipient still read `v6`. The delegator could still remove grants using its separate delete right but could no longer re-add read. See [upstream delegated NAC cases](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/tests/unit/delegated_nac.rs#L55-L108).

**Important route distinction.** On this native GraphQL selection, DAC reader plus `CollectionGet` alone returned `v6`, both before adding and after removing `DocumentRead`. Removing `CollectionGet` blocked selection; restoring just `DocumentRead` still gave a `get-collection` error. Restoring both returned `v6`; removing DAC reader then returned zero rows. Do not use removal of `DocumentRead` alone as a universal kill switch or infer HTTP behavior from native calls. Compare [permission descriptions](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/engine/acp/src/nac/permission.rs#L76-L93) and [separate HTTP edge coverage](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/tests/unit/http_acp.rs#L776-L782).

**Decision:** bind each agent or child application to a verified principal and a smaller operation set. Keep creation, policy changes, applying to original and deployment behind explicit separate decisions. Record downstream grants and remove them explicitly; recheck the effective reader/writer on the actual route. No inference about expiration, in-flight transactions, external Vera, replicated revocation, or erasing already delivered bytes.

## 7. Authorized code search versus traditional search

**A stronger lexical baseline changed the conclusion.** Vector search found four targets missed by whole-phrase search, but a token-aware ripgrep pipeline found those same four, faster. Promoting declarations ahead of references helped first position. The database advantage demonstrated here was querying current grants and revisions, not better semantic understanding or faster search. Protected search still scanned.

**Reproduction corpus.** In a fresh §6 node, use `File` with the policy above, plus a separate node running the same experiment on `Plain` without `@policy` and without the three distractors. Both have the following fields:

```graphql
type Plain {
  path: String
  workspace: String
  rev: Int
  body: String
  embedding: [Float32!] @index(vector: {dimensions: 128, hnsw: {metric: COSINE}})
}
```

Insert the following one-line Python snippets in order (`path` before the colon, remaining code as `body`), workspace `alpha`, revision 2. These are search inputs, not an executable application. Grant the reviewer reader on each protected document. Inserting the 12 records including vector generation, excluding grants, took 67.06 ms protected and 59.69 ms control.

```text
base: def restore_snapshot(store, revision): return store.load(revision)
app: def recover(store): return restore_snapshot(store, 2)
clean: def evict_expired(cache, now): return [k for k in cache if cache[k] < now]
check: def verify_digest(data, expected): return sha256(data).hexdigest() == expected
budget: def limit_runtime(job, seconds): return job.wait(timeout=seconds)
budget_test: assert limit_runtime(job, 2) == 0
net: def retry_request(client): return client.send()
queue: def enqueue_job(queue, job): queue.append(job)
math: def double(value): return value * 2
log: def append_log(path, event): return path.write(event)
view: def show_revision(revision): return str(revision)
cache: def load_cache(store): return store.load(0)
```

- Offline deterministic vector baseline, **not a learned embedding**: lowercase, tokenize with `[a-z]+`, build a sorted vocabulary of the 44 distinct terms in these 12 bodies. Count occurrences into coordinates 0–43, zero-fill, use coordinate 127 for unknowns. Use the same transform for queries and distractors. No cached ONNX model in the local build tree; no model download. This tests actual cosine retrieval and index routing, not a repeat of the earlier MiniLM quality test.
- Add three `File` rows whose bodies are exactly `restore revision`: `private` (alpha/2, no reviewer grant), `old` (alpha/1, readable), `other` (beta/2, readable). Owner’s unfiltered top three were precisely these three at cosine 1. Reviewer without metadata filters got `old`, `other`, `base`. With filters: `base`, `view`, `app`; explicit alpha/1 got `old`. Metadata alone left `private` first for owner. Reviewer lookup by private ID requesting body and embedding returned no rows. An unassigned node reader got no protected vector or literal results.
- Query `File(filter: {workspace: {_eq: "alpha"}, rev: {_eq: 2}}, limit: 3, order: {_alias: {s: DESC}}) { path s: SIMILARITY(embedding: {vector: […]}) }`. For all ten queries compare each of the three scores both to that document’s exhaustive Python cosine and the corresponding sorted score, tolerance `2e-5`; all passed. Ignore scores ≤ 0 for ranking quality; otherwise arbitrary zero-score neighbors could count as hits.
- Literal DB: same scope with `body: {_like: "%…%"}`, return `path body`, check exact substring client-side, sort paths. For local controls, export **only** the reviewer’s filtered rows, assert the 12 path/body pairs match, write each as `src/<path>.py` plus newline. Use [ripgrep 15.1.0](https://github.com/BurntSushi/ripgrep/tree/15.1.0) `rg --no-config --sort path -l -F -- "$query" src`. Token control: `rg --no-config --sort path --no-heading -i -F -e term1 -e term2 … src`, then require all query tokens in the same line’s token set. This is a local search over a previously authorized snapshot, **not** per-request access enforcement.
- Hybrid: literal paths first, append positive-score vector results, deduplicate in order, take three. Structural variant first promotes exact top-level `ast.FunctionDef.name` from the literal bodies using [Python `ast.parse`](https://docs.python.org/3.14/library/ast.html#ast.parse); no extra DB call. `ast.walk` distinguished `base` vs `app` and `budget` vs `budget_test` as definitions vs calls. Not language-server reference resolution.

**Quality and time.** One desired implementation per question: `restore_snapshot` → base, `limit_runtime` → budget, `enqueue_job` → queue, `sha256` → check; `restore revision` → base, `expired cache` → clean, `verify data digest` → check, `retry client request` → net; `roll back to checkpoint` → base, `twice the input` → math. Hits are query counts out of ten, not document precision. Warm each method once, cycle through all ten queries three times interleaved in table order within each node. Python monotonic wall clock, 30 samples per row, nearest-rank p95. Includes local process start per `rg`, or request construction, stdin/stdout, execution, response parsing and ranking on an already-running DB driver. Excludes initial export, process setup and inserts. Local times are not comparable to remote service latency.

| Method | Hit@1 | Hit@3 | Median ms | p95 ms |
|---|---:|---:|---:|---:|
| Local fixed string | 3 | 4 | 1.95 | 2.11 |
| Local all tokens on one line | 7 | 8 | 2.04 | 2.47 |
| Protected DB literal | 3 | 4 | 4.08 | 4.94 |
| Protected DB cosine | 6 | 8 | 7.51 | 8.09 |
| Protected literal then cosine | 7 | 8 | 10.91 | 12.30 |
| Same, declarations first | 8 | 8 | 10.75 | 12.83 |
| NAC-only cosine, no filter (plan control) | — | — | 2.82 | 3.17 |
| NAC-only cosine, metadata filter | — | — | 4.24 | 4.55 |

The literal paths agreed on every query. For `restore_snapshot`, `app` sorted before `base` and scored 0.4714 vs 0.3922. For `limit_runtime`, the test scored 0.7071 vs 0.3780 for the definition. `restore revision` tied `base` and `view` at 0.5883; first-hit counts use observed order, **not** a stable tie-break guarantee. Both no-overlap paraphrases failed on every method. The structural variant’s small median difference versus ordinary hybrid does not establish a speedup.

**Execution plans.** Wrap the selection in `query @explain(type: execute) { … }` for `restore revision`; use `scanNode` counters, not rank or elapsed time, to check index use. The ID cases pass a `docID` list instead of metadata. [Upstream protected vector routing test](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/tests/integration/vector_index_query_path.rs#L65-L131).

| Query | Index fetches | Document fetches | `filterMatches` |
|---|---:|---:|---:|
| Plain, unfiltered | 14 | 3 | 3 |
| Plain, first 11 IDs | 14 | 3 | 3 |
| Plain, metadata | 0 | 12 | 12 |
| DAC alone | 0 | 14 | 14 |
| DAC + metadata | 0 | 14 | 12 |
| DAC + 12 IDs | 0 | 15 | 12 |
| DAC + metadata + literal | 0 | 14 | 0 |

Only the first two reported `Plain_embedding_ASC`; protected plans included `permissionFilterNode`. The controls have different corpus sizes; the plan change is stronger evidence than any timing ratio. An ID shortlist did not restore protected index use.

**Revocation control.** Remove reviewer’s `reader` on `base` while retaining the exported files. DB literal `restore_snapshot` returned only `app`, direct body/vector lookup returned nothing, and `restore revision` no longer ranked `base`. The old local `rg` still found **both** `app` and `base`. Regrant restored `base` to hybrid results. Revoking a document cannot remove mentions from other authorized files, or retract a delivered snapshot.

**Decision:** start with scoped literal/token and definition lookup, supplement with vectors for measured gaps. Bind each returned snippet and derivative cache to principal, workspace, revision, source digest and current authorization; validate again before serving or applying it. Do not create an unrestricted mirror to get an index. These tiny single-line snippets, hand-picked targets, single-threaded requests and debug builds do not establish real-project relevance, protected ANN throughput, or concurrent consistency between hybrid calls.

## 8. Cross-store snapshot consistency

**Four locally valid Bay checkpoints, only one unchanged composite capture.** The experiment deliberately put node changes between the start and finish reads. It is a deterministic interleaving, not a race probability estimate or a distributed transaction.

1. Use experiment 5's initial verified build A, not yet installed. Export the files and historical evidence into a BWF envelope. Record the original witness `(source_digest, build.receipt_id, install.receipt_id or null)` separately. The same envelope remains the candidate for every case.
2. For each case, read `source get`, enroll an independent offline data Draft containing the start witness, upload `app.bwf` via the host's [adapter](../../scripts/rust-adapter.py) with exact length and SHA-256, close the client and confirm the checkpoint head hasn't moved. No node home, access grant or installed byte store is in the Draft.
3. Interpose the indicated operation on the still-resident Gents node. Read the ending witness. From another client create a manual checkpoint and run `bay checkpoint verify POINT --id ID`. Use an independent client to download the **current Draft** file and compare the pin. This reads the quiescent working copy; it is not an API for reading historical checkpoint contents. Compare observations, not just the existence of the checkpoint.

| Intervening action | Same source at both reads | Same three-part witness | Both match original reviewed witness | Bay checkpoint verifies |
|---|---|---|---|---|
| None | yes | yes | yes | yes |
| Install A, no source edit | yes | no | no | yes |
| Replace A with B and build | no | no | no | yes |
| Restore A before starting; then build B and rebuild A | yes | no | no | yes |

Only the first candidate received an external publication marker binding point ID, pin and original witness. **The disposable controller made this decision, not Bay.** Re-reading the source digest alone would miss two changes. The last case returned to identical source bytes but a new build receipt; in general an edit undone without producing a receipt could also fool this triple. A source-only historical capture can remain useful even after the installation changes; this stricter gate tested a request for an unchanged combined state.

**Interruption control:** in a further Draft upload `orphan.bwf`, disconnect before requesting a checkpoint, reconstruct the host client and inspect independently. The head remained `origin`, `origin` still verified, and the working Draft still contained the exact uploaded bytes. No receipt said that the combined snapshot was published. This tested a missing final operation, not a killed database, crash during rename or power loss.

**Recovery control:** remove both temporary source projections and the original loose BWF, then unpack the separately retained approved copy. Rebuild under a new issuer, install under a new local preview, check 22 and reconstruct the same Git tree from the second node. Recovery used the retained copy, **not** a restore of the whole node from the Bay checkpoint.

**Recommendation:** give source, build, deployment, data and session their own coverage and revision markers. For a combined cut, freeze the relevant writers or use authoritative revisions plus conditional publication. Stage content first, verify references, then commit one immutable manifest. A failed precondition leaves recoverable staging, not a current release. A rollback or incomplete capture must say which components did and did not change.

## 9. Concurrent agents editing the same document

**Two valid edits produced a third, invalid source/test combination on both replicas.** Separate fields merged; different lines in one string did not. Both original proposals were readable by revision after convergence. This was a real two-process [DefraDB.rs](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf) experiment with scripted agent clients, not a model session or a Bay Apply.

**Repeat setup for 9 and 11.** Linux x86-64, Bubblewrap 0.13.1 `--unshare-all --die-with-parent --new-session`, cleared environment, private tmpfs, separate working directories, `HOME` and `BAY_HOME` per process. Only loopback in the private network namespace; no HTTP server, real account, discovery service or external peer. Python 3.14.10 controlled two independent, fresh in-memory nodes via pipes. Only coordination and GraphQL commands went over the pipes. Database replication went over PINC, not through the controller.

- Disposable Rust 2024 driver, `rustc 1.100.0-nightly (f7d782a3b 2026-08-19)`, linked only the driver against the existing native replica fixture libraries (`rustc --edition 2024 -L dependency=DEPS --extern … -lcrypto-awslc probe.rs`; pass both `.rlib` and `.rmeta` for the split-metadata build). `defra-node` without defaults, feature `p2p`, library SHA-256 `37897b4c188a60d3ce3cef8a0efabbe9f5f22b959b4f6b3871dbb9ee975a993b`; `defra-pinc`, `defra-core`, `identity`, `crypto`, `edge` with testing from the same revision, `pinc=0.1.0`. The HTTP fixture library is a different build. Linking without the system AWS-LC library failed with undefined symbols. Probe executable SHA-256 `18c1484913ad5800099a520a7fb9509b5e710957438ed0b544da96b08ba6a544`.
- Generate distinct temporary PINC keys and exchange only public node IDs. `PincConfig`: bind `127.0.0.1:43000` and `:43001`, file peer keys, explicit allowlist containing the opposite peer, `load_persisted_collections=false`, `rebroadcast_on_merge=false`. Build `Node` with `with_edge`, `with_pinc` and `with_node_acp_owner`. Each node used separate synthetic Ed25519 owner, writer and network-operator DIDs. Writer grants: `CollectionGet`, `DocumentRead`, `DocumentUpdate`; operator: peer connect/disconnect, collection add/delete and replicator add/delete only. Assert operator query errors and writer read success. Embedded request identities, not proof of remote caller authentication, DAC or Vera enforcement.
- Owner creates `type Edit { path: String @immutable src: String spec: String note: String }` on each. Through `p2p_system().ops_for(&context)` call `add_collections(["Edit"])` on both, `connect_peer` from A to B, then `add_replicator` for the other's `peerID@address` on each (whole test collection, no filters). On A create three rows with distinct path labels `disjoint`, `same`, `hybrid`, each with `src:"x*2", spec:"4", note:"base"`. Check equality of IDs, fields and sorted `_version` CIDs on B before editing. Initial equality observed at 64.0 ms after the inserts in the main run.

Representative requests (substitute the returned ID and revision):

```graphql
mutation { update_Edit(docID:"ID", input:{src:"x*3",spec:"6"}) { _docID src spec _version { cid } } }
query { Edit { _docID path src spec note _version { cid } } }
query { _commits(docID:"ID",filter:{fieldName:{_eq:"_C"}}) { cid height } }
query { Edit(docID:"ID",cid:"CID") { src spec note } }
```

Issue both mutations before waiting for either response. Both nodes stayed connected. Each local response contained its own change, not its peer's. Each pair produced two distinct height-2 composite commits from a height-1 base, visible on **both** nodes. Query each saved CID independently: base and both edits returned the original field pairs on each side. `_version` here included historical ancestors; do not treat its list length as a count of conflicting tips or use the first item as a publication token.

| Case | A writes | B writes | Current read on both | Both local replies / further time to observe equality |
| --- | --- | --- | --- | ---: |
| Distinct fields | `src=x+x` | `spec=2->4` | `x+x`, `2->4` | 12.5 / 66.7 ms |
| Same field | `src=x*3` | `src=x*4` | `x*4`, original `4` | 12.8 / 72.6 ms |
| Two fields per mutation | `x*3`, `6` | `x*2+1`, `5` | **`x*2+1`, `6`** | 11.9 / 72.6 ms |

At input 2 the fixed arithmetic check returned 6 and 5 respectively for the proposals; each matched its own expected value. The combined row returned **5, expected 6**. The controller used a fixed mapping for those two expressions, not evaluation of arbitrary database code. An earlier control using `x*2+3`, `7` on B yielded that intact pair. The problem is possible, not inevitable. The [field CRDT rules](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/documents/crdt.md) specify priority then value bytes, not a wall-clock winner, transaction-wide winner or source merge. All timings are individual observations with process I/O and polling (45 ms between unsuccessful comparisons), not latency percentiles.

**Two representation controls on a fresh pair:**

1. Establish `a=1\nb=1` (actual LF) as `src` on both. A changes only the first line to `a=2`; B only the second to `b=2`. Both height-3 revisions were retrievable by CID on both nodes. The current text was `a=2\nb=1` on both after 84.8 ms of observation, **not** `a=2\nb=2`.
2. Instead of updating a shared document, simultaneously `add_Edit` the two valid source/test proposals with identical `path:"candidate"` and `note:"proposal"`. After 280 ms both nodes returned **two distinct document IDs**, both intact, both checks passing. Default enumeration order differed. `@immutable` on a path does not make it unique; this control did not enforce immutability of the other fields.

**Decision:** make proposals independently addressable and immutable, with the base revision, complete file-set digest, issuer and test evidence bound together. Separate path identity from proposal identity. Compare against the common base, merge nonoverlapping text explicitly, surface conflicting edits and rerun trusted tests on the exact proposed tree. Publish one reviewed revision conditionally; neither the first query row nor a converged mutable projection is a build approval.

## 10. Deployment and rollback

**Returning the source to A did not return the installed application to A.** To test a real rollback rather than an inventory change, install A, install a behaviorally different B, then explicitly deploy a rebuilt A. Use experiment 5's ID throughout. B changes only `*2` to `*3`. Run the installed plugin at every boundary, not just the preview or pack listing.

| Stage | Source run on 11 | Installed run on 11 |
|---|---:|---:|
| Build A | 22 | absent |
| Approve and install A | 22 | 22 |
| Write B, build B | 33 | 22 |
| Approve and install B | 33 | 33 |
| Write A back, before rebuilding | refused as stale | B still installed, checked after rebuild |
| Rebuild A, do not install | 22 | 33 |
| Preview again and install rebuilt A | 22 | 22 |
| Reopen same node | same source digest | 22 |

Each build reported one passed case. The weak zero test alone would have approved both programs; input 11 exposed their difference. Resubmitting B's old installation call after the edit was refused. The install receipt's artifact digest matched the reviewed candidate at each successful installation. A previous issuer's preview was also refused on a clean destination that had built the same source; its plugin was still absent until local approval. See the [upstream approval binding](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-tools/src/builtin/self_config/command/source/install.rs#L70-L91).

| Build | Source digest prefix | Artifact digest prefix | Archive digest prefix |
|---|---|---|---|
| A, first build | `382066de3e2a` | `696b017c7786` | `ce2b65aaf40a` |
| B | `73efdd4c96ed` | `b490f83d4060` | `b6222c959f7a` |
| A, restored on same node | `382066de3e2a` | `dbd362d5d631` | `78ba410d842f` |
| A, new recipient | `382066de3e2a` | `696b017c7786` | `ce2b65aaf40a` |

This was **behavioral recovery by rebuilding and reinstalling**, not byte-identical rollback or a claim about the cause of the different output digests. The plugin was pure and did not own a mutable business schema. No automatic data rollback, downstream agent wiring, in-flight calls, irreversible migrations or zero-downtime cutover were tested. Preserve the old executable bytes and their environment when exact rollback matters. Protect data migrations separately.

## 11. Offline development, reconnect and reconciliation

**Both disconnected writers made progress. Explicit bidirectional replay recovered every observed edit, including the losing versions, but repeated the invalid combination from experiment 9.** A dial from the wrong side of a deliberate disconnect failed. A short pause with subscriptions left intact behaved differently.

Use the same independent processes, permissions, schema and private PINC setup as experiment 9, fresh per run. Create three `Edit` rows named `offline`, `tie`, `aligned` with the same initial values. Wait for identical reads. Follow the [native sync distinction between connection, subscription and replay](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/p2p/sync.md):

1. On both peers `remove_replicator` for the other and `remove_collections(["Edit"])`; A calls `disconnect_peer` on B. Keep both nodes running. This is an intentional sync stop, not a simulated cable failure.
2. A creates `left`, B creates `right`. On `offline`, A writes `src:"x+x"`, B writes `spec:"2->4"`. On `tie`, A writes `x*3`, B writes `x*4`. On `aligned`, A writes `x*3` with `6`, B writes `x*2+1` with `5`. Read and save all versions locally. Each saw **four** rows, its own new row and none of the opposite changes. Requery after 2.25 seconds: both views unchanged and still different.
3. Resubscribe on both; have A reconnect to B. At a 320 ms observation before re-adding replicators the two views still differed, four rows each. This is a bounded negative control, not evidence that no other mechanism could recover them. Re-add both outbound replicators. Read until IDs, fields and sorted revision sets match, including every saved version. Inspect composite heights and fetch the old content by CID on **each** node.
4. Resolve the inconsistent `aligned` row explicitly on A with `update_Edit` setting `src:"x*3",spec:"6",note:"reviewed"`. Wait for identical reads on B, fetch both pre-resolution versions again and repeat the current read after another 300 ms. No controller copied records between stores.

| Fresh pair | Order of `tie` writes and replay registration | Reconnect | Result |
| --- | --- | --- | --- |
| Forward | A then B | A dials B | 5 matching rows after 92.5 ms from starting registration; reviewed row observed on both 85.1 ms after mutation reply |
| Reverse operations, same dialer | B then A | A dials B | 5 matching rows after 82.3 ms; reviewed row observed on both after 81.0 ms |
| Reverse dial, two fresh attempts | B then A writes | B dials A | Both failed before replay: `the peer closed during the handshake` |
| Both explicitly disconnected, one fresh attempt | B then A writes | B dials A | Same handshake failure |

The failed dials returned transport errors; the disposable driver's `unwrap` ended the attempt, not a database crash. The [PINC disconnect gate](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/database/pinc/src/disconnect_gate.rs#L1-L9) documents why direction matters: the disconnecting node blocks the peer until that node explicitly reconnects or names it in a replicator. The block is in memory, not durable revocation. A production client must respect operator intent rather than blindly retry in both directions.

**Both successful runs:** `left` and `right` survived; `offline` combined `x+x` and `2->4`; `tie` selected `x*4` even when A wrote last. `aligned` materialized `x*2+1`, `6` and failed the fixed input-2 check again. Each edited document had the height-1 base and two height-2 composites. Both candidate pairs were recoverable from both nodes, including after review. The repair added a height-3 composite, restored `x*3`, `6` on both and passed. This was a supervised choice of A's proposal, not automatic conflict detection, a conditional transaction, or proof of general semantic correctness.

**Paused-peer control:** leave the connection and both replicators intact. `SIGSTOP` only the private B child, confirm stopped with `waitpid(...,WUNTRACED)`, insert `extra` and make two sequential changes on A (`x+x`, then `2->4`). A served the four-row result through a 2.25 s hold. `SIGCONT` B; without re-registering anything, matching four-row state was observed after 92.8 ms. Both nodes returned the base, intermediate and final contents at heights 1, 2 and 3. This could include buffered delivery; it does not isolate a retry sweep. Bringing the isolated loopback link down was not permitted, so no packet-loss partition is claimed.

**Decision:** expose local, disconnected, replaying, converged and reviewed states separately. Keep the base, all proposals and a durable local outbox; on authorized reconnect compare revision coverage and bytes, not just connectivity or row count. Revalidate grants and tests before selecting a release. This measured same-host, in-memory synchronization and historical queries under local node permissions, not crash/restart durability, long-term history retention, physical-device networking, cross-node policy equivalence, Gents installation, Bay writer fencing or offline ownership transfer.

## 12. One end-to-end Source Network demonstration

**One continuous run carried the actual document-built application from the author through Bay and a separate DefraDB.rs node into a second Gents identity, then back out to a Git tree.** This was not a collage of successful measurements. A trusted disposable controller connected real components. It did not use an autonomous model or a production Bay deployment command.

```mermaid
sequenceDiagram
    participant A as Gents author
    participant H as Lab controller
    participant B as Bay data Draft
    participant D as DefraDB.rs
    participant R as Gents recipient
    A->>H: Verified source, test and build references
    H->>B: Upload pinned BWF and checkpoint
    B-->>H: Verified point and separately read Draft bytes
    H->>D: Authorized write of the exact envelope
    D-->>H: Authorized query returns one record
    H->>H: Check external pin and profile
    H->>R: Source and test, no deployment authority
    R-->>H: Fresh local build and test result
    H->>R: Approve local preview, invoke installed app
    R-->>H: Result 22 and exported source for Git
```

1. Start an independent Bay Process Draft for Gents. Send experiment 5's source build request. Require a verified build, dry-run result 22 and no installation on the publisher. Fetch both documents, recompute each file hash, and retain the node's source, build, archive and receipt references. Publisher source digest `382066de3e2a393b31860d6b6fa866ae7acc3f76d3f7ea428a855e72db01cc4f`.
2. Use the [Rust profile](../../tools/programmable/bwf/PROFILE.md) on the private two-file host export, check it with the [independent reader](../../tools/programmable/reader.py), then unpack. Enroll that materialization as a separate offline Bay Draft. Upload the **919-byte** envelope, create and verify a manual checkpoint, and confirm Gents header and files still match. Close the author. Read the current Draft back via a new adapter session; require the same head and the external envelope pin. Do not give a guest the Bay registry.
3. Inside another network namespace start the [private catalog node](../../crates/bay-catalog/fixtures/private-defra.rs) used in experiment 4. Put the actual envelope in `record` as standard Base64, event `release`, workspace `app`, ordinal `1`, audience `lab`. The synthetic `query` principal's write failed, `rebuild` inserted it, `outsider` could not query, and `query` fetched exactly one result. All four responses were HTTP 200; the controller checked GraphQL results. Decode the returned bytes, require the same **919 bytes** and SHA-256, parse the independent profile and compare historical evidence. The transfer used a disposable schema mapping and separately provisioned node principals, not a shared agent identity or an automatic ACP translation.
4. Pass **only the database-returned source and test** as documents to a freshly initialized Gents node. Require a different issuer, new verified build receipt, same source digest, successful local test and dry-run output 22. Confirm installed invocation fails before deployment. The source-only BWF granted no installation rights. A separate operator step submitted this recipient's own preview, checked the install receipt and invoked the real installed plugin. It returned `{"n":22}`. Only `node.py` appeared in the recipient work directory.
5. Fetch both recipient files again, compare them byte-for-byte to the initial strings, and write their blobs into a new Git index using experiment 3's method. `git write-tree` returned **`10c7a18c19d31110a6d3a9d19474028d083cc288`**, exactly the independent Git control. No commit ancestry, remote push, ambient Git access or third-party credentials were needed.

This establishes **application-level interoperability**, not a production distributed transaction. The managed runtime was Gents' embedded Afterburner, not an external `.afb` imported directly from BWF. The two Gents homes had no application checkout, but the trusted host used temporary files for the packer, checkpoint and Git export. The database was in-memory, and there was no PINC link in this particular path; experiments 9 and 11 test PINC separately. No production schema, cross-device ownership handoff, external Vera, long-lived revocation or model quality is implied.
