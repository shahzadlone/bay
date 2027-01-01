use crate::{Error, Result, store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Workspace {
    pub mode: String,
    pub seed: String,
    pub source: Option<PathBuf>,
    pub binding: Option<PathBuf>,
    #[serde(default)]
    pub exchange: bool,
}

impl Workspace {
    pub fn original(&self) -> Option<&Path> {
        self.source.as_deref().filter(|_| self.mode == "original")
    }
    pub fn label(&self) -> &'static str {
        if self.original().is_some() {
            "Live Mode — Original Workspace"
        } else {
            "Draft Mode — Copy Workspace"
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub kind: String,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default = "root_cwd")]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<OnExit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<ExecWhen>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum OnExit {
    #[default]
    Close,
    Shell,
    HoldOutput,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ExecWhen {
    #[default]
    Once,
    ColdOpen,
}
fn root_cwd() -> String {
    "project:/".into()
}
pub(crate) const MAX_PRESETS: usize = 32;

impl Entry {
    pub fn command(&self, shell: HostShell) -> Result<Vec<String>> {
        require!(
            self.when.is_none() || self.kind == "exec",
            "entry.when requires an exec entry"
        );
        require!(
            self.on_exit.is_none() || matches!(self.kind.as_str(), "exec" | "omp" | "pi"),
            "on_exit requires an exec, omp or pi entry"
        );
        require!(self.argv.iter().all(|s| !s.contains('\0')), "invalid argv");
        match self.kind.as_str() {
            "none" if self.argv.is_empty() => Ok(vec![]),
            "shell" if self.argv.is_empty() => Ok(shell.command()),
            "omp" | "pi" if self.argv.is_empty() => Ok(vec![self.kind.clone()]),
            "omp" | "pi" if self.argv[0] == self.kind => Ok(self.argv.clone()),
            "shell" | "exec" if !self.argv.is_empty() && !self.argv[0].is_empty() => {
                Ok(self.argv.clone())
            }
            _ => Err(Error::Refused("invalid entry kind or argv".into())),
        }
    }
    pub fn path(&self) -> Result<String> {
        let sub = self
            .cwd
            .strip_prefix("project:/")
            .ok_or_else(|| Error::Refused("cwd must start with project:/".into()))?;
        require!(
            Path::new(sub)
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
                && !sub.contains('\0'),
            "invalid working directory"
        );
        Ok(if sub.is_empty() {
            "/work/repo".into()
        } else {
            format!("/work/repo/{sub}")
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub(crate) enum Retain {
    Count(usize),
    All(String),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Checkpoints {
    pub frequency: String,
    pub retain: Retain,
    pub on_stop: Option<bool>,
    pub on_open: Option<bool>,
    pub on_handoff: Option<bool>,
    pub before_write: Option<Vec<String>>,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    pub allow_pinning: bool,
    #[serde(default, skip_serializing_if = "bay_history::Compression::is_auto")]
    pub compression: bay_history::Compression,
    #[serde(
        default,
        skip_serializing_if = "bay_history::Deduplication::is_chunked"
    )]
    pub deduplication: bay_history::Deduplication,
    #[serde(default)]
    pub interval_minutes: u64,
    // Omit enabled defaults so old approved locks retain their digest.
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    pub include_session: bool,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    pub include_attachments: bool,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    pub include_private_notes: bool,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    pub encrypt_session: bool,
}
fn enabled() -> bool {
    true
}
fn is_enabled(value: &bool) -> bool {
    *value
}
fn keep() -> String {
    "keep".into()
}
impl Checkpoints {
    const WRITES: [&'static str; 5] = ["apply", "absorb", "restore", "migrate", "peer-accept"];
    const TRIGGER_FIELDS: [&'static str; 5] = [
        "checkpoints.on_open",
        "checkpoints.on_stop",
        "checkpoints.on_handoff",
        "checkpoints.before_write",
        "checkpoints.interval_minutes",
    ];
    const STORAGE_FIELDS: [&'static str; 3] = [
        "checkpoints.allow_pinning",
        "checkpoints.compression",
        "checkpoints.deduplication",
    ];
    const SESSION_FIELDS: [&'static str; 4] = [
        "checkpoints.include_session",
        "checkpoints.include_attachments",
        "checkpoints.include_private_notes",
        "checkpoints.encrypt_session",
    ];

    fn writes(&self) -> impl Iterator<Item = &'static str> + '_ {
        Self::WRITES.into_iter().filter(|event| self.before(event))
    }

    pub fn effective(&self) -> serde_json::Value {
        serde_json::json!({
            "frequency": self.frequency, "retain": self.retain,
            "allow_pinning": self.allow_pinning,
            "compression": self.compression,
            "deduplication": self.deduplication,
            "include_session": self.include_session,
            "include_attachments": self.include_attachments,
            "include_private_notes": self.include_private_notes,
            "encrypt_session": self.encrypt_session,
            "on_open": self.open(), "on_stop": self.stop(), "on_handoff": self.handoff(),
            "before_write": self.writes().collect::<Vec<_>>(),
            "interval_minutes": self.interval_minutes
        })
    }

    pub fn stop(&self) -> bool {
        self.on_stop.unwrap_or(self.frequency != "manual")
    }
    pub fn open(&self) -> bool {
        self.on_open.unwrap_or(self.frequency == "frequent")
    }
    pub fn handoff(&self) -> bool {
        self.on_handoff.unwrap_or(self.frequency == "frequent")
    }
    pub fn before(&self, event: &str) -> bool {
        self.before_write.as_ref().map_or(
            matches!(self.frequency.as_str(), "balanced" | "frequent"),
            |list| list.iter().any(|e| e == event),
        )
    }
    /// Compare effective triggers, including explicit overrides. Changing
    /// preset names alone need not change a single checkpoint.
    pub(crate) fn trigger_changes(
        &self,
        next: &Self,
        guest: bool,
        next_guest: bool,
    ) -> Vec<String> {
        let mut added = Vec::new();
        let mut removed = Vec::new();
        for (name, before, after) in [
            ("Stop", self.stop(), next.stop()),
            ("Cold Open", self.open(), next.open()),
            (
                "reattach",
                self.open() && !guest,
                next.open() && !next_guest,
            ),
            ("Handoff", self.handoff(), next.handoff()),
        ]
        .into_iter()
        .chain(Self::WRITES.map(|event| {
            let label = match event {
                "apply" => "before Apply",
                "absorb" => "before Absorb",
                "restore" => "before Restore",
                "migrate" => "before Migrate",
                "peer-accept" => "before peer acceptance",
                _ => unreachable!(),
            };
            (label, self.before(event), next.before(event))
        })) {
            match (before, after) {
                (true, false) => removed.push(name),
                (false, true) => added.push(name),
                _ => (),
            }
        }
        let mut lines = Vec::new();
        if !removed.is_empty() {
            lines.push(format!("No longer auto-save at: {}.", removed.join(", ")));
        }
        if self.stop() && !next.stop() {
            lines.push(
                "Use bay stop --checkpoint for an explicit recovery point. Stop does not Apply."
                    .into(),
            );
        }
        if !added.is_empty() {
            lines.push(format!("New automatic saves at: {}.", added.join(", ")));
        }
        let old = self.interval_minutes;
        let new = next.interval_minutes;
        if old != new {
            let timer = |n| {
                if n == 0 {
                    "off".into()
                } else {
                    format!("every {n} min")
                }
            };
            lines.push(format!(
                "Checkpoint timer: {} -> {}.",
                timer(old),
                timer(new)
            ));
        }
        if !added.is_empty() || (new != 0 && (old == 0 || new < old)) {
            lines.push(
                if next.limit().is_some() {
                    "More saves can retire older manual saves. Review rolling history first."
                } else {
                    "No count expiry. A byte budget can still retire older saves."
                }
                .into(),
            );
        }
        lines
    }
    pub fn limit(&self) -> Option<usize> {
        match self.retain {
            Retain::Count(n) => Some(n),
            Retain::All(_) => None,
        }
    }
}
pub(crate) struct CheckpointSummary<'a>(&'a Config);

impl Config {
    pub(crate) fn checkpoint_summary(&self) -> CheckpointSummary<'_> {
        CheckpointSummary(self)
    }
}

impl std::fmt::Display for CheckpointSummary<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0
            .checkpoints
            .describe(f, self.0.barrier.private_kernel())
    }
}

impl Checkpoints {
    fn describe(&self, f: &mut std::fmt::Formatter<'_>, guest: bool) -> std::fmt::Result {
        let on = |enabled| if enabled { "on" } else { "off" };
        write!(f, "Checkpoints: {} · retain ", self.frequency)?;
        match self.limit() {
            Some(count) => write!(f, "{count}")?,
            None => f.write_str("all")?,
        }
        write!(
            f,
            "\nSave on Stop: {} · {}: {} · Handoff: {}\nBefore writes: ",
            on(self.stop()),
            if guest {
                "Cold Open only"
            } else {
                "Open or reattach"
            },
            on(self.open()),
            on(self.handoff())
        )?;
        let mut writes = self.writes();
        f.write_str(writes.next().unwrap_or("none"))?;
        for event in writes {
            write!(f, ",{event}")?;
        }
        match self.interval_minutes {
            0 => f.write_str(" · timer off")?,
            n => write!(f, " · every {n} min")?,
        }
        write!(
            f,
            " · Pinning: {} · Compression: {} · Deduplication: {}\nOMP/Pi conversations: {} · Attachments: {} · Private notes: {} · Encryption: {}",
            on(self.allow_pinning),
            if self.compression.is_auto() {
                "auto"
            } else {
                "off"
            },
            if self.deduplication.is_chunked() {
                "chunked"
            } else {
                "file"
            },
            on(self.include_session),
            on(self.include_attachments),
            on(self.include_private_notes),
            on(self.encrypt_session)
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Network {
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lifecycle {
    pub on_empty: String,
    #[serde(default = "keep")]
    pub on_detach: String,
    #[serde(default)]
    pub idle_shutdown_minutes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_grace_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_shell: Option<HostShell>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum HostShell {
    #[default]
    Bash,
    Sh,
}

impl HostShell {
    pub(crate) fn command(self) -> Vec<String> {
        let path = match self {
            Self::Bash => "/bin/bash",
            Self::Sh => "/bin/sh",
        };
        vec![path.into(), "-i".into()]
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Bash => "Bash",
            Self::Sh => "sh",
        }
    }
}

impl Lifecycle {
    pub(crate) fn shell(&self) -> HostShell {
        self.host_shell.unwrap_or_default()
    }
    fn preset_grace(&self) -> u64 {
        if self.empty_preset.as_deref() == Some("gentrix") {
            600
        } else {
            0
        }
    }

    pub(crate) fn grace(&self) -> u64 {
        self.empty_grace_seconds
            .unwrap_or_else(|| self.preset_grace())
    }

    pub(crate) fn summary(&self) -> serde_json::Value {
        let active = self.on_empty == "stop";
        serde_json::json!({
            "on_empty":self.on_empty, "on_detach":self.on_detach,
            "idle_shutdown_minutes":self.idle_shutdown_minutes,
            "requested_seconds":self.empty_grace_seconds,
            "effective_seconds":active.then(|| self.grace()),
            "preset":self.empty_preset.as_deref().unwrap_or("standalone"),
            "source":if self.empty_grace_seconds.is_some() {"explicit"} else {"preset"},
            "inactive_reason":(!active).then_some("on_empty=keep"),
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Barrier {
    pub kind: String,
    pub image: Option<String>,
    pub inventory: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Updates {
    pub approval: Approval,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Approval {
    Individual,
    Followers,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub schema: u32,
    pub id: Uuid,
    pub name: String,
    pub owner: String,
    pub generation: u64,
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults_sha256: Option<String>,
    pub profiles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<Updates>,
    pub pins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origins: Option<Origins>,
    pub workspace: Workspace,
    pub entry: Entry,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub entries: std::collections::BTreeMap<String, Entry>,
    pub checkpoints: Checkpoints,
    pub network: Network,
    pub lifecycle: Lifecycle,
    pub barrier: Barrier,
    #[serde(default)]
    pub peers: bay_peers::Peers,
}
impl Barrier {
    pub(crate) fn valid_host_toolchain(&self) -> bool {
        self.host_toolchain(false)
    }

    fn host_toolchain(&self, uninstalled: bool) -> bool {
        match self.kind.as_str() {
            "process" => self.image.is_none() && self.inventory.is_none(),
            "container" | "gvisor" => {
                self.image
                    .as_deref()
                    .and_then(|id| id.strip_prefix("sha256:"))
                    .is_some_and(bay_core::valid_digest)
                    && self
                        .inventory
                        .as_deref()
                        .map_or(uninstalled, bay_core::valid_digest)
            }
            _ => false,
        }
    }

    // Describe only supported target syntax. Inspecting proposed settings
    // must not open a new image or confer approval to use it.
    pub(crate) fn migration_args(&self) -> Option<Vec<&str>> {
        let mut args = vec!["--barrier", self.kind.as_str()];
        if self.private_kernel() {
            let image = self
                .image
                .as_deref()
                .filter(|id| bay_core::valid_digest(id))?;
            args.extend(["--image", image]);
        } else if self.host_toolchain(true) {
            if let Some(image) = self.image.as_deref() {
                args.extend(["--oci", image]);
            }
        } else {
            return None;
        }
        Some(args)
    }

    pub fn private_kernel(&self) -> bool {
        matches!(self.kind.as_str(), "fullvm" | "microvm")
    }
}
impl Config {
    pub(crate) fn managed_capture(&self) -> bool {
        self.checkpoints.include_session && matches!(self.entry.kind.as_str(), "omp" | "pi")
    }

    fn session_effects(&self) -> serde_json::Value {
        let capture = self.managed_capture();
        serde_json::json!({
            "entry": self.entry.kind,
            "capture_if_selected": capture,
            "attachments": capture && self.checkpoints.include_attachments,
            "private_notes": capture && self.checkpoints.include_private_notes,
            "encrypted": capture && self.checkpoints.encrypt_session,
        })
    }

    pub(crate) fn shutdown_summary(&self) -> serde_json::Value {
        let mut policy = self.lifecycle.summary();
        if self.barrier.private_kernel() {
            policy["effective_seconds"] = serde_json::Value::Null;
            policy["inactive_reason"] = "guest_managed".into();
        }
        policy
    }

    pub(crate) fn named(&self, name: &str) -> Result<&Entry> {
        self.entries
            .get(name)
            .ok_or_else(|| Error::Refused("unknown approved entry; use bay entry list".into()))
    }

    pub(crate) fn entry_for(&self, name: Option<&str>) -> &Entry {
        name.map_or(&self.entry, |name| &self.entries[name])
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_fields(false)
    }

    // Only read-only explanations may lack an inventory for a different image.
    fn validate_fields(&self, uninstalled: bool) -> Result<()> {
        require!(
            self.schema == 1 && self.generation > 0,
            "unsupported workspace version"
        );
        require!(
            self.defaults_sha256
                .as_deref()
                .is_none_or(bay_core::valid_digest),
            "invalid defaults revision"
        );
        require!(
            self.name.len() <= 64
                && self
                    .name
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_lowercase)
                && self
                    .name
                    .bytes()
                    .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v))
                && Uuid::parse_str(&self.name).is_err(),
            "invalid workspace name"
        );
        require!(
            (self.workspace.mode == "copy"
                || (self.workspace.original().is_some()
                    && self.barrier.kind == "process"
                    && self.network.mode == "off"
                    && !self.workspace.exchange
                    && self.workspace.binding == self.workspace.source))
                && match self.barrier.kind.as_str() {
                    "process" => self.barrier.valid_host_toolchain(),
                    "microvm" | "fullvm" =>
                        (self.barrier.kind != "fullvm"
                            || (matches!(self.entry.kind.as_str(), "shell" | "none")
                                && self.entry.argv.is_empty()
                                && self.entry.cwd == "project:/"))
                            && self.network.mode == "off"
                            && self.workspace.mode == "copy"
                            && !self.workspace.exchange
                            && self.barrier.inventory.is_none()
                            && self
                                .barrier
                                .image
                                .as_deref()
                                .is_some_and(bay_core::valid_digest)
                            && self.guest_conflicts().next().is_none(),
                    _ => self.network.mode == "off" && self.barrier.host_toolchain(uninstalled),
                },
            "Live requires an offline process at the original. Container and gVisor need an offline OCI Draft. A microVM Draft needs an offline image, no exchange, timer or handoff policy, and keep on detach."
        );
        require!(
            matches!(
                self.network.mode.as_str(),
                "off" | "restricted" | "balanced"
            ),
            "unsupported network policy"
        );
        if let Some(routes) = &self.network.required {
            require!(
                bay_profiles::valid_requirements(routes)
                    && (routes.is_empty() || self.network.mode != "off")
                    && (self.network.mode != "restricted"
                        || !routes.iter().any(|r| r.ends_with(":git.push"))),
                "invalid network.required: use unique name:operation routes compatible with this network"
            );
        }
        require!(
            matches!(
                self.checkpoints.frequency.as_str(),
                "manual" | "minimal" | "balanced" | "frequent"
            ) && self.checkpoints.interval_minutes <= 525600
                && self
                    .checkpoints
                    .before_write
                    .as_ref()
                    .is_none_or(|list| list
                        .iter()
                        .all(|e| Checkpoints::WRITES.contains(&e.as_str())))
                && !matches!(&self.checkpoints.retain,Retain::All(s) if s!="all"),
            "unsupported checkpoint policy"
        );
        require!(
            self.checkpoints.limit() != Some(0),
            "retention must be positive or all"
        );
        require!(
            !self.checkpoints.include_session || self.checkpoints.encrypt_session,
            "checkpoints.encrypt_session must be true when checkpoints.include_session is true"
        );
        require!(
            matches!(self.lifecycle.on_empty.as_str(), "keep" | "stop")
                && matches!(self.lifecycle.on_detach.as_str(), "keep" | "stop")
                && self.lifecycle.idle_shutdown_minutes <= 525600
                && self.lifecycle.grace() <= 31_536_000
                && matches!(
                    self.lifecycle.empty_preset.as_deref(),
                    None | Some("standalone" | "gentrix")
                ),
            "invalid lifecycle policy"
        );
        require!(
            matches!(
                (self.workspace.seed.as_str(), &self.workspace.source),
                ("empty", None) | ("copy", Some(_)) | ("original", Some(_))
            ) && (self.workspace.seed == "original") == self.workspace.original().is_some()
                && (!self.workspace.exchange || self.workspace.source.is_some()),
            "invalid seed or exchange target"
        );
        self.peers
            .validate_workspace(self.id, self.workspace.original().is_some())?;
        require!(
            (self.entry.on_exit.is_none() && self.entry.when.is_none())
                || !self.barrier.private_kernel(),
            "entry.on_exit and entry.when are available only on Process, Container and gVisor"
        );
        require!(
            self.tags.len() <= 16
                && self.tags.iter().enumerate().all(|(i, tag)| {
                    tag.len() <= 32
                        && tag.starts_with(|c: char| c.is_ascii_alphanumeric())
                        && tag
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                        && !self.tags[..i]
                            .iter()
                            .any(|prior| prior.eq_ignore_ascii_case(tag))
                }),
            "use up to 16 unique workspace tags, each 1-32 letters, digits, dots, underscores or hyphens starting with a letter or digit"
        );
        require!(
            self.entries.len() <= MAX_PRESETS,
            "at most 32 named entries are supported"
        );
        for (name, entry) in &self.entries {
            require!(
                name.len() <= 48
                    && name.starts_with(|c: char| c.is_ascii_alphabetic())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && !matches!(name.as_str(), "default" | "none" | "shell"),
                "use a short entry name starting with a letter; default, none and shell are reserved"
            );
            require!(
                matches!(entry.kind.as_str(), "shell" | "exec" | "none"),
                "named entries support shell, exec or none; keep native agents as the default entry"
            );
            bay_entry::validate(
                &entry.kind,
                &entry.command(self.lifecycle.shell())?,
                &entry.path()?,
            )?;
        }
        let cwd = self.entry.path()?;
        let command = self.entry.command(self.lifecycle.shell())?;
        if self.barrier.kind == "microvm" && matches!(self.entry.kind.as_str(), "omp" | "pi") {
            bay_entry::guest_options(&self.entry.kind, &command)?;
            bay_entry::validate("none", &[], &cwd)?;
        } else {
            bay_entry::validate(&self.entry.kind, &command, &cwd)?;
        }
        Ok(())
    }
}

impl Config {
    // A review must not open the peer journal: even the presence of a
    // pending incoming offer can reveal an unreleased sender decision.
    pub(crate) fn peer_impact(&self) -> Option<&'static str> {
        (!self.peers.disabled()).then_some(
            "New generation: pending peer offers and device status requests, answers and receipts become invalid. Delivered data cannot be recalled."
        )
    }
}

// Every adoption writes a new lock generation, even for data-only follower
// updates. The broker will not transfer an old binding to that generation.
pub(crate) fn adoption_notice(required: bool) -> &'static str {
    if required {
        "Adoption invalidates prior service grants. Required routes block launch until approved for the new settings."
    } else {
        "Adoption invalidates prior service grants. Review routes again before use."
    }
}

/// A saved policy is not evidence of a live lease or reachable provider.
pub(crate) fn route_status(routes: &[bay_broker::RouteSummary], spec: &str) -> &'static str {
    let Some((name, operation)) = spec.split_once(':') else {
        return "invalid";
    };
    match routes.iter().find(|route| route.name == name) {
        None => "missing",
        Some(route) if route.operation != operation => "wrong_operation",
        Some(route) => route.status,
    }
}

/// Only a complete eligible set has a useful earliest required expiry.
pub(crate) fn first_expiry(
    required: &[String],
    routes: &[bay_broker::RouteSummary],
) -> Option<u64> {
    let mut first = None;
    for spec in required {
        let (name, operation) = spec.split_once(':')?;
        let route = routes.iter().find(|r| r.name == name)?;
        if route.operation != operation || route.status != "eligible" {
            return None;
        }
        first = Some(first.map_or(route.expires, |previous: u64| previous.min(route.expires)));
    }
    first
}

/// Metadata-only cold-start check. A running listener may have admitted an
/// entirely different policy, so never use this for warm attachment.
#[derive(Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RouteCheck {
    NotRequired,
    NotChecked,
    Eligible,
    Blocked,
    Unavailable,
}

impl RouteCheck {
    pub(crate) fn inspect(ws: &Path, cfg: &Config, phase: &str) -> Self {
        let Some(required) = cfg.network.required.as_ref().filter(|r| !r.is_empty()) else {
            return Self::NotRequired;
        };
        if phase != "stopped" {
            return Self::NotChecked;
        }
        let routes = bay_broker::routes(ws).ok().and_then(|mut routes| {
            let horizon = crate::runtime::routes::Horizon::read(0).ok()?;
            crate::runtime::routes::apply_window(&mut routes, horizon);
            Some(routes)
        });
        Self::from_saved(required, routes.as_deref())
    }

    pub(crate) fn from_saved(
        required: &[String],
        routes: Option<&[bay_broker::RouteSummary]>,
    ) -> Self {
        if required.is_empty() {
            return Self::NotRequired;
        }
        let Some(routes) = routes else {
            return Self::Unavailable;
        };
        if required
            .iter()
            .all(|spec| route_status(routes, spec) == "eligible")
        {
            Self::Eligible
        } else {
            Self::Blocked
        }
    }

    pub(crate) fn blocked(&self) -> bool {
        matches!(self, Self::Blocked | Self::Unavailable)
    }

    pub(crate) fn message(&self) -> Option<&'static str> {
        match self {
            Self::NotRequired => None,
            Self::NotChecked => Some("Required routes: live admission not checked."),
            Self::Eligible => {
                Some("Required routes: eligible for launch checks. Provider not verified.")
            }
            Self::Blocked => Some("Required route missing, expired, withheld or wrong operation."),
            Self::Unavailable => Some("Cannot verify required service routes."),
        }
    }
}

fn replaces_section(key: &str, value: &toml::Value) -> bool {
    key == "entry" || key == "barrier" && value.get("kind").is_some()
}

fn merge(base: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        // Provider and image form one selection. Never carry an unrelated
        // image into a Process override or a recovered workspace.
        if !replaces_section(&key, &value) {
            if let (Some(toml::Value::Table(existing)), toml::Value::Table(new)) =
                (base.get_mut(&key), &value)
            {
                merge(existing, new.clone());
                continue;
            }
        }
        base.insert(key, value);
    }
}

const BASE: &str = r#"
schema=1
[barrier]
kind="process"
[entry]
kind="shell"
[checkpoints]
retain=3
frequency="minimal"
[network]
mode="balanced"
[lifecycle]
on_empty="stop"
"#;

/// Isolated attempts must never inherit a default startup command or account.
pub(crate) fn isolated(root: &Path, id: Uuid, name: &str) -> Result<(String, Config)> {
    let mut table: toml::Table = toml::from_str(BASE)?;
    table.insert("id".into(), id.to_string().into());
    table.insert("name".into(), name.into());
    table.insert("profiles".into(), toml::Value::Array(Vec::new()));
    table.insert(
        "workspace".into(),
        toml::Value::Table(toml::toml! {mode="copy"
        seed="empty"}),
    );
    table.insert(
        "network".into(),
        toml::Value::Table(toml::toml! {mode="off"}),
    );
    let text = toml::to_string_pretty(&table)?;
    table.insert("pins".into(), toml::Value::Array(Vec::new()));
    table.insert("generation".into(), 1.into());
    table.insert("owner".into(), store::owner(root)?.into());
    table.insert("digest".into(), digest_source(&text).into());
    let cfg: Config = toml::Value::Table(table).try_into()?;
    cfg.validate()?;
    Ok((text, cfg))
}

pub(crate) fn resolve(root: &Path, text: &str, generation: u64) -> Result<Config> {
    resolve_source(root, text, generation, None)
}

fn needs_migration(active: &Config, candidate: &Config) -> bool {
    candidate.barrier.kind != active.barrier.kind || candidate.barrier.image != active.barrier.image
}

/// bay.lock must represent the successor as a signed TOML integer, even
/// when the source is an older JSON record with an unsigned generation.
pub(crate) fn next_generation(current: u64) -> Result<u64> {
    require!(current < i64::MAX as u64, "settings generation exhausted");
    Ok(current + 1)
}

pub(crate) fn refresh_candidate(root: &Path, ws: &Path, active: &Config) -> Result<Config> {
    let text = store::read(&ws.join("bay.toml"))?;
    let proposed = preferences(root, &text, next_generation(active.generation)?)?;
    if needs_migration(active, &proposed) {
        return Err(Error::MigrationRequired(active.id));
    }
    resolve_image(root, proposed, None)
}

/// Resolve exactly one followed channel. Preserve every other revision
/// (and its precedence) even when a sibling channel has a newer head.
pub(crate) fn profile_candidate(
    root: &Path,
    ws: &Path,
    active: &Config,
    name: &str,
    retained: Option<&str>,
) -> Result<Config> {
    let text = store::read(&ws.join("bay.toml"))?;
    require!(
        digest_source(&text) == active.digest,
        "local preferences changed; review bay config refresh -n first"
    );
    let mut slot = None;
    require!(
        active.profiles.len() == active.pins.len(),
        "incomplete profile pins"
    );
    for (index, (reference, pin)) in active.profiles.iter().zip(&active.pins).enumerate() {
        let (channel, _, follows) = bay_profiles::revision(reference, pin)
            .ok_or_else(|| Error::Refused("invalid approved profile revision".into()))?;
        if channel == name {
            require!(
                follows,
                "profile is pinned; review preferences before following it"
            );
            require!(slot.replace(index).is_none(), "ambiguous profile selection");
        }
    }
    let slot = slot.ok_or_else(|| Error::Refused("expected one followed profile name".into()))?;
    let reference = retained.unwrap_or(&active.profiles[slot]);
    if let Some(pin) = retained {
        require!(
            bay_profiles::revision(name, pin)
                .is_some_and(|(channel, _, follows)| follows && channel == name),
            "expected a retained profile as NAME@SHA256"
        );
    }
    verify_baseline(root, ws, &text, active)?;
    let generation = next_generation(active.generation)?;
    let candidate = read_preferences(
        root,
        &text,
        generation,
        &mut Sources::default(),
        Some(ProfileFocus {
            active,
            selection: Some((slot, reference)),
        }),
    )?;
    require!(
        candidate.pins[slot] != active.pins[slot],
        "profile already current"
    );
    resolve_image(root, candidate, None)
}

fn pinned_preferences(root: &Path, text: &str, active: &Config, generation: u64) -> Result<Config> {
    let mut next = read_preferences(
        root,
        text,
        generation,
        &mut Sources::default(),
        Some(ProfileFocus {
            active,
            selection: None,
        }),
    )?;
    next.barrier.inventory.clone_from(&active.barrier.inventory);
    Ok(next)
}

fn verify_baseline(root: &Path, ws: &Path, text: &str, active: &Config) -> Result<()> {
    require!(
        active.profiles.len() == active.pins.len(),
        "incomplete profile pins"
    );
    bay_profiles::verify_pins(ws, &active.pins)?;
    // Missing defaults today must not undo settings inherited by an older lock.
    require!(
        pinned_preferences(root, text, active, active.generation)? == *active,
        "approved settings cannot be reconstructed; review bay config refresh -n first"
    );
    Ok(())
}

pub(crate) fn inherit_checkpoint(
    root: &Path,
    ws: &Path,
    active: &Config,
    prior: &str,
    next: &str,
    generation: u64,
) -> Result<Config> {
    verify_baseline(root, ws, prior, active)?;
    pinned_preferences(root, next, active, generation)
}

fn preferences(root: &Path, text: &str, generation: u64) -> Result<Config> {
    read_preferences(root, text, generation, &mut Sources::default(), None)
}

#[derive(Default)]
struct Sources {
    winners: Origins,
    field: Option<String>,
    layers: Vec<serde_json::Value>,
    inherited: Option<(toml::Value, serde_json::Value)>,
}

fn note_sources(sources: &mut Sources, name: &str, layer: &toml::Table) {
    for (section, value) in layer {
        if !matches!(
            section.as_str(),
            "entry" | "entries" | "barrier" | "network" | "checkpoints" | "lifecycle" | "updates"
        ) {
            continue;
        }
        let prefix = format!("{section}.");
        if replaces_section(section, value) || !value.is_table() {
            sources.winners.retain(|key, _| !key.starts_with(&prefix));
            if sources
                .field
                .as_ref()
                .is_some_and(|key| key.starts_with(&prefix))
            {
                sources.layers.clear();
            }
        }
        if let Some(fields) = value.as_table() {
            for field in fields.keys() {
                let key = format!("{prefix}{field}");
                if sources.field.as_ref() == Some(&key) {
                    sources
                        .layers
                        .push(serde_json::json!({"source":name,"value":fields[field]}));
                }
                sources.winners.insert(key, name.to_owned());
            }
        }
    }
}

pub(crate) fn read_defaults(root: &Path) -> Result<Option<String>> {
    // Only absence means no defaults; never follow a link to probe its target.
    match store::read(&root.join("defaults.toml")) {
        Ok(text) => Ok(Some(text)),
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// Only an operator-selected, content-addressed host revision may supply
// the historical layer. Never include hidden commands in workspace locks.
fn retained_defaults(root: &Path, revision: &str) -> Result<Option<String>> {
    let dir = root.join("defaults-history");
    let path = dir.join(revision);
    if !crate::workspace::present(&dir)? {
        return Ok(None);
    }
    store::private(&dir)?;
    if !crate::workspace::present(&path)? {
        return Ok(None);
    }
    let text = store::read(&path)?;
    require!(
        digest_source(&text) == revision,
        "retained defaults digest mismatch"
    );
    Ok(Some(text))
}

#[derive(Serialize)]
struct DefaultsCopy {
    state: &'static str,
    verified_bytes: Option<usize>,
    registered: Vec<Uuid>,
}

#[derive(Serialize, Default)]
struct DefaultsInventory {
    revisions: std::collections::BTreeMap<String, DefaultsCopy>,
    unexpected_entries: usize,
    unrecorded_workspaces: usize,
    unavailable_workspaces: usize,
}

// Never infer that an unreferenced revision is disposable: quarantine,
// old locks and offline copies are deliberately outside this inventory.
pub(crate) fn defaults_inventory(root: &Path, owner: &str) -> Result<()> {
    let registry = store::DirectoryLock::Shared.acquire(root)?;
    let report = store::select_from(root, true, &|paths| {
        require!(store::owner(root)? == owner, "registry changed; retry");
        store::private(&root.join("workspaces"))?;
        inspect_defaults(root, paths)
    })?;
    require!(
        store::same_directory(root, &registry)?,
        "registry changed; retry"
    );
    drop(registry);
    crate::actions::output(&report)?;
    require!(
        report.unexpected_entries == 0
            && report.unavailable_workspaces == 0
            && report
                .revisions
                .values()
                .all(|row| row.state != "unavailable"),
        "Defaults inventory incomplete; inspect private storage and approved settings"
    );
    Ok(())
}

fn inspect_defaults(root: &Path, paths: &[PathBuf]) -> Result<DefaultsInventory> {
    let mut report = DefaultsInventory::default();
    for ws in paths {
        match load(root, ws) {
            Ok(cfg) => match cfg.defaults_sha256 {
                Some(revision) => report
                    .revisions
                    .entry(revision)
                    .or_insert_with(|| DefaultsCopy {
                        state: "not-retained",
                        verified_bytes: None,
                        registered: Vec::new(),
                    })
                    .registered
                    .push(cfg.id),
                None => report.unrecorded_workspaces += 1,
            },
            Err(_) => report.unavailable_workspaces += 1,
        }
    }
    let dir = root.join("defaults-history");
    if crate::workspace::present(&dir)? {
        store::private(&dir)?;
        let held = std::fs::File::open(&dir)?;
        for item in std::fs::read_dir(&dir)? {
            let name = item?.file_name();
            let Some(revision) = name.to_str().filter(|s| bay_core::valid_digest(s)) else {
                report.unexpected_entries += 1;
                continue;
            };
            let row = report
                .revisions
                .entry(revision.to_owned())
                .or_insert_with(|| DefaultsCopy {
                    state: "unavailable",
                    verified_bytes: None,
                    registered: Vec::new(),
                });
            row.verified_bytes = retained_defaults(root, revision)
                .ok()
                .flatten()
                .map(|s| s.len());
            row.state = if row.verified_bytes.is_some() {
                "verified"
            } else {
                "unavailable"
            };
        }
        require!(
            store::same_directory(&dir, &held)?,
            "defaults storage changed; retry"
        );
    }
    Ok(report)
}

type DefaultsCheck<'review> = &'review dyn Fn() -> Result<()>;

fn anonymous_defaults(parent: &std::fs::File) -> Result<Option<std::fs::File>> {
    use rustix::fs::{Mode, OFlags, openat};
    use rustix::io::Errno;
    match openat(
        parent,
        ".",
        OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    ) {
        Ok(file) => Ok(Some(file.into())),
        // Encrypted registry mounts may not implement O_TMPFILE.
        Err(Errno::OPNOTSUPP | Errno::INVAL | Errno::ISDIR) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn publish_defaults(
    root: &Path,
    registry: &std::fs::File,
    revision: &str,
    text: &str,
    check: DefaultsCheck<'_>,
) -> Result<()> {
    use std::{io::Write, os::fd::AsRawFd};
    let dir = root.join("defaults-history");
    let parent = store::private_child(registry, "defaults-history")?;
    require!(
        store::same_directory(&dir, &parent)?,
        "defaults storage changed; review again"
    );
    let current = || -> Result<bool> {
        Ok(store::same_directory(root, registry)? && store::same_directory(&dir, &parent)?)
    };
    let prepare = |file: &mut std::fs::File| -> Result<()> {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        check()?;
        require!(current()?, "defaults storage changed; review again");
        Ok(())
    };
    if let Some(mut staged) = anonymous_defaults(&parent)? {
        use rustix::fs::{AtFlags, CWD, linkat};
        prepare(&mut staged)?;
        linkat(
            CWD,
            format!("/proc/self/fd/{}", staged.as_raw_fd()),
            &parent,
            revision,
            AtFlags::SYMLINK_FOLLOW,
        )?;
    } else {
        let stage = PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd()));
        let mut staged = tempfile::NamedTempFile::new_in(&stage)?;
        prepare(staged.as_file_mut())?;
        staged
            .persist_noclobber(stage.join(revision))
            .map_err(|e| e.error)?;
    }
    require!(
        parent.sync_all().is_ok()
            && current().unwrap_or(false)
            && retained_defaults(root, revision).is_ok_and(|saved| saved.as_deref() == Some(text)),
        "Defaults copy published but storage or contents unconfirmed. Inspect defaults-history and the registry mount before retrying."
    );
    Ok(())
}

#[test]
fn retained_defaults_refuse_displaced_storage_and_preserve_an_occupied_revision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("registry");
    let (_, registry) = store::init_held(&root)?;
    let dir = root.join("defaults-history");
    let moved = root.join("moved");
    let text = "# private\n";
    let revision = digest_source(text);
    let anonymous = anonymous_defaults(&registry)?.is_some();
    let displaced = publish_defaults(&root, &registry, &revision, text, &|| {
        if anonymous {
            assert!(std::fs::read_dir(&dir)?.next().is_none());
        }
        std::fs::rename(&dir, &moved)?;
        store::dir(&dir)
    });
    assert!(displaced.is_err());
    for path in [&dir, &moved] {
        assert!(std::fs::read_dir(path)?.next().is_none());
    }
    let target = dir.join(&revision);
    let occupied = publish_defaults(&root, &registry, &revision, text, &|| {
        store::put(&target, b"other")
    });
    assert!(occupied.is_err());
    assert_eq!(store::read(&target)?, "other");
    Ok(())
}

pub(crate) fn retain_defaults(
    root: &Path,
    ws: &Path,
    cfg: &Config,
    args: &[String],
    guard: &crate::runtime::Locks,
) -> Result<serde_json::Value> {
    guard.check_workspace(ws)?;
    let revision = cfg
        .defaults_sha256
        .as_deref()
        .ok_or_else(|| Error::Refused("no approved global defaults revision".into()))?;
    let existing = retained_defaults(root, revision)?;
    let retained = existing.is_some();
    let text = match existing {
        Some(text) => text,
        None => read_defaults(root)?
            .filter(|text| digest_source(text) == revision)
            .ok_or_else(|| {
                Error::Refused(
                    "restore the exact approved defaults.toml before retaining it".into(),
                )
            })?,
    };
    let signer = crate::operator::disclosure(ws, cfg, "retain-defaults", None)?;
    let plan = digest(&("retain-defaults-v2", cfg, revision, &signer))?;
    let mut report = serde_json::json!({
        "workspace":cfg.id,"generation":cfg.generation,"defaults_sha256":revision,
        "bytes":text.len(),"retained":retained,"settings_signer_sha256":signer,
        "scope":"Registry-wide private plaintext, including comments and overridden commands. Keeps this exact revision for scoped updates. Does not adopt settings or grant access."
    });
    match args {
        [flag] if matches!(flag.as_str(), "-n" | "--dry-run") => {
            if !retained {
                report["plan_id"] = plan.into();
            }
        }
        [flag, hash] if flag == "--confirm" => {
            require!(
                hash == &plan && !retained,
                "defaults already retained or review changed; preview again"
            );
            let approved = crate::operator::disclosure(ws, cfg, "retain-defaults", Some(&plan))?;
            let registry = store::lock(root)?;
            let check = || -> Result<()> {
                guard.check_workspace(ws)?;
                crate::runtime::require_custody(ws)?;
                require!(
                    approved == signer
                        && crate::operator::disclosure(ws, cfg, "retain-defaults", None)? == signer
                        && load(root, ws)? == *cfg
                        && read_defaults(root)?.as_ref() == Some(&text),
                    "settings signer, workspace or global defaults changed; preview again"
                );
                Ok(())
            };
            check()?;
            publish_defaults(root, &registry, revision, &text, &check)?;
            report["retained"] = true.into();
        }
        _ => {
            return Err(Error::Refused(
                "config retain-defaults -n | --confirm PLAN".into(),
            ));
        }
    }
    Ok(report)
}

pub(crate) fn scoped_defaults(root: &Path, cfg: &Config) -> Result<Option<String>> {
    let current = read_defaults(root)?;
    let Some(revision) = cfg.defaults_sha256.as_deref() else {
        return Ok(current);
    };
    if current
        .as_ref()
        .is_some_and(|text| digest_source(text) == revision)
    {
        return Ok(current);
    }
    Ok(retained_defaults(root, revision)?.or(current))
}

const DEFAULT_SECTIONS: [&str; 7] = [
    "schema",
    "entry",
    "checkpoints",
    "network",
    "lifecycle",
    "barrier",
    "profiles",
];

fn defaults_table(text: &str) -> Result<toml::Table> {
    let overlay: toml::Table = toml::from_str(text)?;
    require!(
        overlay
            .keys()
            .all(|key| DEFAULT_SECTIONS.contains(&key.as_str())),
        "invalid global settings"
    );
    require!(
        overlay
            .get("schema")
            .is_none_or(|v| v.as_integer() == Some(1)),
        "unsupported defaults schema"
    );
    Ok(overlay)
}

/// Compare the global layer alone, including sections masked by the workspace.
/// A lock fingerprint does not reveal the previous contents of that layer.
pub(crate) fn explain_defaults(root: &Path, cfg: &Config) -> Result<serde_json::Value> {
    use serde_json::json;
    let current = read_defaults(root)?;
    let revision = current.as_deref().map(digest_source);
    let after = current
        .as_deref()
        .map(defaults_table)
        .transpose()?
        .unwrap_or_default();
    let (state, sections) = match cfg.defaults_sha256.as_deref() {
        None => ("unrecorded", None),
        Some(saved) if revision.as_deref() == Some(saved) => ("current", Some(Vec::new())),
        Some(saved) => match retained_defaults(root, saved)? {
            None => ("not-retained", None),
            Some(text) => {
                let before = defaults_table(&text)?;
                let changes: Vec<_> = DEFAULT_SECTIONS
                    .into_iter()
                    .filter_map(|name| {
                        let change = match (before.get(name), after.get(name)) {
                            (None, Some(_)) => "added",
                            (Some(_), None) => "removed",
                            (Some(a), Some(b)) if a != b => "changed",
                            _ => return None,
                        };
                        Some(json!({"section":name, "change":change}))
                    })
                    .collect();
                ("retained", Some(changes))
            }
        },
    };
    require!(
        current == read_defaults(root)?,
        "registry defaults changed during inspection; retry"
    );
    Ok(json!({
        "workspace": cfg.id, "generation": cfg.generation, "baseline": state,
        "approved_sha256": cfg.defaults_sha256, "current_sha256": revision, "changes": sections
    }))
}

struct ProfileFocus<'a> {
    active: &'a Config,
    selection: Option<(usize, &'a str)>,
}

fn read_preferences(
    root: &Path,
    text: &str,
    generation: u64,
    trace: &mut Sources,
    focus: Option<ProfileFocus<'_>>,
) -> Result<Config> {
    let local: toml::Table = toml::from_str(text)?;
    let mut table: toml::Table = toml::from_str(BASE)?;
    note_sources(trace, "built-in", &table);
    let defaults = match &focus {
        Some(focus) => scoped_defaults(root, focus.active)?,
        None => read_defaults(root)?,
    };
    if let Some(text) = defaults {
        let overlay = defaults_table(&text)?;
        // Commit to the same bytes we parsed, including shadowed preferences.
        // Do not copy unrelated commands or comments into portable locks.
        table.insert("defaults_sha256".into(), digest_source(&text).into());
        note_sources(trace, "defaults.toml", &overlay);
        merge(&mut table, overlay);
    }
    let names: Vec<String> = local
        .get("profiles")
        .or_else(|| table.get("profiles"))
        .cloned()
        .map(toml::Value::try_into)
        .transpose()?
        .unwrap_or_default();
    if let Some(ProfileFocus { active, .. }) = &focus {
        require!(
            active.profiles == names
                && active.defaults_sha256.as_deref()
                    == table.get("defaults_sha256").and_then(toml::Value::as_str),
            "global defaults or profile references changed; review bay config refresh -n first"
        );
    }
    require!(
        names.len() <= bay_execution::profiles::MAX_PROFILES as usize,
        "oversized profile selection"
    );
    let mut pins = Vec::with_capacity(names.len());
    if !names.is_empty() {
        let catalog = bay_profiles::SettingsReader::try_open(root)?;
        for (index, name) in names.iter().enumerate() {
            let reference = match &focus {
                Some(ProfileFocus {
                    selection: Some((slot, reference)),
                    ..
                }) if *slot == index => {
                    if *reference != name {
                        catalog.check_selection(reference, true)?;
                    }
                    *reference
                }
                Some(focus) => &focus.active.pins[index],
                None => name,
            };
            let (pin, settings) = catalog.resolve(reference)?;
            require!(
                settings.keys().all(|k| matches!(
                    k.as_str(),
                    "entry" | "checkpoints" | "network" | "lifecycle" | "updates"
                )),
                "profile cannot set workspace identity or access"
            );
            note_sources(trace, &pin, &settings);
            merge(&mut table, settings);
            pins.push(pin);
        }
        validate_profile_selection(&names, &pins)?;
    }
    require!(
        ![
            "pins",
            "owner",
            "generation",
            "digest",
            "origins",
            "defaults_sha256"
        ]
        .iter()
        .any(|k| local.contains_key(*k)),
        "lock fields in workspace preferences"
    );
    if let Some(section @ ("entry" | "barrier")) = trace.field.as_deref() {
        if local.contains_key(section) {
            // Capture the actual merged lower layers, not individual fields:
            // removing an entry must never splice together unrelated commands.
            let value = table
                .get(section)
                .ok_or_else(|| Error::Refused("missing inherited section".into()))?
                .clone();
            trace.inherited = Some((
                value,
                serde_json::to_value(section_sources(section, &trace.winners))?,
            ));
        }
    }
    note_sources(trace, "bay.toml", &local);
    merge(&mut table, local);
    // Removing the only local key may leave an empty [updates] header.
    // Normalize after merging so a reviewed profile's approval still wins.
    if table
        .get("updates")
        .and_then(toml::Value::as_table)
        .is_some_and(toml::Table::is_empty)
    {
        table.remove("updates");
    }
    table.insert("profiles".into(), toml::Value::try_from(names)?);
    table.insert("pins".into(), toml::Value::try_from(pins)?);
    table.insert("generation".into(), toml::Value::try_from(generation)?);
    table.insert("owner".into(), store::owner(root)?.into());
    table.insert("digest".into(), digest_source(text).into());
    let mut config: Config = toml::Value::Table(table).try_into()?;
    config.origins = Some(effective_origins(std::mem::take(&mut trace.winners)));
    require!(
        config.barrier.inventory.is_none(),
        "image inventory is a resolved lock field"
    );
    Ok(config)
}

/// Restore an authenticated image pin into a fresh offline registry. This
/// validates only the lock, not image availability or launch readiness.
pub(crate) fn offline_lock(root: &Path, text: &str, barrier: &Barrier) -> Result<Config> {
    let mut cfg = preferences(root, text, 1)?;
    cfg.barrier.inventory.clone_from(&barrier.inventory);
    require!(
        cfg.barrier == *barrier,
        "restored barrier differs from the archived pin"
    );
    cfg.validate()?;
    Ok(cfg)
}

fn settings(config: &Config) -> serde_json::Value {
    serde_json::json!({
        "barrier": {"kind": config.barrier.kind, "image": config.barrier.image},
        "entry": {"kind":config.entry.kind,"argv":config.entry.argv,"cwd":config.entry.cwd,
                  "when":config.entry.when_or_default(), "on_exit":config.entry.on_exit.unwrap_or_default()},
        "entries": config.entries,
        "network": config.network, "checkpoints": config.checkpoints.effective(),
        "lifecycle": config.lifecycle,
        "updates": {"approval": config.updates.as_ref().map_or(&Approval::Individual, |u| &u.approval)},
        "profiles": config.profiles, "pins": config.pins, "tags": config.tags,
        "defaults_sha256":config.defaults_sha256,
    })
}

type Origins = std::collections::BTreeMap<String, String>;

fn effective_origins(mut winners: Origins) -> Origins {
    // Fields defaulted by serde or the frequency preset, rather than BASE.
    for key in [
        "entry.argv",
        "entry.cwd",
        "lifecycle.on_detach",
        "lifecycle.idle_shutdown_minutes",
        "checkpoints.allow_pinning",
        "checkpoints.interval_minutes",
    ] {
        winners
            .entry(key.into())
            .or_insert_with(|| "built-in".into());
    }
    for key in [
        "checkpoints.on_open",
        "checkpoints.on_stop",
        "checkpoints.on_handoff",
        "checkpoints.before_write",
    ] {
        winners
            .entry(key.into())
            .or_insert_with(|| "checkpoints.frequency".into());
    }
    winners
}

impl Config {
    /// Display implicit sources without changing old lock digests.
    pub(crate) fn display_origins(origins: &Origins) -> impl Iterator<Item = (&str, &str)> {
        origins
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .chain(implicit_sources().filter(|(key, _)| !origins.contains_key(*key)))
    }

    /// A migration writes these fields into private preferences, without
    /// adopting unrelated changes in today's defaults and profiles.
    pub(crate) fn record_offline_transition(&mut self, barrier_changed: bool) {
        self.network.mode = "off".into();
        self.network.required = Some(Vec::new());
        if let Some(origins) = &mut self.origins {
            origins.insert("network.mode".into(), "bay.toml".into());
            origins.insert("network.required".into(), "bay.toml".into());
            if barrier_changed {
                origins.insert("barrier.kind".into(), "bay.toml".into());
                origins.remove("barrier.image");
                if self.barrier.image.is_some() {
                    origins.insert("barrier.image".into(), "bay.toml".into());
                }
            }
        }
    }
}

// Record only explicit policy sources for new fields in locks. Otherwise resolving
// unchanged preferences would invalidate approvals and flag settings drift.
fn implicit_sources<'a>() -> impl Iterator<Item = (&'a str, &'a str)> {
    Checkpoints::SESSION_FIELDS
        .into_iter()
        .chain([
            "checkpoints.compression",
            "checkpoints.deduplication",
            "entry.on_exit",
            "entry.when",
            "lifecycle.empty_preset",
            "lifecycle.host_shell",
            "network.required",
            "updates.approval",
        ])
        .map(|key| (key, "built-in"))
        .chain([("lifecycle.empty_grace_seconds", "lifecycle.empty_preset")])
}

fn policy_source<'a>(origins: &'a Origins, key: &str) -> Option<&'a str> {
    origins
        .get(key)
        .map(String::as_str)
        .or_else(|| implicit_sources().find_map(|(field, source)| (field == key).then_some(source)))
}

// Include defaults supplied by deserialization, without serializing them into
// preferences or a historical lock. A preset delay is derived, not a layer.
fn implicit_layer(key: &str) -> Option<serde_json::Value> {
    match key {
        "entry.on_exit" => Some("close".into()),
        "entry.when" => Some("once".into()),
        "lifecycle.empty_preset" => Some("standalone".into()),
        "lifecycle.host_shell" => Some(serde_json::json!(HostShell::default())),
        "updates.approval" => Some(serde_json::json!(Approval::Individual)),
        "network.required" => Some(serde_json::json!([])),
        "lifecycle.on_detach" => Some(keep().into()),
        "lifecycle.idle_shutdown_minutes" | "checkpoints.interval_minutes" => Some(0.into()),
        "checkpoints.allow_pinning" => Some(enabled().into()),
        "checkpoints.compression" => Some("auto".into()),
        "checkpoints.deduplication" => Some("chunked".into()),
        _ if Checkpoints::SESSION_FIELDS.contains(&key) => Some(enabled().into()),
        _ => None,
    }
}

fn explained_value(config: &Config, section: &str, name: &str) -> serde_json::Value {
    match (section, name) {
        ("network", "required") => {
            serde_json::json!(config.network.required.as_deref().unwrap_or_default())
        }
        ("lifecycle", "empty_preset") => config
            .lifecycle
            .empty_preset
            .as_deref()
            .unwrap_or("standalone")
            .into(),
        ("lifecycle", "empty_grace_seconds") => config.lifecycle.grace().into(),
        ("lifecycle", "host_shell") => serde_json::json!(config.lifecycle.shell()),
        _ => settings(config)[section][name].take(),
    }
}

// Report only reductions relative to what is running, not to a proposal
// which the operator may never adopt.
fn retention_impact(
    ws: &Path,
    active: &Config,
    value: &serde_json::Value,
) -> Result<serde_json::Value> {
    if value == "all" {
        return Ok(serde_json::Value::Null);
    }
    let Some(limit) = value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
    else {
        return Ok(serde_json::json!({"error":"invalid inherited retention"}));
    };
    if active
        .checkpoints
        .limit()
        .is_some_and(|current| limit >= current)
    {
        return Ok(serde_json::Value::Null);
    }
    Ok(serde_json::to_value(bay_history::next_save(
        ws,
        Some(limit),
    )?)?)
}

fn section_sources<'a>(
    section: &str,
    origins: &'a Origins,
) -> std::collections::BTreeMap<&'a str, &'a str> {
    let mut fields: std::collections::BTreeMap<_, _> = origins
        .iter()
        .filter_map(|(key, source)| {
            let (group, field) = key.split_once('.')?;
            (group == section).then_some((field, source.as_str()))
        })
        .collect();
    if section == "entry" {
        for name in ["argv", "cwd", "on_exit", "when"] {
            fields.entry(name).or_insert("built-in");
        }
    }
    fields
}

