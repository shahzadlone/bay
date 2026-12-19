# Reuse lab · workspace operations, retrieval and recovery

[Experiment index](ecosystem-reuse.md) · [Programmable prototype](../../tools/programmable/README.md) · [Source interchange rules](../../tools/programmable/bwf/PROFILE.md)

**2026-12-19 · Linux x86-64 · research only.** Use the Bay sources at `ba90be0` for these fixtures. Binary pins below identify the local tools actually used; a pin does not prove a reproducible build from this revision. The process sandbox, Gents and Rust helpers are real. Identities, documents, grants and test inputs are synthetic. The tool driver schedules calls deterministically, not through a paid model. No user registry, account, external deployment or existing Herdr pane is required. None of these results qualifies the daily-use candidate.

## 6. Can a managed application use Bay without access to the controller?

**Yes, for three specific operations.** The [JS workspace object](../../tools/programmable/app/src/main.js) returns requests. It cannot itself choose another workspace, execute a host command or open the administrative interface through this contract. Gents executes the application with embedded Afterburner; [the host](../../tools/programmable/workflow.py) checks the current step and applies the approved effect through the Bay adapter. The application runs in preview mode, not as an installed plugin. The result is a working demonstration of an SDK pattern, not an authenticated general-purpose SDK.

```mermaid
sequenceDiagram
    participant J as Managed JS
    participant H as Trusted host
    participant B as Data Draft
    J->>H: Read input.json
    H->>B: Check current head and read bytes
    B-->>H: Input and manifest
    H-->>J: Value plus next step grant
    J->>H: Propose result.json
    H->>B: Create approved bytes and read back
    H-->>J: Next step grant
    J->>H: Request checkpoint
    H->>B: Save and verify new point
    H-->>J: Point ID
    J-->>H: Acknowledge point
```

### Reproduction and controls

