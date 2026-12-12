# Network modes and service grants

| Project mode | Guest egress | Host credentials |
| --- | --- | --- |
| `off` | No data-plane routes, including the model broker. A virtual NIC and default route can still appear **inside** the guest. Enforcement is in the host runtime. | None |
| `balanced` | Same default deny, plus one guest-to-host vsock port for this project's HTTP service broker. No route exists until the operator grants it. | Injected at the approved upstream only |
| `open` | Public Internet and gateway DNS. Default ingress and egress deny; the only allows are gateway DNS and egress to the native `public` group. No published ports or broker. | None supplied by Bay |

A terminal, guest provisioning and snapshotting are host-initiated control operations. They do not mount a host folder, expose a manager socket or grant a guest a host command runner. `off` is not a promise that a VM image contains no previously saved private data. Open Internet is a disclosure channel; a public server can relay traffic on its own behalf. The classifier is not an organization-specific firewall for public addresses routed into a private WAN. Scope this deployment to trusted host routing; do not rely on it behind unusual NAT64 or VPN remappings without validating that environment.

## Grant a model or Git operation

Run grants on the **host**. Flags precede the project ID and grant name. Grants require a balanced non-worker project; names must be unique until revoked and `--ttl` is required (maximum 24h). Restore uses an independently named VM in `off` mode; it does not inherit authority. Network and vsock bindings are create-time settings in msb v0.8.4, not an editable guest preference.

```sh
# An explicitly trusted local OpenAI-compatible text chat endpoint; no credential needed.
bay policy grant-model --url http://127.0.0.1:8080/v1/chat/completions \
  --model local-qwen --ttl 15m research local

# For an upstream requiring an API key, read the complete header value from stdin.
# This is deliberately a dummy credential. Never put a real value in argv, shell history, or a profile.
printf '%s\n' 'Bearer TEST-ONLY' | bay policy grant-git \
  --url https://git.example.org/team/project.git --operation fetch --ttl 10m \
  --header Authorization --credential-stdin research origin

bay policy list research
bay policy revoke research origin
```

The guest's fixed transport is `http://127.0.0.1:48891/NAME` and the **same upstream path**. For the model above set the client base URL to `http://127.0.0.1:48891/local/v1` and model ID to `local-qwen`. The client may require a syntactic API-key value; any guest-supplied Authorization is discarded. For Git, run `git clone http://127.0.0.1:48891/origin/team/project.git` inside the guest. Supply a separate `--operation push` grant and use its URL as a push URL if needed. Bay does not rewrite unrelated Git remotes. Terminate the grant with `revoke`, rather than just removing a URL from guest settings.

- Model grants permit only `POST` to the exact `.../chat/completions` path, for the exact model. The supported subset is OpenAI-style text messages, streaming, sampling options and guest-side function tools. Unknown fields, URL/media input, hosted tools and other APIs are refused rather than forwarded. This is not OpenAI Responses, a login adapter or provider billing control. Any process inside the authorized VM can use its grants.
- A Git grant identifies the exact repository path ending in `.git`. `fetch` permits smart-HTTP discovery and upload-pack, `push` discovery and receive-pack. No arbitrary query strings, sibling repos, dumb HTTP object paths, Git LFS, submodule URLs, ref-level restriction or SSH. A push grant is authority for **any ref** accepted by that upstream credential; use server-side branch protection and narrower tokens as appropriate.
- HTTPS verifies the service name with system roots. DNS names must resolve to public IPs; Bay dials the checked IP rather than doing a second lookup. For an operator-selected local service use an explicit loopback IP and unprivileged port. Plain HTTP on other addresses, userinfo, escaped or ambiguous paths and redirects are refused. A local service itself must be trustworthy, authenticated if necessary, and not a relay to arbitrary host resources. An IP/port grant trusts the service occupying that port for its lifetime.
- Only `Authorization` or `X-Api-Key` can be injected, from stdin. No guest-selected upstream, header pass-through, cookies, redirect following, proxy environment, subscription login files or SSH agent. Broker errors are generic; requests, secret headers and upstream error bodies are not logged. A trusted endpoint must not echo credentials in successful response data. Credentials at rest are operator-owned **unencrypted** `0600` grant files inside `BAY_HOME/authority`, outside the guest and export. Expired records are inert; revoke to delete them. A host account with access to this state is trusted.
- Revocation removes the name first, cancels active requests for that grant, and waits for local request leases to drain. Expiry also cancels streams. Stop closes the broker, not just its listener. Neither can undo an operation already performed upstream (a Git push, consumed tokens, or server-side work). Stopping the VM leaves unexpired grants for that same VM's next start.

