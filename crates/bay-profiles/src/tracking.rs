//! A tracking binding is host authority. Keep it out of bundles, applied
//! profiles and workspace backups. Observation never advances a channel.
use crate::{
    Error, Result,
    catalog::{Catalog, Channel, Head},
    files::Dir,
    model::{Bundle, Mode, canonical, digest, is_name, safe_path},
    require,
};
use clap::Args;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

const RECORD: &str = "tracked.json";
const RECORD_LIMIT: usize = 128 << 10;

#[derive(Args)]
pub(super) struct Review {
    #[arg(long)]
    channel: String,
    #[arg(
        short = 'n',
        long,
        conflicts_with = "confirm",
        required_unless_present = "confirm"
    )]
    dry_run: bool,
    #[arg(long)]
    confirm: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<[u8; 32]>,
    owner: String,
    channel: String,
    source: PathBuf,
    to: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<String>,
}

fn owner(root: &Path) -> Result<String> {
    let bytes = Dir::open(root)?.required("owner", 64)?;
    let id = std::str::from_utf8(&bytes).unwrap_or_default().trim();
    require(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid registry owner",
    )?;
    Ok(id.to_owned())
}

impl Binding {
    fn read(dir: &Dir) -> Result<Option<Self>> {
        dir.read(RECORD, RECORD_LIMIT)?
            .map(|raw| {
                serde_json::from_slice(&raw).map_err(|_| Error::Invalid("invalid tracking record"))
            })
            .transpose()
    }

    fn check_grant(&self, owner: &str, name: &str, head: &Head) -> Result<()> {
        // Legacy versions predate grants. Removing or nulling the
        // grant in a newer record must not revive host reads.
        require(
            match (self.version, self.grant) {
                (1 | 2, None) => true,
                (3 | 4, Some(grant)) => {
                    matches!(head,Head::Revised {epoch,..} if *epoch == grant)
                }
                _ => false,
            },
            "tracking grant changed; untrack and review the source again",
        )?;
        require(
            self.owner == owner
                && self.channel == name
                && self.source.is_absolute()
                && matches!(head, Head::Local(Some(_)) | Head::Revised { .. }),
            "tracking requires the original local registry and channel",
        )?;
        if matches!(self.version, 2 | 4) {
            crate::model::tree::check_selection(&self.to, &self.files)
        } else {
            require(self.files.is_empty(), "invalid tracking record")?;
            safe_path(&self.to)
        }
    }

    fn capture(&self, root: &Path, name: &str, channel: &Channel) -> Result<Bundle> {
        self.check_grant(&owner(root)?, name, &channel.state)?;
        if matches!(self.version, 2 | 4) {
            return crate::model::tree::tracked(
                root,
                &self.source,
                &self.to,
                &self.files,
                &channel.bundle,
            );
        }
        let entry = channel
            .bundle
            .files
            .iter()
            .find(|e| e.to == self.to)
            .ok_or(Error::Invalid("publish a managed file before tracking it"))?;
        require(
            entry.mode == Mode::Managed
                && self
                    .source
                    .file_name()
                    .is_some_and(|s| s == entry.from.as_str()),
            "tracking requires an existing managed mapping with the same filename",
        )?;
        channel
            .bundle
            .update_file(root, &self.source, self.to.clone(), Mode::Managed)
    }
}

/// Bind an individual adoption to an existing tracking grant and the
/// exact published bytes. Never publish, or accept other bundle edits.
pub fn file_review(root: &Path, previous: &str, next: &str) -> Result<String> {
    let catalog = Catalog::try_read(root)?;
    let prior = catalog.snapshot(previous)?;
    let name = &prior.name;
    let channel = catalog.channel(name, false)?;
    let binding = Binding::read(&channel.dir)?.ok_or(Error::Invalid("no tracked source"))?;
    require(
        matches!(binding.version, 1 | 3)
            && prior.reference() == previous
            && next == format!("{name}@{}", channel.bundle.id()?),
        "expected a current single-file channel; review the full profile instead",
    )?;
    let captured = binding.capture(root, name, &channel)?;
    require(
        captured == channel.bundle,
        "source changed; review profile update before absorbing",
    )?;
    let old = &prior.bundle;
    require(
        old.settings == captured.settings
            && old.version == captured.version
            && old.files.len() == captured.files.len()
            && old.files.iter().zip(&captured.files).all(|(a, b)| {
                if a.to != binding.to {
                    a == b
                } else {
                    a.from == b.from && a.to == b.to && a.mode == b.mode && a.text != b.text
                }
            })
            && previous != next,
        "other profile changes require full profile review",
    )?;
    Ok(digest(&canonical(&(
        "file-review-v2",
        &channel.state,
        &binding,
    ))?))
}

