# Bay · Illustrated field guides

**[Start the illustrated walkthrough →](https://sourcenetwork.github.io/bay/artifacts/index.html)**

Follow Atlas from a private shell to a reviewed change. These interactive guides describe the intended product. For real projects, check [daily-use qualification](../acceptance.md#daily-agent-readiness) and the [Rust operator guide](../reference/rust.md).

| Read in order | What to try | Source |
| --- | --- | --- |
| [A day in Bay](https://sourcenetwork.github.io/bay/artifacts/index.html) | Reopen Atlas, try a Live or Draft edit, then change the original during review. | [HTML](index.html) |
| [Workspace specification](https://sourcenetwork.github.io/bay/artifacts/specification.html) | Search commands, try a retention policy and configure two independent peer directions. | [HTML](specification.html) |
| [Programmable Bay](https://sourcenetwork.github.io/bay/artifacts/stack.html) | Follow one proposal through Gents, Afterburner and DefraDB. Find out when approval stops being valid. | [HTML](stack.html) |

## Companion studies

| | Field guide |
| --- | --- |
| <picture><source media="(prefers-reduced-motion: reduce)" srcset="bay-dynamic-barriers.png"><img src="bay-dynamic-barriers.gif" width="235" alt="A lighthouse marks five berths"></picture> | **01 · [Dynamic barriers](https://raw.githack.com/shahzadlone/bay/main/docs/artifacts/bay-dynamic-barriers.html)**<br>Choose two providers. See how the files move, what must be rebuilt and why a weaker boundary needs a trust review. [HTML](bay-dynamic-barriers.html) |
| <picture><source media="(prefers-reduced-motion: reduce)" srcset="bay-wasm.png"><img src="bay-wasm.gif" width="235" alt="A worker enclosed in a glass terrarium"></picture> | **02 · [WebAssembly tasks](https://raw.githack.com/shahzadlone/bay/main/docs/artifacts/bay-wasm.html)**<br>Give a single tool less authority than the agent. Explore capabilities, safe extension points and measured denial cases. [HTML](bay-wasm.html) |
| <picture><source media="(prefers-reduced-motion: reduce)" srcset="bay-portability-lab.png"><img src="bay-portability-lab.gif" width="235" alt="A coastal observatory tracking five lights"></picture> | **03 · [The portability lab](https://raw.githack.com/shahzadlone/bay/main/docs/artifacts/bay-portability-lab.html)**<br>Compare native migration and file transport across a five-by-five matrix. Inspect Git state, download the observations and review the limits. [HTML](bay-portability-lab.html) |

## Earlier artifacts

- [Product field guide](product.html) — end-to-end product specification, not a list of shipped commands.
- [Barrier comparison](barriers.html) — original interactive comparison.
- [Preference review](review.html) and [engineering review](engineering-review.html) — historical decision forms. The [plan](../../PLAN.md) and [portable workspace contract](../design/portable-workspaces.md) record the adopted decisions.
- [README illustrations](media/) — original animations and stills.

## Publishing standalone artifacts

**New guides and all Notes copies must work as one HTML file per guide.** Keep reusable artwork in Bay for development and the repository README. Existing multi-file Bay sources here still use `harbor.svg`, the companion GIFs and PNGs and `media/`; keep this directory together when previewing those sources. Do not copy their asset dependencies into the Notes distribution.

1. Publish each Notes page under `artifacts/bay/`. Keep existing shared HTML URLs working. Inline CSS, JavaScript and SVG; embed other artwork, fonts and data with `data:` URLs or inline data. Include every `srcset`, print and reduced-motion fallback.
2. Use the embedded assets for play/pause and other interactive states. Never construct a sidecar filename at runtime. Optional navigation and citations are fine; rendering and interaction must not need a network, CDN, local server or sibling file.
3. Open each exported HTML file by itself with networking disabled. Verify illustrations, controls, pause/resume and reduced motion. Check for browser errors and unexpected resource loads before publishing.

The examples are local simulations; nothing starts a Bay or contacts a model. GitHub’s file viewer shows HTML source rather than a rendered page.