## Use Pi 1.9.1 without giving the guest a credential

A guest running Pi does **not** inherit the host's OMP subscriptions, API keys, environment, keychain or login state. Use a Pi-equipped image and the `balanced` model grant above. Inside the guest, create `/home/dev/.pi/agent/models.json` (create its parent directory first). For the `local` grant:

```json
{
  "providers": {
    "bay-local": {
      "baseUrl": "http://127.0.0.1:48891/local/v1",
      "api": "openai-completions",
      "apiKey": "guest-placeholder",
      "models": [{ "id": "local-qwen" }]
    }
  }
}
```

Select `bay-local/local-qwen` in Pi, or launch `pi --offline --provider bay-local --model local-qwen`. The `apiKey` above is intentionally public; Bay discards the guest header. The guest URL is the relay, **not** the upstream host's loopback URL. For a credential-free upstream, use the first `grant-model` command above unchanged. For an upstream requiring a header, use this **instead** on the host (revoke any existing `local` grant first):

```sh
printf '%s\n' 'Bearer TEST-ONLY' | bay policy grant-model \
  --url http://127.0.0.1:8080/v1/chat/completions --model local-qwen \
  --header Authorization --credential-stdin --ttl 15m research local
```

This example is for a synthetic local service. For an approved real service, pipe a scoped header value from the operator's secret manager, never from a guest. A key-backed upstream uses that key's account, quota and billing; activating 25 sessions does not create 25 separate allowances. A subscription login is a provider-specific flow, **not** a reusable Chat Completions API key. Some plans issue dedicated API keys: use one only if its endpoint, protocol and terms support this usage. Bay neither translates OAuth logins nor refreshes tokens. For direct Pi sign-in, `open` and a separate authorized guest login would be a different trust decision: the guest (and potentially a cold backup of it) then holds the credential.

