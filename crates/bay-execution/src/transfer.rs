//! Project transfers under the controller's stopped-workspace lock.

use std::collections::BTreeSet;
use std::fs::{self, File, Metadata, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{self as sys, Mode, OFlags, RenameFlags, ResolveFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_BYTES: usize = crate::MAX_DATA;
const MAX_MANIFEST: usize = 48 * 1024;
const BELOW: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_SYMLINKS)
    .union(ResolveFlags::NO_XDEV);

/// `path` selects one project-relative root. The first entry describes that
/// root with an empty path. All others are relative to it, in byte order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub path: String,
    pub entries: Vec<Entry>,
}

/// Concatenate file contents in manifest order without separators or padding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Entry {
    Directory {
        path: String,
        mode: u32,
    },
    File {
        path: String,
        mode: u32,
        bytes: u64,
        sha256: String,
    },
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn validate(path: &str) -> io::Result<()> {
    for name in path.split('/') {
        if matches!(name, "" | "." | "..")
            || name.contains('\\')
            || name.chars().any(char::is_control)
        {
            return Err(invalid("expected a normalized project-relative path"));
        }
    }
    Ok(())
}

fn check_mode(mode: u32, directory: bool) -> io::Result<()> {
    let required = if directory { 0o700 } else { 0o400 };
    if mode & !0o755 != 0 || mode & required != required {
        return Err(invalid("unsupported transfer permissions"));
    }
    Ok(())
}

impl Entry {
    fn path(&self) -> &str {
        match self {
            Self::Directory { path, .. } | Self::File { path, .. } => path,
        }
    }

    fn check_parent(&self, prior: &[Self]) -> io::Result<()> {
        let path = self.path();
        let Some(previous) = prior.last() else {
            return if path.is_empty() {
                Ok(())
            } else {
                Err(invalid("missing root descriptor"))
            };
        };
        validate(path)?;
        if path <= previous.path() {
            return Err(invalid("duplicate or unordered transfer path"));
        }
        let parent = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let index = prior.binary_search_by(|item| item.path().cmp(parent));
        if !matches!(index, Ok(i) if matches!(prior[i], Self::Directory { .. })) {
            return Err(invalid("missing parent directory descriptor"));
        }
        Ok(())
    }
}

// Bound compact JSON itself, including escaping, without buffering a second
// copy of an untrusted manifest. Also bound queued names during enumeration.
struct Budget(usize);

impl Budget {
    fn charge(&mut self, amount: usize) -> io::Result<()> {
        self.0 = self
            .0
            .checked_sub(amount)
            .ok_or_else(|| invalid("transfer manifest exceeds 48 KiB"))?;
        Ok(())
    }
}

