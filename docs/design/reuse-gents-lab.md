# Gents reuse: package portability, typed source access and evaluation providers

[All twelve experiments](ecosystem-reuse.md) · [Earlier package study](workspace-stack-lab.md#2-what-gents-can-install-and-actually-execute) · [Existing private executor](../../tools/gents/README.md)

**2026-12-19 · Linux x86-64 · disposable research only.** These are fresh runs, not a product interface or a compatibility claim for all packages.

| Experiment | What worked | What did not follow |
| --- | --- | --- |
| 4 | One **byte-identical 877-byte `.afb`** returned the right answer on 4/4 inputs in both Burn and Gents. | Burn's ordinary compiled JS package passed 4/4 in Gents but trapped 4/4 in `burn run`. The filename is not an ABI. |
| 5 | A Rust caller read signed source rows, recomputed the source digest, exported, tested, built, installed, ran and removed a plugin **without a chat turn**. | This was an existing workspace. Creating it still used the lab fixture. A generic write preview was refused. Rebuilding the export did **not** reproduce the attested artifact. |
| 11 | One Rust provider interface drove both a real local child and a real Bay Process Trial through three Gents server generations each. | This worked outside the full evaluator. Stock rc8 has no registration point for that factory; it rejected `--executor bay`. No grading run or model was needed. |

## Setup and pins

Fresh private homes, isolated environment (`env -i`), synthetic identities, no personal accounts, paid services, external model or registry. Use a new private `.build/` directory for each run. For the standalone experiments use `bwrap --unshare-all --die-with-parent`, private `/tmp` on tmpfs, `/proc`, `/dev`, read-only `/usr` and tool binaries, `/bin` → `usr/bin`, `/lib` and `/lib64` → `usr/lib`, only the disposable directory writable at `/work`, `PATH=/tools:/usr/bin`, `HOME=/work/home`, `RAYON_NUM_THREADS=1`, `TOKIO_WORKER_THREADS=1`. Only `lo` was present. For repeated cases copy a **stopped** fixture home to `/tmp/home` and use that as HOME. The Bay controller instead ran on the host with its own private registry, `--network off` for the guest, and a loopback relay for the signed client. No model grants.

Run inside `systemd-run --user --scope -q -p CPUQuota=150% -p MemoryMax=3G -p MemorySwapMax=0 -p TasksMax=256 -- env -i …`; use one build job. The initial resource check found 16 GiB available, 1.6 TiB disk free and memory full PSI avg10 0.00. Pressure rose during the study; hold new workloads at memory full avg10 ≥ 1 or available memory < 5 GiB. One dual-target launch was deferred at 2.78 and admitted at 0.19. Admission checks are not a continuous guarantee: full avg10 later reached 1.24 during the Trial. No fleet load, timing claims or full Gents rebuild. Python 3.14.10, Bubblewrap 0.13.1, GNU tar 1.35, zstd 1.6.0, Clang and LLD 23.1.5.

| Input | SHA-256 or exact pin |
| --- | --- |
| [Gents release](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8) `gents runtime version` | `1.0.0-rc8`, `56699e38c91eed831fa471f03804641462c07bdf`; executable `edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72` |
| [Tagged source tarball](https://codeload.github.com/gents-ai/gents/tar.gz/refs/tags/v1.0.0-rc8) | `218ac8fcc8ee7290c1a3638d5583c8123929bfd9bd78a531aa82ba96cb4f12c1`; prepared checkout Cargo.lock `3d498beb2fda3741d4a182662ffd1260bc149da466476562420a376b0a8e564a`, Afterburner git `3b05159f6945331919cc90e026759225fbb6d44e` |
| Cached patched `full-check/debug/gents` (CLI comparison only) | `ee210738daf03660c0422bf54083f0e722155f8ac69c3327fba35fc3fa647b81`; self-reported `a72227ed24a3ac888038af3db4c27d94e3b703c9-dirty`, **not** the release executable; both reported rustc 1.100.0 |
| [Burn 0.3.4](https://github.com/afterburner-sh/afterburner/releases/tag/v0.3.4) / [Javy 8.1.1](https://github.com/bytecodealliance/javy/releases/tag/v8.1.1) | `83f55281a7dba585916a064fc01d20b3b5c195d4814e0bbc4d9c6836f4c79422` / `b139108d434a0ccb658a7b83e5e82f6945c6e4c26f25fd74cb4a3ac681bb3fa6` |
| Bay 0.1.0 Rust preview / [host protocol](../../scripts/rust-adapter.py) | `52482867714bc843b25056e77171b003adb4e1dbcdb00bd2cb151d376b1f9822` / `941b6e7418ed3e3b435154275079fbb4e6926ff913bd83f54ddda812036f4107` |

For 5 and 11 use standalone rustc 1.85.1 (`4eb161250`) with `--edition=2021 -C codegen-units=1 -L dependency=DEPS` and `--extern name=DEPS/libname-HASH.rlib` (`.so` for `async_trait`). Reused the `pinned/node-check/target/debug/deps` cache from the [narrow harness](../../tools/gents/qualify.py), **not** a full set of linked Gents libraries. Lock SHA-256 `7140d7959b5708d94f1297f2cf2169a3ad3e84e1cf530de67d7c1d9925baa61a`; serde 1.0.230 with derive, serde_json 1.0.157; for 11 add async-trait 0.1.92, futures 0.3.34, tokio 1.54.2 and thiserror 2.0.21. These are repeat protocols for discarded probes.

## 4. Which exact package can run in both places?

The **same archive**, not equivalent source, went to both consumers. Initialize the private home with `gents init --node-name lab --model-name fixture --inference-url http://127.0.0.1:18333/v1 --openai-wire-api chat-completions --no-default-packs`. No model server is required for this experiment.

### Positive control: one command with two input transports

`burn init dual --namespace lab --name dual --lang c`. Keep the generated `afb.toml` and sealed `manifold.json`. Use the following exact `dual/source/main.c`, LF terminated (937 bytes, `c6548f2da3aa81796b255da67242f48104b240a5429794f7d88e653a7deca25b`). This is a **fixture** for one compact seven-byte input, one digit, one read, no general JSON parser. It doubles the digit, using stdin when available and the last argument otherwise.

```c
typedef unsigned U;
typedef struct { char *p; U n; } Buf;
#define WASI(f) __attribute__((import_module("wasi_snapshot_preview1"),import_name(#f))) int f
WASI(fd_read)(U,Buf*,U,U*);
WASI(fd_write)(U,Buf*,U,U*);
WASI(args_sizes_get)(U*,U*);
WASI(args_get)(char**,char*);
void _start(void) {
    char data[256], *args[8], *input=data;
    U n=0, count=0, size=0;
    Buf b={data,sizeof data};
    if (fd_read(0,&b,1,&n) || !n) {
        if (args_sizes_get(&count,&size) || count<2 || count>8 || size>256 || args_get(args,data)) return;
        input=args[count-1];
        n=0;
        while(input[n]) ++n;
    }
    if (n!=7 || input[0]!='{' || input[1]!='"' || input[2]!='n' || input[3]!='"' || input[4]!=':' || input[5]<'0' || input[5]>'9' || input[6]!='}') return;
    U x=(input[5]-'0')*2;
    char out[]="{\"n\":00}";
    b.p=out;
    b.n= x<10 ? 7 : 8;
    out[5]='1'; out[b.n-2]='0'+x%10; out[b.n-1]='}';
    fd_write(1,&b,1,&n);
}
```

Cross-compile **once** without a sysroot. This was a manually assembled command package, **not** `burn compile` for C. The manifest entry identifies the source, but the package carries only metadata and compiled code. Use file modes `0644` for the first two members, `0755` for the third.

```sh
clang --target=wasm32-wasip1 -nostdlib -Oz -Wl,--export=_start -Wl,--strip-all \
  -o main.wasm dual/source/main.c
mkdir -p pkg/precompiled/wasm32-wasip1
cp main.wasm pkg/precompiled/wasm32-wasip1/
cp dual/afb.toml dual/manifold.json pkg/
printf 'target = "wasm32-wasip1"\n' >>pkg/afb.toml
(cd pkg && tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 \
  -cf - afb.toml manifold.json precompiled/wasm32-wasip1/main.wasm) | zstd -q -o dual.afb
```

The 708-byte WASI member hashed to `d42e6fd1431cc50640489bc74d47d057be5e99686cd79ff8b3627a8e1d91086a`. The archive hashed to `00368e3191864195b337442ed498b367e060784f9f27a49e239a57436c0d993d`.

### Matched negative control and consumer protocol

`burn init double --namespace lab --name double --lang js`; set `double/source/main.js` to `module.exports = (input) => ({ n: input.n * 2 });` plus one LF. Run `burn --sandbox compile double -o d.afb </dev/null`. The 411,957-byte result hashed to `347dfb39929c1b16370df0b3c3c23705ac0506362185187bb51fa2962ff84f25`, with `source/main.js`, plain, batch and columnar targets. Plain WASI member `86a12a932dc408067e14231f90ec77a77ae9f68a6a06c9258d19cc1f8affe68a`. Pin the actual result; do not assume deterministic recompilation.

For each `NAME=dual` or `double`, use [this manifest shape](workspace-stack-lab.md#repeat-the-external-package-test), substituting `NAME` for the pack, plugin and artifact basename, language `c` or `js`, description `Double a number` for both, and the generated sealed manifold. `README.md` was `# NAME\n\n## Configuration\nNone.\n\n## Usage\nDouble a number.\n` with actual newlines. Copy the **unchanged** candidate to `DIR/plugins/NAME.afb`. `gents config pack check DIR` reported no problems. `gents config pack install DIR --home "$HOME/.gents" --preview` reported `authority: []`, `would_write: false`; repeat with `--expect-digest` and the preview's pack digest instead of `--preview`. Observed pack digests, respectively `3bfa50ccb2ae71b7f8bc4553231c4de2c28f9c2d8efdd59704f9771dc918d893` and `7ba2752bd9df733178bc93197a5684ccb3c6b2effc9b90fcab9270057b3f0bc6`. Installed plugin digests matched the input `.afb` hashes. Compared the copies byte-for-byte after execution. Removed each plugin with `gents config pack plugin remove lab/NAME`; both returned the matching plugin bytes in the removal report and retained nothing.

Run each vector with `x` equal to `{"n":0}`, `{"n":2}`, `{"n":7}`, `{"n":9}` in that order. Compare parsed objects, not JSON whitespace.

| Actual invocation | Observed `n` or failure |
| --- | --- |
| `burn --sandbox run dual.afb "$x" </dev/null` | 0, 4, 14, 18 |
| `gents config pack plugin run lab/dual --input "$x"` | 0, 4, 14, 18 |
| `printf '%s\n' "$x" \| burn --sandbox run d.afb` | Four exit 1, WASM `unreachable` traps |
| `gents config pack plugin run lab/double --input "$x"` | 0, 4, 14, 18 |

The [Burn command runner](https://github.com/afterburner-sh/afterburner/blob/v0.3.4/crates/afterburner/src/cli/run.rs#L265-L325) passes arguments but no command stdin; the Gents plugin CLI documents canonical JSON on stdin. The C transport adaptation is **inside the same executable**. This is not evidence of transparent JS portability, equivalent ambient capabilities or interoperability for arbitrary WASM. Require an explicit target, argument contract, exact bytes, local review and an actual consumer test. Don't retry failed managed execution through a shell.

## 5. How much source access works without chat?

**Fixture creation only:** use a fresh copy of the initialized home and [the existing guest fixture](../../tools/programmable/node.py) (`d837dc513bc21e7dbecbf97fe92e5d55f8ba62c69cf9a355d77fb0378025a63d`) in the private namespace. Feed one line, then EOF:

```json
{"calls":[{"argv":["source","build","double"],"set":{"kind":"plugin","spec":{"language":"js"},"files":{"src/main.js":"module.exports = (input) => ({ n: input.n * 2 });","tests/two.json":"{\"input\":{\"n\":2},\"expect\":{\"n\":4}}"}}}]}
```

Unlike experiment 4 the entry has **no trailing newline**. One scripted local completion turn created a verified build, one test passed, none failed. Stop the fixture and server. In a new offline namespace use only the stopped home, stock CLI, typed reader and hashing tool. No `gents -p`, model endpoint service, `--graphql`, runtime server process started by the driver, or database-file reads in the adapter. The seed response was a comparison oracle, not the source of the file or receipt rows.

### Repeat the typed read and export

The disposable Rust probe deserialized `Response<T> { collection, results: Vec<T>, returned_count, truncated }` with separate `Workspace`, `File`, `Receipt` and `Signer { created, latest, unsigned, writers }` types. Use this fixed query shape once per row group, with **one** `--field` per listed field:

```sh
gents utils data query find --collection "$type" --allow-collection "$type" \
  --filter "$filter" --limit 3 --signer --field …
```

| Type | Filter | Typed fields in addition to `_signer` |
| --- | --- | --- |
| `SourceWorkspace` | `{"workspace_id":{"_eq":"double"}}` | `_docID workspace_id node_did kind spec file_count membership_rev` |
| `SourceFile` | `{"_workspaceID":{"_eq":"HEADER_DOC_ID"}}` | `_workspaceID path text` |
| `SourceReceipt` | Same parent document ID | `_workspaceID phase outcome source_digest archive_digest artifact_digest receipt_id` |

Reject a truncated envelope, wrong collection/count, three or more rows in any response, wrong parent, unsigned records, unexpected paths or additional signers. Require 1 header, 2 files, 1 verified build receipt. Observed membership revision 2 and file count 2. Both files and header reported the same single creator/latest writer, the receipt only the header's node DID. This is **signer consistency**, not independent proof of registered ownership. In this private single-node fixture the header itself supplied the node DID. A production client must bind a trusted node/tenant, authenticate the caller, check receipt ownership and handle multiple attempts. Do not trust arbitrary rows just because they name a workspace.

Sort paths, hash the exact UTF-8 text as `sha256:<hex>`, then SHA-256 the compact sorted-key JSON `{"files":[{"hash":"…","path":"src/main.js"},{"hash":"…","path":"tests/two.json"}],"kind":"plugin","spec":{"language":"js"}}` ([digest definition](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-documents/src/source_workspace/digest.rs)). Computed, stored and seeded source digest all agreed: `9b0b85ca161f0a17f709de4b891e9c58e9e20d01d42f3d6d6e9ff6f6191bc7c8`. Receipt ID `sha256:718c06c25aa483e87c39b08aa5e77209b8bb22a6ae7438d1a63a07a4b9840fca` is run-specific.

```sh
gents config pack export double --source double --namespace node --out /tmp/project
gents config pack test /tmp/project
gents config pack build /tmp/project --out /tmp/new.pack
gents config pack verify /tmp/new.pack
gents config pack install /tmp/new.pack --home "$HOME/.gents" --preview
# Review the coordinate, empty authority, plugin and digest before continuing.
gents config pack install /tmp/new.pack --home "$HOME/.gents" --expect-digest "$preview_digest"
gents config pack plugin run node/double --input '{"n":-3}'
gents config pack plugin remove node/double
```

Export selected only `SourceWorkspace/double`; `check.unbuilt` contained `double`. The file list named a future `.afb`, **not** an already built artifact. The probe compared `plugins/double/source/main.js` and `plugins/double/tests/two.json` to the typed file bytes. Test passed 1/1. The test, build, verify and install-preview pack digests agreed; installed plugin digest matched the newly hashed `.afb`. The call returned `{"n":-6}`. Editing only the exported multiplier to 3 and running `pack test` again exited 1: `two.json: returned {"n":6} instead of {"n":4}`. Requerying the original path by parent and path returned the unchanged doubling source.

### Why a rebuild is not receipt recovery

For a **separate diagnostic**, inspect only the synthetic fixture's closed `scratch/source/HEADER_DOC_ID/sealed/ARCHIVE_HEX.pack` named by the receipt. This is internal storage, **not** an API. Hash the bytes and compare with the receipt before use. Run `pack verify`, extract just `plugins/double.afb` with `tar -xOf`, compare its SHA-256 to the receipt and inspect its four members with `tar --zstd -xOf`. Repeat for the exported rebuild. In a fresh home copy, preview, install the original sealed pack with its **preview** digest, run the same `-3` input and remove. That also returned `-6`, with the original plugin digest. Neither `.afb` ran in `burn --sandbox run FILE.afb '{"n":2}'`: both lacked the WASI command entry.

| SHA-256, prefix `sha256:` omitted | Original attested build | Rebuilt `node/double` export |
| --- | --- | --- |
| Raw `.pack` file (`archive_digest` for original) | `1ad7e678783bc75e14e2800eb591a4b895a9993e4ae73b64a05e14d5af8ccbe4` | `a5bfb014c65935efcaa7cff9459e10d34a8a81d99a4800e42217ac15958df0af` |
| Pack content digest (`verify`/preview) | `08f940467bdaec1d7a1aaf7bafbe9285dba4d900b7922dc723f5daae6ed77c5c` | `fa8fe5d2ab1b005f968e8f769703e4378fb07fcf5107debfdbfd6a661ca24cae` |
| Plugin `.afb` (`artifact_digest` for original) | `a6a56dffe394555efa3bbf546b350d8fea367898724c440fb207c93e70cb5561` | `fa0057982a4d9ec9376d5268a096a5d3d018b44ed329b57cced3ba4d62900141` |

The two `.afb` files had **identical** JS entry (`5c12e6a8…`), sealed manifold (`ccfac56a…`) and 639-byte `precompiled/quickjs/bundle.js` (`8003827c…`). Both used `afterburner-quickjs-wasm`. But `afb.toml` changed from format 1.3, runtime min 0.3.4, description `double tool.` to 1.0, min 0.1.0, no description. Equal code did not imply equal release metadata. Use the [pack content digest](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-pack/src/pack/archive/format.rs#L209-L236) for install review, not the sealed file hash. Comparing one kind of digest with the other would also be wrong even on a single unchanged pack.

### Limits and decision

- `gents config source --help` exited 2, unrecognized. `pack export absent --source missing …` exited 1: not on this node or not readable. `utils data write --allow-collection SourceFile --call` with `argv:["preview","update"]`, options `collection:SourceFile`, parent and path equality filters, `max_targets:1` and replacement `input.text` exited 1: **“SourceFile is Gents-managed; use config or its runtime owner”**. No apply was attempted. The CLI accepted `argv:["help","update"]`, not the `help,mutate,update` spelling suggested by the help text.
- This was a bounded two-text-file profile with one receipt, not binary handling, paging (the query CLI caps string fields at 2,000 bytes), delegation, concurrent snapshots or a generic workspace exporter. Three CLI reads and export are separate operations. [Existing-file edits do not advance membership revision](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-documents/src/source_workspace/store.rs); that number cannot guard content replacement.
- **Reuse now:** typed, bounded inspection of an already authorized workspace and explicit pack export/test/deployment. **Request upstream:** one authenticated snapshot with content revision, files and owner-checked receipts; conditional edit/build; fetch the exact approved sealed artifact; preview/install, dry-run/invoke and rollback with durable results. Do not replace the source owner with raw document writes, expose its scratch paths, or treat pack removal as transactional rollback. A fresh build needs fresh review.

## 11. Can a generic provider run real Gents nodes?

**Yes for lifecycle and mapping, not yet as a stock evaluator extension.** `gents utils eval run --executor bay --scope dedicated` rejected `bay` (choices `child-process`, `in-process`). The cached patched executable accepted the value and stopped on missing `--cell` and definition. This parser control did not run a grade. The following is a separate real execution test using the release server.

### Repeat the factory experiment

1. Use the [prepared rc8 checkout](../../tools/gents/prepare.py) and [qualification harness](../../tools/gents/qualify.py) (`7cabb2479bb62c6f1bd09fa4ae81a2342102009d43c3d414ba8d04b7b7db575c`). The [private patch](../../tools/gents/rc8.patch) SHA-256 was `36969dba0a575ec120458dbcf2738356e05429dc4d51c4d5cc8fc6935bdd0a55`. As in `build()`, take the actual `ClusterError` and [NodeControl](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-eval/src/runner/cluster/mod.rs#L204-L245) slices from `cluster/mod.rs` (prepared file `b9872030f7656be8ed31768c9fc1fc4039faf3fabcfa8a15f2571ac634154364`), include the prepared [bay.rs](../../tools/gents/bay.rs) (`f91d52aeb25666fb8c0cbcc280dbd4219c50f0eb1622db6feb0ed768e4a9bed7`) and its [node.py](../../tools/gents/node.py) (`09591d8fc10542d0118eaf24d98c94cb4d0d3acc455ce37234728d553224b50c`). In a disposable copy replace the final `check.rs` include with a provider harness, not a change to Gents. Link as above. Run sequentially on a current-thread Tokio runtime.
2. The tested interface was `Request { did, home, workspace, cli, count, pooled }`, `Running { control: Box<dyn NodeControl>, capture: PathBuf, guest: PathBuf }`; an `async_trait` provider exposed `guest(&Request) -> PathBuf` **before** preparation and `start(&Request) -> Result<Running, ClusterError>`. The same `provision(&dyn Provider, …)` refused pooled or `count != 1` before spawn. The harness chose the implementation once; the lifecycle consumer used the returned trait object. Two adapter refusals per backend (pooled one, dedicated two) preceded the successful dedicated single. These are prototype restrictions, not native Gents placement results.
3. **Direct**: in a private Bubblewrap namespace initialize as in 4, now with `--tool-root /tmp/workspace` and `fixture` containing `synthetic` without LF. Use the new home and default agent DID. Return the workspace as both paths. The local test implementation (not Gents' stock child executor) held `std::process::Child` under a mutex, launched `gents runtime server --http-addr 127.0.0.1 --http-port PORT --p2p-transport none --store-memory desktop --bash-mode off --home /tmp/home/.gents --tool-root /tmp/workspace`, chose a fresh ephemeral port on restart and parsed at most 64 KiB of readiness JSON. Require `serving`, expected DID and GraphQL URL; consult the reported event-source reconciliation and error fields. Kill and reap on forced stop or live drop; SIGINT and wait for success on graceful stop. **Negative control:** reusing initialization with no published tool root failed startup for `/tmp/workspace` with “not published as a WorkspaceRoot”. Publishing it at initialization fixed the run.
4. **Trial**: in a short private `.build/gXXXXX` directory on one filesystem use `exercise(base, provider_binary, bay, stock_gents)` from `qualify.py`, **only through the first normal disposal assertion**, no `--model` or unsafe-output section. Short paths matter for the Unix socket. This runs `bay init`, enrolls an offline template with `empty/` and pinned `--gents-binary`, initializes the stopped synthetic node inside the Draft with published root `/work/repo`, separates its signing client, and previews `trial create --path empty --tool gents --ttl 600 -n`. Use its plan ID in the host-only spec. The Trial provider returns `/work/repo` for guest mapping and wraps `BayNodeControl::spawn(spec, home, workspace, did)` with `capture = control.project()`. The helper stages the two stopped roots, relays loopback traffic, records receipts, returns closed roots and disposes. The evaluator-side signing client never becomes the guest home. `qwen` here is only the helper's configured model name; no model calls or model route.
5. **Same consumer**: require matching planned/reported guest path, host capture equal to guest only for Direct, correct marker, running state, no P2P peer, reconciled event sources. Call `gents config agent list --output json --home CLIENT --graphql CURRENT_URL` and require the expected agent DID. Kill, await exit, require stopped/not ready and read the marker again. Restart, require a changed URL and stable DID, query again. Gracefully shut down and require the returned home data directory and workspace marker. Restart once more, require the returned URL equals the current URL, query again, then drop the live control. The local version was deliberately sequential, with an outer timeout, not a production async supervisor.

### Observations and upstream boundary

Both completed all three signed queries and lifecycle transitions. For Trial `5aaad60a-a292-4946-8c7d-26693d698c0f` the host saw three distinct operations on generation 1 of one target: `exited` code **137**, `exited` code **0**, then **`cancelled`** with no code. The harness required a retired receipt, absence of the live Trial, empty `bay trial list`, recovered store and unchanged marker. Direct had no Bay receipts. The two setups used independent disposable identities, not shared homes. There was no attempt to validate a real user's session, pooled operation or multi-node scheduling.

**Decision:** keep the existing lifecycle trait. Add a provider factory around [host-driven provisioning](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-eval/src/runner/embedded/executor/host_driven.rs), not just a callback after startup. Resolve guest home and tool root before publishing grants, keep the capture path separate, and return endpoint/identity, readiness, restart, cancellation and explicit cleanup evidence. The unpublished-root failure is why paths cannot be inferred afterwards. Gents should retain subjects, identities, evaluator signing, stage semantics, evidence and grading. Bay owns local admission, isolation, mapping and disposal. The factory removed backend branching from the small lifecycle consumer; it did **not** eliminate the private helper or patch the full evaluator. Native factory selection, host-to-runtime grant translation through a real stage, uncertain cleanup and full grader equivalence still need upstream qualification.