| Pinned client | Default model configuration | Default saved credentials |
| --- | --- | --- |
| [Pi 1.9.1](https://github.com/earendil-works/pi/blob/v1.9.1/packages/coding-agent/docs/configuration.md) | `~/.pi/agent/models.json` (JSON); `PI_CODING_AGENT_DIR` can relocate the agent directory | `auth.json` there, keyed by provider, with typed API-key or OAuth records; [supported subscriptions](https://github.com/earendil-works/pi/blob/v1.9.1/packages/coding-agent/docs/subscriptions.md) differ by provider |
| [OMP 19.4.11](https://github.com/can1357/oh-my-pi/blob/v19.4.11/packages/coding-agent/src/session/auth-broker-config.ts) | `~/.omp/agent/models.yml` (YAML) | Local SQLite `~/.omp/agent/agent.db` by default; profiles, XDG layout or a configured OMP auth broker can change the source |

These are not interchangeable formats. Do not mount or copy either client's private store, configure an OMP auth gateway into the guest, or export host credential variables to Pi. Neither a local model nor a subscription is required to start a terminal.

**Compatibility check:** The digest-pinned Pi 1.9.1 Linux release rendered two synthetic streamed replies in a loopback-only network namespace. Each `pi --offline --no-session --provider bay-local --model local-qwen -p hello` run sent one text request with function tool definitions through the production Bay broker. The local test upstream observed the exact granted path and model, once with only the host's dummy Authorization and once with no Authorization. This used a test TCP-to-Unix bridge in place of the VM's vsock relay; it was not an end-to-end Pi VM run, a tool execution, an OAuth login or a paid/provider compatibility test. The separate native test below exercises guest transport. No broker rule change was needed.

## Use one host OMP account through a scoped gateway

Pi can call [OMP 19.5.1's `auth-gateway`](https://github.com/can1357/oh-my-pi/blob/v19.5.1/docs/auth-broker-gateway.md#client-tokens) through a balanced Bay grant. It cannot consume a host subscription merely because OMP is installed. The trust chain is **project → Bay grant → scoped OMP client → one authorized account**. Direct OMP `auth-broker` access is **not** an alternative: its trusted clients can read provider keys and access tokens.

**Once on the trusted host**, use the supported OMP sign-in for the account, subject to the provider's terms. Select one exact `provider/model` served by the gateway and the matching OAuth `identityKey` from `omp usage accounts`; do not guess an identity from a display name. The following uses the **synthetic** IDs from the qualification run. Replace all three selections for a real integration. Start the broker in the account's trusted OMP configuration, not in a guest: `omp auth-broker serve --bind=127.0.0.1:8765`. Keep both listeners and their master token files host-only.

```sh
# First setup only: use a NEW directory outside the profile, repo and backup.
set -eu
umask 077
dir="$HOME/.bay-omp-client"
mkdir -m 700 "$dir"
provider=lm-studio
model="$provider/bay-witness"
account=account:selected
openssl rand -hex 32 > "$dir/client.token"
digest=$(tr -d '\n' < "$dir/client.token" | sha256sum | cut -d' ' -f1)
jq -n --arg d "$digest" --arg m "$model" --arg p "$provider" --arg a "$account" \
  '{bay:{tokenSha256:$d, models:[$m], accounts:{($p):[$a]}}}' > "$dir/clients.json"

# In its own supervised host process, using the broker's token file in the same OMP config:
OMP_AUTH_BROKER_URL=http://127.0.0.1:8765 omp auth-gateway serve \
  --bind=127.0.0.1:4000 --clients="$dir/clients.json"
```

Do not omit `models` or `accounts`, use a wildcard, or set `--no-auth`. With `accounts` set, a missing OAuth identity is a denial, **not** permission to use a stored or environment API key. For a key-only service use a separate, explicitly approved [direct grant](#grant-a-model-or-git-operation) instead of removing the account constraint.

**Authorize only reviewed stable project IDs**, on the host. For example, in a shell with `dir` and `model` set as above:

```sh
for id in research; do  # add only explicitly approved balanced project IDs
  { printf 'Bearer '; cat "$dir/client.token"; } | bay policy grant-model \
    --url http://127.0.0.1:4000/v1/chat/completions --model "$model" \
    --header Authorization --credential-stdin --ttl 15m "$id" selected || exit 1
done
```

These are independent grants, not a transaction. On error inspect grants already issued before retrying. **Publish Pi's nonsecret settings once** using a [reviewed profile](profiles.md) targeting `.pi/agent/models.json`. For the synthetic example the complete file is:

```json
{"providers":{"bay":{"api":"openai-completions","baseUrl":"http://127.0.0.1:48891/selected/v1","models":[{"id":"lm-studio/bay-witness"}]}}}
```

Inside the project, `pi --offline --provider bay --model lm-studio/bay-witness --api-key guest-placeholder` uses that entry. The last argument is a **public placeholder**, never a host secret. Pi 1.9.1 refused the custom provider without it or an equivalent local key setting. Keep `apiKey` assignments out of published profiles; for a native Pi preset, the trusted tool image can supply the public placeholder in its Pi launcher. The profile can follow across projects, but it neither issues nor renews authority. `bay policy revoke research selected` disables the project route. To withdraw the shared gateway client everywhere, atomically replace `clients.json` without its entry; OMP reloads approximately every 10 seconds and does not cancel already admitted work. This shared upstream client is not per-project billing or a fleet budget, and any process with the project route can call it.

**What ran:** Release Pi 1.9.1, the production Bay grant/broker, release OMP 19.5.1 `auth-gateway serve` and `auth-broker serve`, and a loopback LM Studio protocol fixture, in a fresh user/PID/network namespace with only `lo`. The trusted test broker held two synthetic OAuth-shaped identities and a stored API key; the gateway also had a dummy environment key. Pi rendered one streamed reply. The fixture saw exactly the selected account's dummy access token and the unqualified upstream model. Wrong account, alternate model/role, catalog/admin paths and ungranted routes produced no extra inference. A subsequent quota `429` went back to the gateway client without using the sibling or either API key. Revoking the Bay grant denied the next request; removing the gateway client denied its bearer after reload.

This was **not** a live subscription, sign-in, token refresh, LM Studio login, VM or Podman integration. The synthetic broker records exercise account selection, not issuance. The gateway intentionally ignores host `models.yml` base URL overrides; a local Pi model definition cannot redirect a real subscription provider to a test server. Do not disable TLS checks or substitute the gateway master token to force a positive result.

To reproduce on Linux/x86-64 with Python 3.12+, `ip`, unprivileged user/network namespaces and the [OMP executable](https://github.com/can1357/oh-my-pi/releases/tag/v19.5.1) and [Pi release archive](https://github.com/earendil-works/pi/releases/tag/v1.9.1) (runner checks both SHA-256 digests):

```sh
work=$(mktemp -d)
go test -c -o "$work/policy.test" ./internal/policy
python3 -I tests/e2e/model_gateway.py --omp /path/to/omp-linux-x64 \
  --pi-archive /path/to/pi-linux-x64.tar.gz --policy-test "$work/policy.test"
rm -r "$work"
```

## Runtime and verification

`off` uses `--no-net`; `balanced` uses it plus exactly one `--vsock PRIVATE_SOCKET:48891`. There are no mounts or published ports in these arguments. `bay-guest relay` listens only on guest loopback and can dial only vsock host CID 2, port 48891. On the host each VM gets its own private Unix socket; this socket implements service HTTP only, not policy management. No generic CONNECT proxy is part of Bay. Native protected `--secret` substitution scopes by host and cannot enforce an exact repository operation or model, so it is not used for these grants.

`open` uses explicit native rules. The v0.8.4 [address classifier](https://github.com/superradcompany/microsandbox/blob/v0.8.4/crates/network/lib/engine/policy/destination.rs) excludes the host interfaces and gateway, directly connected interface networks, private, CGNAT, loopback, link-local, metadata and multicast from `public`; it also projects configured NAT64 addresses. Bay additionally denies IPv4 `0/8`, `240/4` and Azure's `168.63.129.16` platform IP before the public allow. [Upstream rules](https://github.com/superradcompany/microsandbox/blob/v0.8.4/crates/network/lib/model/policy/types.rs) are ordered by first matching rule per direction. The DNS exception uses msb's DNS interceptor and its default rebind protection, not a forwarded arbitrary TCP listener.

For reproducible packet-level checks (Linux/KVM, pinned msb binary and sibling firmware, built Bay image including smart-HTTP Git, and static `bay-guest`):

```sh
BAY_POLICY_MSB=/absolute/path/to/msb \
BAY_POLICY_IMAGE=/absolute/path/to/guest-image.tar \
BAY_POLICY_GUEST=/absolute/path/to/bay-guest \
  go test -count=1 -run TestNativeEnforcement ./internal/policy
```

The test creates a fresh short private runtime, loads the archive with no pulls, verifies transferred guest helper bytes, and removes only its own VMs. A non-forwarding loopback test witness discriminates a permitted **public-class** address from private/metadata and default-denied destinations without contacting external servers. A host gateway canary has an independent positive control. It also exercises an approved route, a denied route and a disabled broker using an actual guest. These are controlled reachability checks, not a claim to have tested every provider, route or network topology. `go test ./internal/policy` without those variables tests request scoping, redirect handling, expiry and stream revocation on local endpoints.
