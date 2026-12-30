use super::{GitProbe, Selection, git_label, git_report, needs_review, rows, text};
use crate::{Error, Result};
use crossterm::event::{self, Event};
use serde_json::Value;
use std::{
    path::Path,
    sync::Arc,
    thread::{Scope, ScopedJoinHandle},
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(5);

pub(super) struct Inventory {
    library: crate::store::Library,
    pub items: Arc<Vec<Value>>,
    pub trials: Option<Vec<crate::trial::Summary>>,
    git: Vec<Option<GitObservation>>,
    observed: Instant,
    failed: bool,
}

struct GitObservation {
    label: String,
    at: Option<String>,
    previous: bool,
    review: bool,
}

// The registry format distinguishes native and legacy IDs.
fn key(row: &Value) -> (Option<u64>, &str) {
    (row["version"].as_u64(), text(row, "id"))
}

// Sort only at inventory creation. Git updates cannot reorder rows, and a
// rename may move the selection but never change its identity.
fn order(a: &Value, b: &Value) -> std::cmp::Ordering {
    let folded = |byte: u8| byte.to_ascii_lowercase();
    (a["unavailable"] != true)
        .cmp(&(b["unavailable"] != true))
        .then_with(|| {
            super::name(a)
                .bytes()
                .map(folded)
                .cmp(super::name(b).bytes().map(folded))
        })
        .then_with(|| key(a).cmp(&key(b)))
}

impl Inventory {
    pub fn read(root: &Path) -> Result<Self> {
        let observed = Instant::now();
        let library = crate::store::Library::read(root)?;
        let paths = crate::store::workspaces(root)?;
        let mut items = rows(root, paths, true, GitProbe::Skip, true, false)?;
        let trials = crate::trial::summaries(root).ok();
        library.recheck(root)?;
        items.sort_unstable_by(order);
        Ok(Self {
            library,
            git: (0..items.len()).map(|_| None).collect(),
            items: Arc::new(items),
            trials,
            observed,
            failed: false,
        })
    }

    pub fn replace(&mut self, result: Result<Self>, selection: &mut Selection, sweep: bool) {
        let Ok(mut next) = result else {
            self.failed = true;
            return;
        };
        let selected = selection.index.and_then(|i| self.items.get(i));
        selection.index = selected.and_then(|old| {
            next.items.iter().position(|row| {
                key(row) == key(old) && row["owner"] == old["owner"] && selection.matches(row)
            })
        });
        if !sweep && self.library.unchanged(&next.library) {
            for (index, row) in next.items.iter().enumerate() {
                if row["version"] != 2 || Some(index) == selection.index {
                    continue;
                }
                let Ok(i) = self.items.binary_search_by(|previous| order(previous, row)) else {
                    continue;
                };
                let old = &self.items[i];
                if ["owner", "generation", "phase"]
                    .iter()
                    .all(|k| old[*k] == row[*k])
                {
                    if let Some(mut git) = self.git[i].take() {
                        if !git.previous {
                            git.label.insert_str(0, "last: ");
                            git.previous = true;
                        }
                        next.git[index] = Some(git);
                    }
                }
            }
        }
        *self = next;
    }

    pub fn git_review(&self, index: usize) -> bool {
        // Unchecked, unavailable and legacy guest rows have no native sample.
        self.git[index].as_ref().is_none_or(|git| git.review)
    }

    pub fn label(&self, index: usize) -> &str {
        self.items[index]["git"]
            .as_str()
            .or_else(|| self.git[index].as_ref().map(|git| git.label.as_str()))
            .unwrap_or("checking Git…")
    }

    pub fn git_time(&self, index: usize) -> Option<&str> {
        self.items[index]["git_observed_at"]
            .as_str()
            .or_else(|| self.git[index].as_ref()?.at.as_deref())
    }

    fn stale(&self) -> bool {
        self.observed.elapsed() >= 2 * INTERVAL
    }

    pub fn warning(&self) -> Option<&'static str> {
        if self.stale() {
            Some("Inventory stale · actions paused · R retry")
        } else if self.failed {
            Some("Inventory unavailable · actions paused · R retry")
        } else {
            None
        }
    }
}

type Inspect<'review, T> = dyn FnMut() -> Result<Option<T>> + 'review;

enum Update {
    Inventory(Result<Inventory>),
    Git(usize, GitObservation),
}

// One outstanding read, never a backlog of ticks or focus events. Joining the
// scope also fences an in-flight observer before any action or terminal handoff.
pub(super) struct Monitor<'scope, 'env> {
    scope: &'scope Scope<'scope, 'env>,
    root: &'scope Path,
    task: Option<ScopedJoinHandle<'scope, Update>>,
    deferred: Option<Update>,
    visible: bool,
    next: Option<Instant>,
    sweep: Option<usize>,
}

impl<'scope, 'env> Monitor<'scope, 'env> {
    pub fn new(scope: &'scope Scope<'scope, 'env>, root: &'scope Path) -> Self {
        Self {
            scope,
            root,
            task: None,
            deferred: None,
            visible: true,
            next: Some(Instant::now() + INTERVAL),
            sweep: Some(0),
        }
    }

