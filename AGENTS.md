# Working on Bay

This checkout owns the `bay` host CLI, `bay-guest`, guest images and the runtime/backup boundary. Start here in a new development session; no parent checkout or previous agent transcript is required. Start with [the plan](PLAN.md), [the user flow](docs/getting-started.md) and [the measured acceptance limits](docs/acceptance.md). Historical design proposals do not override the current implementation or evidence.

- From the repository root: `make build check test`. Use a disposable `BAY_HOME` for integration work. Do not borrow a user's registry, Herdr session, credentials or live VMs.
- Keep public examples synthetic. `.build/`, guest disks, backups, keys and raw test receipts are local data, not source. Use the documented resource guard for fleet experiments; 50 saved projects is not proof of 25 concurrent agents.
- Session Map is a separate optional picker; its integration is the Bay CLI, not a shared Go package. Use [the acceptance report](docs/acceptance.md) for qualification protocols. Keep HTML field guides in Notes only, never in Bay. Use repository-relative documentation links and avoid personal repository URLs.
