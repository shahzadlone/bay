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
