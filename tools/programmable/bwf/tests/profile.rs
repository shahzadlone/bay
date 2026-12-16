use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const SOURCE: &str = "// café\r\nmodule.exports = x => x;";
const TEST: &str = "{\"input\":3,\"expect\":3}\n";
const PIN: &str = "75968674734478ad96f1d52c301775935d68008ec5b2c7e1a9dcaca67ae97a2f";
const PACK: [&str; 4] = ["pack", "tree", "refs", "wire"];
const UNPACK: [&str; 4] = ["unpack", "wire", PIN, "dest"];

fn evidence() -> Value {
    json!({
        "issuer": "did:key:zLab123",
        "source_digest": format!("sha256:{}", "a".repeat(64)),
        "artifact_digest": format!("sha256:{}", "b".repeat(64)),
        "archive_digest": format!("sha256:{}", "c".repeat(64)),
        "receipt_id": format!("sha256:{}", "d".repeat(64)),
    })
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Lab(TempDir);

impl Lab {
    fn new() -> Self {
        let lab = Self(tempfile::tempdir().unwrap());
        fs::create_dir_all(lab.path("tree/src")).unwrap();
        fs::create_dir(lab.path("tree/tests")).unwrap();
        fs::write(lab.path("tree/src/main.js"), SOURCE).unwrap();
        fs::write(lab.path("tree/tests/basic.json"), TEST).unwrap();
        fs::write(lab.path("refs"), evidence().to_string()).unwrap();
        lab
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn run(&self, args: [&str; 4]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_bay-bwf"))
            .env_clear()
            .env("HOME", self.0.path())
            .env("BAY_HOME", self.path("bay"))
            .current_dir(self.0.path())
            .args(args)
            .output()
            .unwrap()
    }

    fn success(&self, args: [&str; 4]) -> String {
        let result = self.run(args);
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    }

    fn deny(&self, args: [&str; 4]) {
        let result = self.run(args);
        assert_eq!(result.status.code(), Some(1), "{args:?}: {result:?}");
        assert!(result.stdout.is_empty());
    }

    fn wire(&self) -> String {
        assert_eq!(self.success(PACK), format!("{PIN}\n"));
        fs::read_to_string(self.path("wire")).unwrap()
    }

    fn deny_pack(&self) {
        self.deny(PACK);
        assert!(!self.path("wire").try_exists().unwrap());
    }

    fn deny_wire(&self, bytes: &[u8]) {
        fs::write(self.path("wire"), bytes).unwrap();
        self.deny(["unpack", "wire", &sha(bytes), "dest"]);
        assert!(!self.path("dest").try_exists().unwrap());
    }
}

#[test]
fn canonical_vector_preserves_utf8_line_endings_and_history_only() {
    let lab = Lab::new();
    let source = lab.path("tree/src/main.js");
    fs::set_permissions(source, fs::Permissions::from_mode(0o755)).unwrap();
    let bytes = lab.wire();
    assert_eq!(sha(bytes.as_bytes()), PIN);
    let refs = lab.success(UNPACK);
    assert_eq!(serde_json::from_str::<Value>(&refs).unwrap(), evidence());
    assert_eq!(refs.lines().count(), 1);
    for (path, expected) in [
        ("dest/src/main.js", SOURCE),
        ("dest/tests/basic.json", TEST),
    ] {
        let path = lab.path(path);
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o177, 0);
    }
    // A fresh pack of the materialized tree must accept exactly this inventory.
    let repack = lab.success(["pack", "dest", "refs", "second"]);
    assert_eq!(repack, format!("{PIN}\n"));
    assert_eq!(fs::read_to_string(lab.path("second")).unwrap(), bytes);
}

#[test]
fn trusted_pin_binds_even_well_formed_historical_references() {
    let lab = Lab::new();
    let wire = lab.wire();
    lab.deny(["unpack", "wire", &PIN.to_uppercase(), "dest"]);
    let changed = wire.replace("zLab123", "zLab456");
    fs::write(lab.path("wire"), &changed).unwrap();
    lab.deny(UNPACK);
    assert!(!lab.path("dest").exists());
    let refs = lab.success(["unpack", "wire", &sha(changed.as_bytes()), "dest"]);
    let evidence: Value = serde_json::from_str(&refs).unwrap();
    assert_eq!(evidence["issuer"], "did:key:zLab456");
}

#[test]
fn new_pin_cannot_relax_declarations_or_inject_authority() {
    let lab = Lab::new();
    let wire = lab.wire();
    for (before, after) in [
        ("plugin-js.1", "plugin-js.2"),
        ("\"plugin\"", "\"page\""),
        ("bayapp", "other"),
        ("\"language\":\"js\"", "\"language\":\"ts\""),
        ("managed-only", "native"),
        ("no-install", "install"),
        ("\"spec\":", "\"grants\":[\"net\"],\"spec\":"),
        ("\"language\":", "\"recipe\":{},\"language\":"),
        ("\"id\":", "\"id\":\"bayapp\",\"id\":"),
        ("src/main.js", "../escape"),
        ("tests/basic.json", "src/main.js"),
        ("\"bytes\":34", "\"bytes\":33"),
        ("\"bytes\":23", "\"bytes\":-1"),
        ("sha256:415b", "sha256:515b"),
        ("x => x;", "x => 0;"),
        ("did:key:zLab123", "did:key:"),
        ("sha256:aaaa", "sha256:AAAA"),
        ("\"issuer\":", "\"verified\":true,\"issuer\":"),
        ("café", "caf\\u00e9"),
    ] {
        lab.deny_wire(wire.replacen(before, after, 1).as_bytes());
    }
    assert!(!lab.path("escape").exists());
}

#[test]
fn malformed_truncated_or_excess_input_is_not_published() {
    let lab = Lab::new();
    let wire = lab.wire();
    lab.deny_wire(&wire.as_bytes()[..wire.len() - 1]);
    lab.deny_wire(format!("{wire}\n").as_bytes());
    lab.deny_wire(format!("{wire}{{}}").as_bytes());
    lab.deny_wire(&[0xff]);
    lab.deny_wire(&vec![b' '; (1 << 20) + 1]);
    // Keep the inner declarations and the external pin consistent with an
    // oversized decoded file, not just an oversized transport.
    let text = "x".repeat(65_537);
    let large = wire
        .replace(r#"// café\r\nmodule.exports = x => x;"#, &text)
        .replace(&sha(SOURCE.as_bytes()), &sha(text.as_bytes()))
        .replace("\"bytes\":34", "\"bytes\":65537");
    lab.deny_wire(large.as_bytes());
}

#[test]
fn host_evidence_requires_one_exact_object() {
    let lab = Lab::new();
    let refs = evidence().to_string();
    let digests = format!(",\"sha256:{}\"", "a".repeat(64)).repeat(4);
    for bad in [
        refs.replace("zLab123", "node#fragment"),
        refs.replace("did:key:", "did:web:"),
        refs.replace("sha256:bbbb", "sha256:bbb"),
        refs.replace("sha256:cccc", "sha256:cccc0"),
        refs.replace("sha256:dddd", "sha256:DDDD"),
        refs.replace("\"source_digest\"", "\"source\""),
        refs.replace('{', "{\"issuer\":\"did:key:zOther\","),
        refs.replace('{', "{\"install\":false,"),
        format!("{refs}{}", " ".repeat(4096)),
        format!(r#"["did:key:zLab123"{digests}]"#),
    ] {
        fs::write(lab.path("refs"), bad).unwrap();
        lab.deny_pack();
    }
}

#[test]
fn captures_only_the_declared_tree_and_text_domain() {
    let lab = Lab::new();
    for path in ["tree/README", "tree/src/.hidden", "tree/tests/other.json"] {
        fs::write(lab.path(path), "").unwrap();
        lab.deny_pack();
        fs::remove_file(lab.path(path)).unwrap();
    }
    lab.deny(["pack", "tree", "refs", "tree/src/output"]);
    let source = lab.path("tree/src/main.js");
    for bytes in [vec![0xff], vec![0], vec![b'x'; 65_537]] {
        fs::write(&source, bytes).unwrap();
        lab.deny_pack();
    }
    fs::remove_file(&source).unwrap();
    lab.deny_pack();
    let _socket = UnixListener::bind(&source).unwrap();
    lab.deny_pack();
}

#[test]
fn maximum_escape_expansion_and_empty_text_round_trip() {
    let lab = Lab::new();
    let text = vec![1; 65_536];
    for path in ["tree/src/main.js", "tree/tests/basic.json"] {
        fs::write(lab.path(path), &text).unwrap();
    }
    let pin = lab.success(PACK);
    lab.success(["unpack", "wire", pin.trim(), "dest"]);
    assert_eq!(fs::read(lab.path("dest/src/main.js")).unwrap(), text);
    fs::write(lab.path("dest/src/main.js"), "").unwrap();
    let pin = lab.success(["pack", "dest", "refs", "empty"]);
    lab.success(["unpack", "empty", pin.trim(), "again"]);
    assert!(fs::read(lab.path("again/src/main.js")).unwrap().is_empty());
}

#[test]
fn refuses_symlink_components_and_shared_inodes() {
    let lab = Lab::new();
    lab.wire();
    symlink("tree", lab.path("alias")).unwrap();
    lab.deny(["pack", "alias", "refs", "second"]);
    symlink("refs", lab.path("alias-refs")).unwrap();
    lab.deny(["pack", "tree", "alias-refs", "second"]);
    symlink("wire", lab.path("alias-wire")).unwrap();
    lab.deny(["unpack", "alias-wire", PIN, "dest"]);
    lab.deny(["unpack", "wire", PIN, "alias/dest"]);
    fs::remove_file(lab.path("wire")).unwrap();
    fs::rename(lab.path("tree/src"), lab.path("private")).unwrap();
    symlink("../private", lab.path("tree/src")).unwrap();
    lab.deny_pack();
    fs::remove_file(lab.path("tree/src")).unwrap();
    fs::create_dir(lab.path("tree/src")).unwrap();
    let source = lab.path("tree/src/main.js");
    symlink("../../private/main.js", &source).unwrap();
    lab.deny_pack();
    fs::remove_file(&source).unwrap();
    fs::hard_link(lab.path("private/main.js"), &source).unwrap();
    lab.deny_pack();
}

#[test]
fn publishing_never_replaces_files_links_or_even_empty_directories() {
    let lab = Lab::new();
    let wire = lab.wire();
    fs::write(lab.path("tree/src/main.js"), "changed").unwrap();
    lab.deny(PACK);
    assert_eq!(fs::read_to_string(lab.path("wire")).unwrap(), wire);
    let dest = lab.path("dest");
    fs::create_dir(&dest).unwrap();
    lab.deny(UNPACK);
    assert!(fs::read_dir(&dest).unwrap().next().is_none());
    fs::remove_dir(&dest).unwrap();
    symlink("missing", &dest).unwrap();
    lab.deny(UNPACK);
    assert!(dest.is_symlink());
    assert!(!lab.path("missing").exists());
    // Only tree, refs, wire and the pre-existing link remain after staging.
    assert_eq!(fs::read_dir(lab.0.path()).unwrap().count(), 4);
}