impl Entry {
    pub(crate) fn when_or_default(&self) -> Option<ExecWhen> {
        (self.kind == "exec").then(|| self.when.unwrap_or_default())
    }

    pub(crate) fn cold_exec(&self) -> bool {
        self.when == Some(ExecWhen::ColdOpen)
    }

    pub(crate) fn projected_command(&self, cfg: &Config) -> Result<Vec<String>> {
        let barrier = &cfg.barrier;
        let manual = barrier.kind == "microvm" && self.kind == "none";
        if barrier.private_kernel()
            && matches!(self.kind.as_str(), "shell" | "none")
            && self.argv.is_empty()
        {
            let mut argv = vec!["/bin/sh".into()];
            if manual || self.cwd != "project:/" {
                argv.push("-i".into());
            }
            Ok(argv)
        } else {
            self.command(cfg.lifecycle.shell())
        }
    }
}

fn entry_view(entry: &Entry, cfg: &Config) -> Result<serde_json::Value> {
    Ok(
        serde_json::json!({"kind":entry.kind,"argv":entry.argv,"cwd":entry.cwd,
        "on_exit":entry.on_exit.unwrap_or_default(),
        "when":entry.when_or_default(),
        "command":entry.projected_command(cfg)?,"directory":entry.path()?,"barrier":cfg.barrier.kind,
        "interactive_shell": (!cfg.barrier.private_kernel()).then(|| cfg.lifecycle.shell().command())}),
    )
}

