//! Cooked terminal, explicit refresh, no action dispatch or terminal controls.
use super::super::{Inventory, Selection, access, current, line, observe, text};
use crate::Result;
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

fn display(message: &str) {
    for line in message.lines() {
        println!("{}", line.escape_debug());
    }
}

fn list(inventory: &Inventory, selection: &Selection) {
    println!(
        "Workspace snapshot: name, barrier and mode, state, network, Git (use git to inspect){}",
        selection.filters
    );
    let mut hits = Vec::new();
    selection.results(&inventory.items, &mut hits);
    for hit in &hits {
        let row = &inventory.items[hit.index];
        let marker = if selection.index == Some(hit.index) {
            '>'
        } else {
            ' '
        };
        print!(
            "{marker} {}  {}",
            text(row, "id").escape_debug(),
            line(row).escape_debug()
        );
        if !selection.query.is_empty() {
            let matched = hit.matched(&inventory.items, selection.query.len());
            print!("  {}: [{}]", hit.field.label(), matched.escape_debug());
        }
        println!();
    }
    if inventory.items.is_empty() {
        println!("No workspaces yet. Use bay enroll to create one or trash to inspect quarantine.");
    } else if hits.is_empty() {
        println!("No matching workspaces. Use / to clear the filter.");
    } else if selection.index.is_none() {
        println!("No selection. Use / followed by a full ID.");
    }
}

fn git_review(root: &Path, inventory: &Inventory, selection: &Selection) {
    let mut hits = Vec::new();
    selection.results(&inventory.items, &mut hits);
    if hits.is_empty() {
        println!("No matching workspaces.");
        return;
    }
    println!("Git review · filtered snapshot · local checks only, no fetch");
    let mut count = 0;
    for hit in &hits {
        let row = &inventory.items[hit.index];
        let (label, time) = if row["unavailable"] == true || row["version"] != 2 {
            ("unchecked".into(), None)
        } else {
            let result = super::super::git_report(root, row);
            if !super::super::needs_review(&result) {
                continue;
            }
            result
                .map(super::super::git_label)
                .unwrap_or_else(|_| ("unknown".into(), None))
        };
        count += 1;
        println!(
            "{}  {}  {} · {}",
            text(row, "id").escape_debug(),
            super::super::name(row).escape_debug(),
            label.escape_debug(),
            time.as_deref().unwrap_or("time unavailable").escape_debug()
        );
    }
    println!(
        "For review: {count} of {} · includes unknown · r refreshes the library",
        hits.len()
    );
}