pub(super) fn inventory(root: &Path, channel: Option<String>, out: &mut dyn Write) -> Result<()> {
    let catalog = Catalog::try_read(root)?;
    let owner = owner(root)?;
    let scoped = channel.is_some();
    let names = match channel {
        Some(name) => {
            require(is_name(&name), "expected a lowercase profile name")?;
            vec![name]
        }
        None => catalog.tracking_names()?,
    };
    let mut rows = Vec::new();
    for name in names {
        let inspect = || -> Result<_> {
            let dir = catalog.directory(&name, false)?;
            let Some(binding) = Binding::read(&dir)? else {
                return Ok("untracked");
            };
            let head = Head::read(&dir)?;
            binding.check_grant(&owner, &name, &head)?;
            require(
                head.current(&name)?.is_some_and(crate::model::is_digest),
                "invalid head",
            )?;
            Ok(if binding.grant.is_some() {
                "bound"
            } else {
                "legacy"
            })
        };
        let status = inspect().unwrap_or("unavailable");
        if scoped || status != "untracked" {
            rows.push(serde_json::json!({"channel":name,"grant":status}));
        }
    }
    drop(catalog);
    writeln!(out, "{}", serde_json::to_string(&rows)?)?;
    Ok(())
}

pub(super) enum Action {
    Track(PathBuf, String, Option<Vec<String>>),
    Update,
}

// Withdrawal depends on the installed permission, not on the availability
// of the source, the channel head or the published revision.
pub(super) fn untrack(root: &Path, review: Review, out: &mut dyn Write) -> Result<()> {
    let name = review.channel;
    let catalog = Catalog::locked(root, false, review.confirm.is_some())?;
    let dir = catalog.directory(&name, false)?;
    let binding = Binding::read(&dir)?.ok_or(Error::Invalid("no tracked source"))?;
    let plan = digest(&canonical(&("untrack-v3", owner(root)?, &name, &binding))?);
    if let Some(approval) = review.confirm {
        require(approval == plan, "tracking review expired; preview again")?;
        dir.remove(RECORD)?;
        drop(catalog);
        return confirmed(out, "untrack", &name, None);
    }
    drop(catalog);
    binding.describe("untrack", &name, out)?;
    writeln!(
        out,
        "Stop checking these sources. Keep all published and installed copies."
    )?;
    writeln!(out, "Review ID: {plan}")?;
    Ok(())
}

impl Binding {
    fn describe(&self, verb: &str, name: &str, out: &mut dyn Write) -> Result<()> {
        if matches!(self.version, 2 | 4) {
            writeln!(
                out,
                "{verb} @{name}: selected files only in {:?}",
                self.source
            )?;
            for file in &self.files {
                let to = if self.to.is_empty() {
                    file.clone()
                } else {
                    format!("{}/{file}", self.to)
                };
                writeln!(out, "  {file:?} -> {to:?} (managed)")?;
            }
        } else {
            writeln!(
                out,
                "{verb} @{name}: {:?} -> {:?} (managed)",
                self.source, self.to
            )?;
        }
        Ok(())
    }
}

pub(super) fn change(
    root: &Path,
    review: Review,
    action: Action,
    out: &mut dyn Write,
) -> Result<()> {
    let name = review.channel;
    let catalog = Catalog::locked(root, false, review.confirm.is_some())?;
    let mut channel = catalog.channel(&name, false)?;
    let existing = Binding::read(&channel.dir)?;
    let current = channel
        .state
        .current(&name)?
        .ok_or(Error::Invalid("unpublished channel"))?;
    let (verb, mut binding, candidate) = match action {
        Action::Track(source, to, files) => {
            require(existing.is_none(), "untrack the existing source first")?;
            let binding = Binding {
                version: if files.is_some() { 2 } else { 1 },
                grant: None,
                files: files.unwrap_or_default(),
                owner: owner(root)?,
                channel: name.clone(),
                source,
                to,
            };
            // Reserve the largest serialized 32-byte grant before
            // approval so random byte widths cannot invalidate a preview.
            let grant_capacity = br#","grant":[]"#.len() + 32 * 3 + 31;
            require(
                canonical(&binding)?.len() + grant_capacity <= RECORD_LIMIT,
                "tracking record too large",
            )?;
            let next = binding.capture(root, &name, &channel)?;
            require(
                next.id()? == current,
                "publish matching bytes before tracking",
            )?;
            ("track", binding, None)
        }
        Action::Update => {
            let binding = existing.ok_or(Error::Invalid("no tracked source"))?;
            let next = binding.capture(root, &name, &channel)?;
            require(next.id()? != current, "tracked files already current")?;
            ("update", binding, Some(next))
        }
    };
    let next = candidate.as_ref().map(Bundle::id).transpose()?;
    let plan = digest(&canonical(&(
        "tracking-v2",
        &channel.state,
        owner(root)?,
        &name,
        verb,
        &binding,
        &next,
    ))?);
    let Some(approval) = review.confirm else {
        // Preview is advisory. Confirmation recaptures under writer custody
        // and checks the exact old head, binding and candidate.
        drop(catalog);
        binding.describe(verb, &name, out)?;
        writeln!(out, "Published: {current}")?;
        if let Some(bundle) = candidate {
            bundle.review(&channel.bundle, out)?;
            writeln!(
                out,
                "Publish {}. Existing Bays still require adoption.",
                bundle.id()?
            )?;
        } else {
            writeln!(
                out,
                "Allow host checks of the listed files only. No automatic publication or installation."
            )?;
        }
        writeln!(out, "Review ID: {plan}")?;
        return Ok(());
    };
    require(approval == plan, "tracking review expired; preview again")?;
    if let (Some(bundle), Some(id)) = (candidate, &next) {
        channel.state.set_local(id.clone())?;
        channel.publish(id, &bundle)?;
    } else {
        // Retire the review before installing access. Interruption may
        // require a new preview but cannot reuse the consumed confirmation.
        channel.state = Head::revised(current.to_owned())?;
        if let Head::Revised { epoch, .. } = &channel.state {
            binding.version = if binding.files.is_empty() { 3 } else { 4 };
            binding.grant = Some(*epoch);
        }
        let bytes = canonical(&binding)?;
        channel.save()?;
        channel.dir.write(RECORD, &bytes, 0o600, false)?;
    }
    drop(catalog);
    confirmed(out, verb, &name, next)
}

