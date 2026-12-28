# Peer channels: share a result, not a workspace

**Design, not a general peer bus.** Part of the [workspace contract](workspace-contract.md). The Go release has [worker seed, review and apply](../reference/workflows.md), [service grants](../reference/network.md) and [cold transfer](../reference/transfer.md). See the separate [Rust preview exchanges](../reference/rust.md#exchange-a-note) and [collaboration gates](../planning/README.md#x--collaboration-and-distributed-custody). The TOML, wire protocol and storage options below are design decisions. No DefraDB service, library or account is required for local work.

**Decision:** start with explicit, host-mediated exchanges between two named Bays on one machine. Use the same contract between paired controllers later. A process sandbox can send a test result to a VM, or a VM can offer selected changes to a container. Neither gets the other's disk, network, shell, agent session or controller API. Changing a barrier changes the adapter, not the meaning of the exchange. If either adapter cannot enforce the requested isolation, refuse that channel. Use a host-local journal first; evaluate DefraDB.rs as an optional, rebuildable **index and sync layer for approved records**, never the source of permission.

**Transform before sending:** a [bounded WASM task](portable-workspaces.md#bounded-tasks) may summarize only the authorized inputs. Revalidate the output independently against schema, audience and both current direction policies before sending. A successful transform, a replicated row and Vera read permission are not consent to execute, Apply or take workspace ownership. See [distributed custody](portable-workspaces.md#distributed-custody).

## What the operator writes

Each fragment lives in that Bay's own host-only `$BAY_HOME/workspaces/<uuid>/bay.toml`, **outside** either the Original or Copy tree. These are synthetic pairs. `draft` (`a1111111-1111-4111-8111-111111111111`) may offer one file to `review` (`b2222222-2222-4222-8222-222222222222`); the display names aren't selectors.

```toml
# draft/bay.toml (identified by UUID above)
[peers]
direction = "out"

[[peers.channels]]
peer = "b2222222-2222-4222-8222-222222222222"
channel = "proposal"
direction = "out"
type = "change-set.v1"
paths = ["src/tide.go"]
max_bytes = 65536
ttl_seconds = 1800
review = "each"
```

```toml
# review/bay.toml
[peers]
direction = "in"

[[peers.channels]]
peer = "a1111111-1111-4111-8111-111111111111"
channel = "proposal"
direction = "in"
type = "change-set.v1"
paths = ["src/tide.go"]
max_bytes = 32768
ttl_seconds = 600
review = "each"
```

Direction is relative to **payload crossing this Bay's boundary**, not who opens a connection, polls a mailbox or requests a pull:

| `[peers].direction` | Send | Receive |
|---|---|---|
| `none` (also absent) | no | no |
| `in` | no | yes |
| `out` | yes | no |
| `both` | yes | yes |

This is a ceiling, not a grant. Every channel needs an exact reciprocal `(peer UUID, channel, versioned type)` entry. Intersect the ceiling with the entry at **each** end. Allow S → R only when S may send **and** R may receive. `both` at S cannot override `out` at R; `out`/`out`, `in`/`in` and any `none` cannot exchange payload. A pull by R still needs S → R; a request containing a question needs its own R → S channel. No discovery, catch-all peers, delegation or automatic return path.

For the example, the offer must fit **32 KiB and 10 minutes**, not 64 KiB and 30 minutes. Each selected path must be listed by both parties; reject the whole offer on mismatch, never silently truncate it. Limits apply to canonical payload bytes, including metadata, with independent host caps on decoded size, items, outstanding bytes, rate and lifetime. Use the smaller bound and all required approvals. `review = "each"` requires a local operator decision on sealed bytes at that endpoint before release. Permit `review = "automatic"` only for a closed, host-derived status enum, never free text, files or writes. Unknown keys, duplicate peer/channel rows, self-pairs, invalid limits, missing required entries or unknown transforms don't produce a usable grant. The deny switch `direction = "none"` suspends even retained channel definitions.

To return only a local Trial verdict, change **both** ceilings to `both`, keep `proposal` unchanged and append this row at `review` before creating the Trial:

```toml
[[peers.channels]]
peer = "a1111111-1111-4111-8111-111111111111"
channel = "verdict"
direction = "out"
type = "trial-verdict.v1"
max_bytes = 128
ttl_seconds = 300
review = "each"
```

At `draft` add the same row with `peer = "b2222222-2222-4222-8222-222222222222"` and `direction = "in"`. Now a pass/fail can come back, not a patch, log or arbitrary reply. To disconnect, set either ceiling to `none` and activate that revision. Profiles resolved by `bay.lock` may narrow limits or supply type templates, never silently add recipients. The host shows the effective edges, restrictions, policy revision and blocked reasons before activation. Resolve local names for display only.

## Precisely what crosses

A channel fixes a schema and a built-in transformation, not a command, URL, hook or peer-selected host path. Parse bounded, versioned data; reject unrecognized fields and versions. Require an explicit new agreement for a new type. Example contracts:

| Type | Sender projects | Receiver can do |
|---|---|---|
| `trial-verdict.v1` | Host receipt of a selected Trial execution: `passed`, `failed` or `cancelled`, with opaque exchange ID. [Two local reviews](../reference/rust.md#return-a-trial-verdict) | Display historical result, not check identity, proof of correctness or authority to run a task |
| `status.v1` | Separate paired-device status protocol, not a local Trial verdict | Display the agreed status only |
| `note.v1` | Reviewed, bounded UTF-8 text, no active attachments | Show escaped text in the inbox; never inject it into an agent prompt or terminal |
| `files.v1` | Selected regular file bytes with relative names, lengths and digests from a sealed snapshot | Inspect an immutable package; separately approve a staged import into an allowed local destination |
| `change-set.v1` | For each selected file: expected old digest or absence, proposed new bytes and digest or explicit delete. No Git objects, ancestry, filters or hooks | Generate a local diff; verify preconditions before any change. A rename requires two approved paths |
| `checkpoint-ref.v1` | Opaque offer ID, schema, approved projection digest and counts from a particular checkpoint | Compare provenance or request an exchange separately. The ID isn't a read capability, mount, restore command or full manifest |

Do the selection on an immutable source. Normalize once, require unambiguous relative paths rooted in that selection, and reject traversal, links, special files, aliases, duplicate or case-colliding destinations and unbounded expansion. Don't follow guest paths into the host. Exclude `.git`, control files, private homes, agent history, credentials, grants, encrypted secret copies and their unlock references. Never project a whole checkpoint just because an ID was allowed. No byte scanner can prove a permitted source file or note contains no secret; review the **exact** outbound content and destination. A lessee can encode information even in a verdict or its timing.

**Example: draft → review.** From a Copy workspace inside a VM, select the delta to `src/tide.go` between two saved states. The sending host shows the old digest and exact change, seals the approved projection and sends that, not the original snapshots. The receiving host stages it outside an Original workspace with a process barrier. Seeing an inbox item does not edit the checkout. Preview and confirm the exact plan first. Then stop competing writers, recheck paths and old digests, take the `peer-accept` checkpoint when enabled, secure a scoped undo record and use the workspace's recoverable apply path. Stale base, missing space or conflicting writes stop the operation; ask for a new projection, don't force it. In Live Mode, accepting a change writes the host tree and must say so **before** approval. In Draft Mode it stays private until a separate Apply. `bay apply --dry-run` previews that transfer without writing to the host. Preserve both current protected checkpoints under `$BAY_HOME/checkpoints/<uuid>/`; a received change never becomes the baseline. Record the source receipt and any pre-change checkpoint ID in the operation log, not a second automatic save.

A checkpoint offer can thus become **selected files**, a **delta against an agreed base**, or **metadata only**. Every new payload needs its own enabled type and fresh approval. No implicit forwarding through a third Bay. Receiving bytes cannot prevent a recipient from copying them later; treat every allowed recipient and its other exits as part of the disclosure decision. Whole-instance moves, forks and `bay migrate --dry-run` are separate lifecycle operations, not peer messages.

## Who authenticates whom

1. **Operator → controller.** Host ownership and a private management interface gate pairing and local policy activation. Keep approved policy and resolved lock digest, monotonic revision, revocation epoch and active owner generation outside writable workspace state. A manual edit is a candidate, not a live grant. Activate atomically against the last approved revision; invalid, missing or unapproved changes suspend peer use pending review. Keep an independent immediate disable control. Never accept policy from a repository, imported profile, peer document or restored queue.
2. **Barrier → controller.** Give each running instance only its own narrow submit/read adapter, bound by the host to UUID, runtime instance and boot generation (e.g. a private per-VM transport or an isolated process endpoint). Derive identity from that binding, not request fields. Treat any process with access as the Bay, not as the human. No generic sockets shared across Bays. Host-initiated checkpoint selection needn't start either Bay. No new guest network route: existing network restrictions remain in force; strict-off blocks remote exchange, including metadata. Same-host exchange still needs the explicit peer grants. `none` governs Bay channels, not unrelated Internet access or a shared Original folder; surface those overlaps.
3. **Controller → controller.** Same host: authenticate both endpoints against the local registry under ordered locks. Remote: pair out of band, compare fingerprints and pin each `(workspace UUID, owning controller public key, owner generation, workspace signing key)` plus an operator-approved route. Use mutually authenticated TLS and fresh challenges; no ambient LAN trust or trust on first contact. Keep private keys in host custody, separate from transport credentials, backups of workspace contents and DB identities. No arbitrary peer-supplied dial target. A signature authenticates an issuer, **not** the requested disclosure.
4. **Continuity.** Rename keeps the UUID. A fork gets a new UUID, keys, empty channels and no pending deliveries. Fence the old owner before a move; require new owner binding and re-pairing. On migration invalidate boot sessions, re-evaluate adapter and exposure changes, and require reapproval before resuming affected edges. A copied registry is not fencing. If owner or anti-rollback state is uncertain, suspend exchanges until re-paired.

**Later config/start locks:** support separate host-local requirements for `activate-policy` (including changing or disabling the lock, pairing and profile resolution) and `start` (including implicit starts by open, exec, schedulers and recovery). Bind a one-use, short-lived approval to the operator, action, UUID, current generation, expected prior revision and exact proposed config/lock or launch digest. Reject stale approvals and unattended locked starts; don't treat reconnect as cold start or promise start protection locks an already running session. Keep stop and revoke available. Prefer OS authentication or hardware-backed user presence; for an optional passphrase use a trusted host prompt, salted memory-hard verifier in protected host storage, rate limits and audited offline recovery that invalidates sessions. No passwords in TOML, environment, arguments, logs or replicas. Store the minimum gate outside the file it guards. This needs a separately protected verifier/controller for a meaningful boundary against a process as the same desktop user; see [operator boundaries](../operator-boundaries.md).

## Exchange, failure and revocation

- **Prepare locally.** Persist an encrypted, quota-bound outbox item and a random exchange ID. Bind the source approval to this ID, peer, payload digest and local revision. While the other host is disconnected, keep it `pending-local` only; no upload to an intermediary. The deadline starts at creation. A stopped Bay doesn't boot for delivery. No surprise send on policy broadening.
- **Admit.** Recheck local grants before contact. The controllers prove their pair binding and negotiate the exact type, limits, policy revisions/epochs and fresh receiver challenge before releasing content. Fail closed on stale bindings, skew outside tolerance or unavailable authority. Use a short-lived permit for this exchange only. Sign a domain-separated canonical envelope covering protocol version, exchange ID, both UUIDs, key IDs and generations, both policy revisions/epochs, challenge, channel, type, transform version, creation and expiry, length and SHA-256 of the exact projected payload. The receiver verifies all fields and its live policy before staging bounded bytes and verifying their digest. No free-form metadata in the handshake. Review at the receiver is before **workspace** release; the recipient controller already sees the bytes.
- **Record before acknowledging.** Under the receiver's lock, atomically commit a unique inbox record and receipt intent after durable staging. Deduplicate on `(source UUID, source owner generation, target UUID, exchange ID)`; the same logical content and policy binding returns the prior result, not a second delivery. Different content for a used ID is a conflict. Authenticate retries with a fresh challenge; never replay a previous permit. Keep replay records beyond maximum lifetime plus skew, reject expired envelopes, and retain retired key/epoch fences independently of checkpoint restores. Untrusted clocks or rollback of the journal require reconciliation, not accepting old traffic.
- **Receipts are not replies.** A signed, fixed-format controller receipt binds both identities, ID, digest, epochs and `staged` or `refused`; no guest-supplied text, paths, read status or error payload. A staged receipt proves durable custody, not inspection, successful apply or execution. Authentication, admission and acknowledgments create limited reverse traffic even on `out`; do not expose a guest-controlled reply or remote status oracle. This isn't a physical data diode. Where even control metadata is forbidden, use `none`, not this protocol.
- **Resolve uncertainty.** On disconnect after send, show `attempted-unconfirmed`. On explicit retry reconcile the receipt first, then resend only the identical unexpired approved offer under still-current rules. At-least-once transport with deduplicated staging is not exactly-once application. Journal `apply-intent` before mutation and `applied` after verification; after a crash inspect pre/post digests and reconcile or recover, never blindly reapply. Terminal local outcomes include `rejected`, `expired`, `revoked` and `conflict`. No state is inferred from a database subscription.
- **Revoke.** Bump the local epoch durably, bar new permits, cancel active transfers, invalidate queued approvals and drain outstanding local leases. Check both ends again before sending, releasing to a workspace or applying; remote release requires fresh online confirmation, not cached permission. Quarantine stale staged items and discard their keys per retention policy. Old messages don't revive if a rule returns. The other controller may be offline; record notification as unconfirmed. Local revocation cannot recall shipped bytes, undo an apply or guarantee instant remote cut-off. Rotate compromised keys and re-pair; don't resurrect grants from backups.

## Storage decision and DefraDB.rs investigation

**Local first.** Follow Bay's [controller pattern](../../PLAN.md): one owner, private per-workspace lock, immutable payloads separate from metadata, atomic replace plus file and directory sync. Keep per-exchange transitions and receipt intent in one durable record; reconcile pending records by ID after restart instead of assuming a transaction across two directories or hosts. Append bounded, redacted audit events with stable event IDs, actor, action, policy revision, outcome and previous-event hash. Reconcile missing audit appends from durable transitions. Sign periodic chain heads and retain independent copies to detect truncation; a log beside its signing key isn't independent evidence. Bound retention, restrict digest visibility (even hashes can identify files), and never log payloads. Local indexed transactions such as SQLite become attractive if queue scans or multi-record updates dominate; neither approach needs distributed consensus to exchange one reviewed file.

**Source basis:** static review of the Rust implementation [sourcenetwork/defradb.rs at `9c9d52ae78eb`](https://github.com/sourcenetwork/defradb.rs/tree/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf), not the Go server or a Bay runtime trial. Observations apply to that snapshot, not necessarily published binaries.

| Finding in the Rust project | Consequence for Bay |
|---|---|
| [Block DAG](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/documents/blocks.md) and [history](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/query/history.md): CIDs identify bytes, `_commits` and as-of reads expose history, unsigned blocks are supported, deletion is another block until pruning. | Useful provenance and comparison, not proof of the operator's intent, durable backup, secure erasure or an append-only audit guarantee. Require Bay signatures and retain authoritative objects separately. |
| [CRDT rules](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/documents/crdt.md) and [register merge](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/building-blocks/crdt/src/field/lww.rs#L142-L155): default fields resolve by higher priority, then greater value bytes, **not** wall-clock recency. An empty tombstone has priority, not veto power. Convergence assumes the same deltas; even floating-point increment ordering has a caveat. | Concurrent edits to `peer` and `direction` could materialize a combination nobody approved. A revoke cannot race an allow as two register writes. Keep signed whole revisions with parent digests; competing children are conflicts for the operator, never a field merge or “latest wins.” |
| [Identity](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/building-blocks/identity/src/lib.rs) and [access control](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/acp/dac-nac.md): DID-key principals, local node ACP (NAC), document ACP (DAC) with Zanzibar relations or [external Vera](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/acp/vera.md). CLI document ACP defaults to none; identity-less creation can be public. Disabled NAC doesn't gate operations; `bypass-dac` exists. Vera confirmation and retry can outlive a local write. | Explicitly bind a restricted application principal and collection policy, reject anonymous writes, require NAC and DAC checks as additional gates. Don't grant node-owner privileges to peers. A DID, a transport key, a Bay UUID and a human approval are four distinct things. External decisions add connectivity and freshness dependencies. |
| [Push/pull](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/p2p/sync.md) uses push announcements, durable replicator retries and missing-DAG fetch. [pinc transport](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/p2p/transports.md) uses encrypted direct UDP sessions, hubs for topics/KMS exchange, optional relay and peer exchange; no Go libp2p interoperability. [Filter validation](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/database/replication-filter/src/lib.rs#L17-L92) requires immutable scalar LWW fields. The [block read gate](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/surfaces/p2p-adapter/src/read_gate.rs#L211-L253) permits data without a bound policy. | Useful for disconnected catalogs, not one-way disclosure control. Filters cannot express live Bay policy. A registered replica can receive history, not just today's row. Keep general replication off; no open hub, discovery, early metadata publish or guest DB connections. |
| [Engine sealing](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/storage/encryption-at-rest.md) requires configured keys; values are clear inside the engine and file sizes remain visible. Field encryption is separate: without KMS the local node can read the linked key. [Key release policy](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/database/kms/src/nac_dac_policy.rs#L134-L168) distinguishes document DAC and collection NAC; ordinary document release without DAC isn't denied. | Use distinct host-held store keys, test rotation and old-file recovery. Neither encryption layer nor searchable indexes implement per-tool secret mediation or claw back a disclosed key. Keep Bay secrets, private keys, grants and payloads out of replicas. |
| [Embedded Rust](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/src/lib.rs#L1-L35) offers a node builder with [in-memory or persistent store, key settings and optional transport hooks](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/defra-node/src/node_builder.rs); direct node calls act as the node unless scoped. [C FFI](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/ffi/src/lib.rs#L1-L15) uses generated headers, handles and explicit result free, not Go DefraDB's ABI. [FFI options](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/crates/entry-points/ffi/src/types/node_init_options.rs#L5-L127) include `disable_p2p`, at-rest key and local DAC by default, unlike the CLI. | Prefer an opt-in host helper embedding Rust without P2P or HTTP, constrained to bounded records over private IPC. Direct Go/cgo embedding adds native builds, ABI pinning, memory ownership and crash coupling to a static Go CLI. Pin matching header/library and explicitly disable P2P if trialing FFI; don't assume zero options mean offline. |

### A useful optional projection

[Integration and independent PINC plan](../../PLAN.md#defradb-integration-and-independent-pinc-port). PINC carries messages; the DefraDB adapter maps records to queries and, if qualified, scoped replication. Neither authorizes a transfer. The following three private views complement the five shareable record types. Do not publish them into peer datasets.

| Host-only record | Question answered | Limit |
|---|---|---|
| `WorkspaceObservation` | Which Drafts have uncommitted changes or commits ahead, on which device and as of when? | Last observation, not a remote fetch or a writer lease. |
| `RecoveryReceipt` | Which point was protected, verified, backed up or actually restored? | A receipt cannot reconstruct a missing disk. |
| `ProfileAdoption` | Which revision did this Bay accept and what is awaiting review? | A catalog entry cannot change active permissions. |

Use one immutable, signed record per event. Verify issuer, schema, parent and digest independently on ingestion; deduplicate by Bay event ID, not document ID. Index mutable **views** locally, never write their results back as decisions.

| Record | Useful replica fields, only with explicit disclosure | Never derive from the replica |
|---|---|---|
| `PolicyRevision` | Revision, parent digest, resolved lock digest, issuer, signature; full approved TOML stays in the private host archive | Active rules, unlock state or rollback authorization |
| `IdentityBinding` | UUID, public fingerprint, generation, signed succession or retirement notice | Pairing, possession, current ownership or fencing |
| `ExchangeEvent` | Opaque exchange ID, channel/type, signed receipt, expiry, predecessor | Permission to release content, replay ledger or proof of apply |
| `CheckpointOffer` | Selected projection ID, parent offer, digest, counts, compatibility version | Snapshot bytes, `origin`, storage paths or restore capability |
| `AuditAnchor` | Issuer, sequence, signed chain head | Completeness, confidentiality or independent witnessing by itself |

Default to local-only projections. A later sync trial should export only explicitly approved, audience-specific records to an isolated per-pair dataset; never filter a shared registry after replication. Treat even a catalog update as payload requiring the same two-ended checks. If durable retries, history, topology or key exchange cannot be confined to those grants, **keep native P2P disabled** and deliver signed records over the Bay protocol instead. Missing ancestors stay pending, conflicting signatures or branches stay quarantined, and a stale index is labeled stale. Rebuild from host records without changing permissions. [Lens migrations](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb5075aac63994ddff08d16b6c9fdf/docs/book/src/lens/index.md) can transform database views, not authorize a filesystem transform or reinterpret signed policy bytes.

## Acceptance before enabling

1. Exercise all 16 ceiling pairs in both directions with mismatched channels, limits, types and paths. Show a process ↔ VM offer, a verdict-only return and a strict-off remote refusal. A name change keeps the edge; a fork, stale boot, unpaired key or policy edit does not inherit it.
2. Stage a change in Original and Copy destinations. Show no write on receipt, stale-base refusal, explicit Original host warning, separate Apply from Copy, unchanged protection on peer acceptance, and recovery after interrupted apply. Reject links, traversal, unknown encodings, oversize content and accidental private inputs.
3. Disconnect before and after durable staging, lose an acknowledgment, repeat an ID with changed bytes, revoke in flight, restart from older workspace state and reconnect after expiry. Observe no duplicate apply, no unauthorized release, accurate unknown outcomes and no revival after re-grant.
4. Check locked policy edits, lock removal and every implicit start path; no guest prompt or stored password. Confirm an operator can still disable sharing and recover offline.
5. Compare the same synthetic journal and optional Rust projection for idle memory, cold start, durable write/read latency, disk growth, offline catch-up, rebuild and upgrade/rollback. Require no unintended listeners or traffic, no widening during partition or concurrent config edits, and unchanged local operation with the helper absent, stale or corrupt. Adopt it only if multi-host history or discovery **within an approved catalog** justifies the added cost.
