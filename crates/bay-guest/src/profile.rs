mod bundle;
#[cfg(test)]
mod tests;

use crate::storage::{Dir, bounded, optional};
use crate::{Error, Protocol, Result};
use bundle::{BUNDLE, Bundle, Entry, Mode, TEXT, digest, parse, valid_digest};
use rustix::fs::{FlockOperation, flock};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};

const STATE: &str = ".bay-profile";

fn payload(target: &str) -> String {
    format!("file-{}", digest(target.as_bytes()))
}

fn managed_link(target: &str) -> PathBuf {
    let prefix = "../".repeat(target.matches('/').count());
    format!("{prefix}{STATE}/current/{}", payload(target)).into()
}

fn current(state: &Dir) -> Result<String> {
    let link = state.path().join("current");
    let Some(info) = optional(link.symlink_metadata())? else {
        return Ok(String::new());
    };
    ensure!(
        info.is_symlink() && info.nlink() == 1,
        "invalid current generation link"
    );
    let dest = fs::read_link(link)?;
    let id = dest
        .to_str()
        .and_then(|s| s.strip_prefix("generations/"))
        .filter(|s| valid_digest(s))
        .ok_or(Protocol("invalid current generation reference"))?;
    Ok(id.into())
}

fn stage(state: &Dir, id: &str, bytes: &[u8], bundle: &Bundle) -> Result<()> {
    let generations = state.walk("generations", true)?;
    if optional(generations.walk(id, false))?.is_some() {
        return Ok(());
    }
    let tmp = tempfile::Builder::new()
        .prefix(".stage-")
        .tempdir_in(generations.path())?;
    let dir = generations.walk(tmp.path().file_name().unwrap(), false)?;
    dir.replace("bundle", bytes, 0o400)?;
    for entry in &bundle.files {
        if entry.mode == Mode::Managed {
            dir.replace(&payload(&entry.to), entry.text.as_bytes(), 0o400)?;
        }
    }
    fs::rename(tmp.path(), generations.path().join(id))?;
    generations.0.sync_all()?;
    Ok(())
}

fn generation(state: &Dir, id: &str) -> Result<Bundle> {
    ensure!(valid_digest(id), "invalid stored generation digest");
    let dir = state.walk(Path::new("generations").join(id), false)?;
    let bytes = dir
        .read("bundle", BUNDLE)?
        .ok_or(Protocol("missing profile artifact"))?;
    ensure!(digest(&bytes) == id, "stored profile digest mismatch");
    let bundle = parse(&bytes)?;
    let mut count = 1;
    for file in &bundle.files {
        if file.mode == Mode::Managed {
            count += 1;
            ensure!(
                dir.read(&payload(&file.to), TEXT)?.as_deref() == Some(file.text.as_bytes()),
                "managed generation drift"
            );
        }
    }
    // An obsolete link awaiting cleanup must not resolve to an extra member.
    let mut members = fs::read_dir(dir.path())?;
    for _ in 0..count {
        members
            .next()
            .ok_or(Protocol("incomplete profile generation"))??;
    }
    ensure!(members.next().is_none(), "unexpected generation members");
    Ok(bundle)
}

#[derive(PartialEq)]
enum Kind {
    Missing,
    Link,
    Private,
    Staged,
    Other,
}

struct Target<'a> {
    path: &'a str,
    parent: Option<Dir>,
    leaf: &'a str,
}

impl<'a> Target<'a> {
    fn open(home: &Dir, path: &'a str, create: bool) -> Result<Self> {
        let (dir, leaf) = path.rsplit_once('/').unwrap_or(("", path));
        let parent = optional(home.walk(dir, create))?;
        Ok(Self { path, parent, leaf })
    }

    fn location(&self) -> PathBuf {
        self.parent.as_ref().unwrap().path().join(self.leaf)
    }

    fn kind(&self, state: &Dir) -> Result<Kind> {
        if self.parent.is_none() {
            return Ok(Kind::Missing);
        }
        let path = self.location();
        let Some(info) = optional(path.symlink_metadata())? else {
            return Ok(Kind::Missing);
        };
        if info.is_symlink() && info.nlink() == 1 && fs::read_link(path)? == managed_link(self.path)
        {
            return Ok(Kind::Link);
        }
        if info.is_file() {
            if info.nlink() == 1 {
                return Ok(Kind::Private);
            }
            let tmp = state.path().join(format!("seed-{}", payload(self.path)));
            if info.nlink() == 2
                && optional(tmp.symlink_metadata())?
                    .is_some_and(|other| other.ino() == info.ino() && other.dev() == info.dev())
            {
                return Ok(Kind::Staged);
            }
        }
        Ok(Kind::Other)
    }
}

fn seen(state: &Dir, path: &str) -> Result<bool> {
    let Some(dir) = optional(state.walk("seeded", false))? else {
        return Ok(false);
    };
    match dir.read(&payload(path), 4)?.as_deref() {
        None => Ok(false),
        Some(b"seed") => Ok(true),
        _ => Err(Protocol("invalid seed marker")),
    }
}

