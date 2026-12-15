# Bay

![Bay — Give your agent a project, not your home directory.](docs/media/project-berths.svg)

A **Bay** is a workspace you can leave and reopen. It keeps your project files, private home, settings and saved agent conversations together. Run a shell, OMP, Pi or your own command.

[Interactive walkthrough](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html) · [Set up Bay on Linux](docs/getting-started.md#first-project-on-this-laptop) · [Command guide](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#commands)

> **Product preview.** The screens and examples below illustrate the production workflow. The [current CLI](docs/getting-started.md) runs Linux microVMs with private checkouts. Guided setup, other barriers, Live editing and the recovery timeline are design previews.

## Two choices define a workspace

**Barrier — what can the agent reach?** Choose the lightest option that meets your requirements. Bay never silently switches to a weaker one.

| Barrier | Choose it for | Tradeoff |
| --- | --- | --- |
| **Process sandbox** | Everyday edits with local tools and on-demand RAM and disk | Shares the host kernel |
| **Rootless container** | A repeatable toolchain per project | Shares the kernel; writable mounts expose real files |
| **Sandboxed container** | Extra checks between programs and the host kernel | Some debuggers and builds need compatibility testing |
| **MicroVM** | A private Linux kernel and project disk | Boot time and guest resource limits |
| **Full VM** | A complete OS with its own services and devices | Larger images and more upkeep |

**Mode — which files change?** Even a separate kernel can’t protect files you let the agent overwrite.

- **Live Mode — Original Workspace:** edit the same files as your host editor. Changes and mistakes are immediate.
- **Draft Mode — Copy Workspace:** work in a persistent copy. Review changes before they reach the original.

## Open your first project

```sh
cd ~/work/atlas
bay
```

On first open, name the workspace, choose a barrier and mode, then review its permissions. Choose **Shell** to start tools yourself, or select an agent as the entry. A **profile** reuses approved settings across projects without sharing your entire home.

Next time, `bay` returns to the existing workspace. A live terminal reattaches; after a stop, Bay starts the configured program on the saved files.

## `bay -i` · Find work and resume

```sh
bay -i                  # Browse projects and their Git status
bay open --id atlas     # Open directly from any folder
bay stop atlas          # End processes from the host; keep the files
```

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/console.svg">
  <img src="docs/media/console.gif" alt="Bay Console preview: select Atlas, inspect two changed files and one unpushed commit, then reattach to OMP in its private Draft.">
</picture>

Use **↑/↓** to select a workspace and **Enter** to open it. **Detach** leaves jobs running. **Stop** releases runtime resources. The Git column compares against the last known upstream, not a live GitHub fetch.

## Review a Draft before it leaves Bay

```sh
bay checkpoint create --name before-refactor  # Save a recovery point before editing
bay apply --dry-run                           # Preview Draft → original without writing
bay resolve --direction apply --path src/parser.rs
bay apply                                     # Review and confirm the outgoing changes
```

![Apply preview: the host changed a timeout and Atlas improved the error. Resolve stages a merge that keeps both edits. Nothing is written until confirmation.](docs/media/review.svg)

**Resolve** stages a decision when both copies changed. **Apply** writes selected changes to the original. **Absorb** brings changes into the Draft instead: preview with `bay absorb -n`, then review with `bay absorb`. Neither commits nor pushes.

A **checkpoint** lets you recover an earlier version. It doesn’t replace an [independent encrypted backup](docs/reference/transfer.md).

## Change protection without starting over

```sh
bay migrate --barrier microvm --dry-run
```

Need a separate kernel for integration tests? Preview the tool, storage and permission changes. After approval, Bay stops the source, verifies a backup and checks the destination before switching. The workspace keeps its identity, mode and history. Only one copy becomes writable.

[Try the barrier switcher](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#switcher) · [Share a patch between Bays with DefraDB](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#channels) · [Trust boundaries](docs/operator-boundaries.md) · [Implementation plan](PLAN.md)