fn barrier_view(barrier: &Barrier) -> serde_json::Value {
    serde_json::json!({"kind":barrier.kind,"image":barrier.image})
}

fn explain_section(
    root: &Path,
    ws: &Path,
    active: &Config,
    section: &str,
    mut trace: Sources,
) -> Result<serde_json::Value> {
    let text = store::read(&ws.join("bay.toml"))?;
    let mut candidate = read_preferences(root, &text, active.generation, &mut trace, None)?;
    let migration_required = needs_migration(active, &candidate);
    // A new provider may have no image on this host. Do not reuse inventory
    // from another image, or require the operator to install it to inspect it.
    if !migration_required {
        candidate
            .barrier
            .inventory
            .clone_from(&active.barrier.inventory);
        candidate.validate()?;
    }
    let pending = policy_changed(active, &mut candidate);
    let view = |cfg: &Config| {
        if section == "entry" {
            entry_view(&cfg.entry, cfg)
        } else {
            Ok(barrier_view(&cfg.barrier))
        }
    };
    let mut report = serde_json::json!({
        "id":active.id,"generation":active.generation,"pending":pending,"section":section,"migration_required":migration_required,
        "active":view(active)?,"active_sources":active.origins.as_ref().map(|s|section_sources(section,s)),
        "candidate":view(&candidate)?,"candidate_sources":section_sources(section,candidate.origins.as_ref().unwrap()),
        "without_override":null,
    });
    if section == "barrier" {
        report["comparison"] =
            crate::migration::compare::comparison(active, active.digest != candidate.digest)?;
        if migration_required {
            report["migration"] = crate::migration::guidance(active, &candidate)?;
        }
    }
    if let Some((raw, origins)) = trace.inherited {
        // Reuse the resolved proposal only after rendering it. No second
        // catalog read, cross-image inventory reuse or launcher probe.
        let fallback = || -> Result<serde_json::Value> {
            if section == "entry" {
                candidate.entry = raw.try_into()?;
            } else {
                candidate.barrier = raw.try_into()?;
                require!(
                    candidate.barrier.inventory.is_none(),
                    "image inventory is a resolved lock field"
                );
            }
            Ok(serde_json::json!({
                "value":view(&candidate)?,
                "settings_compatible":candidate.validate_fields(true).is_ok(),
                "migration_required":needs_migration(active, &candidate),
            }))
        };
        let mut inherited = fallback().unwrap_or_else(|_| {
            serde_json::json!({
                "settings_compatible":false,
                "error":"invalid inherited section; repair it before removing the override",
            })
        });
        inherited["sources"] = origins;
        report["without_override"] = inherited;
    }
    Ok(report)
}

