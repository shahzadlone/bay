use std::fs::{self, File, Permissions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use rustix::fs::{
    AtFlags, CWD, Mode, Timespec, Timestamps, XattrFlags, mkfifoat, setxattr, utimensat,
};
use tempfile::{Builder, TempDir};

use super::*;

fn private() -> Result<TempDir> {
    Ok(Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?)
}

fn unpack(data: &[u8]) -> Result<String> {
    receive(private()?.path(), private()?.path(), data)
}

fn stamp(path: &Path, nanos: i64) -> Result<()> {
    let t = Timespec {
        tv_sec: 1_648_500_123,
        tv_nsec: nanos,
    };
    let times = Timestamps {
        last_access: t,
        last_modification: t,
    };
    utimensat(CWD, path, &times, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(())
}

#[test]
fn cold_guest_omits_only_runtime_sockets_in_the_private_home() -> Result<()> {
    use std::os::unix::net::UnixListener;
    let (project, user, dst, home) = (private()?, private()?, private()?, private()?);
    let base = ".omp/run/daemon";
    let path = user.path().join(base);
    fs::create_dir_all(&path)?;
    drop(UnixListener::bind(path.join("daemon.sock"))?);
    fs::write(path.join("touch.sock"), b"regular file")?;
    assert!(send(project.path(), user.path(), io::sink()).is_err());
    let mut bytes = Vec::new();
    send_cold_guest(project.path(), user.path(), &mut bytes)?;
    receive(dst.path(), home.path(), bytes.as_slice())?;
    assert!(!home.path().join(base).join("daemon.sock").exists());
    assert_eq!(
        fs::read(home.path().join(base).join("touch.sock"))?,
        b"regular file"
    );
    assert!(send_cold_guest(user.path(), project.path(), io::sink()).is_err());
    drop(UnixListener::bind(path.join("another.sock"))?);
    assert!(send_cold_guest(project.path(), user.path(), io::sink()).is_err());
    Ok(())
}

#[test]
fn growing_hardlink_cannot_exceed_the_charged_payload() -> Result<()> {
    struct GrowOnWrite {
        file: File,
        bytes: usize,
    }
    impl io::Write for GrowOnWrite {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if self.bytes == 0 {
                self.file.set_len(8 * BUFFER as u64)?;
            }
            self.bytes += data.len();
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (src, home) = (private()?, private()?);
    let first = src.path().join("a");
    let file = File::create(&first)?;
    fs::hard_link(&first, src.path().join("z"))?;
    // The middle payload fills the sender's buffer after the first link
    // header, while the last link is still waiting to be visited.
    File::create(src.path().join("m"))?.set_len(2 * BUFFER as u64)?;
    let mut sink = GrowOnWrite { file, bytes: 0 };
    let limit = 3 * BUFFER as u64;
    assert!(matches!(
        send_to_volume(src.path(), home.path(), &mut sink, limit),
        Err(Error::Changed)
    ));
    assert!(sink.bytes > 0 && (sink.bytes as u64) < limit);
    Ok(())
}

#[test]
fn volume_counts_each_regular_inode_once_across_both_roots() -> Result<()> {
    let (src, home) = (private()?, private()?);
    let (src, home) = (src.path(), home.path());
    fs::write(src.join("first"), b"abc")?;
    fs::hard_link(src.join("first"), src.join("second"))?;
    symlink("first", src.join("link"))?;
    fs::write(home.join("copy"), b"abc")?;
    for capacity in [0, 3, 5, 6] {
        assert!(matches!(send_to_volume(src, home, io::sink(), capacity),
            Err(Error::Volume { capacity: n }) if n == capacity));
    }
    let mut bytes = Vec::new();
    let digest = send_to_volume(src, home, &mut bytes, 7)?;
    assert_eq!(digest, send(src, home, io::sink())?);
    assert_eq!(digest, unpack(&bytes)?);
    File::create(src.join("000-sparse"))?.set_len(4 * BUFFER as u64)?;
    bytes.clear();
    assert!(matches!(
        send_to_volume(src, home, &mut bytes, BUFFER as u64),
        Err(Error::Volume { .. })
    ));
    assert!(bytes.len() < BUFFER);
    Ok(())
}

#[test]
fn sparse_guest_payload_preserves_the_wire_digest_and_linked_file_length() -> Result<()> {
    let (src, user, dst, home) = (private()?, private()?, private()?, private()?);
    let (src, user, dst, home) = (src.path(), user.path(), dst.path(), home.path());
    let image = src.join("image");
    fs::write(&image, b"header")?;
    File::options().write(true).open(&image)?.set_len(262145)?;
    fs::hard_link(&image, src.join("second"))?;
    File::create(user.join("blank"))?.set_len(131075)?;
    let mut wire = Vec::new();
    let sent = send(src, user, &mut wire)?;
    struct Short<'a>(&'a [u8]);
    impl Read for Short<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(1023);
            self.0.read(&mut buf[..len])
        }
    }
    assert_eq!(receive(dst, home, Short(&wire))?, sent);
    assert_eq!(send(dst, home, io::sink())?, sent);
    let copy = dst.join("image");
    assert_eq!(fs::read(&image)?, fs::read(&copy)?);
    assert_eq!(copy.metadata()?.nlink(), 2);
    assert_eq!(home.join("blank").metadata()?.len(), 131075);
    if image.metadata()?.blocks() * 512 < 131072 {
        assert!(copy.metadata()?.blocks() * 512 < 131072);
    }
    Ok(())
}

