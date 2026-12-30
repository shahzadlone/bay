use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::files::Dir;
use crate::model::{BUNDLE, Bundle, canonical, digest, is_digest, is_name};
use crate::signed::Trust;
use crate::{Error, Result, require};

/// Read-only resolver for the original microVM catalog. Never enrolls a
/// channel, creates a registry, or interprets a process-workspace setting.
pub fn resolve(root: &Path, selection: &str) -> Result<String> {
    bundle(root, selection).map(|(id, _)| id)
}

/// Return exactly the canonical v1 bytes verified against the pin or signed head.
pub fn bundle(root: &Path, reference: &str) -> Result<(String, Vec<u8>)> {
    let registry = Catalog::open(root, false)?;
    let id = if let Some(name) = reference.strip_prefix('@') {
        require(is_name(name), "invalid channel")?;
        let raw = registry.0.required(&format!("channels/{name}"), 2048)?;
        match std::str::from_utf8(&raw) {
            Ok(id) if is_digest(id) => id.to_owned(),
            _ => {
                let trust: Trust = serde_json::from_slice(&raw)
                    .map_err(|_| Error::Invalid("invalid signed trust record"))?;
                require(canonical(&trust)? == raw, "noncanonical trust record")?;
                trust
                    .checked(name)?
                    .ok_or(Error::Invalid("unpublished signed channel"))?
                    .to_owned()
            }
        }
    } else {
        require(is_digest(reference), "expected @channel or SHA-256 pin")?;
        reference.to_owned()
    };
    let raw = registry.0.required(&format!("bundles/{id}"), BUNDLE)?;
    require(digest(&raw) == id, "v1 profile digest mismatch")?;
    let parsed: Bundle =
        serde_json::from_slice(&raw).map_err(|_| Error::Invalid("invalid v1 profile bundle"))?;
    require(
        parsed.settings.is_empty() && parsed.bytes()? == raw,
        "noncanonical v1 profile",
    )?;
    Ok((id, raw))
}

/// Project a reviewed file-only revision into the immutable VM bundle store.
/// Never publish a second channel head or strip workspace policy fields.
pub fn pin_vm(root: &Path, reference: &str) -> Result<String> {
    let catalog = Catalog::open(root, true)?;
    let snapshot = catalog.snapshot(reference)?;
    require(
        snapshot.bundle.settings.is_empty(),
        "VM profile must contain only files",
    )?;
    let bytes = snapshot.bundle.bytes()?;
    let pin = snapshot.digest;
    require(digest(&bytes) == pin, "incompatible VM profile encoding")?;
    let dir = catalog.0.create("bundles")?;
    dir.private()?;
    match dir.read(&pin, BUNDLE)? {
        Some(existing) => require(existing == bytes, "corrupt immutable VM bundle")?,
        None => dir.write(&pin, &bytes, 0o400, false)?,
    }
    Ok(pin)
}

/// Freeze a named reference before reviewing an effective workspace configuration.
pub fn pin(root: &Path, name: &str) -> Result<String> {
    Ok(Catalog::try_read(root)?.snapshot(name)?.reference())
}

/// Group review is limited to text in existing managed data mappings.
/// Startup scripts, settings, seed files and changes of scope need local review.
pub fn follower_files(root: &Path, previous: &str, next: &str) -> Result<Vec<String>> {
    let catalog = Catalog::try_read(root)?;
    let old = catalog.snapshot(previous)?;
    let new = catalog.snapshot(next)?;
    require(
        old.name == new.name
            && old.reference() == previous
            && new.reference() == next
            && old.bundle.settings == new.bundle.settings
            && old.bundle.files.len() == new.bundle.files.len(),
        "profile scope changed",
    )?;
    let mut paths = Vec::new();
    for (a, b) in old.bundle.files.iter().zip(&new.bundle.files) {
        if a == b {
            continue;
        }
        require(
            a.from == b.from
                && a.to == b.to
                && a.mode == b.mode
                && b.mode == crate::model::Mode::Managed
                && b.to.ends_with(".txt")
                && !b.text.starts_with("#!"),
            "group review requires unchanged managed text data mappings",
        )?;
        paths.push(b.to.clone());
    }
    require(!paths.is_empty(), "no managed data changes")?;
    Ok(paths)
}