fn shell_effects(config: &Config) -> serde_json::Value {
    if config.barrier.private_kernel() {
        return serde_json::json!({"barrier":config.barrier.kind, "guest_managed":true});
    }
    let usage = |entry: &Entry| {
        if entry.kind == "shell" && entry.argv.is_empty() {
            Some("startup")
        } else if entry.on_exit == Some(OnExit::Shell) {
            Some("after_success")
        } else {
            None
        }
    };
    let presets = config
        .entries
        .iter()
        .filter_map(|(name, entry)| usage(entry).map(|when| (name, when)))
        .collect::<std::collections::BTreeMap<_, _>>();
    serde_json::json!({
        "barrier":config.barrier.kind, "guest_managed":false,
        "interactive_shell":config.lifecycle.shell().command(),
        "default_entry":usage(&config.entry), "named_entries":presets,
    })
}

#[derive(Serialize)]
pub(crate) struct NetworkEffects<'a> {
    mode: &'a str,
    required: &'a [String],
    added_requirements: Vec<&'a str>,
    removed_requirements: Vec<&'a str>,
    unchanged_requirements: Vec<&'a str>,
    grants_checked: bool,
}

impl NetworkEffects<'_> {
    pub(crate) fn explain(&self, out: &mut dyn std::io::Write) -> Result<()> {
        for (label, routes) in [
            ("No longer required", &self.removed_requirements),
            ("New requirement", &self.added_requirements),
            ("Still required", &self.unchanged_requirements),
        ] {
            for route in routes {
                writeln!(out, "{label}: {route}")?;
            }
        }
        Ok(())
    }
}

