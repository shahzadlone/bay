# Programmable workspaces: ten integration experiments

[Approved design](programmable-workspaces.md) · [Rust support](../reference/rust.md) · [Acceptance record](../acceptance.md#programmable-workspace-qualification)

**Result:** a real Gents source plugin traveled through an experimental inventory, an offline Bay Draft, two Trials and a second node. A separately tested JavaScript broker requested real Bay operations. Protected semantic retrieval returned the right answers but did not use the vector index. These were **separate controlled runs**, not a shipped SDK or a production end-to-end pipeline.

**Follow-up:** the [runnable joint prototype](../../tools/programmable/README.md) now connects a Rust profile, Gents and the host gate in one workflow. Its matched timing controls are separate from experiment 10. The ten original studies below used disposable probes.

## Setup and evidence boundary

- Linux x86-64; optimized Bay binary SHA-256 `04a1ea4b0141974fc9d0f9e3105397ab631261a131f83575f42b5862bf69a995`. Private temporary directories, isolated homes and `BAY_HOME` registries, offline Process Drafts and Bubblewrap namespaces. The source, transfer and Gents control used tmpfs. Do not use a real user home, key, model subscription, registry or running service. Disposable nodes, archives, models and probes were removed. This is a repeat protocol, not a checked-in runner.
- [Gents 1.0.0-rc8](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8), build `56699e38c91eed831fa471f03804641462c07bdf`, Linux executable SHA-256 `edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72`. The [source guide](https://github.com/gents-ai/gents/blob/98d2582cba4d4c0d81717733f86bbf68dbc2fbd2/crates/gents-tools/src/builtin/self_config/command/source/help.rs#L17-L39) is a design reference at a different revision. `source` here is an agent `config` tool operation, **not** a `gents config source` shell command.
- Initialize fresh nodes with `gents init --node-name lab --model-name fixture --inference-url http://127.0.0.1:18333/v1 --openai-wire-api chat-completions --no-default-packs`. Use `gents server --http-addr 127.0.0.1 --http-port 9191 --p2p-transport none --store-memory desktop --bash-mode off` inside each private namespace. Wait for serving and a runnable agent. A deterministic loopback driver advertised the fixture at `/v1/models`, supplied scripted `config` tool calls over streaming chat completions to `gents -p`, and collected actual tool responses. Model discovery is required; a POST-only driver left the backend unavailable. No model reasoning, grading or external API. Gents itself stored, built, tested, previewed, installed and ran the plugin.
- The application was `double`, kind `plugin`, spec `{"language":"js"}`. The two UTF-8 values below had **no trailing newline** in the Gents test. `src/main.js` was 49 bytes and `tests/two.json` was 34. Independent managed-runtime controls used LF-terminated files and a different module name; do not equate their hashes.

```json
{"argv":["source","build"],"target_id":"double","set":{"kind":"plugin","spec":{"language":"js"},"files":{"src/main.js":"module.exports = (input) => ({ n: input.n * 2 });","tests/two.json":"{\"input\":{\"n\":2},\"expect\":{\"n\":4}}"}}}
```

## 1. Create, edit, build and verify in Gents

Read `source get double`, `source file read` for both paths, `source build double`, `source run double` with input `{"n":2}`, and `source preview install double`. Check `verified:true`, one passing case, the sealed artifact digest, source digest and build receipt. The dry run returned `{"n":4}`, `installed:false`, `writes_applied:false`. A dry run is not a live execution receipt.

Change `* 2` to `* 3` with `source file write`. Submit the previous preview's `apply_with`: **nothing installed** because the source changed. Rebuild: one of one cases failed (6 instead of 4); preview rejected `cases_failed`. Change to `input.n + input.n` (revision B), rebuild, preview again and submit that preview's exact `apply_with`. The install committed `node/double` with a separate install receipt linked to the winning build. No automatic wiring to another agent.

## 2. Request Bay operations from managed JavaScript

[Burn 0.3.4 GNU/Linux](https://github.com/afterburner-sh/afterburner/releases/tag/v0.3.4) release archive SHA-256 `9b126fdb985fc0dcbde203878fde19174d11e28bd5bec6e5c4840e8ed7992b1b`, executable `83f55281a7dba585916a064fc01d20b3b5c195d4814e0bbc4d9c6836f4c79422`. Python 3.14.10, Bubblewrap 0.13.1. Stage the checked module through `bay exec` from an offline Draft. Invoke `burn --sandbox --permission --mode wasm --timeout 1200 --allow-fs-read /work` with only the driver and module mounted read-only there. No host shell, Draft mount, controller endpoint, Bay registry, inherited account or network. A sealed invocation without the read grant could not load the module.

The experimental package made four fresh calls: request `ws.read('tests/two.json')`, submit `ws.write('result.json', double(input))`, request `ws.checkpoint('double')`, then consume the verified point ID. One-line stdout requests and JSON argv responses carried synthetic data only. A host Python broker checked exact schema, per-run random grant, sequence, fixed paths and label, expected result, UUID, generation, stopped offline Process state and unchanged head. The host alone ran fixed Bay operations: no-follow read, exclusive output creation, readback, manual checkpoint and `checkpoint verify`. Validate the tree, parent and label, reopen independently, check original, unrelated and sibling files. Account for the normal stop point even after a read using `bay exec`.

**13/13 broker denials with unchanged head:** unrelated path, traversal, arbitrary execution, target override, premature checkpoint, revoked grant, different grant, stale head, replayed read, invalid output, source overwrite, changed label and replayed checkpoint. Direct JS attempts to read a synthetic sibling or `/controller`, write `/tmp` or launch `true` failed. Dummy environment and `BAY_HOME` were absent. This tests the combined controls, not directional Burn flags or fuel guarantees. It does not prove atomic check-and-act, durable replay prevention, bounded streaming, a resident plugin or the embedded Gents API. See the [earlier Burn comparison](../acceptance.md#afterburner-and-process-comparison).

## 3. Round-trip a BWF inventory

Encode a **lab-only** `bwf-lab-0` JSON record: random lineage UUID, source ID, kind, spec, tags, source digest, reported path/byte/hash list, file text by path, issuing DID, selected build receipt and required features `source.plugin.js` and `tests.json`. Sorted keys and compact separators yielded 1,209 bytes. Retain the expected SHA-256 outside the imported data. Reject truncation and a changed multiplier before decoding; require the exact two paths, byte lengths and content hashes, a verified receipt linked to the source, and the expected features. Decode and compare the complete plugin input to the original. Validate again after the encrypted transfer in experiment 9.

| Identity (SHA-256 prefixes) | Source | Artifact | Archive |
| --- | --- | --- | --- |
| A first build | `9b0b85ca161f` | `a6a56dffe394` | `1ad7e678783b` |
| A on fresh recipient | `9b0b85ca161f` | `a6a56dffe394` | `1ad7e678783b` |
| A rebuilt after restoring over B | `9b0b85ca161f` | `667e85a6c51c` | `81932b824151` |
| B under `double` | `0bd54f6231ae` | `f2ba00af99a8` | `ba22e5df6a0e` |
| B under `left` | `0bd54f6231ae` | `0fb9800922d9` | `970b13969cfb` |

Three more A rebuilds on the restored node repeated the new artifact with distinct receipt IDs. The pilot did not isolate the cause of the change. **Identical source does not select a unique build.** Store the issuer, source, artifact, archive and receipt identities separately. The external digest and known fixture receipt are controls, not a general cross-node signature verifier or a canonical BWF v1 parser.

## 4. Materialize a Draft and return a reviewed edit

Write the two verified source files and inert `inventory.json` to an operator-owned temporary folder. Run `bay enroll app --from DIR --quiesced --network off --yes`. Check the stopped manifest. Leave the original and its inventory as the base, not a writable replica. After experiment 7, import the selected top-level result, checkpoint `pre-reconcile`, check the old bytes and replace only the private Draft's `src/main.js`. The original still contained A and no result file.

On the recipient, read the current Gents source digest and file, match A, write the reviewed B bytes, rebuild and dry-run. The new source digest matched the selected Trial; the output was 4. No recipient plugin was installed. The old base no longer matched. This used a **sequential, supervised** comparison and write, not an atomic concurrent merge or a shipped document Apply. A production adapter needs revision-conditional publication and independent conflict/undo tests.

## 5. Restore source without rolling back deployment

After installing B, save `gents config pack plugin list` and the Gents install receipt. Restore A's original text from the inventory. `build_current` was false before rebuilding. After rebuilding, the entire installed plugin listing and B install receipt were unchanged. Check the actual behavior, not just the listing: with `{"n":"2"}`, the installed `gents config pack plugin run node/double` returned the string `"22"`; restored source via `source run` returned the number `4`.

On the second node, add `tests/string.json` expecting numeric 4 for the string input. B failed one of two cases and became ineligible for installation. A passed both. The first numeric test alone could not distinguish them. **Verified means the stated tests passed**, not semantic equivalence or authorization to deploy. No production data or account restore was attempted.

## 6. Search approved content with local embeddings

Use the [pinned DefraDB.rs revision](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf) native + HTTP libraries from the [private fixture build](../../crates/bay-catalog/fixtures/build-private-defra.sh). A separate disposable harness supplied the vector schema rather than replacing the fixture's `BayObservation` schema. Rust 1.100.0-nightly `f7d782a3b`; `defra-node` library SHA-256 `d686b593bda9bacc012bf36529b90561c03f87537932dd393589a7faeeba7e92`. In-memory node, isolated loopback, synthetic Ed25519 identities, 120-second JWTs, no P2P.

- [Quantized MiniLM model and tokenizer](https://huggingface.co/Xenova/all-MiniLM-L6-v2/tree/751bff37182d3f1213fa05d7196b954e230abad9), ONNX SHA-256 `afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1`. Python 3.14.10, NumPy 2.5.5, ONNX Runtime 1.32.0 CPU with two threads, tokenizers 1.0.0. Local unpadded mean pooling and L2 normalization. Supply vectors explicitly, not through a hosted embedding service.
- Create 16 synthetic `Note` documents including the plugin and test, with workspace, audience, revision, digest, body and 384-dimensional Float32 cosine HNSW index. Use node access control (NAC) plus a local document policy (DAC) with `read: reader`. Separately create 12 approved `PublicNote` controls with NAC only. POST to `/api/v1/graphql` with `Host: bay-catalog.local`. Filter workspace `alpha`, audience `team`, revision 2; order by descending `SIMILARITY` alias and take three. Inspect `@explain(type: execute)` rather than inferring index use from rankings.
- **4/4 intended first results** for recovery, isolation, doubling and read access. Top three and scores agreed with exhaustive cosine within `2e-5` on both paths. The recovery paraphrase had no literal match. A private exact match, another workspace, wrong audience and stale revision all outranked the intended answer before controls. DAC excluded the first two; metadata filters were still necessary for the next two. Explicit revision 1 returned the labeled historical row; absent revision 3 returned none. A separate source check refused cached data after a simulated revision, digest or permission change.
- Anonymous, outsider, reader writes and wrong vector dimensions returned **HTTP 200 with GraphQL errors**. A NAC reader without grants received no protected rows. Forbidden direct IDs yielded no content or vectors. Remove the control copy and revoke a reader relation: approved results fell from 12 to 11; the writer retained access. Regrant restored top rank. After deletion neither reader nor writer retrieved that document by ID or ranking. Literal source search remained available after shutdown.
- **Protected retrieval scanned.** Unfiltered control: `PublicNote_embedding_ASC`, 14 index / 3 document fetches. An 11-ID subset excluding the first result still indexed (28 / 6). Metadata filtering alone or DAC alone yielded `VECTOR_INDEX_UNUSED` with reason `filter`, zero index fetches. DAC plus filters fetched 15 documents for 12 candidates. DAC plus IDs still scanned. [Upstream routing coverage](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/tests/integration/vector_index_query_path.rs#L65-L131). Never drop authorization for speed.

| Warm top-three query, fresh loopback connection | Samples | Median ms | P95 ms |
| --- | ---: | ---: | ---: |
| Protected + filters, precomputed query | 20 | 24.11 | 25.80 |
| Indexed NAC-only control | 20 | 17.21 | 19.37 |
| Indexed control + 12 IDs | 20 | 17.61 | 19.67 |

Protected including embedding: 12 calls, median 26.47 ms, max 28.65 ms. Load model 77.29 ms, embed 16 documents 21.62 ms, node ready 143.53 ms, protected/control inserts 329.84/236.57 ms. Peak node/Python RSS 105,808/107,996 KiB. Tiny debug fixture, not a scalability result. No durable purge, external Vera, replication, concurrent revocation or live checkpoint adapter was qualified.

## 7. Trial selection and stale result rejection

Create two independent Trials from `app` at `latest`, selecting only `src` and `tests`. Use each preview's `plan_id`. Both saw A, neither saw `inventory.json`. Write each candidate as `result.js`; the parent had no result. On a separate Gents node build the actual candidate strings against the original controlled test, not tests supplied by the Trial. Addition passed the initial numeric case; multiplication by three returned 6 and failed. See experiment 5 for the stronger test that disqualified addition later.

Match the winning bytes to the previewed result digest, confirm `bay trial import` into the Draft and check the original stayed unchanged. A preview of the other Trial was possible; Bay does **not** enforce this external grade automatically. Modify that result after preview. The old confirmation failed with `stale Trial approval; preview again` and did not publish a result. Discard both attempts through separate reviews. Production must bind the verified result and required verifier identity to the actual import decision.

## 8. Cross-runtime comparison

Run the exported no-newline source and test in a private read-only mount with [Node 22.16.0](https://registry.npmjs.org/node-linux-x64/22.16.0), checking package integrity and output. Native Node and Gents `source run` agreed on numeric 4. Nine fresh isolated Node processes had a median of 21.73 ms. This is the same JS input and vector, not the same compiled bytes.

Independent runtime control: `double.js` and `tests/two.json` with trailing LF, concatenated SHA-256 `d0ddd57178eae9ff6d87e92cfa6351822a274e321e7cbfd42ec0c213e6edd35e`. [Node 22.22.0 Linux x64](https://nodejs.org/dist/v22.22.0/SHASUMS256.txt) tar.xz SHA-256 `9aa8e9d2298ab68c600bd6fb86a6c13bce11a4eca1ba9b39d79fa021755d7c37` and managed Burn both returned `{"n":4}`. CommonJS, arrows, spread, JSON and argv worked in this fixture. Do not generalize to arbitrary modules, native dependencies, TypeScript, ABI compatibility or automatic dispatch.

## 9. Transfer to an independent node

Use only a clean, source-only Draft for this test. Its home was empty; the Gents node's private home was **outside** the archive. Generate two temporary keys outside the workspace. Export with one key and verify; verification and `fork -n` with the wrong key both failed authentication. The destination remained empty. Use a separate initialized `BAY_HOME`, preview `bay fork received`, confirm its plan, and check a fresh UUID, offline shell, no binding, empty home and exact inventory and file bytes. The archive was 7,198 bytes in this run. Ordinary Bay backups can include private home files; this test does not establish automatic secret removal.

Initialize another Gents home and check different DIDs. Reconstruct only the verified source input. The new node returned the same initial source, archive, artifact and numeric result, but issued a **different build receipt**. Submitting the first node's preview failed with “nothing was installed”; the recipient's installed list stayed empty. This establishes a reviewed same-host encrypted **fork** between two registries and two separately initialized nodes, not direct network replication, physical-device transfer, remote authorization or a custody move.

## 10. Overhead and comparison limits

**Gents:** two fresh private homes, same executable, loopback fixture, node startup, source build, dry run, shutdown and result checks. Direct control used Bubblewrap without Bay, not unrestricted host execution. Bay used a staged `--gents-binary` in an offline Process Draft, including normal `bay exec` stop. After one warm-up per arm alternate order across five runs each. Exclude initial enrollment and initialization. Every measured call verified the source digest, case and dry-run output.

| End-to-end Gents cycle | Median ms | Range ms |
| --- | ---: | ---: |
| Bubblewrap control | 2527.77 | 2361.54–2765.11 |
| Bay Process | 2613.48 | 2419.30–2975.28 |

The observed median difference was 85.71 ms (3.39%). The ranges overlap. Do not extrapolate to interactive agents, models, other filesystems or a general overhead guarantee.

**Runtime cost:** one offline Bay Process Draft, alternating fresh CLIs under one Python harness, CPUs 0–2. Time spawn through `wait4`, excluding Bay lifecycle. All 24 outputs matched. Both binaries in the copied 237,479,959-byte tree; unchanged after execution. Enrollment 3.038 s, combined batch 3.937 s. Separate fresh namespaces with no shared home/tmp had very different cache behavior.

| Runtime | First ms | Next 11 median ms | Next 11 range ms | Max child RSS KiB | Fresh namespace median ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Node 22.22.0 | 26.190 | 18.381 | 14.613–49.512 | 46448 | 20.646 |
| Burn 0.3.4 | 641.815 | 55.766 | 54.431–93.108 | 181332 | 690.557 |

**Delegated workflow:** five fresh Drafts per arm. Same host-side Bay read, write, checkpoint and verification; exclude enrollment, staging and final independent reopen. All 15 workflows verified.

| Workflow | Median ms | Range ms | Broker portion median ms |
| --- | ---: | ---: | ---: |
| Host orchestration, one Node computation | 124.915 | 121.974–127.522 | 102.936 |
| Four JS calls on Node | 199.922 | 179.849–210.899 | 111.163 |
| Four JS calls on Burn | 2899.404 | 2807.907–2984.353 | 111.969 |

**Decision:** prototype a bounded resident binding or batch before a public package. Do not start a cold managed engine for each file operation. The timing does not measure Gents' embedded Afterburner engine. Keep native operation independent and preserve all [remaining qualification gates](programmable-workspaces.md#implementation-order-and-release-gates).
