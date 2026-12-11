# Working on Bay

This checkout owns the `bay` host CLI, `bay-guest`, guest images and the runtime/backup boundary. Start here in a new development session; no parent checkout or previous agent transcript is required. Start with [the plan](PLAN.md), [the user flow](docs/getting-started.md) and [the measured acceptance limits](docs/acceptance.md). Historical design proposals do not override the current implementation or evidence.

- From the repository root: `make build check test`. Use a disposable `BAY_HOME` for integration work. Do not borrow a user's registry, Herdr session, credentials or live VMs.
- Keep public examples synthetic. `.build/`, guest disks, backups, keys and raw test receipts are local data, not source. Use the documented resource guard for fleet experiments; 50 saved projects is not proof of 25 concurrent agents.
- The picker lives in [Session Map](https://github.com/shahzadlone/session-map); its integration is the Bay CLI, not a shared Go package. Backend comparisons, the reusable bench protocol and historical results live in the [experiment notebook](https://github.com/shahzadlone/notes/tree/main/experiments/bay). Normal builds do not need either checkout.