pub(crate) fn network_changes<'a>(active: &'a Config, candidate: &'a Config) -> NetworkEffects<'a> {
    let previous = active.network.required.as_deref().unwrap_or_default();
    let required = candidate.network.required.as_deref().unwrap_or_default();
    let mut effects = NetworkEffects {
        mode: &candidate.network.mode,
        required,
        removed_requirements: previous
            .iter()
            .filter(|r| !required.contains(r))
            .map(String::as_str)
            .collect(),
        added_requirements: Vec::new(),
        unchanged_requirements: Vec::new(),
        grants_checked: false,
    };
    for route in required {
        if previous.contains(route) {
            effects.unchanged_requirements.push(route);
        } else {
            effects.added_requirements.push(route);
        }
    }
    effects
}

fn network_effects(active: &Config, candidate: &Config) -> serde_json::Value {
    serde_json::json!(network_changes(active, candidate))
}

// Simulate removal in the already resolved candidate, preserving other
// overrides. Never reload a potentially different profile.
fn override_effects(
    active: &Config,
    mut candidate: Config,
    field: &str,
    inherited: &serde_json::Value,
) -> serde_json::Value {
    let view = |config: &Config| match field {
        "checkpoints.frequency" => config.checkpoints.effective(),
        key if Checkpoints::TRIGGER_FIELDS.contains(&key) => serde_json::json!({
            "effective":config.checkpoints.effective(),
            "trigger_changes":active.checkpoints.trigger_changes(
                &config.checkpoints,
                active.barrier.private_kernel(),
                config.barrier.private_kernel(),
            )
        }),
        key if Checkpoints::STORAGE_FIELDS.contains(&key) => serde_json::json!({
            "new_pins_allowed":config.checkpoints.allow_pinning,
            "new_objects":{
                "compression":config.checkpoints.compression,
                "deduplication":config.checkpoints.deduplication,
            },
        }),
        key if Checkpoints::SESSION_FIELDS.contains(&key) => config.session_effects(),
        "lifecycle.host_shell" => shell_effects(config),
        key if key.starts_with("lifecycle.") => config.shutdown_summary(),
        _ => network_effects(active, config),
    };
    let current = view(&candidate);
    let fallback = (!inherited.is_null()).then(|| {
        let value = &inherited["value"];
        let invalid =
            || serde_json::json!({"error":"inherited value incompatible with proposed settings"});
        match (field, value.as_str()) {
            ("checkpoints.frequency", Some(preset)) => {
                preset.clone_into(&mut candidate.checkpoints.frequency)
            }
            ("checkpoints.interval_minutes", _) => {
                let Some(minutes) = value.as_u64() else {
                    return invalid();
                };
                candidate.checkpoints.interval_minutes = minutes;
            }
            ("checkpoints.before_write", _) => {
                let Ok(events) = Vec::<String>::deserialize(value) else {
                    return invalid();
                };
                candidate.checkpoints.before_write = Some(events);
            }
            ("checkpoints.on_open" | "checkpoints.on_stop" | "checkpoints.on_handoff", _) => {
                let Some(enabled) = value.as_bool() else {
                    return invalid();
                };
                let policy = &mut candidate.checkpoints;
                match field {
                    "checkpoints.on_open" => policy.on_open = Some(enabled),
                    "checkpoints.on_stop" => policy.on_stop = Some(enabled),
                    _ => policy.on_handoff = Some(enabled),
                }
            }
            ("lifecycle.host_shell", Some(_)) => {
                let Ok(shell) = HostShell::deserialize(value) else {
                    return invalid();
                };
                candidate.lifecycle.host_shell = Some(shell);
            }
            ("lifecycle.empty_preset", Some(preset)) => {
                candidate.lifecycle.empty_preset = Some(preset.into())
            }
            ("lifecycle.on_empty", Some(mode)) => {
                mode.clone_into(&mut candidate.lifecycle.on_empty)
            }
            ("lifecycle.on_detach", Some(mode)) => {
                mode.clone_into(&mut candidate.lifecycle.on_detach)
            }
            ("lifecycle.empty_grace_seconds", _) => {
                candidate.lifecycle.empty_grace_seconds =
                    if inherited["source"] == "lifecycle.empty_preset" {
                        None
                    } else if let Some(seconds) = value.as_u64() {
                        Some(seconds)
                    } else {
                        return invalid();
                    };
            }
            ("lifecycle.idle_shutdown_minutes", _) => {
                let Some(minutes) = value.as_u64() else {
                    return invalid();
                };
                candidate.lifecycle.idle_shutdown_minutes = minutes;
            }
            ("checkpoints.allow_pinning", _) => {
                let Some(allowed) = value.as_bool() else {
                    return invalid();
                };
                candidate.checkpoints.allow_pinning = allowed;
            }
            ("checkpoints.compression", Some(_)) => {
                let Ok(mode) = bay_history::Compression::deserialize(value) else {
                    return invalid();
                };
                candidate.checkpoints.compression = mode;
            }
            ("checkpoints.deduplication", Some(_)) => {
                let Ok(mode) = bay_history::Deduplication::deserialize(value) else {
                    return invalid();
                };
                candidate.checkpoints.deduplication = mode;
            }
            (key, _) if Checkpoints::SESSION_FIELDS.contains(&key) => {
                let Some(enabled) = value.as_bool() else {
                    return invalid();
                };
                let policy = &mut candidate.checkpoints;
                match key {
                    "checkpoints.include_session" => policy.include_session = enabled,
                    "checkpoints.include_attachments" => policy.include_attachments = enabled,
                    "checkpoints.include_private_notes" => policy.include_private_notes = enabled,
                    "checkpoints.encrypt_session" => policy.encrypt_session = enabled,
                    _ => unreachable!(),
                }
            }
            ("network.mode", Some(mode)) => mode.clone_into(&mut candidate.network.mode),
            ("network.required", _) => {
                let Ok(required) = Vec::<String>::deserialize(value) else {
                    return invalid();
                };
                candidate.network.required = Some(required);
            }
            _ => return invalid(),
        }
        if candidate.validate_fields(true).is_err() {
            return invalid();
        }
        view(&candidate)
    });
    serde_json::json!({
        "active":view(active), "candidate":current, "without_override":fallback
    })
}