fn confirmed(out: &mut dyn Write, verb: &str, name: &str, next: Option<String>) -> Result<()> {
    writeln!(out, "{verb} @{name} confirmed").and_then(|()| out.flush()).map_err(|_| {
        match next {
            Some(id) => crate::cli::publication_lost(name, &id),
            None => Error::ReplyLost(format!("{verb} @{name} confirmed. Check `bay profile watch --channel {name} --once` before another review.")),
        }
    })
}

/// Check only mutable channels selected by this Bay. Return redacted
/// notices, never paths, file text, or errors from the host filesystem.
pub fn source_notices(root: &Path, profiles: &[String]) -> Vec<String> {
    let mut notices = Vec::new();
    for profile in profiles {
        let name = profile.strip_prefix('@').unwrap_or(profile);
        if !is_name(name) {
            continue;
        }
        match observe(root, name, None) {
            Ok(State::Untracked | State::Current) => (),
            Ok(State::Changed(_)) => notices.push(format!(
                "@{name} source changed · bay profile update --channel {name} -n"
            )),
            Err(_) => notices.push(format!(
                "@{name} source or catalog unavailable · keeping approved files"
            )),
        }
    }
    notices
}

#[derive(PartialEq)]
enum State {
    Untracked,
    Current,
    Changed(String),
}

fn observe(root: &Path, name: &str, details: Option<&mut Vec<u8>>) -> Result<State> {
    let catalog = Catalog::try_read(root)?;
    let dir = catalog.directory(name, false)?;
    let Some(binding) = Binding::read(&dir)? else {
        return Ok(State::Untracked);
    };
    let channel = catalog.channel(name, false)?;
    let candidate = binding.capture(root, name, &channel)?;
    if candidate.files == channel.bundle.files {
        return Ok(State::Current);
    }
    let revision = candidate.id()?;
    if let Some(report) = details {
        let current = channel
            .state
            .current(name)?
            .ok_or(Error::Invalid("unpublished channel"))?;
        writeln!(report, "  Published: {current}\n  Candidate: {revision}")?;
        // Capture only replaces existing managed files in the ordered bundle.
        for (old, new) in channel.bundle.files.iter().zip(&candidate.files) {
            if old != new {
                writeln!(
                    report,
                    "  {} · {} -> {} bytes",
                    new.to,
                    old.text.len(),
                    new.text.len()
                )?;
            }
        }
    }
    Ok(State::Changed(revision))
}

/// Only fixed strings cross the desktop boundary, including on failures.
pub enum DesktopAlert {
    ProfileChanged,
    ProfileUpdate,
    ProfileUnavailable,
    GrantsDue,
    GrantsExpired,
    GrantsUnavailable,
    StorageLow,
    RecoveryAttention,
    TerminalRequest,
    RetentionReview,
    CheckIncomplete,
    SaveCompleted,
    SaveReview,
    StopCompleted,
    StopReview,
}