/// Resolve all settings layers under one shared catalog view. Never wait
/// for a publisher that may itself be waiting on a terminal or pipe.
pub struct SettingsReader(Catalog);

impl SettingsReader {
    pub fn try_open(root: &Path) -> Result<Self> {
        Catalog::try_read(root).map(Self)
    }

    /// A retained bundle has no release authority of its own. A signed
    /// follower can select only the currently verified release, even when
    /// a restored catalog happens to contain other bytes under that name.
    pub fn check_selection(
        &self,
        reference: &str,
        retained: bool,
    ) -> Result<Option<serde_json::Value>> {
        let (name, pin) = reference
            .split_once('@')
            .filter(|(name, pin)| is_name(name) && is_digest(pin))
            .ok_or(Error::Invalid("expected NAME@SHA256"))?;
        let channel = self.0.channel(name, false)?;
        match &channel.state {
            Head::Local(Some(current)) | Head::Revised { id: current, .. } => {
                require(retained || current == pin, "profile changed; preview again")?;
                Ok(None)
            }
            Head::Local(None) => Err(Error::Invalid(
                "no active channel; review an explicit settings pin instead",
            )),
            Head::Signed(trust) => {
                require(
                    channel.state.current(name)? == Some(pin),
                    "signed follower requires the current verified release; publish rollback as a new signed release",
                )?;
                Ok(Some(trust.signer_status()))
            }
        }
    }

    pub fn resolve(&self, name: &str) -> Result<(String, toml::Table)> {
        let snapshot = self.0.snapshot(name)?;
        Ok((snapshot.reference(), snapshot.bundle.settings))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub name: String,
    pub digest: String,
    pub bundle: Bundle,
}

impl Snapshot {
    pub fn reference(&self) -> String {
        format!("{}@{}", self.name, self.digest)
    }
}

pub(crate) struct Catalog(Dir);

impl Catalog {
    pub(crate) fn try_read(root: &Path) -> Result<Self> {
        Self::open(root, false)
    }

    pub fn open(root: &Path, write: bool) -> Result<Self> {
        Self::locked(root, write, write)
    }

    pub(crate) fn locked(root: &Path, create: bool, exclusive: bool) -> Result<Self> {
        let dir = Self::directory_root(root, create)?;
        dir.try_lock(exclusive).map_err(|error| match error {
            Error::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock => Error::Busy,
            other => other,
        })?;
        Ok(Self(dir))
    }

    fn directory_root(root: &Path, create: bool) -> Result<Dir> {
        Dir::open(root)?
            .walk("profiles", create)?
            .ok_or(Error::Invalid("no profiles published"))
    }

    pub(crate) fn directory(&self, name: &str, create: bool) -> Result<Dir> {
        require(is_name(name), "expected a lowercase profile name")?;
        self.0
            .walk(name, create)?
            .ok_or_else(|| Error::Unavailable(name.into()))
    }

    pub fn names(&self) -> Result<Vec<String>> {
        let mut published = Vec::new();
        for name in self.0.names()? {
            if is_name(&name)
                && self
                    .0
                    .read(&format!("{name}/channel.json"), 4096)?
                    .is_some()
            {
                published.push(name);
            }
        }
        Ok(published)
    }

    pub(crate) fn tracking_names(&self) -> Result<Vec<String>> {
        let mut names = self.0.names()?;
        names.retain(|name| is_name(name));
        Ok(names)
    }

    pub fn channel(&self, name: &str, create: bool) -> Result<Channel> {
        let dir = self.directory(name, create)?;
        let state = Head::read(&dir)?;
        let id = state.current(name)?;
        let bundle = match id {
            Some(id) => published(&dir, id)?,
            None => Bundle::empty(),
        };
        Ok(Channel { dir, state, bundle })
    }