pub(crate) fn explain_sources(
    root: &Path,
    ws: &Path,
    active: &Config,
    field: Option<&str>,
) -> Result<serde_json::Value> {
    let mut sources = Sources {
        field: field.map(str::to_owned),
        ..Sources::default()
    };
    if let Some(section @ ("entry" | "barrier")) = field {
        return explain_section(root, ws, active, section, sources);
    }
    if let Some(value) = field.and_then(implicit_layer) {
        sources
            .layers
            .push(serde_json::json!({"source":"built-in","value":value}));
    }
    let mut candidate = candidate_settings(root, ws, active, &mut sources)?;
    let migration_required = needs_migration(active, &candidate);
    if migration_required {
        candidate
            .validate_fields(true)
            .map_err(|_| Error::MigrationRequired(active.id))?;
    }
    let pending = policy_changed(active, &mut candidate);
    let winners = candidate.origins.as_ref().unwrap();
    let saved = active.origins.as_ref();
    if let Some(key) = field {
        let (section, name) = key.split_once('.').ok_or_else(|| {
            Error::Refused("use section.field, for example checkpoints.retain".into())
        })?;
        let source = policy_source(winners, key);
        let removed = section == "entries"
            && active.entries.contains_key(name)
            && !candidate.entries.contains_key(name);
        require!(
            source.is_some() || removed,
            "unknown or unset policy field; see config explain --sources"
        );
        let mut without_override = serde_json::Value::Null;
        if source == Some("bay.toml") && !matches!(section, "entry" | "barrier") {
            if let Some(previous) = sources.layers.iter().rev().nth(1) {
                without_override = previous.clone();
            } else if let Some(value) = implicit_layer(key) {
                without_override = serde_json::json!({"source":"built-in","value":value});
            } else if matches!(
                key,
                "checkpoints.frequency"
                    | "checkpoints.retain"
                    | "network.mode"
                    | "lifecycle.on_empty"
            ) {
                without_override =
                    serde_json::json!({"error":"missing required inherited setting"});
            } else if key == "lifecycle.empty_grace_seconds" {
                without_override = serde_json::json!({
                    "source":"lifecycle.empty_preset",
                    "value":candidate.lifecycle.preset_grace()
                });
            } else if section == "checkpoints" {
                let mut inherited = candidate.checkpoints.clone();
                match name {
                    "on_stop" => inherited.on_stop = None,
                    "on_open" => inherited.on_open = None,
                    "on_handoff" => inherited.on_handoff = None,
                    "before_write" => inherited.before_write = None,
                    _ => (),
                }
                if matches!(name, "on_stop" | "on_open" | "on_handoff" | "before_write") {
                    without_override = serde_json::json!({"source":"checkpoints.frequency","value":inherited.effective()[name]});
                }
            }
        }
        let mut report = serde_json::json!({
            "id": active.id, "generation": active.generation, "pending": pending,
            "active_source": saved.and_then(|origins| policy_source(origins, key)),
            "field": key, "active": explained_value(active, section, name),
            "candidate": explained_value(&candidate, section, name),
            "source": source, "layers": sources.layers, "without_override": without_override,
        });
        if migration_required {
            report["migration_required"] = true.into();
        }
        if matches!(key, "checkpoints.frequency" | "lifecycle.empty_preset") {
            report["preset_effects"] = override_effects(active, candidate, key, &without_override);
        } else if Checkpoints::TRIGGER_FIELDS.contains(&key) {
            report["trigger_effects"] = override_effects(active, candidate, key, &without_override);
        } else if key == "lifecycle.host_shell" {
            report["shell_effects"] = override_effects(active, candidate, key, &without_override);
        } else if matches!(
            key,
            "lifecycle.on_empty"
                | "lifecycle.on_detach"
                | "lifecycle.idle_shutdown_minutes"
                | "lifecycle.empty_grace_seconds"
        ) {
            report["shutdown_effects"] =
                override_effects(active, candidate, key, &without_override);
        } else if Checkpoints::STORAGE_FIELDS.contains(&key) {
            report["storage_effects"] = override_effects(active, candidate, key, &without_override);
        } else if Checkpoints::SESSION_FIELDS.contains(&key) {
            report["session_effects"] = override_effects(active, candidate, key, &without_override);
        } else if matches!(key, "network.mode" | "network.required") {
            report["network_effects"] = override_effects(active, candidate, key, &without_override);
        }
        if key == "checkpoints.retain" {
            let inherited = match without_override.get("value") {
                Some(value) => retention_impact(ws, active, value)?,
                None => without_override,
            };
            report["lower_retention_next_save"] = serde_json::json!({
                "candidate": retention_impact(ws, active, &report["candidate"])?,
                "without_override": inherited,
            });
        }
        return Ok(report);
    }
    let mut review = approved_settings(active);
    if migration_required {
        review["migration_required"] = true.into();
    }
    review["pending"] = pending.into();
    review["profile_updates"] = serde_json::json!(profile_updates(root, active, &candidate));
    review["candidate"] = settings(&candidate);
    review["candidate_sources"] = display_sources(Some(winners));
    review["candidate_shutdown"] = candidate.shutdown_summary();
    review["network_effects"] = network_effects(active, &candidate);
    review["peer_policy"] = serde_json::to_value(
        active
            .peers
            .compare_policy(&candidate.peers, active.workspace.original().is_some()),
    )?;
    review["checkpoint_trigger_changes"] = active
        .checkpoints
        .trigger_changes(
            &candidate.checkpoints,
            active.barrier.private_kernel(),
            candidate.barrier.private_kernel(),
        )
        .into();
    Ok(review)
}