#[test]
fn both_roots_are_reproducible_across_fresh_destinations() -> Result<()> {
    let (src, user, dst, home) = (private()?, private()?, private()?, private()?);
    let (src, user, dst, home) = (src.path(), user.path(), dst.path(), home.path());
    let odd = OsStr::from_bytes(b"ignored-\xff");
    let body = vec![0x8c; BUFFER * 3 + 7];
    fs::create_dir(src.join("a"))?;
    fs::create_dir(src.join("empty"))?;
    fs::write(src.join("a/file"), &body)?;
    fs::hard_link(src.join("a/file"), src.join("z"))?;
    fs::hard_link(src.join("a/file"), src.join(odd))?;
    fs::set_permissions(src.join("a/file"), Permissions::from_mode(0o450))?;
    fs::set_permissions(src.join("a"), Permissions::from_mode(0o751))?;
    symlink("./a/file", src.join("alias"))?;
    fs::write(user.join("note"), b"offline home")?;
    fs::write(user.join("z"), [])?;
    for (name, nanos) in [
        ("", 123),
        ("a", 456),
        ("a/file", 789),
        ("alias", 999_999_999),
    ] {
        stamp(&src.join(name), nanos)?;
    }
    stamp(user, 123_456_789)?;
    let mut data = Vec::new();
    let id = send(src, user, &mut data)?;
    assert_eq!(id, format!("{:x}", Sha256::digest(&data)));
    assert!(
        !data
            .windows(src.as_os_str().len())
            .any(|w| w == src.as_os_str().as_bytes())
    );
    assert_eq!(receive(dst, home, &data[..])?, id);
    assert_eq!(fs::read(home.join("note"))?, b"offline home");
    assert!(dst.join("empty").is_dir());
    assert_eq!(fs::read_link(dst.join("alias"))?, Path::new("./a/file"));
    assert_eq!(fs::read(dst.join("alias"))?, body);
    let file = dst.join("a/file").metadata()?;
    assert_eq!(file.nlink(), 3);
    assert_eq!(file.ino(), dst.join(odd).metadata()?.ino());
    assert_eq!(file.ino(), dst.join("z").metadata()?.ino());
    assert_ne!(file.ino(), src.join("z").metadata()?.ino());
    assert_eq!(file.mode() & 0o7777, 0o450);
    assert_eq!(dst.join("a").metadata()?.mode() & 0o7777, 0o751);
    assert_eq!(dst.join("a").metadata()?.mtime_nsec(), 456);
    assert_eq!(
        dst.join("alias").symlink_metadata()?.mtime_nsec(),
        999_999_999
    );
    assert_eq!(dst.metadata()?.mtime_nsec(), 123);
    assert_eq!(home.metadata()?.mtime_nsec(), 123_456_789);
    let mut again = Vec::new();
    assert_eq!(send(dst, home, &mut again)?, id);
    assert_eq!(again, data);
    Ok(())
}