Use the [lab prerequisites](../../tools/programmable/README.md#run-the-example). Set `BAY`, `BWF` and `GENTS` to absolute, independently trusted executable paths. Run from the Bay checkout as an unprivileged user with delegated cgroups; allow only disposable private homes. The temporary directory contains a plaintext **synthetic** envelope. Keep it only through experiment 12.

| Tool | SHA-256 |
| --- | --- |
| Rust Bay host | `52482867714bc843b25056e77171b003adb4e1dbcdb00bd2cb151d376b1f9822` |
| bay-bwf | `c2c821611a42b7d912050b15c976333068c5c869de24ede4852972d4c7940891` |
| Gents rc8 | `edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72` |

```sh
umask 077
lab=$(mktemp -d)
mkdir "$lab/home"
systemd-run --user --scope -q -p MemoryMax=3G -p MemorySwapMax=0 -p CPUQuota=150% -p TasksMax=256 \
  env -i PATH=/usr/bin:/bin HOME="$lab/home" LANG=C.UTF-8 \
  python3 -IB tools/programmable/qualify.py --bay "$BAY" --bwf "$BWF" --gents "$GENTS" \
  --number -19 --rounds 2 --out "$lab/recovered.bwf" > "$lab/managed.json"
```

The [qualification driver](../../tools/programmable/qualify.py) first cross-checks two BWF readers, then exercises malformed frames, denied effects, wrong outputs, stale history, grant expiry, replay, cancelled execution, restart and a lost checkpoint reply. A new client recovered the committed point by operation ID. A repeat returned its receipt, not another checkpoint. An intervening source change invalidated the prior runnable build; failing tests stopped the installation preview.

| Case | Observed elapsed time | What the clock includes |
| --- | ---: | --- |
| Four cold reopens | 19,776.03 ms | Four separate starts and managed turns, input −3 |
| Resident node, four turns | 8,206.03 ms | Same initialized identity, new conversation per step, input −3 |
| Resident node, one conversation, round 1 | 1,277.39 ms | Four calls including Bay effects, input −19 |
| Resident node, one conversation, round 2 | 1,179.93 ms | New data Draft, same recipient, input −19 |

Both one-conversation rounds returned **−38** and distinct verified checkpoints. The original input directories had no result file. The host independently checked the expected value. The four-call clock starts after enrollment and connection and ends before the fresh-client readback. This was a shared machine, with other lab activity. One cold observation, one four-turn observation and two single-conversation rounds on different fixtures do not establish a speedup ratio. They do justify retaining a conversation for related steps, **not** one reusable grant for the whole workflow.

**Boundary:** the host compares the head separately from applying each effect. This single-writer exercise does not prove transactional publication under competing writers. A general SDK needs authenticated caller binding, revision-conditional commit, durable operation receipts and recovery without replaying an uncertain effect. Keep grant administration outside the application.

## 8. Which search should an agent use?

**Choose the method from the question.** When asked for a declaration, prefer a language-aware lookup. For concepts, compare lexical and semantic candidates. An exact word match is not a symbol resolution; a vector neighbor is not a definition. Do not force a database or an embedding model onto the exact-name path.

### Experiment

A disposable Rust reader linked the real `bay-scope` library built in experiment 10. It used `Session::new(1)` from the [boundary fixture](../../tools/programmable/policy/tests/boundary.rs), set the revision to the digest of the input lines, and replaced both sets of allowed paths with `src/doc0.js` through `src/doc7.js`. It issued grant 10, supplied the document digest and size for each path, and used `Grants::search → scan → release` for both `Token` and `JsFunction` on each identifier. A ninth document at `src/doc8.js`, `function snapshot() {} // persist undo state`, matched a target but did not have a path grant. Its query was refused before scanning. Only the eight permitted bodies went to local ranking. The trusted harness knew all synthetic bytes. This tests scoped selection with fixed authority, **not** an authenticated DefraDB index or reauthorization after an asynchronous model call.

Reconstruct the corpus in table order with `function NAME() { BODY; } // DESCRIPTION`. Use a single space at each displayed boundary. The bare version drops ` // DESCRIPTION`. The noisy version appends `; see NEXT NEXT` to the description, where NEXT is the following function name, wrapping at the end. This intentionally weights comments against declaration lookup.

| Name | Body | Description | Paraphrase query | Mixed query |
| --- | --- | --- | --- | --- |
| snapshot | `store(tree)` | save a recovery checkpoint | persist undo state | save this revision |
| revert | `load(old)` | bring back a previous version | recover earlier files | load the old version |
| publish | `git.push(ref)` | send commits to a remote repository | upload local changes | push changes to remote |
| absorb | `copy(host,draft)` | import host files into draft | pull external edits | incorporate host changes |
| withdraw | `grants.delete(user)` | cancel access for a user | revoke permission | remove user access |
| attach | `pty.connect(id)` | join an existing terminal | reopen running console | resume a terminal |
| prune | `remove(unused)` | free space occupied by unused objects | reclaim disk storage | clean unused objects |
| fork | `clone(uuid())` | duplicate the project with a fresh identity | independent working copy | start another copy |

Each query targets its own row. Score identifiers by count of case-sensitive whole tokens or named function declarations. For sentence queries score the number of distinct shared `[a-z]+` tokens, without stemming or weighting. For semantic retrieval, use the pinned [all-MiniLM-L6-v2 files](https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/tree/1110a243fdf4706b3f48f1d95db1a4f5529b4d41). Only public dependencies and model files were downloaded. No query, user code or model request went to a provider.

- `onnx/model.onnx` SHA-256 `6fd5d72fe4589f189f8ebc006442dbb529bb7ce38f8082112682524616046452`; `tokenizer.json` SHA-256 `be50c3628f2bf5bb5e3a7f17b1f74611b2561a3a27eeab05e5aa30f411572037`.
- Python 3.14.10, NumPy 2.5.5, ONNX Runtime 1.32.0 CPU, one inter/intra-op thread, `tokenizers` 0.22.2. The initially resolved tokenizer 1.0.0 lacked `enable_padding`; that setup attempt did not produce scores. Earlier memory-pressure readings of 2.49%, 1.67% and 3.29% prevented admission of the search runs. The scored passes started with full PSI avg10 of 0.10% and 0.01% under the unchanged 1% cutoff and over 8 GiB available. Other labs ran concurrently; no latency comparison.
- Encode a padded batch of eight documents, eight identifiers and eight sentence queries, first with paraphrases and then separately with mixed wording. Feed token IDs, attention mask and zero token-type IDs. Average the first model output over unmasked tokens, L2-normalize each vector, then use every query/document dot product. For all methods discard nonpositive scores and break ties by document order.

### Correct target at rank 1 / within the first 3

Each cell reports two counts out of eight; the repeated identifier queries are counted once. No relevance judgments were made by a model.

| Query and ranker | Plain | Bare | Noisy |
| --- | ---: | ---: | ---: |
| Identifier · token count | 8 / 8 | 8 / 8 | 0 / 8 |
| Identifier · JS declaration | 8 / 8 | 8 / 8 | 8 / 8 |
| Identifier · MiniLM | 8 / 8 | 8 / 8 | 7 / 8 |
| Paraphrase · token overlap | 0 / 0 | 0 / 0 | 0 / 0 |
| Paraphrase · MiniLM | 5 / 8 | 5 / 7 | 4 / 8 |
| Mixed · token overlap | 6 / 6 | 5 / 5 | 6 / 6 |
| Mixed · MiniLM | 6 / 8 | 6 / 7 | 7 / 8 |

The paraphrases deliberately have no literal matches in their intended rows. The mixed group was added after seeing that outcome; it is a control, not an independent benchmark. In the bare corpus, the `attach` paraphrase ranked sixth and the mixed question fourth with MiniLM. Vector retrieval is therefore not enough on its own. The noisy case is adversarial to token frequency by construction. This is a routing experiment, not a general code-search leaderboard.

**Next:** keep local lexical and structural lookup; make semantic reranking an opt-in local provider. Before serving shared results, bind candidates to caller, scope, revision and document digest, recheck before release including after revocation, and measure against a larger unseen corpus. The earlier [DefraDB search pilot](workspace-stack-lab.md#7-authorized-code-search-versus-traditional-search) tested database behavior with a different vector baseline. Do not merge those results with these.

## 9. Independent control: replay and release are different operations

The [database experiment](reuse-data-lab.md) examines replication. For a separate **application-level** control run `python3 -IB tools/programmable/revision/qualify.py "$REV"` with [bay-revision](../../tools/programmable/revision/README.md) SHA-256 `e20a0064f98574a296c44cb5788d739f98415e3b6df9f647a575200084ba56f7`, clean environment and the scope above. This command uses temporary local journals, not a network link. Two admission attempts deferred at full memory PSI avg10 3.30% and 2.22%; the run at 0.09% passed all four reported groups.

- Queue while the destination is disconnected. Rebinding the operation or replacing the destination directory failed. Changing the direction at either end invalidated the old approval even after reconnect.
- Transfer two of four required ancestors. The sender recorded `attempted-unconfirmed`, the target had only the first two revisions, and the next review had only two missing. Reconciliation after a lost reply did not publish twice.
- Keep the divergent siblings and a proposed reconciliation. Missing parents, conflicting proposal IDs and an approval from the other journal were rejected. Reverse replay succeeded with separate review. Equal evidence did not make one journal's release plan valid at the other.
- Competing writers, operation receipt lookup, no-replace Git export and changed stored bytes were exercised. The receiving operator's release decision remained independent.

Use these checks **after** transport. They do not establish that DefraDB automatically preserves both proposals, that PINC retries the same operation, or that a physical second device owns the workspace. The fixture's `attest` represents an operator assertion, not an independent build.

## 10. What survives withdrawal and a supervisor restart?

Run the [scope boundary tests](../../tools/programmable/policy/tests/boundary.rs) with Rust 1.85.1, a populated public dependency cache, an empty private target directory, no network and the same resource limits as above:

```sh
CARGO_TARGET_DIR="$lab/policy" cargo +1.85.1 test -j1 --offline --locked \
  --manifest-path tools/programmable/policy/Cargo.toml --test boundary -- --test-threads=1
```

**11 passed, 0 failed.** This includes search and authority controls, not eleven separate restart scenarios. Two complementary restart cases matter:

1. Withdraw a parent and delegated child, leaving a separate grant to the same subject. Reopen the journal. Only the issuer sees its pending work; live grants and old reviews do not return. Have the provider confirm the parent but give an uncertain answer for the child. After another reopen only the child is retried. The recorded sequence is `10, 7, 7`, not `10, 7, 10, 7`. A later damaged journal blocked reconciliation; no new grant was inferred.
2. In a child process remove the provider's marker for binding 7 and exit with code 73 **before** recording confirmation. The next supervisor found the pending record, checked that binding's absence and confirmed it. The independent marker for 20 remained active. The old live permission could not be used. Wrong journal permissions and linked files were rejected.

This tests real process exit and local persistence with a **test provider**, not a real remote Vera revocation, a power cut or rollback-resistant storage. The [provider interface](../../tools/programmable/policy/README.md) should keep ownership of provider verification. Before claiming remote withdrawal, repeat against a real authenticated provider, disconnect it before acknowledgment and check the affected and unaffected relationships independently after restart.

### What happens if we also ask the real local Vera evaluator?

In a separate bounded run, three successive Rust processes shared one private `Grants` journal. The harness reused the same synthetic `Session` implementation, child and leaf IDs as the crash case. It started the existing [bay-vera helper](../../tools/bay-vera/src/main.rs) afresh for each decision (executable SHA-256 `0716994c5bf8d3f9c8eb4173fbcc1dd8096158f77239cb4d052741cd60b58ff4`). Admission was deferred at full memory PSI avg10 2.51% and succeeded at 0.01%.

Use a synthetic `note.v1` read with actor and audience `00000000-0000-4000-8000-000000000007`. Format each numeric binding as a 64-digit lowercase hexadecimal note digest. For each binding, use the fixture's `prepare(leaf, leaf.edit(id))` outcome **only as a boolean test signal**: if positive supply the matching audience/digest pair to the helper, otherwise `grant: null`. Require successful exit and exactly `allow` or `deny` followed by LF. This mapping models presence of a host fact. It is not a proposed conversion of edit authority into read authority.

| Supervisor state | Delegated 7 | Independent 20 | Outstanding provider action |
| --- | --- | --- | --- |
| Before withdrawing 7 | Allow | Allow | None |
| After withdrawing 7 | Deny | Allow | 7 |
| First fresh process | Deny | Deny | 7, issuer only |
| Second fresh process | Deny | Deny | 7, issuer only |

For both restarts a `Provider` callback verified the exact binding and returned **no confirmation** after checking the local denial. Both reconciliations stayed `Pending`. That is the desired outcome. [The Vera helper](../../tools/bay-vera/src/policy.rs) computes access from a fresh local projection; it cannot attest to the state of a remote provider. The other grant was not revoked during the live run, but neither live grant was restored. This distinction matters when reopening a backed-up Bay: require fresh authorization, even when historical evidence is valid.

## 12. Can a third node reconstruct the application after the author is gone?

**Yes for this closed source profile.** The qualification process in experiment 6 exited and deleted its runtime homes, registries, source copies and working Drafts. In a new Python process we used the exported envelope, separately captured SHA-256, pinned binaries and existing fixture driver. No previous node home, installed pack, previous live grant or build cache from the original node was supplied. Original fixture sources still exist in the checkout; the new build was given only the unpacked directory.

| Recorded object | SHA-256 |
| --- | --- |
| BWF envelope for this run | `c24a921804694b741ebc8478f786801ef61c28b2edf2448d9ff567855aed679a` |
| Gents source | `17c4a7b9f84871640838997722dc2b584d44f641c0e151e8016d2520ef9fea79` |
| Managed artifact on all three nodes | `9257e5b912d3513ecfb7197bb1c7546fe498c3b728632cfb794db829284f2566` |

The envelope includes issuer and build references; expect its digest to change on a new run. Verify executable pins again. The following reproduces the second process using the lab variables above; run inside the same bounded, clean environment with those variables explicitly forwarded. Do not disable Python assertions.

```python
import json, os, subprocess, sys, tempfile
from pathlib import Path
sys.path.insert(0, str(Path('tools/programmable').resolve()))
from demo import Host, runtime, build, execute
lab = Path(os.environ['LAB'])
wire = lab / 'recovered.bwf'
pin = json.loads((lab / 'managed.json').read_text())['sha256']
with tempfile.TemporaryDirectory(dir='/tmp', prefix='brec-') as tmp:
    base = Path(tmp)
    host = Host(Path(os.environ['BAY']), base)
    src = base / 'restored'
    def unpack(key):
        return subprocess.run([os.environ['BWF'], 'unpack', wire, key, src], capture_output=True)
    assert unpack('0' * 64).returncode != 0 and not src.exists()
    result = unpack(pin)
    assert result.returncode == 0
    old = json.loads(result.stdout)
    assert unpack(pin).returncode != 0
    with host.resident(runtime(host, 'rebuild', Path(os.environ['GENTS']))) as node:
        new = build(node, src)
        assert new['issuer'] != old['issuer'] and new['receipt_id'] != old['receipt_id']
        assert new['source_digest'] == old['source_digest']
        print({k: new[k] == old[k] for k in ('artifact_digest', 'archive_digest')})
        for i, n in enumerate([0, 37, -(2**51)]):
            print(execute(host, node, new['artifact_digest'], i, n))
```

A wrong pin left no destination; unpacking twice refused replacement. The third issuer and receipt were new. Both the artifact and archive matched the historical digests. The three inputs returned `0`, `74` and `−4503599627370496` in 1,250.41, 1,271.20 and 1,296.95 ms respectively, each with a different verified point. Those are individual workflow times, **not** complete recovery times.

The envelope carries `src/main.js` and `tests/basic.json` plus references. The host provides Gents and the fixture protocol separately. This is not dependency discovery for arbitrary projects, installed-state restoration, Git fidelity or migration of an active process. Keep build recipes and deployment approvals separate from source transport. Rebuild on the receiving identity and verify actual behavior before enabling installation.