fn seed(home: &Dir, state: &Dir, file: &Entry) -> Result<()> {
    if seen(state, &file.to)? {
        return Ok(());
    }
    let t = Target::open(home, &file.to, true)?;
    let name = payload(t.path);
    let tmp = format!("seed-{name}");
    match t.kind(state)? {
        Kind::Missing => {
            state.replace(&tmp, file.text.as_bytes(), 0o600)?;
            fs::hard_link(state.path().join(&tmp), t.location())?;
        }
        Kind::Staged | Kind::Private => (),
        _ => return Err(Error::Conflict(file.to.clone())),
    }
    t.parent.unwrap().0.sync_all()?;
    state.remove(&tmp)?;
    state.walk("seeded", true)?.replace(&name, b"seed", 0o400)
}

#[derive(Default)]
struct Change<'a> {
    was_managed: bool,
    next: Option<&'a Entry>,
}

impl Change<'_> {
    fn managed(&self) -> bool {
        self.next.is_some_and(|e| e.mode == Mode::Managed)
    }

    fn check(
        &self,
        home: &Dir,
        state: &Dir,
        path: &str,
        replay: bool,
        switched: bool,
    ) -> Result<()> {
        let seed = self.next.is_some_and(|e| e.mode == Mode::Seed);
        if !self.was_managed && seed && seen(state, path)? {
            return Ok(());
        }
        let kind = Target::open(home, path, false)?.kind(state)?;
        let accepted = if self.was_managed {
            kind == Kind::Link
                || (switched
                    && !self.managed()
                    && (kind == Kind::Missing
                        || (seed && matches!(kind, Kind::Private | Kind::Staged))))
        } else if self.managed() {
            (!switched && kind == Kind::Missing) || (replay && kind == Kind::Link)
        } else {
            matches!(kind, Kind::Missing | Kind::Private) || (replay && kind == Kind::Staged)
        };
        if !accepted {
            return Err(Error::Conflict(path.to_owned()));
        }
        Ok(())
    }
}

fn transition(
    home: &Dir,
    state: &Dir,
    base: &str,
    next: &str,
    replay: bool,
    switched: bool,
) -> Result<()> {
    let new = generation(state, next)?;
    let previous = if !base.is_empty() && base != next {
        Some(generation(state, base)?)
    } else {
        None
    };
    let mut targets = BTreeMap::<&str, Change>::new();
    if !base.is_empty() {
        for entry in &previous.as_ref().unwrap_or(&new).files {
            if entry.mode == Mode::Managed {
                targets.entry(&entry.to).or_default().was_managed = true;
            }
        }
    }
    for entry in &new.files {
        targets.entry(&entry.to).or_default().next = Some(entry);
    }
    for (&path, change) in &targets {
        change.check(home, state, path, replay, switched)?;
    }
    if base == next {
        return Ok(());
    }
    if !replay {
        state.replace("pending", format!("{base}\n{next}").as_bytes(), 0o600)?;
    }
    if !switched {
        for (&path, change) in &targets {
            if !change.was_managed && change.managed() {
                let t = Target::open(home, path, true)?;
                match t.kind(state)? {
                    Kind::Link if replay => (),
                    Kind::Missing => symlink(managed_link(path), t.location())?,
                    _ => return Err(Error::Conflict(path.into())),
                }
                t.parent.unwrap().0.sync_all()?;
            }
        }
        let pending = state.path().join("next");
        let dest = Path::new("generations").join(next);
        match symlink(&dest, &pending) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && replay => {
                ensure!(
                    fs::read_link(&pending)? == dest,
                    "invalid pending generation link"
                );
            }
            Err(e) => return Err(e.into()),
        }
        fs::rename(pending, state.path().join("current"))?;
        state.0.sync_all()?;
    }
    for (path, change) in targets {
        if change.was_managed && !change.managed() {
            let t = Target::open(home, path, false)?;
            match t.kind(state)? {
                Kind::Missing => (),
                Kind::Link => t.parent.unwrap().remove(t.leaf)?,
                Kind::Private | Kind::Staged if change.next.is_some() => (),
                _ => return Err(Error::Conflict(path.into())),
            }
        }
        if let Some(file) = change.next.filter(|f| f.mode == Mode::Seed) {
            seed(home, state, file)?;
        }
    }
    state.remove("pending")
}

// The host fences guest writers for the whole operation. The directory lock
// serializes helpers, not arbitrary applications running under this same UID.
pub(super) fn apply(home: &Path, expected: Option<&str>, input: impl Read) -> Result<()> {
    let bytes = bounded(input, BUNDLE)?;
    let id = digest(&bytes);
    ensure!(
        expected.is_none_or(|s| s == id),
        "incoming profile digest mismatch"
    );
    let bundle = parse(&bytes)?;
    let home = Dir::absolute(home, false)?;
    let state = home.walk(STATE, true)?;
    flock(&state.0, FlockOperation::LockExclusive)?;
    let mut cur = current(&state)?;
    if let Some(pending) = state.read("pending", 129)? {
        let pending = String::from_utf8(pending)?;
        let (base, next) = pending
            .split_once('\n')
            .ok_or(Protocol("corrupt profile activation journal"))?;
        ensure!(
            valid_digest(next)
                && (base.is_empty() || valid_digest(base))
                && base != next
                && (cur == base || cur == next),
            "invalid profile activation journal"
        );
        transition(&home, &state, base, next, true, cur == next)?;
        cur = next.to_owned();
    }
    if cur != id {
        stage(&state, &id, &bytes, &bundle)?;
    }
    drop(bundle);
    drop(bytes);
    transition(&home, &state, &cur, &id, false, false)
}