impl Write for Budget {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.charge(buf.len())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_size(bundle: &Bundle) -> io::Result<()> {
    serde_json::to_writer(Budget(MAX_MANIFEST), bundle)
        .map_err(|_| invalid("transfer manifest exceeds 48 KiB"))
}

impl Bundle {
    /// Apply the transfer descriptor rules to verified checkpoint metadata,
    /// without opening a filesystem tree or requiring a payload.
    pub fn check_descriptors(&self) -> crate::Result<()> {
        validate(&self.path)?;
        check_size(self)?;
        if self.entries.is_empty() {
            return Err(invalid("empty transfer").into());
        }
        for (index, entry) in self.entries.iter().enumerate() {
            entry.check_parent(&self.entries[..index])?;
            match entry {
                Entry::Directory { mode, .. } => check_mode(*mode, true)?,
                Entry::File { mode, .. } => check_mode(*mode, false)?,
            }
        }
        Ok(())
    }
}

fn project(root: &Path) -> io::Result<File> {
    let dir = File::from(sys::openat2(
        sys::CWD,
        root,
        OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?);
    // Reject a bind mount at the project itself, too.
    sys::openat2(
        &dir,
        "..",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_XDEV,
    )?;
    Ok(dir)
}

fn below(dir: &File, path: &str, flags: OFlags) -> io::Result<File> {
    Ok(sys::openat2(dir, path, flags | OFlags::CLOEXEC, Mode::empty(), BELOW)?.into())
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn exact_name(file: &File, path: &str) -> io::Result<()> {
    if !fs::read_link(fd_path(file))?.ends_with(path) {
        return Err(invalid("transfer path aliases another name"));
    }
    Ok(())
}

fn parent<'a>(dir: &File, path: &'a str) -> io::Result<(File, &'a str)> {
    match path.rsplit_once('/') {
        None => Ok((dir.try_clone()?, path)),
        Some((prefix, name)) => {
            let parent = below(dir, prefix, OFlags::DIRECTORY)?;
            exact_name(&parent, prefix)?;
            Ok((parent, name))
        }
    }
}

fn check_attrs(file: &File) -> io::Result<()> {
    if sys::flistxattr(file, &mut [0u8; 256][..])? != 0 {
        return Err(invalid("unsupported ACL or extended attributes"));
    }
    Ok(())
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn install(dir: &File, name: &str, entry: &Entry, payload: &mut &[u8]) -> io::Result<File> {
    let (file, mode) = match entry {
        Entry::Directory { mode, .. } => {
            check_mode(*mode, true)?;
            sys::mkdirat(dir, name, Mode::RWXU)?;
            (below(dir, name, OFlags::DIRECTORY)?, *mode)
        }
        Entry::File {
            mode,
            bytes,
            sha256,
            ..
        } => {
            check_mode(*mode, false)?;
            let length = usize::try_from(*bytes).map_err(|_| invalid("invalid transfer length"))?;
            let (data, rest) = payload
                .split_at_checked(length)
                .ok_or_else(|| invalid("truncated transfer"))?;
            if digest(data) != *sha256 {
                return Err(invalid("transfer digest mismatch"));
            }
            let mut file = File::from(sys::openat2(
                dir,
                name,
                OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
                BELOW,
            )?);
            file.write_all(data)?;
            *payload = rest;
            (file, *mode)
        }
    };
    file.set_permissions(Permissions::from_mode(mode))?;
    check_attrs(&file)?;
    if file.metadata()?.mode() & 0o7777 != mode {
        return Err(invalid("transfer permissions changed"));
    }
    if matches!(entry, Entry::File { .. }) {
        file.sync_all()?;
    }
    Ok(file)
}

fn populate(stage: &File, entries: &[Entry], mut data: &[u8]) -> io::Result<()> {
    let (first, rest) = entries
        .split_first()
        .ok_or_else(|| invalid("empty transfer"))?;
    first.check_parent(&[])?;
    let tree = install(stage, "payload", first, &mut data)?;
    for (i, entry) in rest.iter().enumerate() {
        entry.check_parent(&entries[..=i])?;
        let (dir, name) = parent(&tree, entry.path())?;
        install(&dir, name, entry, &mut data)?;
    }
    if !data.is_empty() {
        return Err(invalid("trailing transfer bytes"));
    }
    // Directories must be synced after all their children, leaves first.
    for entry in rest.iter().rev() {
        if let Entry::Directory { path, .. } = entry {
            below(&tree, path, OFlags::DIRECTORY)?.sync_all()?;
        }
    }
    if matches!(first, Entry::Directory { .. }) {
        tree.sync_all()?;
    }
    stage.sync_all()
}

type PublicationGate<'lease> = dyn Fn() -> bool + 'lease;

/// Publish a new file or tree. Its parent must exist; never merge or replace.
pub fn upload(
    root: &Path,
    bundle: &Bundle,
    bytes: &[u8],
    allow: &PublicationGate<'_>,
) -> io::Result<bool> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid("transfer exceeds 8 MiB"));
    }
    check_size(bundle)?;
    validate(&bundle.path)?;
    let (dir, name) = parent(&project(root)?, &bundle.path)?;
    let temp = tempfile::Builder::new()
        .prefix(".bay-transfer-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(fd_path(&dir))?;
    let leaf = temp
        .path()
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| invalid("invalid staging name"))?;
    let stage = below(&dir, leaf, OFlags::DIRECTORY)?;
    check_attrs(&stage)?;
    populate(&stage, &bundle.entries, bytes)?;
    if !allow() {
        temp.close()?;
        dir.sync_all()?;
        return Ok(false);
    }
    sys::renameat_with(&stage, "payload", &dir, name, RenameFlags::NOREPLACE)?;
    stage.sync_all()?;
    temp.close()?;
    dir.sync_all()?;
    Ok(true)
}

