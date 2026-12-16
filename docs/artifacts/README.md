# Bay · Illustrated field guides

[Start with the story](https://raw.githack.com/shahzadlone/notes/main/artifacts/bay-private-workspaces-for-coding-agents.html) · [Product specification](https://raw.githack.com/shahzadlone/bay/main/docs/artifacts/product.html) · [Rust operator guide](../reference/rust.md)

The same project can outlive its runtime. Explore the design, then see exactly which combinations were tested. Each title opens the rendered guide; the source links stay in this repository.

| | Field guide |
| --- | --- |
| <picture><source media="(prefers-reduced-motion: reduce)" srcset="bay-dynamic-barriers.png"><img src="bay-dynamic-barriers.gif" width="235" alt="A lighthouse marks five berths"></picture> | **01 · [Dynamic barriers](https://raw.githack.com/shahzadlone/notes/main/artifacts/bay-dynamic-barriers.html)**<br>Choose two providers. See how the files move, what must be rebuilt and why a weaker boundary needs a trust review. [HTML](bay-dynamic-barriers.html) |
| <picture><source media="(prefers-reduced-motion: reduce)" srcset="bay-wasm.png"><img src="bay-wasm.gif" width="235" alt="A worker enclosed in a glass terrarium"></picture> | **02 · [WebAssembly tasks](https://raw.githack.com/shahzadlone/notes/main/artifacts/bay-wasm.html)**<br>Give a single tool less authority than the agent. Explore capabilities, safe extension points and measured denial cases. [HTML](bay-wasm.html) |
| <picture><source media="(prefers-reduced-motion: reduce)" srcset="bay-portability-lab.png"><img src="bay-portability-lab.gif" width="235" alt="A coastal observatory tracking five lights"></picture> | **03 · [The portability lab](https://raw.githack.com/shahzadlone/notes/main/artifacts/bay-portability-lab.html)**<br>Compare native migration and file transport across a five-by-five matrix. Inspect Git state, download the observations and review the limits. [HTML](bay-portability-lab.html) |

## Earlier artifacts

- [Product field guide](product.html) — end-to-end product specification, not a list of shipped commands.
- [Barrier comparison](barriers.html) — original interactive comparison.
- [Preference review](review.html) and [engineering review](engineering-review.html) — historical decision forms. The [plan](../../PLAN.md) and [portable workspace contract](../design/portable-workspaces.md) record the adopted decisions.
- [README illustrations](media/) — original animations and stills.

For offline reading, keep the three companion HTML files, same-named GIFs and PNGs together. Open the HTML in a browser. The interactive examples run locally; nothing starts a Bay or contacts a model. GitHub’s file viewer shows HTML source rather than a rendered page.