impl DesktopAlert {
    /// Never let GLib discover or start a session bus on behalf of this command.
    pub fn send(self) -> bool {
        use std::process::{Command, Stdio};
        let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") else {
            return false;
        };
        if !address.starts_with("unix:path=/") || address.contains(';') {
            return false;
        }
        let (title, body) = match self {
            Self::SaveCompleted => (
                "Bay checkpoint",
                "Save command completed. Check coverage in the host terminal.",
            ),
            Self::SaveReview => (
                "Bay checkpoint",
                "Check the save result in the host terminal before retrying.",
            ),
            Self::StopCompleted => (
                "Bay session",
                "Stop command completed. Check recovery details in the host terminal.",
            ),
            Self::StopReview => (
                "Bay session",
                "Check the Stop result in the host terminal before retrying.",
            ),
            Self::StorageLow => (
                "Bay storage",
                "Checkpoint space is low. Review in the host terminal.",
            ),
            Self::RecoveryAttention => (
                "Bay recovery",
                "A session needs attention. Review in the host terminal.",
            ),
            Self::TerminalRequest => (
                "Bay terminal",
                "A handoff request is pending. Review in the host terminal.",
            ),
            Self::RetentionReview => (
                "Bay checkpoint",
                "Review checkpoint retention in the host terminal before saving.",
            ),
            Self::CheckIncomplete => (
                "Bay recovery",
                "Workspace check incomplete. Review in the host terminal.",
            ),
            Self::ProfileUnavailable => (
                "Bay profile",
                "A profile source is unavailable. Approved files are unchanged.",
            ),
            Self::ProfileUpdate => (
                "Bay profile",
                "A published profile differs from an approved version. Review in the host terminal.",
            ),
            Self::ProfileChanged => (
                "Bay profile",
                "A profile source changed. Review it in the host terminal.",
            ),
            Self::GrantsDue => (
                "Bay access",
                "Saved grants are due to expire. Review in the host terminal.",
            ),
            Self::GrantsExpired => (
                "Bay access",
                "Saved grants have expired. Review in the host terminal.",
            ),
            Self::GrantsUnavailable => (
                "Bay access",
                "Grant deadline check incomplete. Review in the host terminal.",
            ),
        };
        // gdbus --timeout covers the method, not bus authentication.
        let Ok(mut child) = Command::new("/usr/bin/gdbus")
            .current_dir("/")
            .env_clear()
            .env("DBUS_SESSION_BUS_ADDRESS", address)
            .args([
                "call",
                "--session",
                "--timeout",
                "2",
                "--dest",
                "org.freedesktop.Notifications",
                "--object-path",
                "/org/freedesktop/Notifications",
                "--method",
                "org.freedesktop.Notifications.Notify",
                "Bay",
                "0",
                "",
                title,
                body,
                "[]",
                "{}",
                "5000",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }
}

/// Foreground, opt-in, redacted notifications. Release the catalog lock
/// between observations so publication and untracking are never blocked.
pub(super) fn watch(
    root: &Path,
    names: &[String],
    desktop: bool,
    once: bool,
    files: bool,
    out: &mut dyn Write,
) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    require(
        !names.is_empty() && names.iter().all(|name| is_name(name) && seen.insert(name)),
        "select distinct profile channels",
    )?;
    let registry = owner(root)?;
    let mut channels: Vec<_> = names.iter().map(|name| (name, None)).collect();
    let mut details = Vec::new();
    loop {
        let mut unavailable = false;
        for (name, previous) in &mut channels {
            require(owner(root)? == registry, "registry changed")?;
            details.clear();
            let state = observe(root, name, files.then_some(&mut details)).ok();
            unavailable |= state.is_none();
            if previous.as_ref() == Some(&state) {
                continue;
            }
            let label = match state {
                Some(State::Untracked) => "not tracked",
                Some(State::Current) => "current",
                Some(State::Changed(_)) => "source changed · review required",
                None => "unavailable · keeping approved files",
            };
            writeln!(out, "@{name} {label}")?;
            if matches!(state, Some(State::Changed(_))) {
                out.write_all(&details)?;
            }
            out.flush()?;
            // Repeat terminal notices for a new digest, but only alert the
            // desktop when this channel enters a problem state.
            if desktop
                && !matches!(state, Some(State::Current | State::Untracked))
                && !matches!(
                    (&*previous, &state),
                    (Some(Some(State::Changed(_))), Some(State::Changed(_)))
                )
                && !if state.is_none() {
                    DesktopAlert::ProfileUnavailable
                } else {
                    DesktopAlert::ProfileChanged
                }
                .send()
            {
                writeln!(
                    out,
                    "Desktop alert unavailable; continuing in this terminal."
                )?;
                out.flush()?;
            }
            *previous = Some(state);
        }
        if once {
            return require(!unavailable, "one or more profile sources unavailable");
        }
        channels.retain(|(_, previous)| !matches!(previous, Some(Some(State::Untracked))));
        if channels.is_empty() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}