fn display_sources(saved: Option<&Origins>) -> serde_json::Value {
    let Some(origins) = saved else {
        return serde_json::Value::Null;
    };
    serde_json::Value::Object(
        Config::display_origins(origins)
            .map(|(field, source)| (field.to_owned(), source.into()))
            .collect(),
    )
}

// Pin values normally omitted from the lock so a new default cannot change
// the next save or shutdown. Inventory is revalidated, never a preference.
pub(crate) fn freeze_policy(
    prefs: &mut toml::Table,
    barrier: &Barrier,
    checkpoints: &Checkpoints,
    lifecycle: &Lifecycle,
) -> Result<()> {
    let mut provider = toml::Table::new();
    provider.insert("kind".into(), barrier.kind.clone().into());
    if let Some(image) = &barrier.image {
        provider.insert("image".into(), image.clone().into());
    }
    prefs.insert("barrier".into(), provider.into());
    prefs.insert(
        "checkpoints".into(),
        toml::Value::try_from(checkpoints.effective())?,
    );
    let mut shutdown = lifecycle.clone();
    shutdown.host_shell = Some(lifecycle.shell());
    shutdown.empty_grace_seconds = Some(lifecycle.grace());
    shutdown
        .empty_preset
        .get_or_insert_with(|| "standalone".into());
    prefs.insert("lifecycle".into(), toml::Value::try_from(shutdown)?);
    Ok(())
}

