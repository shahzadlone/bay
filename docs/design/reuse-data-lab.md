# Reuse lab: DefraDB.rs for the catalog and peer exchange

**7. Keep the signed journal; evaluate the native API in a private, optional helper.** A caller-scoped transaction inserted 25 observations and a separate reader found the exact missing sequence. The public Bay catalog bridge independently checked the same 26 signed records. A direct database query was cheaper here, but it did not check that the journal was complete, current or authentic. An audience filter did not limit what a node reader could ask for.

**9. Use a separate publication record for each approved revision.** Two local PINC peers replicated only the selected documents in the tested reads, including after disconnected edits. A newly selected document brought its *earlier drafts* with it. Removing it from the selection did not remove the receiving copy. Two individually consistent edits also converged to a broken source/test pair. Selecting a document, approving its history, and accepting a merged revision are three different decisions.

These were new synthetic runs, not a guest-fleet qualification or results extrapolated from the [earlier whole-collection trials](workspace-stack-lab.md). No production data, external services, remote accounts or live Bay workspaces were involved.

## Reproduction environment

- Linux x86-64, 7.3.8-1-cachyos; Python 3.14.10 standard library controller; Bubblewrap 0.13.1; socat 1.8.1.3. Check `/proc/pressure/{cpu,io,memory}` and available memory first. For the measured runs, memory full-stall `avg10` was below 1 and available memory above 8 GiB. Use `systemd-run --user --scope -p CPUQuota=150% -p MemoryMax=3G -p MemorySwapMax=0 -p TasksMax=256` with an empty environment, private home and one build job. Each trial used a fresh `bwrap --unshare-all --die-with-parent --new-session`, private `/tmp` tmpfs, `/proc`, `/dev`, read-only tools and probe inputs, umask 077 and a 55 s outer timeout. `/proc/net/dev` showed only `lo`. Give every node a distinct working directory, `HOME` and `BAY_HOME`; use a separate 0700 operator directory. All stores were in memory. No guest, host listener, discovery service or public network was needed.
- [DefraDB.rs `9c9d52ae78eb5075aac63994ddff08d16b6c9fdf`](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf), source tarball SHA-256 `8ddfceeb53706364eec404844d1681ab3e9340887ed1cbb1264a2c6438ea3212`. Crates `defra-node` and `defra-pinc` 0.5.0; PINC 0.1.0; Regolith 0.2.6 at `6621f2e681e9e49b59c6ba9a5bbbbe9d13611205`; Rust `1.100.0-nightly (f7d782a3b 2026-08-19)` from `nightly-2026-08-20`. No default Defra features, Vera or Wasmtime. Use the dependency sets in [build-private-defra.sh](../../crates/bay-catalog/fixtures/build-private-defra.sh) and [build-replica.sh](../../crates/bay-catalog/fixtures/build-replica.sh), not a released CLI. Corresponding resolved `Cargo.lock` SHA-256s: `92a2ff3d9281c1ecbad6445c9622eed1d4f375e60d339110f2ec8295068f42df` (HTTP), `2224758db24d530994e1210c6ddcb38229530c503d2a29c3db076f2520dbd148` (PINC).
- The [private server](../../crates/bay-catalog/fixtures/private-defra.rs) used `native,http`; executable SHA-256 `007a34a31f28580dad122df716360cccc8ddcb0f8745f01c84b4e3a47235269d`, `defra-node` rlib `d686b593bda9bacc012bf36529b90561c03f87537932dd393589a7faeeba7e92`. The disposable native driver for **both** experiments used `p2p` (implies `native`), rlib `37897b4c188a60d3ce3cef8a0efabbe9f5f22b959b4f6b3871dbb9ee975a993b`, driver `0a6309e7c3979b7091483e86921459188023539d210fa1bdfafff599813369d3`. In catalog mode it **did not configure** a transport or HTTP. No database rebuild supplied the measured binaries. Offline all-platform metadata wanted an uncached Android dependency; Linux-only resolution worked. An unnecessary partial build was canceled when the split artifacts were located.
- To relink just the driver from this fixture layout, pass `rustc --edition 2024 -lcrypto-awslc -C link-arg=-Wl,--threads=1`, `-L dependency=DIR` for each `target/debug/build/*/*/out` and **both** `--extern NAME=DIR/libNAME-HASH.rlib` and `--extern NAME=DIR/libNAME-HASH.rmeta` for each direct dependency. In this cache the hashes were `defra_node=8a3eb617e7e08b86`, `defra_pinc=73d72b2f0d179a6b`, `defra_core=1a4e2849a69f30c6`, `pinc=3ea7349aef1e66b5`, `edge=c98c40a025bd56c7`, `crypto=7d088a3cac082be0`, `identity=5d51f2cbb6d98eb7`, `serde_json=63577f15f5bd5655`. These filenames are cache-specific. The following protocols describe the disposable drivers; no new runtime or permanent service is required.
- Start with the [replica fixture's](../../crates/bay-catalog/fixtures/replica.rs) `edge::testing::edge().block_on`, fresh Ed25519 DIDs, `Node::builder().with_edge(...).with_node_acp_owner(...)`, owner-only schema and grant setup. Use one process per node. Instead of its guest command line and fixed sequence, use line-delimited commands on pipes, a blocking stdin thread, and poll the command channel with a 1 ms edge sleep when idle. For GraphQL, call `node.with_identity(did).execute(query)` or `node.anonymous().execute(query)`, check `has_errors()` before using data and return structured results. Never issue routine operations on the unscoped node. Assign one query DID `CollectionGet, DocumentRead`, one writer the same plus `DocumentUpdate`, and no grants to an unrelated DID. These are embedded identities chosen by a trusted caller, not authentication of a remote agent.

## 7. Current bridge versus caller-scoped native operations

### Run the same observation corpus through two independent stores

Use Bay source at `ba90be0c726681b2a6558830d470b49f8b7226de`. Link a thin caller of the public [`bay_catalog::observe` and `bay_catalog::run`](../../crates/bay-catalog/src/lib.rs) using Rust 1.85.1, `--edition 2024 -L dependency=target/release/deps --extern bay_catalog=target/release/deps/libbay_catalog-189fd81113ad11bd.rlib` (rlib SHA-256 `418673cb05e0084da31157fa95e3b1434f5a2e5f4f15091db4c429ccc5fc12ed`). Pass the private operator root and arguments starting at `catalog`, not a mocked projection client. Invoke afresh per operation. The caller did not run a full Bay CLI or create a Draft.

1. Mount the HTTP fixture executable at `/node`. Read its `ready PORT` line; install its separate 120 s query/rebuild JWTs as private `defra-query.jwt` and `defra-rebuild.jwt` under the operator root. Keep the unrelated identity separate. Bridge `UNIX-LISTEN:<root>/defra.sock,mode=0600,fork` to `TCP:127.0.0.1:PORT` with socat. Use the fixture's exact `BayObservation` SDL on the native store too: immutable strings `event` (unique index), `audience`, `workspace`, `ordinal` (indexed), `record` (not indexed).
2. Call `observe` 25 times cycling through `00000000-0000-4000-8000-00000000000N` for N = 1, 2, 3, respectively `(running, Some(2))`, `(stopped, Some(0))`, `(unknown, None)`. Call `catalog query --defra --json`, `catalog rebuild --defra --json`, append one more observation for N = 1 with the same values, query again globally and for N = 3, then rebuild twice. Compare local and projected JSON after omitting only `source` and `age_ms`.
3. Read the bridge's projected documents in ordinal order. Compare all five fields against the journal: `audience = operator:<public-key-hex>`, `ordinal` the zero-padded 20-digit sequence, `event = audience:ordinal`, `workspace` the observation ID, `record` the exact signed JSON string. The controller obtained the audience prefix from a projected event; [Bay](../../crates/bay-catalog/src/journal.rs) derives it from the local signing key. Reuse those same verified rows in the independent native store. Never transfer the signing key or JWTs to that store.
4. On the native writer use `node.with_identity(writer).new_txn(false).await`, `txn.add_docs("BayObservation", &rows, &Default::default()).await`, then `discard()` or `commit()`; on an add error discard rather than committing. Read back on a **separate query scope**. First discard rows 1–2. Then commit 1–24 and 26 as one batch, compare ordered membership, and insert just 25 by `add_BayObservation`. Check the returned document and re-read all pages. Finally try a two-row transaction with a new `event` followed by a duplicate of row 1. The [typed API](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/src/node_core/document.rs#L14-L28) uses the node request path; it is not raw access to Regolith.

Representative matched read; substitute the actual audience. Use offset 24 for the second page, add `workspace:{_eq:"UUID"}` for the single-Draft variant, and change to `DESC, limit:1` for that Draft's latest observation.

```graphql
query {
  BayObservation(filter:{audience:{_eq:"AUDIENCE"}},order:{ordinal:ASC},limit:24,offset:0) {
    event audience workspace ordinal record
  }
}
```

### Observed results

| Operation | Result |
| --- | --- |
| Empty projection, journal at 25 | `Stale`; rebuild verified 25 and added 25 in 406.77 ms. |
| Journal advanced to 26 | Global query `Stale`; unrelated `--id` still succeeded with **cursor 26**. Its matching subset was current, not the whole projection. |
| Incremental then unchanged rebuild | Verified 26 both times, added 1 then 0; 70.09 and 33.69 ms. |
| Local and `--defra` reports | Equal: sequences 26, 23, 24 with dirty counts 2, 0, unknown. `--unapplied` returned only 26 and still counted one unknown. `--after 24` and `--id` for N = 1 each returned only 26 with zero unknown. |
| Native discard and commit | Two returned IDs, zero rows after discard. Batch commit returned 25 distinct IDs in 28.652 ms inside the driver (30.18 ms controller wall). The missing sequence was **25**, despite seeing 26. After repair both stores matched all 26 rows. |
| Duplicate and immutable edits | Mixed native batch failed `document ... already exists`; no partial row on re-read. Individual duplicate adds failed on both paths. Updating `record` by event failed on both as immutable. |
| Role checks | Anonymous and unrelated reads: `get-collection` denied on both. Reader mutation: `update-document` denied on both, also for the native transaction attempt. HTTP errors were GraphQL errors in HTTP 200 responses. |
| Audience controls | Added a synthetic row in a different audience to both stores. Original scoped results stayed unchanged, but both query identities could explicitly read the other audience. The predicate is not tenant isolation. |
| Unjournaled same-audience row | Added a distinct event at ordinal 27 carrying the first record's bytes. Native selection returned it. Bay query and rebuild both returned `Conflict`, not automatic repair or acceptance. |
| Stop server and bridge | `--defra` failed with missing-socket I/O; local query still returned cursor 26. |

**Timing boundaries.** Seven warm samples, milliseconds, median [min–max], fixed order. For each matched GraphQL shape, discard one initial pair, then alternate native and HTTP with identical fields and verify exact result equality. Native internal time starts after command decode and includes scoped execution and creation of the response value. Native wall includes the JSON pipe, scheduling and decoding. HTTP wall uses a fresh Unix connection through socat, reading the private credential, POST `/api/v1/graphql`, host `bay-catalog.local`, bearer token, connection close, and JSON decoding. This last column measures the bridge transport with a Python client, **not** `bay_catalog::run`.

| Matched selection | Native internal | Native wall | HTTP wall |
| --- | ---: | ---: | ---: |
| First 24 | 2.60 [2.09–2.82] | 4.39 [3.95–5.03] | 13.30 [12.14–14.86] |
| Workspace 1, 10 records | 2.29 [2.15–2.60] | 3.70 [2.60–4.56] | 13.66 [12.53–15.62] |
| Final 2 | 2.24 [2.12–2.44] | 3.45 [2.36–4.35] | 13.43 [12.50–13.92] |
| Workspace 1 latest, sequence 26 | 2.16 [2.03–2.34] | 2.94 [2.44–4.28] | 13.24 [12.92–13.81] |

Separately, seven alternating **actual catalog calls** including process launch took 2.36 [2.17–5.34] ms local and 30.35 [28.38–33.24] ms with `--defra`. The [query path](../../crates/bay-catalog/src/query.rs) verifies the signed journal and computes latest per Draft there. The [bridge](../../crates/bay-catalog/src/defra.rs) additionally probes anonymous denial and compares ordered documents. The native batch did not do all that work. Different feature sets, JWT verification, socat forks, batching and in-process identity selection preclude a database speedup ratio. No throughput, persistence, concurrent-writer, cold-start or packaging claim follows. The useful native advantages here were a scoped batch with explicit discard and a direct latest-row query, not a replacement for integrity checks.

## 9. Filtered replication, disconnected edits and history

### Pair protocol

Use two fresh processes per run. In each, generate a transient PINC seed, store it only in that node's private directory, and exchange public IDs. Set `PincConfig` to `127.0.0.1:43000` (A) and `:43001` (B), `PeerKeySource::File`, explicit allowlist containing just the opposite ID, `load_persisted_collections=false`, `rebroadcast_on_merge=false`. Add `with_pinc(config)` to the builder. Use `p2p_system().ops_for(&RequestContext::ambient().with_identity(Some(operator_did)))` for network commands. Give that DID only `P2pPeerConnect/Disconnect`, `P2pCollectionAdd/Delete`, `P2pReplicatorAdd/Delete`; its document query failed `get-collection` on both nodes. Do **not** subscribe to the entire collection. Use `connect_peer` from A to B and bilateral `add_replicator(vec!["Approved".into()], Some(&peer_id_at_address), filters, Vec::new(), None)`. The controller sent local requests and inspected responses; it did not copy document data between peers.

```graphql
type Approved {
  audience: String @immutable
  item: String @immutable
  src: String
  spec: String
  state: String
}
```

Deserialize this map as the third argument to `add_replicator`; both conditions must match. Using mutable `state` instead failed `must be marked @immutable`. An integer equality on string `item` failed `does not match the field type`. These were live registration attempts. [ACP-based filters are explicitly unimplemented at this pin](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/database/replication-filter/src/lib.rs#L25-L40); that limitation is from source, not a claim of testing Vera or DAC.

```json
{"Approved":{"Conditions":{"audience":{"_eq":"team"},"item":{"_in":["tie","split","pair","live","left","right","after","other-start","other-live","other-offline"]}}}}
```

1. Before registration, add `tie`, `split`, `pair` on A. All inserts start `audience=team, src=x*2, spec=4, state=draft` unless specified. Include negative controls: A adds `other-start` with audience `other` and `not-selected` with audience `team`; B adds `not-yet` with `team`. Register both directions. Read **unfiltered** `Approved { _docID audience item src spec state _version { cid } }` on each; compare the exact local-only set and every selected row including sorted CIDs. Verify base versions by CID. Initially A held five rows and B four; three matched. While connected add `other-live` (`other`) on A, `not-selected-live` on B, then `live` on B. Only `live` joined the shared set. The `other-*` labels were deliberately in the allowlist, isolating the audience condition.
2. On both call `remove_replicator` for `Approved` and the opposite address, then A calls `disconnect_peer`. Keep processes alive. This is an explicit sync stop, not packet loss. Add `other-offline` (`other`) and `left` on A, `not-selected-offline` and `right` on B. Make the edits below by `update_Approved(docID:"ID", input:{...})`; save the new CID by set difference after each write. Each new edit revision was present on only its originating peer. After 2.25 s the views still differed and were unchanged: nine rows on A, eight on B.
3. A reconnects. After 320 ms without registration, both views were still unchanged. Install one outbound filtered replicator. After 260 ms only the receiving side had both `left` and `right`. Install the other direction. Poll reads with 35 ms sleeps, 4.5 s deadline. Require all six selected rows, fields, IDs and revision sets to match and all six offline edit CIDs to be present. For `pair`, `_commits(docID:"ID",filter:{fieldName:{_eq:"_C"}}) { cid height }` gave heights **1, 2, 2** on both. Fetch `Approved(docID:"ID",cid:"CID") { audience item src spec state }` for all six saved edits on **both** peers and compare with their original contents.
4. Resolve `pair` explicitly on A with `src=x*3, spec=6, state=reviewed`. Check exact convergence and retrieve all six pre-resolution edits again. Stop as above. A updates `pair.state=later-private`; B inserts `after`. Redial and register only `after` plus the same `other-*` negative controls, still requiring `team`. After shared `after` arrived and another 2.25 s elapsed, A showed `later-private`, B still `reviewed`. B retained the six older edits by CID. Final full reads had 11 rows on A and 10 on B: seven common item names, different current `pair` values, and the same four/three local-only controls. No excluded control appeared on the other side in the checked reads.
5. Repeat with fresh stores, identities and keys, changing the order of offline edits and the order of re-registration, not the dialer. Both runs produced the same merge results.

| Item | A offline | B offline | Both current after replay |
| --- | --- | --- | --- |
| `tie` | `src=x*3` | `src=x*4` | `x*4`, unchanged spec `4` |
| `split` | `src=x+x` | `spec=2->4` | `x+x`, `2->4` |
| `pair` | `src=x*3, spec=6` | `src=x*2+1, spec=5` | **`x*2+1`, `6`** |

At input 2 the two `pair` proposals give 6 and 5, each matching its own spec; the merged formula gives **5, not 6**. This is arithmetic on fixed synthetic strings, not execution of replicated code. A shared database value was not sufficient evidence to publish it. Each edited row had three `_version` entries, not three independent pending approvals.

| Observed time to matching reads, ms | A writes/registers first | B writes/registers first |
| --- | ---: | ---: |
| Initial replay from first registration | 62.32 | 61.01 |
| Live row from insert start | 72.84 | 65.85 |
| Reconciliation from first re-registration, **including** 260 ms pause | 372.10 | 361.09 |
| Review from start of read/update/read sequence | 117.54 | 109.60 |
| Narrowed `after` replay from first registration | 93.40 | 84.43 |

These are observation intervals, not transport ACK times or service guarantees. The 320 ms reconnect control cannot establish that recovery would never happen by another mechanism.

### Fresh third pair: what does later selection disclose?

Use one direction only, A to B. Before connecting, A inserts `hold`, `one`, `later` with `audience=team, src=first, spec=one, state=draft`. Filter by team and `item:{_eq:"one"}`. B read exactly `one` 47.73 ms after the registration call returned. On A change `later` twice, setting both `src` and `state` first to `intermediate`, then `approved`. After 300 ms B still held only `one`. Remove that replicator and re-register with `item:{_eq:"later"}`. B matched `one` and `later` after 50.18 ms from return, not `hold`. Reading the three `later` CIDs on each node returned **`first/draft`, `intermediate/intermediate`, `approved/approved`**. After removal and disconnect, B still had `one` and `later` at 350 ms.

**Decision for shared workspaces:** if approval covers the latest revision only, publish fresh immutable content with just that approved payload, not a pointer that enrolls an existing draft document in replay. Keep the original journal, prior edits and authorization state outside that dataset. Require explicit review of the resulting revision after reconciliation. If recipients must instead receive the entire history, make that a separate explicit choice. No result here establishes remote caller authentication, filtering of every metadata/block or pull path, durable revocation, deletion, crash recovery, broad gossip behavior, or safety of a shared multi-tenant node.