fn enqueue(
    dir: File,
    prefix: &str,
    pending: &mut BTreeSet<String>,
    budget: &mut Budget,
) -> io::Result<()> {
    check_attrs(&dir)?;
    for child in sys::Dir::new(dir)? {
        let child = child?;
        let name = child
            .file_name()
            .to_str()
            .map_err(|_| invalid("non-UTF-8 transfer name"))?;
        if matches!(name, "." | "..") {
            continue;
        }
        validate(name)?;
        let path = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        // Every descriptor requires at least 32 bytes besides the path.
        budget.charge(path.len() + 32)?;
        if !pending.insert(path) {
            return Err(invalid("duplicate transfer name"));
        }
    }
    Ok(())
}

fn regular(handle: &File, meta: &Metadata, remaining: usize) -> io::Result<File> {
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(invalid("expected a single-link regular file"));
    }
    if meta.len() > remaining as u64 {
        return Err(invalid("transfer exceeds 8 MiB"));
    }
    // Reopen the pinned regular inode, never a path that could now be a FIFO
    // or device. O_PATH is sufficient for the preceding type inspection.
    let file = File::options()
        .read(true)
        .custom_flags(OFlags::NOATIME.bits() as i32)
        .open(fd_path(handle))?;
    check_attrs(&file)?;
    Ok(file)
}

fn read_file(handle: &File, meta: &Metadata, data: &mut Vec<u8>) -> io::Result<String> {
    let file = regular(handle, meta, MAX_BYTES - data.len())?;
    let start = data.len();
    if file.take(meta.len()).read_to_end(data)? as u64 != meta.len() {
        return Err(invalid("short transfer read"));
    }
    Ok(digest(&data[start..]))
}

fn unchanged(handle: &File, before: &Metadata) -> io::Result<()> {
    let after = handle.metadata()?;
    if after.len() != before.len()
        || after.ctime() != before.ctime()
        || after.ctime_nsec() != before.ctime_nsec()
    {
        return Err(invalid("transfer source changed"));
    }
    Ok(())
}

/// Compare every entry below a stopped project, including empty directories.
/// Only open a file after the expected path, kind, mode and length match.
/// The caller must hold workspace custody through the dependent action.
pub fn project_matches(root: &Path, entries: &[Entry]) -> crate::Result<bool> {
    let source = project(root)?;
    let before = source.metadata()?;
    let mut budget = Budget(MAX_MANIFEST);
    let mut pending = BTreeSet::new();
    enqueue(
        below(&source, ".", OFlags::DIRECTORY | OFlags::NOATIME)?,
        "",
        &mut pending,
        &mut budget,
    )?;
    let mut remaining = MAX_BYTES;
    for entry in entries {
        let Some(name) = pending.pop_first() else {
            return Ok(false);
        };
        if name != entry.path() {
            return Ok(false);
        }
        let handle = below(&source, &name, OFlags::PATH)?;
        let meta = handle.metadata()?;
        let mode = meta.mode() & 0o7777;
        check_mode(mode, meta.is_dir())?;
        match entry {
            Entry::Directory { mode: expected, .. } if meta.is_dir() && *expected == mode => {
                enqueue(
                    below(&handle, ".", OFlags::DIRECTORY | OFlags::NOATIME)?,
                    &name,
                    &mut pending,
                    &mut budget,
                )?;
            }
            Entry::File {
                mode: expected,
                bytes,
                sha256,
                ..
            } if meta.is_file() && *expected == mode && *bytes == meta.len() => {
                let mut file = regular(&handle, &meta, remaining)?.take(*bytes);
                let mut hash = Sha256::new();
                if io::copy(&mut file, &mut hash)? != *bytes
                    || format!("{:x}", hash.finalize()) != *sha256
                {
                    return Ok(false);
                }
                remaining -= *bytes as usize;
            }
            _ => return Ok(false),
        }
        unchanged(&handle, &meta)?;
    }
    unchanged(&source, &before)?;
    Ok(pending.is_empty())
}

