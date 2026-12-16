# Protected inputs: use a credential or read a file?

**Proposal, not a CLI reference.** Part of the [workspace contract](workspace-contract.md). A Bay can use a model account without receiving the key. A program that must parse a private file **does** receive the bytes. Encryption protects a copy before release; it cannot make plaintext unreadable to its reader. Ask the operator to choose the disclosure, not just a storage format.

| Operator's intent | What crosses into the workspace | What can be revoked |
| --- | --- | --- |
| Copy a reviewed setting | Ordinary bytes, e.g. a Vim mapping or model URL in a [profile](../reference/profiles.md) | Future updates, not old copies |
| **Use** an account | Local route and, if necessary, a public dummy key. The host makes one permitted kind of request. | Further requests and local streams, not upstream effects |
| **Use** a sealed file | An operation result, e.g. whether a fixture conforms to a private schema. A separate trusted adapter reads the schema. | Future operations, not information in prior answers |
| **Read** a sealed file | Exact plaintext, delivered to an explicitly approved reader | Future releases only. The reader may retain or disclose it. |

Default to no input. Never infer `read` from `use`, from permission to copy ciphertext, or from a tool failing to work with a placeholder. If a file only contains an endpoint and an API key, split it: publish the local endpoint as a setting and broker the account. Do not distribute an encrypted copy of the key just to reconstruct that file.