pub(in crate::dashboard) fn browse(
    root: &Path,
    mut inventory: Inventory,
    mut selection: Selection,
) -> Result<()> {
    println!(
        "Bay / Read-only library. /text filters by name, ID, entry, preset or tag. / clears. r refreshes."
    );
    println!(
        "Cycle filters: f state, m mode, v barrier. Inspect history [protected | beginning | manual | automatic | pinned | workspace | host | paired | sessions | issues | sealed | receipts]."
    );
    list(&inventory, &selection);
    let mut input = String::new();
    let mut stdin = io::stdin().lock();
    loop {
        print!(
            "list | /text | folder | plan | presets | history | git | git review | wip | wip compare | wip find | resources | shared | storage | traffic | recovery | settings | tools | barriers | transitions | trials | trials storage | groups | coverage | channels | routes | audit | sealed | trash | r | q > "
        );
        io::stdout().flush()?;
        input.clear();
        if stdin.read_line(&mut input)? == 0 {
            return Ok(());
        }
        let command = input.trim();
        match command {
            "q" | "quit" => return Ok(()),
            "list" | "" => (),
            "git review" => {
                git_review(root, &inventory, &selection);
                continue;
            }
            "folder" => {
                match crate::opening::summary(root) {
                    Ok(summary) => display(&summary),
                    Err(_) => {
                        println!("Folder choice unavailable. Check bay default --show privately.")
                    }
                }
                continue;
            }
            "trash" => {
                match crate::trash::summary(root) {
                    Ok(summary) => display(&summary),
                    Err(_) => println!("Cannot inspect quarantine. Check bay trash list."),
                }
                continue;
            }
            "r" => inventory.replace(Ok(Inventory::read(root)?), &mut selection, true),
            "f" | "m" | "v" => {
                selection.filters.cycle(command.as_bytes()[0] as char);
                selection.filter(&inventory.items);
            }
            query if query.starts_with('/') => {
                selection.query = query[1..].trim().to_ascii_lowercase();
                if selection.query.is_empty() {
                    selection.filters = Default::default();
                }
                selection.filter(&inventory.items);
            }
            "plan" | "presets" | "settings" | "routes" | "audit" | "sealed" | "git" | "wip"
            | "wip compare" | "wip find" | "resources" | "shared" | "storage" | "traffic"
            | "recovery" | "channels" | "channels verify" | "transitions" | "barriers"
            | "trials" | "trials storage" | "groups" | "coverage" | "tools" | "history"
            | "history sessions" | "history issues" | "history protected" | "history pinned"
            | "history beginning" | "history workspace" | "history host" | "history paired"
            | "history manual" | "history automatic" | "history sealed" | "history receipts" => {
                let Some(row) = selection.index.map(|i| &inventory.items[i]) else {
                    println!("No selection. Use / followed by a full ID.");
                    continue;
                };
                let id = text(row, "id");
                println!("Selected: {}", id.escape_debug());
                if row["unavailable"] == true || row["version"] != 2 {
                    println!("Inspection unavailable for this registration.");
                    continue;
                }
                let report = match command {
                    cmd if cmd.starts_with("history") => {
                        if super::super::history::plain(root, row, command).is_err() {
                            println!("Cannot inspect this snapshot. Refresh with r.");
                        }
                        continue;
                    }
                    "resources" | "shared" | "storage" | "traffic" | "recovery" => {
                        let args = (command != "resources").then(|| format!("--{command}"));
                        let result = current(root, row).and_then(|cfg| {
                            let ws = root.join("workspaces").join(id);
                            crate::resource_view::report(&ws, &cfg, args.as_slice())
                        });
                        if result.is_err() {
                            println!("Cannot inspect this snapshot. Refresh with r.");
                        }
                        continue;
                    }
                    "plan" => super::plan(root, row, true).map(|(body, _)| body),
                    "presets" => super::super::presets::blocked_commands(root, row),
                    "settings" => super::settings(root, row),
                    "wip" => super::wip(root, row).map(|(body, _)| body),
                    "wip compare" => Ok(super::wip_compare(root, row, None)),
                    "wip find" => Ok(super::wip_find(root, row)),
                    "routes" => access::review(root, row, true),
                    "audit" => access::audit(root, row),
                    "sealed" => access::sealed(root, row),
                    "tools" => super::tools(root, row),
                    "transitions" | "barriers" => super::transitions(root, row, command, true),
                    "trials" => super::trials(root, row),
                    "trials storage" => {
                        super::trial_storage(root, row, false).map(Option::unwrap_or_default)
                    }
                    "groups" => super::groups(root, row, true),
                    "coverage" => super::coverage(root, row),
                    "channels" => super::channels(root, row).map(|(body, _)| body),
                    "channels verify" => super::verify_pause(root, row),
                    _ => observe(root, row).map(|(git, when)| {
                        format!("{git} · {}", when.as_deref().unwrap_or("time unavailable"))
                    }),
                };
                match report {
                    // The transition view contains only fixed labels, UUIDs and
                    // numbers. Preserve shell quotes and line continuations.
                    Ok(value) if command == "transitions" => println!("{value}"),
                    Ok(value) => display(&value),
                    Err(_) => println!("Cannot inspect this snapshot. Refresh with r."),
                }
                continue;
            }
            _ => {
                println!("Unknown command. This view cannot launch or change a workspace.");
                continue;
            }
        }
        list(&inventory, &selection);
    }
}