    fn finish(&mut self) -> Result<Update> {
        self.task
            .take()
            .unwrap()
            .join()
            .map_err(|_| Error::Refused("Dashboard observer failed".into()))
    }

    // Join only our own observer on a contended review. Keep the displayed
    // selection fixed until the user leaves the modal.
    pub(super) fn defer_observer(&mut self) -> Result<bool> {
        if self.task.is_none() {
            return Ok(false);
        }
        self.deferred = Some(self.finish()?);
        Ok(true)
    }

    // Only for read-only review preparation. Never repeat an approved action
    // or wait for another client's lock. Keep the visible row fixed.
    pub(super) fn stopped_review<T>(
        &mut self,
        inventory: &Inventory,
        inspect: &mut Inspect<'_, T>,
    ) -> Result<Option<T>> {
        match inspect() {
            Err(Error::Busy(_)) if self.defer_observer()? => {
                if inventory.warning().is_some() {
                    return Ok(None);
                }
                inspect()
            }
            result => result,
        }
    }

    // An explicit R is a barrier: a following keystroke belongs to the new
    // screen, not to the previous selection or its old Trial counts.
    pub fn reload(&mut self, inventory: &mut Inventory, selection: &mut Selection) -> Result<()> {
        if self.task.is_some() {
            self.finish()?;
        }
        self.deferred = None;
        inventory.replace(Inventory::read(self.root), selection, true);
        self.sweep = Some(0);
        self.next = Some(Instant::now() + INTERVAL);
        Ok(())
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn advance(&mut self, inventory: &mut Inventory, selection: &mut Selection) -> Result<()> {
        if !self.visible {
            return Ok(());
        }
        if let Some(task) = &self.task {
            if !task.is_finished() {
                return Ok(());
            }
            self.defer_observer()?;
        }
        if let Some(update) = self.deferred.take() {
            // A modal can defer either kind of observation long after
            // the worker finished. Check the stamp at delivery as well.
            let changed = match &update {
                Update::Git(..) => inventory.library.check_sample(self.root).is_err(),
                Update::Inventory(result) => result
                    .as_ref()
                    .is_ok_and(|next| next.library.recheck(self.root).is_err()),
            };
            match update {
                _ if changed => {
                    inventory.failed = true;
                    self.next = Some(Instant::now());
                }
                Update::Git(i, git) => inventory.git[i] = Some(git),
                Update::Inventory(result) => {
                    // A read started before losing focus can't satisfy the return.
                    if self.next.is_none() {
                        inventory.replace(result, selection, false);
                        if self.sweep.is_some() {
                            self.sweep = Some(0);
                        }
                        let now = Instant::now();
                        let due = inventory.observed + INTERVAL;
                        self.next = Some(if inventory.failed || due <= now {
                            now + INTERVAL
                        } else {
                            due
                        });
                    }
                }
            }
        }
        let root = self.root;
        if self.next.is_some_and(|at| at <= Instant::now()) {
            self.next = None;
            self.task = Some(
                self.scope
                    .spawn(move || Update::Inventory(Inventory::read(root))),
            );
        } else if !inventory.failed {
            // Keep the entry / explicit R sweep. Automatic updates only probe the
            // selected checkout; a registry refresh is not a fleet-wide Git scan.
            let index = selection
                .index
                .filter(|&i| {
                    inventory.items[i]["version"] == 2
                        && inventory.items[i]["unavailable"] != true
                        && inventory.git[i].as_ref().is_none_or(|git| git.previous)
                })
                .or_else(|| {
                    let start = self.sweep?;
                    let i = (start..inventory.items.len()).find(|&i| {
                        inventory.items[i]["version"] == 2
                            && inventory.items[i]["unavailable"] != true
                            && inventory.git[i].is_none()
                    });
                    self.sweep = i.map(|i| i + 1);
                    i
                });
            if let Some(i) = index {
                let items = Arc::clone(&inventory.items);
                self.task = Some(self.scope.spawn(move || {
                    let result = git_report(root, &items[i]);
                    let review = needs_review(&result);
                    let (label, at) = result
                        .map(git_label)
                        .unwrap_or_else(|_| ("unknown".into(), None));
                    Update::Git(
                        i,
                        GitObservation {
                            label,
                            at,
                            previous: false,
                            review,
                        },
                    )
                }));
            }
        }
        Ok(())
    }

    pub fn read(&mut self, inventory: &Inventory, confirming: bool) -> Result<Option<Event>> {
        let stale = inventory.stale();
        if !confirming && self.visible {
            // A compact resize can cancel confirmation before advance runs.
            if self.deferred.is_some() {
                return Ok(None);
            }
            loop {
                let mut wait = if let Some(task) = &self.task {
                    if task.is_finished() {
                        return Ok(None);
                    }
                    Duration::from_millis(60)
                } else {
                    self.next.unwrap().saturating_duration_since(Instant::now())
                };
                if !stale {
                    wait = wait.min((2 * INTERVAL).saturating_sub(inventory.observed.elapsed()));
                }
                if wait.is_zero() {
                    return Ok(None);
                }
                if event::poll(wait)? {
                    break;
                }
            }
        }
        match event::read()? {
            Event::FocusLost => self.visible = false,
            Event::FocusGained => {
                if !self.visible || self.next.is_some() {
                    self.next = Some(Instant::now());
                }
                self.visible = true;
            }
            event => return Ok(Some(event)),
        }
        Ok(None)
    }
}

#[cfg(test)]
#[test]
fn stopped_review_joins_its_observer_but_respects_another_writer() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    crate::store::init(&root.join("state"))?;
    let inventory = Inventory::read(&root.join("state"))?;
    std::thread::scope(|scope| {
        let mut monitor = Monitor::new(scope, root);
        let observer = crate::store::lock(root)?;
        let (release, ready) = std::sync::mpsc::channel();
        monitor.task = Some(scope.spawn(move || {
            ready.recv_timeout(Duration::from_secs(3)).unwrap();
            drop(observer);
            Update::Inventory(Inventory::read(&root.join("state")))
        }));
        let mut release = Some(release);
        let file = monitor.stopped_review(&inventory, &mut || {
            let lock = crate::store::lock(root);
            if let Some(release) = release.take() {
                release.send(()).unwrap();
            }
            lock.map(Some)
        })?;
        let _writer = file.expect("review acquired the workspace after the observer left");
        assert!(matches!(
            monitor.stopped_review(&inventory, &mut || crate::store::lock(root).map(Some)),
            Err(Error::Busy(_))
        ));
        Ok(())
    })
}