#[test]
fn refuse_outside_hard_links_without_sending_their_payload() -> Result<()> {
    let (project, home) = (private()?, private()?);
    let canary = b"not part of this project";
    fs::write(home.path().join("outside"), canary)?;
    fs::hard_link(home.path().join("outside"), project.path().join("inside"))?;
    let mut bytes = Vec::new();
    assert!(matches!(
        send(project.path(), home.path(), &mut bytes),
        Err(Error::Entry)
    ));
    assert!(!bytes.windows(canary.len()).any(|w| w == canary));
    Ok(())
}

#[test]
fn preflight_both_private_roots_before_writing() -> Result<()> {
    let (project, home) = (private()?, private()?);
    let (p, h) = (project.path(), home.path());
    let mut data = Vec::new();
    fs::write(p.join("sample"), b"sample")?;
    send(p, h, &mut data)?;
    fs::remove_file(p.join("sample"))?;
    fs::write(h.join("keep"), b"keep")?;
    assert!(matches!(receive(p, h, &data[..]), Err(Error::Root)));
    assert!(!p.join("sample").exists());
    assert_eq!(fs::read(h.join("keep"))?, b"keep");
    fs::remove_file(h.join("keep"))?;
    fs::set_permissions(h, Permissions::from_mode(0o750))?;
    assert!(matches!(send(p, h, io::sink()), Err(Error::Root)));
    assert!(matches!(receive(p, h, &data[..]), Err(Error::Root)));
    assert!(matches!(receive(p, p, &data[..]), Err(Error::Root)));
    fs::set_permissions(h, Permissions::from_mode(0o700))?;
    let fd = File::open(p)?;
    let magic = format!("/proc/self/fd/{}", fd.as_raw_fd());
    assert!(matches!(
        send(Path::new(&magic), h, io::sink()),
        Err(Error::Filesystem(_))
    ));
    Ok(())
}

#[test]
fn reject_external_git_dependencies_without_reading_them() -> Result<()> {
    let (project, home) = (private()?, private()?);
    let info = project.path().join(".git/objects/info");
    fs::create_dir_all(&info)?;
    fs::write(info.join("alternates"), b"/other/objects\n")?;
    assert!(matches!(
        send(project.path(), home.path(), io::sink()),
        Err(Error::Entry)
    ));
    let pointer = b"gitdir: /other";
    let file = Node {
        size: pointer.len() as u64,
        ..FILE
    };
    assert!(matches!(
        unpack(&archive(&[(file, b".git", pointer)])),
        Err(Error::Entry)
    ));
    Ok(())
}

#[test]
fn reject_deeply_nested_stream_before_creating_the_excess_child() -> Result<()> {
    let (project, home) = (private()?, private()?);
    let mut bytes = MAGIC.to_vec();
    bytes.extend(DIR.header(0));
    let mut path = project.path().to_owned();
    for _ in 0..=MAX_DEPTH {
        bytes.extend(DIR.header(1));
        bytes.push(b'x');
        path.push("x");
    }
    assert!(matches!(
        receive(project.path(), home.path(), &bytes[..]),
        Err(Error::Limit)
    ));
    assert!(!path.exists());
    Ok(())
}

#[test]
fn capture_refuses_fifo_special_bits_xattrs_and_unsafe_symlinks() -> Result<()> {
    let (project, home) = (private()?, private()?);
    let (p, h) = (project.path(), home.path());
    let leaf = p.join("special");
    mkfifoat(CWD, &leaf, Mode::RUSR | Mode::WUSR)?;
    assert!(matches!(send(p, h, io::sink()), Err(Error::Entry)));
    fs::remove_file(&leaf)?;
    for target in ["../outside", "a/../b", "/absolute"] {
        symlink(target, &leaf)?;
        assert!(matches!(send(p, h, io::sink()), Err(Error::Entry)));
        fs::remove_file(&leaf)?;
    }
    fs::write(&leaf, [])?;
    fs::set_permissions(&leaf, Permissions::from_mode(0o4700))?;
    assert!(matches!(send(p, h, io::sink()), Err(Error::Entry)));
    fs::set_permissions(&leaf, Permissions::from_mode(0o600))?;
    setxattr(&leaf, "user.bay", b"extra", XattrFlags::empty())?;
    assert!(matches!(send(p, h, io::sink()), Err(Error::Entry)));
    Ok(())
}