**WASM tasks:** [bounded workers](portable-workspaces.md#bounded-tasks) receive selected bytes or narrowly typed operations, not the parent environment, raw credentials, a general proxy or a mount of the project by default. A read grant still permits disclosure through results. Independently check the recipient, fields and size before release. Never carry an active grant into a replacement runtime.

## What Docker `sbx` actually does

This comparison uses Docker's **local** Sandboxes documentation, not a live credential trial or a claim about its cloud product.

1. [Architecture](https://docs.docker.com/ai/sandboxes/architecture/#follow-an-authenticated-request) and [isolation layers](https://docs.docker.com/ai/sandboxes/security/isolation/#network-isolation): the HTTP(S) forward proxy runs **on the host**, not in the agent. Network policy must permit the destination. Both transparent and forward paths enforce network policy; only the forward proxy injects AI credentials.
2. [Manage credentials](https://docs.docker.com/ai/sandboxes/configuration/credentials/): for a matching built-in or kit service the host resolves the value and overwrites the declared auth header before forwarding. `proxy-managed` can satisfy a client's startup check; for these services the literal environment value is **not** what authorizes injection. A host environment import populates the store, not the guest's environment. Service secrets default to global scope; a sandbox-specific value wins. Linux uses Secret Service when available, otherwise a permissions-protected file, not guaranteed encryption.
3. [Credential bindings](https://docs.docker.com/ai/sandboxes/configuration/credentials/#credential-bindings) record approved service domains separately for API keys and OAuth, not the values. Bundled kits need no separate approval. Other kits request bindings; unattended startup can proceed with credentials withheld, even for a required one. External injection defaults to HTTPS; there are explicit plaintext exceptions for some mechanisms. OAuth `passthrough` deliberately exposes the real token response.
4. [Experimental custom secrets](https://docs.docker.com/ai/sandboxes/configuration/credentials/#custom-secrets) are different: a generated environment placeholder is substituted on eligible hosts **in bound request headers**, not arbitrary request bodies, file reads or local computation. Docker documents limited response masking for these substitutions, not guaranteed removal of transformed values or WebSocket content.

A sentinel is not proof that the caller is a particular program. Authorized traffic can spend money or send private data. A real value placed in an environment, ordinary config, or even a [read-only mounted checkout](https://docs.docker.com/ai/sandboxes/security/isolation/#clone-mode) is readable. No proxy fixes that. Adopt the separation of value, binding and request; do not require general TLS interception or assume arbitrary applications can be adapted.

## Start from Bay's existing boundary

[Today's network reference](../reference/network.md) describes `bay policy grant-model` and `grant-git` on non-worker, `balanced` VMs. The guest calls `http://127.0.0.1:48891/NAME/...`; a vsock relay reaches a host broker. The host ignores guest authorization, chooses the upstream and can inject `Authorization` or `X-Api-Key`. Routes are exact text Chat Completions/model or Git smart-HTTP repo/operation grants, **not** arbitrary HTTP or ref-level Git controls. Any process in the VM can call them. `off` has no route; `open` has public egress but no Bay broker. Neither is a credential mode.

Today grant files under `$BAY_HOME/authority` are operator-only `0600` **plaintext**. Grants expire within 24 hours, may survive stop until expiry, and are not [transferred](../reference/transfer.md). A [scoped OMP gateway](../reference/network.md#use-one-host-omp-account-through-a-scoped-gateway) is a specific integration, not generic subscription support. Profiles publish reviewed non-secret bytes; even a signed release cannot authorize an account. The rest of this document proposes new behavior.

## Host declaration and approval

Example excerpt from `$BAY_HOME/workspaces/<uuid>/bay.toml`, outside all agent-writable trees. This example needs `balanced` and a barrier able to isolate a reader. Names refer to host-enrolled sources and reviewed tool definitions, never guest-supplied paths or commands.

```toml
[inputs]
[inputs.chat]
source = "account:lab-chat"
access = "use"
consumer = "workspace"
operation = "model.chat"
endpoint = "https://model.example.org/v1/chat/completions"
model = "demo-text"
ttl = "15m"
required = true

[inputs.rules]
source = "sealed:invoice-schema"
access = "use"
consumer = "workspace"
operation = "schema.validate"
portable = true
required = false

[inputs.palette]
source = "sealed:private-palette"
access = "read"
consumer = "tool:preview"
delivery = "fd"
portable = true
required = false
```

- `account:` is a local binding to one provider, account identity and allowed credential mechanism in an operator-controlled secret store. `sealed:` is an immutable captured revision, not a live mount. `portable` defaults false and applies only to sealed objects. Neither TOML nor profile templates accept secret literals, shell resolvers, interpolation or implicit host environment/home discovery. Account inputs only support `use`.
- Resolve profile references into `bay.lock` together with input names, opaque revisions, ciphertext digests, exact operations, tool/image digests and required barrier features. Keep private source paths, actual account mappings, decryption identities and approvals in a separate local registry. A reusable profile may request a slot, not populate a grant. Reject unknown fields, conflicting mappings and ambiguous consumers. Never merge two requests into broader authority.
- Plan without opening a secret: show effective UUID, source alias/revision, who sees bytes versus results, endpoint, scope, expiry, outbound paths, required isolation and missing bindings. Apply only after an operator approves this exact resolved scope under local ceilings. Bind approval to host owner, immutable Bay UUID, ownership generation, policy revision, source identity/version and consumer definition. A rename changes none of these. A changed recipient, reader, operation, profile code affecting the reader, or wider data path needs review. A rollback cannot restore an old approval.
- Missing/locked/unapproved means **withheld**. Block a required launch before running the tool; show optional omissions explicitly. An operator may open a recovery session without inputs. A failed adapter, unavailable keyring or unsupported barrier must not select a sibling account, plaintext file, broader network mode or workspace-wide reader. No automatic import of legacy plaintext grants.

## Runtime contract

**Brokered use.** Bind each private transport to a host-created runtime and fresh run epoch, never a UUID or tool name asserted in request data. Intersect local ceilings, resolved request, approval, current network policy and an unexpired lease on every operation. Preserve `balanced`-only network grants, existing URL/DNS/TLS checks, fixed request schemas and no redirects, forwarded auth or arbitrary destinations. Resolve the exact account on the host only after admission; rebuild the request and inject at the last hop. No secret lookup API. Bound time, body, concurrency and shared account spend where enforceable; refuse a required limit that cannot be enforced. Trust the approved upstream not to return its key. Generic error responses and response filtering are not proof against a malicious endpoint.

For `rules`, expose a bounded validation call returning a boolean, not a file handle, diagnostics quoting the schema or a general evaluator. Disable external references, plugins and network in the adapter. Repeated queries may reveal rules: limit calls and approve that output explicitly. A guest-callable adapter is a broker route, not an exception to `off`. Cold provisioning of an approved **non-credential** local file can work offline without a route; it must not trigger a remote fetch or unlock an account.

**Who is the reader?** `workspace` means every process within that trust boundary. `tool:preview` means a separate host-supervised compartment with a pinned executable and dependencies, private invocation channel, no shared process inspection, writable plugins, inherited environment, unrelated descriptors, network or arbitrary subprocesses. Expose only declared input and output formats. A tool-only `use` lease also belongs exclusively to that compartment; never publish it on the common relay. A name, executable path, PID, environment flag or same-user wrapper is not isolation. A plugin, shell or agent executing inside the reader can access what it reads. If only workspace isolation exists, reject `tool:` rather than relabel it. The operator can separately approve `consumer = "workspace"` for `read` as full disclosure.

**Plaintext read.** After a fresh release decision deliver one read-only descriptor to the approved invocation, or a private ephemeral read-only file for path-only tools. No persistent home, environment, argv, project path, secret mount shared with siblings or VM memory snapshot. Disable dumps and durable spill in the delivery path; refuse when the required isolation is unavailable. Tear down the compartment and temporary storage on exit, expiry, revoke or crash recovery. Unlinking cannot recall open descriptors, copied bytes, outputs, notes or history. Even an isolated preview can intentionally reveal its input in its output.

**Lifetime.** Leases end at the earliest of policy TTL, source expiry, revoke, stop or epoch change. Detach does not renew. A cold start may issue a fresh lease only under still-valid local approval; a read release is per invocation. On tightening, rotation or retirement, deny new work first, cancel streams, drain admitted work and retire the old epoch before reporting success. Pending teardown blocks relaunch. Restart closed after a crash. Revoke at the provider too if bytes were disclosed; no action undoes a completed request.

## Sealed copies and recovery

1. **Capture once on the trusted host.** Select one bounded regular file outside every exposed tree. Use descriptor-relative traversal, reject symlinks, multiple links, special files and concurrent changes. If an original is already readable through an Original folder, Copy seed, history or profile, sealing a second copy cannot protect it. Resolve overlaps **before** the first `origin` capture or launch; refuse the protected claim and require a clean source. Do not silently edit the user's tree or omit ordinary files from a promised recovery point.
2. **Seal a new immutable revision.** Use a maintained [age v1](https://c2sp.org/age) implementation with a fresh file key per object, local host recipient and optionally a separately held recovery recipient. Encrypt a versioned record containing the Bay UUID, slot, random revision, length and bytes. Atomically publish only complete ciphertext in private host storage. Pin its digest in the trusted inventory; no public plaintext hash of a guessable secret. Encryption alone does not authenticate the publisher. Verify trusted manifest provenance, digest, complete authenticated stream and inner binding **before** releasing any bytes. Never accept guest-provided ciphertext as the current revision.
3. **Preserve history, not access.** [Checkpoints](checkpoints.md), including immutable `origin`, pin sealed revision references; retain referenced ciphertext independently of the active selection. No unseal on list, diff, restore or `bay apply --dry-run`. Show revision changes, not contents. Neither Original edits nor Apply from Copy, Git publication, profiles or [peer channels](peer-channels.md) distribute protected objects or grant handles. A normal file produced after `read` can still contain the data. Mark the workspace and subsequent snapshots as potentially sensitive; require separate review before outbound publication. Do not claim a scan or path exclusion can sanitize them.
4. **Move or back up explicitly.** `bay migrate --dry-run` inventories every referenced revision, missing dependency, recipient and target capability. A portable encrypted backup may include opted-in ciphertext and its authenticated inventory, never private keys, account values, grants or unlock state. List local-only dependencies as unavailable remotely; refuse a requested self-contained recovery if any are missing. A TOML backup describes the request, not the data. Verify a destination public key independently and reseal on a trusted host, or recover using the separately held recovery identity. Adding a recipient discloses to that key holder; removing it cannot invalidate their old copy. Loss of all identities means unrecoverable bytes.
5. **Reapprove locally.** Import stopped, network-off and locked, even for a move retaining the UUID. Verify ownership/fencing, reconcile revisions against trusted local history, inspect the new barrier and rebind accounts explicitly. Require fresh destination approval before release. A fork has a new UUID: omit protected inputs by default; an authorized copy requires a newly sealed record bound to the fork, not an alias to the parent's authority. Same-host barrier changes also invalidate live leases and require review of the effective boundary. Old data may be restored deliberately, never old permissions.

## Audit and acceptance gates

Record host-only, access-controlled decisions: time, operator or runtime identity, UUID/generation/epoch, policy revision, opaque slot/revision, consumer, operation, result/reason, expiry and correlation ID. Record approval, denial, use, plaintext release, recipient change, export and revocation. Persist an intent before disclosure; if interrupted report outcome unknown, never replay automatically. No secret, request/response body, input bytes, raw provider errors, environment, sensitive path or reusable handle in logs, plans or receipts. The [operator account](../operator-boundaries.md) and authorized decryption key holders remain trusted.

Proposed checks with disposable registries, synthetic canaries and controlled endpoints only:

- A model request reaches only the chosen witness with the expected host header; guest settings, logs, checkpoint and archive contain no broker key. Wrong Bay, model, operation, expired lease, revoked stream, `off` and `open` yield no further upstream work.
- A shared relay works from a second workspace process as advertised. A tool-only route does not. An unsupported barrier blocks activation. The isolated validator returns only its declared result; an explicit reader receives exact bytes and can retain a copy despite revoke.
- Reject an overlapping Original source, changed source, swapped slot, truncated envelope and wrong key before release. An interrupted seal leaves the prior revision intact. Changing a profile head or restoring `origin` cannot revive grants or roll back revocation.
- Rename retains references. An unrelated host recovers portable bytes only with the separate key and fresh authorization; a local-only slot stays missing. A fork, peer transfer, host sync and barrier change carry no live authority. Inspect audit records and failure output for canaries.