#[test]
fn replaced_library_invalidates_cached_and_deferred_clean_git() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("state");
    let owner = crate::store::init(&root)?;
    let snapshot = || -> Result<Inventory> {
        let mut inventory = Inventory::read(&root)?;
        inventory.items = Arc::new(vec![serde_json::json!({
            "owner":owner,"version":2,"id":"alpha","name":"alpha","phase":"stopped","generation":1
        })]);
        inventory.git.push(None);
        Ok(inventory)
    };
    let clean = || GitObservation {
        label: "clean".into(),
        at: None,
        previous: false,
        review: false,
    };
    let mut inventory = snapshot()?;
    let mut selection = Selection::default();
    inventory.git[0] = Some(clean());
    inventory.replace(snapshot(), &mut selection, false);
    assert_eq!(inventory.label(0), "last: clean");
    assert!(!inventory.git_review(0));
    std::thread::scope(|scope| {
        let mut monitor = Monitor::new(scope, &root);
        monitor.sweep = None;
        monitor.deferred = Some(Update::Git(0, clean()));
        std::fs::rename(&root, temp.path().join("old"))?;
        crate::store::init(&root)?;
        std::fs::copy(temp.path().join("old/owner"), root.join("owner"))?;
        monitor.advance(&mut inventory, &mut selection)?;
        assert!(inventory.warning().is_some());
        assert_eq!(inventory.label(0), "last: clean");
        assert!(monitor.defer_observer()?);
        inventory.replace(snapshot(), &mut selection, false);
        assert!(inventory.git_review(0));
        assert_eq!(inventory.label(0), "checking Git…");
        Ok(())
    })
}

#[cfg(test)]
#[test]
fn replaced_deferred_inventory_is_not_delivered_after_modal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("state");
    crate::store::init(&root)?;
    let mut inventory = Inventory::read(&root)?;
    let mut selection = Selection::default();
    std::thread::scope(|scope| {
        let mut monitor = Monitor::new(scope, &root);
        monitor.next = None;
        monitor.deferred = Some(Update::Inventory(Inventory::read(&root)));
        std::fs::rename(&root, temp.path().join("old"))?;
        crate::store::init(&root)?;
        monitor.advance(&mut inventory, &mut selection)?;
        assert!(inventory.warning().is_some());
        assert!(monitor.defer_observer()?);
        monitor.advance(&mut inventory, &mut selection)?;
        assert!(inventory.warning().is_none());
        inventory.library.recheck(&root)
    })
}

#[cfg(test)]
#[test]
fn cancelled_review_applies_deferred_inventory_failure_before_polling() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("missing");
    std::thread::scope(|scope| {
        let mut monitor = Monitor::new(scope, &root);
        let mut selection = Selection::default();
        let state = temp.path().join("state");
        crate::store::init(&state)?;
        let mut inventory = Inventory::read(&state)?;
        monitor.next = Some(Instant::now());
        monitor.advance(&mut inventory, &mut selection)?;
        assert!(monitor.defer_observer()?);
        assert!(monitor.read(&inventory, false)?.is_none());
        monitor.advance(&mut inventory, &mut selection)?;
        assert_eq!(
            inventory.warning(),
            Some("Inventory unavailable · actions paused · R retry")
        );
        Ok(())
    })
}
