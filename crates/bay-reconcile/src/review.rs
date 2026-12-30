use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::PathBuf;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::store::{State, Store};
use crate::tree::{
    self, Identity, Image, equivalent, identity, image, parent, selected_image, split, validate,
};
use crate::{Error, Pair, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Direction {
    Apply,
    Absorb,
}

impl Direction {
    pub fn command(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::Absorb => "absorb",
        }
    }

    pub fn roots(self, pair: &Pair) -> (&File, &File) {
        match self {
            Self::Apply => (
                pair.saved.as_ref().map_or(&pair.draft, |s| &s.root),
                &pair.host,
            ),
            Self::Absorb => (&pair.host, &pair.draft),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Choice {
    Merge,
    Source,
    Destination,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Decision {
    UseSource,
    KeepDestination,
    AcceptDeletion,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Request {
    pub direction: Direction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decisions: BTreeMap<String, Decision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoints: Option<crate::CheckpointImpact>,
    pub choice: Option<Choice>,
    pub save_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_dir: Option<PathBuf>,
    pub undo: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Action {
    Add,
    Replace,
    Delete,
    Agreed,
    DestinationOnly,
    Conflict,
    KeepDestination,
    KeepBoth,
    Merge,
    RequiresExactPath,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub path: String,
    pub base: Option<Image>,
    pub source: Option<Image>,
    pub before: Option<Image>,
    pub action: Action,
    pub parent: Identity,
    pub automation_or_executable: bool,
}

impl Entry {
    pub fn writes(&self) -> bool {
        matches!(
            self.action,
            Action::Add | Action::Replace | Action::Delete | Action::KeepBoth | Action::Merge
        )
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub request: Request,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incoming: Option<Image>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_identity: Option<Identity>,
    pub workspace: Identity,
    pub draft: PathBuf,
    pub host: PathBuf,
    pub draft_identity: Identity,
    pub host_identity: Identity,
    pub generation: u64,
    pub policy: Option<Image>,
    pub issued: u64,
    pub recovery: bool,
    pub entries: Vec<Entry>,
    pub excluded: BTreeSet<String>,
}

fn sensitive(path: &str, source: &Option<Image>, dest: &Option<Image>) -> bool {
    source.iter().chain(dest).any(|f| f.mode & 0o111 != 0)
        || path.starts_with('.')
        || path.contains("/.")
        || automation_name(split(path).1)
}

/// Match a single project entry name without opening it. A review hint
/// shared by enrollment, migration and exchange, not a safety verdict.
pub fn automation_name(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "AGENTS.md",
        "AGENTS.override.md",
        "CLAUDE.md",
        "CLAUDE.local.md",
        "GEMINI.md",
        "SKILL.md",
        "bay.toml",
        "build.rs",
        "Cargo.toml",
        "Cargo.lock",
        "go.mod",
        "go.work",
        "Makefile",
        "GNUmakefile",
        "BSDmakefile",
        "CMakeLists.txt",
        "meson.build",
        "justfile",
        "Taskfile.yml",
        "Taskfile.yaml",
        "build.ninja",
        "configure",
        "Dockerfile",
        "Containerfile",
        "compose.yml",
        "compose.yaml",
        "docker-compose.yml",
        "docker-compose.yaml",
        "Jenkinsfile",
        "package.json",
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "pnpm-workspace.yaml",
        "bun.lock",
        "bun.lockb",
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "tox.ini",
        "conftest.py",
        "Gemfile",
        "Rakefile",
        "pom.xml",
        "gradlew",
        "mvnw",
        "flake.nix",
    ];
    const EXTENSIONS: &[&str] = &[
        "sh",
        "bash",
        "zsh",
        "fish",
        "ps1",
        "cmd",
        "bat",
        "mk",
        "cmake",
        "gradle",
        "code-workspace",
        "sublime-project",
        "dockerfile",
        "containerfile",
    ];
    if NAMES.iter().any(|n| name.eq_ignore_ascii_case(n)) {
        return true;
    }
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let first = stem.split_once('.').map_or(stem, |(first, _)| first);
    EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e))
        || (ext.eq_ignore_ascii_case("kts")
            && stem
                .rsplit('.')
                .next()
                .is_some_and(|part| part.eq_ignore_ascii_case("gradle")))
        || ["Dockerfile", "Containerfile", "Makefile"]
            .iter()
            .any(|prefix| first.eq_ignore_ascii_case(prefix))
}

pub(crate) fn operation(source: &Option<Image>, before: &Option<Image>) -> Action {
    if source.is_none() {
        Action::Delete
    } else if before.is_none() {
        Action::Add
    } else {
        Action::Replace
    }
}

/// Advisory relationships within the selected paths, never an instruction
/// to move a file or to include another path in an approval.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RenameHint<'a> {
    PossibleFrom(&'a str),
    PossibleTo(&'a str),
    Ambiguous,
}

impl std::fmt::Display for RenameHint<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PossibleFrom(path) => {
                write!(f, "Possible rename from: {}", path.escape_default())
            }
            Self::PossibleTo(path) => write!(f, "Possible rename to: {}", path.escape_default()),
            Self::Ambiguous => f.write_str("Multiple matching paths; cannot pair a rename."),
        }
    }
}

impl Plan {
    pub(crate) fn rename_hints(&self) -> BTreeMap<&str, RenameHint<'_>> {
        let mut hints = BTreeMap::new();
        if self.entries.len() < 2
            || !self.entries.iter().any(|entry| entry.source.is_none())
            || !self.entries.iter().any(|entry| entry.before.is_none())
        {
            return hints;
        }
        let mut groups = BTreeMap::new();
        for entry in &self.entries {
            let (image, side) = match (entry.action, &entry.before, &entry.source) {
                (Action::Add | Action::RequiresExactPath, None, Some(image)) => (image, 0),
                (Action::Delete | Action::RequiresExactPath, Some(image), None) => (image, 1),
                _ => continue,
            };
            let key = (image.sha256.as_str(), image.mode, image.bytes);
            let paths = groups
                .entry(key)
                .or_insert_with(|| [Vec::new(), Vec::new()]);
            paths[side].push(entry.path.as_str());
        }
        for [added, deleted] in groups.into_values() {
            match (added.as_slice(), deleted.as_slice()) {
                ([], _) | (_, []) => {}
                ([new], [old]) => {
                    hints.insert(*new, RenameHint::PossibleFrom(old));
                    hints.insert(*old, RenameHint::PossibleTo(new));
                }
                _ => {
                    for path in added.into_iter().chain(deleted) {
                        hints.insert(path, RenameHint::Ambiguous);
                    }
                }
            }
        }
        hints
    }

    pub(crate) fn cost(&self) -> crate::TransferCost {
        let mut cost = crate::TransferCost::default();
        for row in self.entries.iter().filter(|entry| entry.writes()) {
            cost.writes += 1;
            cost.undo_bytes += row.before.as_ref().map_or(0, |i| i.bytes);
            cost.stage_bytes += row.source.as_ref().map_or(0, |i| i.bytes);
        }
        cost
    }

    pub fn build(
        pair: &Pair,
        state: &State,
        store: &Store,
        request: Request,
        issued: u64,
    ) -> Result<Self> {
        let recovery = state.pending.is_some();
        if let Some(pending) = &state.pending {
            if request.undo.as_ref() != Some(pending) {
                return Err(Error::Pending(pending.clone()));
            }
        }
        let mut plan = Self {
            checkpoint_sha256: pair.saved.as_ref().map(|s| s.digest.clone()),
            incoming: None,
            merge_identity: None,
            request,
            workspace: state.workspace,
            draft: pair.project.clone(),
            host: state.host.clone(),
            host_identity: state.host_identity,
            draft_identity: identity(&pair.draft)?,
            policy: image(
                &tree::open_root(pair.project.parent().unwrap())?,
                "bay.lock",
            )?,
            generation: state.generation,
            issued,
            recovery,
            entries: Vec::new(),
            excluded: BTreeSet::new(),
        };
        let (source, dest) = plan.request.direction.roots(pair);
        if let Some(id) = &plan.request.undo {
            if !recovery && !matches!(state.receipts.get(id), Some(None)) {
                return Err(Error::Unsafe("unknown or already reversed receipt"));
            }
            plan.reverse(state, dest, store.plan(id)?)?;
        } else {
            plan.compare(state, source, dest)?;
            if plan.request.choice == Some(Choice::Merge) {
                crate::merge::prepare(&mut plan, source, dest)?;
            }
        }
        crate::aliases::check(pair, &plan, state, crate::aliases::Phase::Before)?;
        Ok(plan)
    }

    fn compare(&mut self, state: &State, source: &File, dest: &File) -> Result<()> {
        let mut names = BTreeSet::new();
        let paths = &self.request.paths;
        let decisions = &self.request.decisions;
        if decisions.is_empty() && paths.is_empty() {
            for root in [source, dest] {
                tree::list(root, "", false, &mut names, &mut self.excluded)?;
            }
            names.extend(state.base.keys().cloned());
        }
        for path in paths.iter().chain(decisions.keys()) {
            if let Some(subtree) = path.strip_suffix('/') {
                if !decisions.is_empty() {
                    return Err(Error::Unsafe("batch decisions require exact file paths"));
                }
                validate(subtree)?;
                for root in [source, dest] {
                    tree::list(root, subtree, false, &mut names, &mut self.excluded)?;
                }
                names.extend(state.base.keys().filter(|p| p.starts_with(path)).cloned());
            } else {
                validate(path)?;
                if !names.insert(path.clone()) && !decisions.is_empty() {
                    return Err(Error::Unsafe("select each path only once"));
                }
            }
        }
        for path in names {
            let src = parent(source, &path)?;
            let dst = parent(dest, &path)?;
            let incoming = selected_image(&src, &path)?;
            let before = selected_image(&dst, &path)?;
            let base = state.base.get(&path);
            let risky = sensitive(&path, &incoming, &before);
            let decision = decisions.get(&path);
            let invalid = |reason| Error::Path(path.clone(), Box::new(Error::Unsafe(reason)));
            let mut action = if equivalent(incoming.as_ref(), before.as_ref()) {
                if decision.is_some() {
                    return Err(invalid("cannot resolve an unchanged path"));
                }
                if equivalent(base, incoming.as_ref()) {
                    continue;
                }
                Action::Agreed
            } else if equivalent(incoming.as_ref(), base) {
                Action::DestinationOnly
            } else if equivalent(before.as_ref(), base) {
                if (risky || before.is_none() || incoming.is_none())
                    && decisions.is_empty()
                    && !paths.contains(&path)
                {
                    Action::RequiresExactPath
                } else {
                    operation(&incoming, &before)
                }
            } else {
                Action::Conflict
            };
            let choice = match decision {
                Some(Decision::AcceptDeletion) if incoming.is_none() => Some(Choice::Source),
                Some(Decision::AcceptDeletion) => {
                    return Err(invalid("cannot accept deletion of a present source"));
                }
                Some(Decision::UseSource) if incoming.is_none() => {
                    return Err(invalid(
                        "source is absent; use --accept-deletion or omit this file",
                    ));
                }
                Some(Decision::UseSource) => Some(Choice::Source),
                Some(Decision::KeepDestination) => Some(Choice::Destination),
                None => self.request.choice,
            };
            if matches!(action, Action::Conflict | Action::DestinationOnly) {
                match choice {
                    Some(Choice::Source) => action = operation(&incoming, &before),
                    Some(Choice::Destination) => action = Action::KeepDestination,
                    Some(Choice::Both) => {
                        let sibling = self
                            .request
                            .save_as
                            .as_deref()
                            .ok_or(Error::Unsafe("keep both requires --save-as PATH"))?;
                        validate(sibling)?;
                        if incoming.is_none()
                            || before.is_none()
                            || split(sibling).0 != split(&path).0
                            || state.base.contains_key(sibling)
                            || selected_image(&dst, sibling)?.is_some()
                            || selected_image(&src, sibling)?.is_some()
                        {
                            return Err(Error::Unsafe(
                                "choose an unused sibling name for two regular files",
                            ));
                        }
                        self.entries.push(Entry {
                            path: sibling.to_owned(),
                            base: None,
                            before: None,
                            source: incoming.clone(),
                            action: Action::KeepBoth,
                            parent: identity(&dst)?,
                            automation_or_executable: sensitive(sibling, &incoming, &None),
                        });
                        action = Action::KeepDestination;
                    }
                    Some(Choice::Merge) | None => {}
                }
            } else if choice.is_some() && decision != Some(&Decision::AcceptDeletion) {
                return Err(invalid("selected path is not a conflict"));
            }
            if !decisions.is_empty()
                && action == Action::Delete
                && decision != Some(&Decision::AcceptDeletion)
            {
                return Err(invalid(
                    "select batch deletions with --accept-deletion FILE",
                ));
            }
            self.entries.push(Entry {
                path,
                base: base.cloned(),
                source: incoming,
                before,
                action,
                parent: identity(&dst)?,
                automation_or_executable: risky,
            });
        }
        Ok(())
    }

    fn reverse(&mut self, state: &State, dest: &File, old: Plan) -> Result<()> {
        // Reversing a completed recovery would reinstall only the subset
        // that happened to land before interruption, not the reviewed batch.
        if old.recovery && !self.recovery {
            return Err(Error::Unsafe(
                "recovery is complete; review a fresh transfer instead",
            ));
        }
        if old.request.direction != self.request.direction
            || old.host_identity != self.host_identity
            || old.workspace != self.workspace
            || old.draft_identity != self.draft_identity
                && self.request.direction == Direction::Absorb
        {
            return Err(Error::Unsafe("receipt direction or destination mismatch"));
        }
        for entry in old.entries.into_iter().filter(Entry::writes) {
            let dir = parent(dest, &entry.path)?;
            if identity(&dir)? != entry.parent {
                return Err(Error::Stale);
            }
            let actual = selected_image(&dir, &entry.path)?;
            if self.recovery && actual == entry.before {
                continue;
            }
            if actual != entry.source {
                return Err(Error::LaterEdit(entry.path));
            }
            // An older receipt may predate a warning. Keep its bytes and
            // identity intact, but review reversal under today's rules.
            let risky =
                entry.automation_or_executable || sensitive(&entry.path, &entry.before, &actual);
            self.entries.push(Entry {
                base: state.base.get(&entry.path).cloned(),
                action: operation(&entry.before, &actual),
                path: entry.path,
                source: entry.before,
                before: actual,
                parent: entry.parent,
                automation_or_executable: risky,
            });
        }
        Ok(())
    }

    pub fn executable(&self) -> bool {
        (self.recovery || self.entries.iter().any(Entry::writes))
            && !self
                .entries
                .iter()
                .any(|entry| matches!(entry.action, Action::Conflict | Action::RequiresExactPath))
    }
}