/// Export a single file or a complete tree. Never silently omit an entry.
pub fn download(root: &Path, path: &str) -> io::Result<(Bundle, Vec<u8>)> {
    validate(path)?;
    let root = project(root)?;
    let source = below(&root, path, OFlags::PATH)?;
    exact_name(&source, path)?;
    let mut budget = Budget(MAX_MANIFEST);
    budget.charge(path.len())?;
    let mut pending = BTreeSet::from([String::new()]);
    let mut entries = Vec::new();
    let mut data = Vec::new();
    // A sorted frontier gives byte order even for siblings like a.txt and a/x.
    while let Some(relative) = pending.pop_first() {
        let child;
        let handle = if relative.is_empty() {
            &source
        } else {
            child = below(&source, &relative, OFlags::PATH)?;
            &child
        };
        let meta = handle.metadata()?;
        let mode = meta.mode() & 0o7777;
        check_mode(mode, meta.is_dir())?;
        let entry = if meta.is_dir() {
            let dir = below(handle, ".", OFlags::DIRECTORY | OFlags::NOATIME)?;
            enqueue(dir, &relative, &mut pending, &mut budget)?;
            Entry::Directory {
                path: relative,
                mode,
            }
        } else {
            let sha256 = read_file(handle, &meta, &mut data)?;
            Entry::File {
                path: relative,
                mode,
                bytes: meta.len(),
                sha256,
            }
        };
        unchanged(handle, &meta)?;
        entries.push(entry);
    }
    let bundle = Bundle {
        path: path.to_owned(),
        entries,
    };
    check_size(&bundle)?;
    Ok((bundle, data))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn upload(root: &Path, bundle: &Bundle, bytes: &[u8]) -> io::Result<bool> {
        super::upload(root, bundle, bytes, &|| true)
    }

    #[test]
    fn expiry_after_staging_retires_the_payload_without_publication() -> crate::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let bundle = Bundle {
            path: "output".into(),
            entries: vec![directory(""), file("note", b"trial")],
        };
        let published = super::upload(root, &bundle, b"trial", &|| {
            let stage = root.read_dir().unwrap().next().unwrap().unwrap().path();
            assert_eq!(fs::read(stage.join("payload/note")).unwrap(), b"trial");
            assert!(!root.join("output").exists());
            false
        })?;
        assert!(!published);
        assert!(root.read_dir()?.next().is_none());
        let upload = |boot_ms, unix_ms| {
            crate::upload(
                root,
                &bundle,
                b"trial",
                Some(crate::Deadline { boot_ms, unix_ms }),
            )
        };
        assert!(!upload(0, None)?);
        assert!(!upload(u64::MAX, Some(1))?);
        assert!(root.read_dir()?.next().is_none());
        assert!(upload(u64::MAX, Some(u64::MAX))?);
        assert_eq!(fs::read(root.join("output/note"))?, b"trial");
        Ok(())
    }

    fn directory(path: &str) -> Entry {
        Entry::Directory {
            path: path.to_owned(),
            mode: 0o700,
        }
    }

    fn file(path: &str, data: &[u8]) -> Entry {
        Entry::File {
            path: path.to_owned(),
            mode: 0o751,
            bytes: data.len() as u64,
            sha256: digest(data),
        }
    }

    #[test]
    fn project_guard_checks_exact_sorted_descendants_without_following_links() -> crate::Result<()>
    {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        assert!(project_matches(root, &[])?);
        let entries = vec![
            directory("a"),
            file("a.txt", b"x"),
            file("a/b", b"y"),
            directory("empty"),
        ];
        upload(
            root,
            &Bundle {
                path: "tree".into(),
                entries: std::iter::once(directory(""))
                    .chain(entries.clone())
                    .collect(),
            },
            b"xy",
        )?;
        let tree = root.join("tree");
        assert!(project_matches(&tree, &entries)?);
        assert!(!project_matches(&tree, &entries[..3])?);
        fs::write(tree.join("a/b"), b"z")?;
        assert!(!project_matches(&tree, &entries)?);
        fs::write(tree.join("a/b"), b"y")?;
        fs::set_permissions(tree.join("a/b"), Permissions::from_mode(0o600))?;
        assert!(!project_matches(&tree, &entries)?);
        fs::remove_file(tree.join("a/b"))?;
        symlink("../a.txt", tree.join("a/b"))?;
        assert!(project_matches(&tree, &entries).is_err());
        Ok(())
    }

    #[test]
    fn tree_order_is_global_and_preserves_binary_files_and_empty_directories() -> crate::Result<()>
    {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut bundle = Bundle {
            path: "src".into(),
            entries: vec![
                directory(""),
                directory("a"),
                file("a.txt", b"x\0"),
                file("a/x", b"\xff"),
                directory("empty"),
            ],
        };
        let data = b"x\0\xff";
        upload(root, &bundle, data)?;
        assert_eq!(fs::read(root.join("src/a/x"))?, b"\xff");
        assert!(root.join("src/empty").is_dir());
        let (result, payload) = download(root, "src")?;
        assert_eq!(result, bundle);
        assert_eq!(payload, data);
        bundle.path = "src/empty/copy".into();
        upload(root, &bundle, &payload)?;
        assert_eq!(download(root, &bundle.path)?, (bundle, payload));
        Ok(())
    }

    #[test]
    fn single_file_wire_format_and_no_clobber() -> crate::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut wire = serde_json::json!({
            "path": "item",
            "entries": [{"kind": "file", "path": "", "mode": 420, "bytes": 3,
                "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}]
        });
        let mut bundle: Bundle = serde_json::from_value(wire.clone())?;
        upload(root, &bundle, b"abc")?;
        let (result, data) = download(root, "item")?;
        assert_eq!(serde_json::to_value(result)?, wire);
        assert_eq!(data, b"abc");
        bundle.entries = vec![file("", b"replacement")];
        assert_eq!(
            upload(root, &bundle, b"replacement").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(root.join("item"))?, b"abc");
        wire["entries"][0]["target"] = "elsewhere".into();
        assert!(serde_json::from_value::<Bundle>(wire).is_err());
        Ok(())
    }

    #[test]
    fn failed_tree_import_never_publishes_a_prefix() -> crate::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        for entries in [
            vec![],
            vec![directory("other")],
            vec![directory(""), file("../other", b"x")],
            vec![directory(""), file("missing/x", b"x")],
            vec![directory(""), file("a", b"x"), directory("a/b")],
            vec![directory(""), directory("a"), file("a", b"x")],
            vec![directory(""), directory("z"), file("a", b"x")],
            vec![directory(""), file("ok", b"x"), file("truncated", b"x")],
            vec![directory(""), file("a", b""), file("b", b"y")],
            vec![directory(""), file("a", b"xy")],
            vec![directory(""), file("a", b"")],
            vec![
                Entry::Directory {
                    path: String::new(),
                    mode: 0o4777,
                },
                file("a", b"x"),
            ],
        ] {
            let bundle = Bundle {
                path: "out".into(),
                entries,
            };
            assert!(upload(root, &bundle, b"x").is_err());
            assert!(root.read_dir()?.next().is_none());
        }
        Ok(())
    }

    #[test]
    fn reject_aliases_links_and_special_objects() -> crate::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir(root.join("tree"))?;
        fs::write(root.join("tree/file"), b"x")?;
        fs::set_permissions(root.join("tree"), Permissions::from_mode(0o700))?;
        fs::set_permissions(root.join("tree/file"), Permissions::from_mode(0o600))?;
        symlink("tree", root.join("alias"))?;
        for path in [
            "",
            ".",
            "..",
            "./x",
            "x/.",
            "x//y",
            "x/",
            "/x",
            "x/../y",
            "x\\y",
            "x\0y",
            "alias/new",
        ] {
            let bundle = Bundle {
                path: path.into(),
                entries: vec![file("", b"")],
            };
            assert!(upload(root, &bundle, &[]).is_err(), "{path:?}");
        }
        assert!(!root.join("tree/new").exists());
        assert!(download(root, "alias/file").is_err());
        symlink("../tree/file", root.join("tree/link"))?;
        assert!(download(root, "tree").is_err());
        fs::remove_file(root.join("tree/link"))?;
        fs::hard_link(root.join("tree/file"), root.join("other"))?;
        assert!(download(root, "tree/file").is_err());
        sys::mkfifoat(sys::CWD, root.join("fifo"), Mode::RUSR | Mode::WUSR)
            .map_err(io::Error::from)?;
        assert!(download(root, "fifo").is_err());
        Ok(())
    }

    #[test]
    fn reject_mount_crossing_before_reading_a_pseudo_file() {
        let err = download(Path::new("/"), "proc/version").unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EXDEV));
    }

    #[test]
    fn reject_oversize_files_and_charge_escaped_manifest_bytes() -> crate::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let big = File::create(root.join("big"))?;
        big.set_permissions(Permissions::from_mode(0o600))?;
        big.set_len(MAX_BYTES as u64 + 1)?;
        assert!(download(root, "big").is_err());
        let mut entries = vec![directory("")];
        for n in 0..110 {
            entries.push(directory(&format!("{n:03}{}", "\"".repeat(220))));
        }
        let bundle = Bundle {
            path: "large".into(),
            entries,
        };
        assert!(upload(root, &bundle, &[]).is_err());
        assert!(!root.join("large").exists());
        Ok(())
    }
}