    pub fn snapshot(&self, reference: &str) -> Result<Snapshot> {
        if is_digest(reference) {
            // Identical content can belong to independently managed channels.
            // Directory enumeration order must not choose the saved identity.
            let mut selected = None;
            for name in self.names()? {
                let Some(dir) = self.0.walk(&name, false)? else {
                    continue;
                };
                if dir.walk(reference, false)?.is_some() {
                    require(
                        selected.is_none(),
                        "profile digest matches multiple channels; specify NAME@SHA256",
                    )?;
                    selected = Some((name, dir));
                }
            }
            let (name, dir) = selected.ok_or_else(|| Error::Unavailable(reference.to_owned()))?;
            return Ok(Snapshot {
                name,
                digest: reference.to_owned(),
                bundle: published(&dir, reference)?,
            });
        }
        let (name, pin) = if let Some(name) = reference.strip_prefix('@') {
            (name, None)
        } else if let Some((name, pin)) = reference.split_once('@') {
            (name, Some(pin))
        } else {
            (reference, None)
        };
        require(is_name(name), "invalid profile name")?;
        let (digest, bundle) = match pin {
            Some(pin) => {
                let dir = self
                    .0
                    .walk(name, false)?
                    .ok_or_else(|| Error::Unavailable(name.into()))?;
                (pin.to_owned(), published(&dir, pin)?)
            }
            None => {
                let channel = self.channel(name, false)?;
                let id = channel
                    .state
                    .current(name)?
                    .ok_or_else(|| Error::Unavailable(name.into()))?;
                (id.to_owned(), channel.bundle)
            }
        };
        Ok(Snapshot {
            name: name.to_owned(),
            digest,
            bundle,
        })
    }
}

fn published(dir: &Dir, id: &str) -> Result<Bundle> {
    require(is_digest(id), "invalid profile digest")?;
    let raw = dir.required(&format!("{id}/profile.toml"), BUNDLE * 2)?;
    let invalid = || Error::Invalid("invalid published profile");
    let profile: Bundle =
        toml::from_str(std::str::from_utf8(&raw).map_err(|_| invalid())?).map_err(|_| invalid())?;
    require(profile.id()? == id, "published profile digest mismatch")?;
    Ok(profile)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Head {
    Local(Option<String>),
    Revised { id: String, epoch: [u8; 32] },
    Signed(Trust),
}

impl Head {
    pub(crate) fn read(dir: &Dir) -> Result<Self> {
        match dir.read("channel.json", 4096)? {
            None => Ok(Self::Local(None)),
            Some(raw) => {
                serde_json::from_slice(&raw).map_err(|_| Error::Invalid("invalid channel record"))
            }
        }
    }

    pub(crate) fn revised(id: String) -> Result<Self> {
        use rand_core::{OsRng, RngCore};
        let mut epoch = [0; 32];
        OsRng
            .try_fill_bytes(&mut epoch)
            .map_err(|_| Error::Invalid("OS randomness unavailable"))?;
        Ok(Self::Revised { id, epoch })
    }

    pub(crate) fn set_local(&mut self, digest: String) -> Result<()> {
        match self {
            // A missing head may be a reconstructed channel. Never
            // resurrect reviews from before loss of the original head.
            Self::Local(None) => *self = Self::revised(digest)?,
            Self::Local(Some(id)) => *id = digest,
            Self::Revised { id, .. } => *id = digest,
            Self::Signed(_) => return Err(Error::Invalid("signed channel requires profile sign")),
        }
        Ok(())
    }

    pub fn current(&self, name: &str) -> Result<Option<&str>> {
        match self {
            Self::Local(id) => Ok(id.as_deref()),
            Self::Revised { id, .. } => Ok(Some(id)),
            Self::Signed(trust) => trust.checked(name),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    prior: String,
    candidate: Bundle,
}

pub(crate) struct Channel {
    pub(crate) dir: Dir,
    pub state: Head,
    pub bundle: Bundle,
}

// Keep the old inodes alive across output. Bay atomically replaces both
// files, including a publication that returns to the same digest.
pub(crate) struct ReviewInputs([Option<std::fs::File>; 2]);

impl ReviewInputs {
    pub fn matches(&self, channel: &Channel) -> Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let current = channel.review_inputs()?;
        for (before, after) in self.0.iter().zip(&current.0) {
            match (before, after) {
                (None, None) => (),
                (Some(a), Some(b)) => {
                    let a = a.metadata()?;
                    let b = b.metadata()?;
                    if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
                        return Ok(false);
                    }
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}

impl Channel {
    pub(super) fn revisions(&self, name: &str, after: Option<&str>) -> Result<serde_json::Value> {
        const LIMIT: usize = 16;
        require(
            after.is_none_or(is_digest),
            "expected a lowercase SHA-256 cursor",
        )?;
        let current = self.state.current(name)?;
        let signer = match &self.state {
            Head::Local(_) | Head::Revised { .. } => None,
            Head::Signed(trust) => Some(trust.signer_status()),
        };
        let mut page = std::collections::BTreeSet::<String>::new();
        let mut more = false;
        for entry in self.dir.entries()? {
            let filename = entry?.file_name();
            let Some(id) = filename.to_str() else {
                continue;
            };
            if !is_digest(id) || after.is_some_and(|cursor| id <= cursor) {
                continue;
            }
            if page.len() == LIMIT {
                more = true;
                if id >= page.last().unwrap().as_str() {
                    continue;
                }
                page.pop_last();
            }
            page.insert(id.to_owned());
        }
        let mut revisions = Vec::with_capacity(page.len());
        for id in &page {
            let bundle;
            let data = if current == Some(id.as_str()) {
                &self.bundle
            } else {
                bundle = published(&self.dir, id)?;
                &bundle
            };
            revisions.push(serde_json::json!({
                "digest":id, "files":data.files.len(), "settings":!data.settings.is_empty(),
            }));
        }
        Ok(serde_json::json!({
            "channel":name, "current":current, "signer":signer, "revisions":revisions,
            "next_after":page.last().filter(|_| more),
        }))
    }

    pub fn review_inputs(&self) -> Result<ReviewInputs> {
        Ok(ReviewInputs([
            self.dir.inspect("channel.json")?,
            self.dir.inspect("review.json")?,
        ]))
    }

    pub fn record(&self, candidate: Bundle) -> Result<()> {
        let review = Review {
            prior: digest(&canonical(&self.state)?),
            candidate,
        };
        self.dir
            .write("review.json", &canonical(&review)?, 0o600, true)
    }

    pub fn reviewed(&self, id: &str) -> Result<Bundle> {
        require(is_digest(id), "publish requires a reviewed SHA-256 digest")?;
        let raw = self.dir.required("review.json", BUNDLE + 256)?;
        let review: Review =
            serde_json::from_slice(&raw).map_err(|_| Error::Invalid("invalid review record"))?;
        require(
            review.prior == digest(&canonical(&self.state)?) && review.candidate.id()? == id,
            "missing or stale review; diff this channel again",
        )?;
        Ok(review.candidate)
    }

    pub fn save(&self) -> Result<()> {
        self.dir
            .write("channel.json", &canonical(&self.state)?, 0o600, true)
    }

    pub fn publish(&self, id: &str, next: &Bundle) -> Result<()> {
        store_revision(&self.dir, id, next)?;
        self.save()
    }
}

/// Store only the immutable record, independent of any local or signed head.
pub(crate) fn store_revision(dir: &Dir, id: &str, next: &Bundle) -> Result<()> {
    let data = toml::to_string(next)?;
    require(data.len() <= BUNDLE * 2, "encoded snapshot too large")?;
    let revision = dir.create(id)?;
    match revision.read("profile.toml", BUNDLE * 2)? {
        Some(existing) => require(existing == data.as_bytes(), "corrupt immutable snapshot"),
        None => revision.write("profile.toml", data.as_bytes(), 0o400, false),
    }
}