// Validate at review and observation, not on general lock loading:
// operators must still be able to stop and recover an invalid registration.
pub(crate) fn validate_profile_selection(names: &[String], pins: &[String]) -> Result<()> {
    require!(
        names.len() <= bay_execution::profiles::MAX_PROFILES as usize,
        "oversized profile selection"
    );
    require!(
        names.len() == pins.len(),
        "incomplete approved profile pins"
    );
    let mut channels = std::collections::BTreeSet::new();
    for (reference, pin) in names.iter().zip(pins) {
        let (name, _, _) = bay_profiles::revision(reference, pin)
            .ok_or_else(|| Error::Refused("invalid approved profile revision".into()))?;
        require!(channels.insert(name), "duplicate profile channel");
    }
    Ok(())
}

pub(crate) fn approved_preferences(cfg: &Config) -> Result<String> {
    validate_profile_selection(&cfg.profiles, &cfg.pins)?;
    let mut prefs = toml::Table::new();
    prefs.insert("schema".into(), cfg.schema.into());
    prefs.insert("id".into(), cfg.id.to_string().into());
    prefs.insert("name".into(), cfg.name.clone().into());
    prefs.insert("profiles".into(), toml::Value::try_from(&cfg.pins)?);
    if !cfg.tags.is_empty() {
        prefs.insert("tags".into(), toml::Value::try_from(&cfg.tags)?);
    }
    prefs.insert("workspace".into(), toml::Value::try_from(&cfg.workspace)?);
    prefs.insert("entry".into(), toml::Value::try_from(&cfg.entry)?);
    if !cfg.entries.is_empty() {
        prefs.insert("entries".into(), toml::Value::try_from(&cfg.entries)?);
    }
    let mut network = toml::Table::new();
    network.insert("mode".into(), cfg.network.mode.clone().into());
    network.insert(
        "required".into(),
        toml::Value::try_from(cfg.network.required.as_deref().unwrap_or_default())?,
    );
    prefs.insert("network".into(), network.into());
    let updates = cfg
        .updates
        .as_ref()
        .map_or(&Approval::Individual, |value| &value.approval);
    prefs.insert(
        "updates".into(),
        toml::Value::try_from(serde_json::json!({"approval":updates}))?,
    );
    if cfg.peers != bay_peers::Peers::default() {
        prefs.insert("peers".into(), toml::Value::try_from(&cfg.peers)?);
    }
    freeze_policy(&mut prefs, &cfg.barrier, &cfg.checkpoints, &cfg.lifecycle)?;
    Ok(toml::to_string_pretty(&prefs)?)
}

/// Never resolve a candidate, defaults or profile heads during lock recovery.
pub(crate) fn approved_field(active: &Config, key: &str) -> Result<serde_json::Value> {
    let (section, name) = key.split_once('.').ok_or_else(|| {
        Error::Refused("use section.field, for example checkpoints.retain".into())
    })?;
    require!(
        matches!(
            section,
            "entry" | "entries" | "barrier" | "network" | "lifecycle" | "checkpoints" | "updates"
        ),
        "unknown approved policy section"
    );
    let value = explained_value(active, section, name);
    require!(!value.is_null(), "unknown or unset approved policy field");
    Ok(serde_json::json!({
        "id":active.id, "generation":active.generation, "field":key,
        "active":value,
        "active_source":active.origins.as_ref().and_then(|saved| policy_source(saved, key)),
    }))
}

pub(crate) fn approved_settings(active: &Config) -> serde_json::Value {
    serde_json::json!({
        "id": active.id, "generation": active.generation,
        "active": settings(active),
        "active_sources": display_sources(active.origins.as_ref()),
        "active_shutdown": active.shutdown_summary(),
    })
}

/// Compare policy inputs without opening a runtime image or installing files.
pub(crate) fn pending(root: &Path, ws: &Path, active: &Config) -> Result<bool> {
    Ok(pending_candidate(root, ws, active)?.is_some())
}

pub(crate) fn profile_updates<'a>(root: &Path, active: &'a Config, next: &Config) -> Vec<&'a str> {
    if active.digest != next.digest
        || active.origins.is_none()
        || active.profiles.is_empty()
        || active.profiles.len() != active.pins.len()
        || needs_migration(active, next)
    {
        return Vec::new();
    }
    let same_channels = active.profiles == next.profiles;
    if active.defaults_sha256 != next.defaults_sha256 {
        if !active
            .defaults_sha256
            .as_deref()
            .is_some_and(|revision| matches!(retained_defaults(root, revision), Ok(Some(_))))
        {
            return Vec::new();
        }
    } else if !same_channels {
        return Vec::new();
    }
    // Changed defaults can reorder or remove inherited channels. Never
    // pair an approved pin with an unrelated channel by its new position.
    let catalog = (!same_channels)
        .then(|| bay_profiles::SettingsReader::try_open(root).ok())
        .flatten();
    active
        .profiles
        .iter()
        .zip(&active.pins)
        .enumerate()
        .filter_map(|(index, (reference, old))| {
            let (name, _, true) = bay_profiles::revision(reference, old)? else {
                return None;
            };
            let changed = if same_channels {
                let new = next.pins.get(index)?;
                old != new && bay_profiles::revision(reference, new).is_some()
            } else {
                catalog.as_ref()?.resolve(reference).ok()?.0 != *old
            };
            changed.then_some(name)
        })
        .collect()
}

pub(crate) fn pending_candidate(root: &Path, ws: &Path, active: &Config) -> Result<Option<Config>> {
    let mut candidate = candidate_settings(root, ws, active, &mut Sources::default())?;
    if needs_migration(active, &candidate) {
        return Err(Error::MigrationRequired(active.id));
    }
    Ok(policy_changed(active, &mut candidate).then_some(candidate))
}

fn policy_changed(active: &Config, candidate: &mut Config) -> bool {
    // Old locks cannot tell us the historical inputs. Only explicit refresh
    // may start recording provenance; discovery never rewrites a lock.
    if active.origins.is_some() {
        return candidate != active;
    }
    let sources = candidate.origins.take();
    let revision = std::mem::replace(
        &mut candidate.defaults_sha256,
        active.defaults_sha256.clone(),
    );
    let changed = candidate != active;
    candidate.origins = sources;
    candidate.defaults_sha256 = revision;
    changed
}

fn candidate_settings(
    root: &Path,
    ws: &Path,
    active: &Config,
    trace: &mut Sources,
) -> Result<Config> {
    let text = store::read(&ws.join("bay.toml"))?;
    let mut candidate = read_preferences(root, &text, active.generation, trace, None)?;
    if !needs_migration(active, &candidate) {
        candidate
            .barrier
            .inventory
            .clone_from(&active.barrier.inventory);
        candidate.validate()?;
    }
    Ok(candidate)
}

pub(crate) fn resolve_source(
    root: &Path,
    text: &str,
    generation: u64,
    source: Option<&bay_msb::Upgrade<'_>>,
) -> Result<Config> {
    resolve_image(root, preferences(root, text, generation)?, source)
}

fn resolve_image(
    root: &Path,
    mut config: Config,
    source: Option<&bay_msb::Upgrade<'_>>,
) -> Result<Config> {
    if let Some(id) = config.barrier.image.as_deref() {
        if config.barrier.kind == "fullvm" {
            crate::qemu::check(root, id)?;
        } else if config.barrier.kind == "microvm" {
            if let Some(upgrade) = source {
                upgrade.check_image(id)?;
            } else if matches!(config.entry.kind.as_str(), "omp" | "pi") {
                bay_msb::draft_agent(root, id, &config.entry.kind)?;
            } else {
                bay_msb::draft_image(root, id)?;
            }
        } else {
            config.barrier.inventory =
                Some(crate::image::resolve(root, id, config.lifecycle.shell())?.1);
        }
    }
    config.validate()?;
    Ok(config)
}

pub(crate) fn load(root: &Path, ws: &Path) -> Result<Config> {
    load_source(root, ws).map(|(config, _)| config)
}

pub(crate) fn load_source(root: &Path, ws: &Path) -> Result<(Config, String)> {
    let source = store::read(&ws.join("bay.lock"))?;
    let config: Config = toml::from_str(&source)?;
    require!(
        ws.file_name().unwrap() == config.id.to_string().as_str()
            && config.owner == store::owner(root)?,
        "workspace ID or owner mismatch"
    );
    config.validate()?;
    Ok((config, source))
}

pub(crate) fn digest_source(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}
pub(crate) fn digest<T>(value: &T) -> Result<String>
where
    T: Serialize,
{
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

#[cfg(test)]
mod tests;