// A malicious sender can recompute checksums. Exercise validation independently
// of damage detection with complete, correctly sealed streams.
const DIR: Node = Node {
    kind: b'D',
    attributes: Attributes {
        mode: 0o700,
        seconds: 10,
        nanos: 1,
    },
    size: 0,
    links: 0,
};
const FILE: Node = Node {
    kind: b'F',
    links: 1,
    ..DIR
};

fn archive(entries: &[(Node, &[u8], &[u8])]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(DIR.header(0));
    let mut payload = 0u64;
    for (node, name, data) in entries {
        bytes.extend(node.header(name.len() as u8));
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(data);
        payload += data.len() as u64;
    }
    bytes.push(b'E');
    bytes.extend(DIR.header(0));
    bytes.push(b'E');
    bytes.extend((2 + entries.len() as u32).to_be_bytes());
    bytes.extend(payload.to_be_bytes());
    bytes.extend(Sha256::digest(&bytes));
    bytes
}

#[test]
fn refuse_unsafe_names_targets_attributes_and_link_groups() -> Result<()> {
    assert!(unpack(&archive(&[(FILE, b"a", b"")])).is_ok());
    let unreadable = Node {
        attributes: Attributes {
            mode: 0o100,
            ..DIR.attributes
        },
        ..DIR
    };
    assert!(matches!(
        unpack(&archive(&[(unreadable, b"blocked", b"E")])),
        Err(Error::Entry)
    ));
    for name in [
        b"".as_slice(),
        b".",
        b"..",
        b"/abs",
        b"a/b",
        b"a\0b",
        b"../out",
    ] {
        assert!(unpack(&archive(&[(FILE, name, b"")])).is_err());
    }
    for target in [b"/outside".as_slice(), b"../out", b"a/../b", b"x\0y"] {
        let link = Node {
            kind: b'L',
            size: target.len() as u64,
            attributes: Attributes {
                mode: 0o777,
                ..DIR.attributes
            },
            ..DIR
        };
        assert!(matches!(
            unpack(&archive(&[(link, b"x", target)])),
            Err(Error::Entry)
        ));
    }
    let pair = Node { links: 2, ..FILE };
    let alias = Node {
        kind: b'H',
        size: 2,
        ..DIR
    };
    for node in [
        Node { kind: b'?', ..FILE },
        Node { links: 0, ..FILE },
        Node {
            links: MAX_ENTRIES + 1,
            ..FILE
        },
        Node {
            size: u64::MAX,
            ..FILE
        },
        Node {
            attributes: Attributes {
                mode: 0o4755,
                ..FILE.attributes
            },
            ..FILE
        },
        Node {
            attributes: Attributes {
                nanos: 1_000_000_000,
                ..FILE.attributes
            },
            ..FILE
        },
        pair,
        alias,
    ] {
        assert!(unpack(&archive(&[(node, b"x", b"")])).is_err());
    }
    let a = (FILE, b"a".as_slice(), b"".as_slice());
    let b = (FILE, b"b".as_slice(), b"".as_slice());
    assert!(unpack(&archive(&[a, a])).is_err());
    assert!(unpack(&archive(&[b, a])).is_err());
    assert!(
        unpack(&archive(&[
            (pair, b"a", b""),
            (alias, b"b", b""),
            (alias, b"c", b"")
        ]))
        .is_err()
    );
    Ok(())
}

#[test]
fn refuse_version_truncation_damage_counts_and_trailing_bytes() -> Result<()> {
    let bytes = archive(&[(Node { size: 3, ..FILE }, b"x", b"abc")]);
    let mut invalid = bytes.clone();
    invalid[7] = 2;
    assert!(matches!(unpack(&invalid), Err(Error::Version)));
    for end in [0, 7, 20, MAGIC.len() + 58, bytes.len() - 1] {
        assert!(unpack(&bytes[..end]).is_err());
    }
    let mut damaged = bytes.clone();
    damaged[MAGIC.len() + 57] ^= 1;
    assert!(matches!(unpack(&damaged), Err(Error::Invalid)));
    for offset in [44, 33] {
        let mut bad_count = bytes[..bytes.len() - 32].to_vec();
        bad_count[bytes.len() - offset] ^= 1;
        bad_count.extend(Sha256::digest(&bad_count));
        assert!(matches!(unpack(&bad_count), Err(Error::Invalid)));
    }
    let mut extra = bytes;
    extra.push(0);
    assert!(matches!(unpack(&extra), Err(Error::Trailing)));
    Ok(())
}
