use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use sha2::{Digest, Sha256};

fn ok(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    ok(Command::new("/usr/bin/git").current_dir(dir).env_clear().env("PATH", "/usr/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Lab").env("GIT_COMMITTER_NAME", "Lab")
        .env("GIT_AUTHOR_EMAIL", "lab@example.invalid").env("GIT_COMMITTER_EMAIL", "lab@example.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000").env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .args(args).output().unwrap())
}

fn tool(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bay-git-profile")).current_dir(dir).args(args).output().unwrap()
}

fn fixture(root: &Path, format: &str) {
    fs::create_dir(root).unwrap();
    git(root, &["init", "--template=", "-q", "-b", "main", format]);
    for (name, data) in [(".gitignore", "ignored\n"), ("note", "base\n"), ("run", "run"), ("missing", "y"), ("empty", ""), ("remove", "x"), ("old", "move")] {
        fs::write(root.join(name), data).unwrap();
    }
    fs::write(root.join(OsStr::from_bytes(b"raw-\xff\n\t")), b"raw").unwrap();
    fs::write(root.join("data"), b"\0\xff").unwrap();
    fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("note", root.join("link")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "root"]);
    git(root, &["tag", "-a", "v1", "-m", "one"]);
    git(root, &["switch", "-qc", "side"]);
    fs::write(root.join("side"), "side").unwrap();
    git(root, &["add", "side"]);
    git(root, &["commit", "-qm", "side"]);
    git(root, &["switch", "-q", "main"]);
    fs::write(root.join("note"), "head\n").unwrap();
    git(root, &["commit", "-qam", "main"]);
    git(root, &["merge", "--no-ff", "side", "-m", "merge"]);
    git(root, &["tag", "latest"]);
    git(root, &["pack-refs", "--all"]);
    fs::write(root.join("note"), "index\n").unwrap();
    fs::write(root.join("data"), b"\x00\xffstage").unwrap();
    fs::remove_file(root.join("remove")).unwrap();
    fs::rename(root.join("old"), root.join("new")).unwrap();
    git(root, &["add", "-A"]);
    fs::write(root.join("note"), "work\n").unwrap();
    fs::write(root.join("data"), b"\x00\xffwork").unwrap();
    fs::remove_file(root.join("missing")).unwrap();
    fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o644)).unwrap();
    fs::remove_file(root.join("link")).unwrap();
    symlink("data", root.join("link")).unwrap();
    fs::write(root.join("ignored"), b"hidden").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/u"), b"outside").unwrap();
}

fn files(root: &Path, dir: &Path) -> Vec<(Vec<u8>, u32, Vec<u8>)> {
    let mut out = Vec::new();
    for node in fs::read_dir(dir).unwrap() {
        let p = node.unwrap().path();
        if p == root.join(".git") { continue; }
        let meta = p.symlink_metadata().unwrap();
        if meta.is_dir() {
            out.extend(files(root, &p));
        } else {
            let data = if meta.is_symlink() { fs::read_link(&p).unwrap().as_os_str().as_bytes().to_vec() } else { fs::read(&p).unwrap() };
            out.push((p.strip_prefix(root).unwrap().as_os_str().as_bytes().to_vec(), meta.permissions().mode(), data));
        }
    }
    out.sort();
    out
}

#[test]
fn many_staged_deletions_of_one_blob_are_counted_without_rejecting_the_inventory() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = root.join("src");
    fs::create_dir(&src).unwrap();
    git(&src, &["init", "--template=", "-q", "-b", "main"]);
    fs::write(src.join("seed"), b"repeat").unwrap();
    let oid = String::from_utf8(git(&src, &["hash-object", "-w", "seed"])).unwrap();
    let mut input = tempfile::tempfile().unwrap();
    for i in 0..16385 {
        writeln!(input, "100644 {}\titem{i:05}", oid.trim()).unwrap();
    }
    std::io::Seek::rewind(&mut input).unwrap();
    ok(Command::new("/usr/bin/git").current_dir(&src).env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["update-index", "--index-info"]).stdin(input).output().unwrap());
    git(&src, &["commit", "-qm", "many"]);
    git(&src, &["read-tree", "--empty"]);
    let pin = String::from_utf8(ok(tool(root, &["capture", "workspace", "src", "saved"]))).unwrap();
    let result = ok(tool(root, &["inspect", "saved", pin.trim(), "dest"]));
    let detail: Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(detail["pending"]["staged_total"], 16385);
    assert_eq!(detail["pending"]["staged_truncated"], true);
    assert_eq!(detail["pending"]["staged_hex"].as_array().unwrap().len(), 8192);
    assert_eq!(detail["pending"]["unstaged_hex"], serde_json::json!([]));
    ok(tool(root, &["restore", "saved", pin.trim(), "dest"]));
    let dest = root.join("dest");
    assert!(git(&dest, &["ls-files", "-z"]).is_empty());
    git(&dest, &["fsck", "--strict", "--full"]);
    ok(tool(root, &["compare", "saved", pin.trim(), "dest"]));
}

#[test]
fn inspect_preserves_raw_paths_and_distinguishes_link_type_from_contents() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = root.join("src");
    fixture(&src, "--object-format=sha256");
    let raw = b"raw-\xff\n\t";
    fs::write(src.join(OsStr::from_bytes(raw)), b"changed").unwrap();
    fs::remove_file(src.join("link")).unwrap();
    fs::write(src.join("link"), b"note").unwrap();
    let pin = String::from_utf8(ok(tool(root, &["capture", "workspace", "src", "saved"]))).unwrap();
    fs::remove_dir_all(src).unwrap();
    let result = ok(tool(root, &["inspect", "saved", pin.trim(), "dest"]));
    let detail: Value = serde_json::from_slice(&result).unwrap();
    let expected = [b"data".as_slice(), b"link", b"missing", b"note", raw, b"run"].map(hex::encode);
    assert_eq!(detail["pending"]["unstaged_hex"], serde_json::json!(expected));
    assert!(!root.join("dest").exists());
}

#[test]
fn selected_history_and_dirty_state() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let src = d.join("src");
    fixture(&src, "--object-format=sha1");
    let commands: &[&[&str]] = &[
        &["symbolic-ref", "HEAD"], &["show-ref", "--dereference"], &["rev-list", "--all", "--parents"], &["ls-tree", "-rz", "HEAD"],
        &["ls-files", "-sz"], &["status", "--porcelain=v1", "-zuall"], &["diff", "--cached", "--binary"], &["diff", "--binary"],
    ];
    let before: Vec<_> = commands.iter().map(|args| git(&src, args)).collect();
    let paths = files(&src, &src);
    git(&src, &["config", "core.fsmonitor", "touch ../executed"]);
    let mut args = vec!["capture", "repository", "src", "repo", "--ref", "refs/heads/side", "--ref", "refs/tags/v1", "--ref", "refs/tags/latest"];
    let repo = String::from_utf8(ok(tool(d, &args))).unwrap();
    args[1] = "workspace";
    args[3] = "work";
    args.extend(["--untracked", "sub/u", "--ignored", "ignored"]);
    let work = String::from_utf8(ok(tool(d, &args))).unwrap();
    assert!(!d.join("executed").exists());
    fs::remove_dir_all(&src).unwrap();
    for (file, pin, target, count) in [("repo", repo.trim(), "clean", 4), ("work", work.trim(), "dirty", 8)] {
        let detail: Value = serde_json::from_slice(&ok(tool(d, &["inspect", file, pin, target]))).unwrap();
        assert_eq!(detail["objects"].as_array().unwrap().iter().filter(|o| o["index_only"] == true).count(), if count == 4 {0} else {2});
        if count == 4 {
            assert_eq!(detail.get("pending"), Some(&Value::Null));
        } else {
            assert_eq!(detail["pending"], serde_json::json!({
                "staged_total": 5, "staged_truncated": false,
                "staged_hex": (["data", "new", "note", "old", "remove"].map(hex::encode)),
                "unstaged_hex": (["data", "link", "missing", "note", "run"].map(hex::encode))
            }));
        }
        let dest = d.join(target);
        assert!(!dest.exists());
        ok(tool(d, &["restore", file, pin, target]));
        git(&dest, &["fsck", "--full", "--strict"]);
        for (n, cmd) in commands[..count].iter().enumerate() {
            assert_eq!(git(&dest, cmd), before[n], "{cmd:?}");
        }
        if count == 8 { assert_eq!(files(&dest, &dest), paths); } else { assert!(git(&dest, &["status", "--porcelain"]).is_empty()); }
        assert!(!tool(d, &["restore", file, pin, target]).status.success());
        let compare = || tool(d, &["compare", file, pin, target]);
        let restored = || tool(d, &["compare", file, pin, target, "--restored"]);
        let index = fs::read(dest.join(".git/index")).unwrap();
        let strict: Value = serde_json::from_slice(&ok(restored())).unwrap();
        assert_eq!(strict["working_state_compared"], true);
        assert_eq!(strict["restored_files"], files(&dest, &dest).len());
        assert_eq!(strict["restored_refs"], 4);
        for dir in std::iter::once(dest.clone()).chain((count == 8).then(|| dest.join("sub"))) {
            assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o7777, 0o700);
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
            ok(compare());
            let mismatch = restored();
            assert!(!mismatch.status.success() && mismatch.stdout.is_empty());
            assert!(String::from_utf8_lossy(&mismatch.stderr).contains("changed restored directory permissions"));
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            ok(restored());
        }
        git(&dest, &["branch", "topic/extra"]);
        ok(compare());
        let extra = restored();
        assert!(!extra.status.success() && extra.stdout.is_empty());
        git(&dest, &["pack-refs", "--all"]);
        ok(compare());
        let extra = restored();
        assert!(!extra.status.success() && extra.stdout.is_empty());
        git(&dest, &["branch", "-D", "topic/extra"]);
        ok(restored());
        git(&dest, &["update-ref", "refs/remotes/origin/extra", "HEAD"]);
        ok(compare());
        assert!(!restored().status.success());
        git(&dest, &["update-ref", "-d", "refs/remotes/origin/extra"]);
        ok(restored());
        let report: Value = serde_json::from_slice(&ok(compare())).unwrap();
        assert_eq!(report["working_state_compared"], count == 8);
        assert_eq!(report["selected_refs"], 4);
        assert!(!report.to_string().contains("note"));
        assert_eq!(fs::read(dest.join(".git/index")).unwrap(), index);
        fs::write(dest.join("unselected"), "not captured").unwrap();
        ok(compare());
        let extra = restored();
        assert!(!extra.status.success() && extra.stdout.is_empty());
        fs::remove_file(dest.join("unselected")).unwrap();
        fs::create_dir(dest.join("unexpected")).unwrap();
        assert!(!restored().status.success());
        fs::remove_dir(dest.join("unexpected")).unwrap();
        ok(restored());
        if count == 8 {
            let unexpected = dest.join("sub/.gitignore");
            fs::write(&unexpected, b"u\n").unwrap();
            let mismatch = restored();
            assert!(String::from_utf8_lossy(&mismatch.stderr).contains("unexpected path in restored checkout"));
            fs::remove_file(unexpected).unwrap();
            fs::write(dest.join("missing"), b"").unwrap();
            assert!(!restored().status.success());
            fs::remove_file(dest.join("missing")).unwrap();
            for name in ["note", "ignored", "sub/u"] {
                let path = dest.join(name);
                let data = fs::read(&path).unwrap();
                fs::write(&path, b"new").unwrap();
                let mismatch = compare();
                assert!(!mismatch.status.success() && mismatch.stdout.is_empty());
                assert_eq!(fs::read(&path).unwrap(), b"new");
                fs::write(path, data).unwrap();
            }
            ok(compare());
            git(&dest, &["add", "note"]);
            assert!(!compare().status.success());
            fs::write(dest.join("added"), b"private").unwrap();
            git(&dest, &["add", "added"]);
            fs::hard_link(dest.join("added"), d.join("alias")).unwrap();
            let mismatch = restored();
            assert!(String::from_utf8_lossy(&mismatch.stderr).contains("restored index differs from Workspace"));
        } else {
            fs::remove_file(dest.join("empty")).unwrap();
            assert!(!restored().status.success());
            fs::write(dest.join("empty"), b"").unwrap();
            fs::set_permissions(dest.join("empty"), fs::Permissions::from_mode(0o644)).unwrap();
            let run = dest.join("run");
            fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
            assert!(!restored().status.success());
            fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
            let link = dest.join("link");
            fs::remove_file(&link).unwrap();
            fs::write(&link, "note").unwrap();
            assert!(!restored().status.success());
            fs::remove_file(&link).unwrap();
            symlink("note", link).unwrap();
            ok(restored());
            fs::write(dest.join("note"), b"new").unwrap();
            assert!(!restored().status.success());
            git(&dest, &["add", "note"]);
            fs::write(dest.join("note"), b"head\n").unwrap();
            let mismatch = restored();
            assert!(String::from_utf8_lossy(&mismatch.stderr).contains("restored index differs from HEAD"));
            ok(compare());
            git(&dest, &["tag", "-d", "v1"]);
            assert!(!compare().status.success());
        }
    }
}

#[test]
fn checkout_budget_counts_repeated_blobs_links_deletions_and_selected_extras() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = root.join("src");
    fs::create_dir(&src).unwrap();
    git(&src, &["init", "--template=", "-q", "-b", "main"]);
    for name in ["a", "b"] {
        fs::write(src.join(name), b"base").unwrap();
    }
    symlink("a", src.join("link")).unwrap();
    git(&src, &["add", "-A"]);
    git(&src, &["commit", "-qm", "root"]);
    fs::remove_file(src.join("b")).unwrap();
    fs::write(src.join("other"), b"\0\xff").unwrap();
    for (profile, size) in [("repository", 9u64), ("workspace", 7)] {
        let mut args = vec!["capture", profile, "src", profile];
        if profile == "workspace" { args.extend(["--untracked", "other"]); }
        let pin = String::from_utf8(ok(tool(root, &args))).unwrap();
        let target = format!("out-{profile}");
        let preview = ok(tool(root, &["inspect", profile, pin.trim(), &target]));
        let detail: Value = serde_json::from_slice(&preview).unwrap();
        assert_eq!(detail["checkout_bytes"], size);
        assert_eq!(detail["inventory_bytes"], root.join(profile).metadata().unwrap().len());
        let restore = |value: &str| tool(root, &["restore", profile, pin.trim(), &target, "--max-checkout-bytes", value]);
        for value in ["-1", "+10", "18446744073709551616", "0", &(size - 1).to_string()] {
            assert!(!restore(value).status.success());
            assert!(!root.join(&target).exists());
        }
        ok(restore(&size.to_string()));
        let restored: usize = files(&root.join(&target), &root.join(&target)).iter().map(|row| row.2.len()).sum();
        assert_eq!(restored as u64, size);
    }
    fs::remove_file(src.join("link")).unwrap();
    fs::write(src.join("a"), b"").unwrap();
    let pin = String::from_utf8(ok(tool(root, &["capture", "workspace", "src", "zero"]))).unwrap();
    ok(tool(root, &["restore", "zero", pin.trim(), "out-zero", "--max-checkout-bytes", "0"]));
    assert_eq!(fs::read(root.join("out-zero/a")).unwrap(), b"");
    assert!(!root.join("out-zero/link").is_symlink());
    assert!(!root.join("out-zero/other").exists());
}

#[test]
fn checkout_entries_include_shared_parents_once_even_for_empty_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = root.join("src");
    fs::create_dir_all(src.join("d/a")).unwrap();
    fs::create_dir_all(src.join("d/ab")).unwrap();
    git(&src, &["init", "--template=", "-q", "-b", "main"]);
    for path in ["d/a/first", "d/a/middle", "d/a/third", "d/ab/file"] {
        fs::write(src.join(path), []).unwrap();
    }
    git(&src, &["add", "-A"]);
    git(&src, &["commit", "-qm", "root"]);
    for path in ["d/a/middle", "d/ab/file"] { fs::remove_file(src.join(path)).unwrap(); }
    symlink("first", src.join("d/a/link")).unwrap();
    for (profile, count, bytes) in [("repository", 7u64, "0"), ("workspace", 5, "5")] {
        let mut args = vec!["capture", profile, "src", profile];
        if profile == "workspace" { args.extend(["--untracked", "d/a/link"]); }
        let pin = String::from_utf8(ok(tool(root, &args))).unwrap();
        let preview = ok(tool(root, &["inspect", profile, pin.trim(), "dest"]));
        assert_eq!(serde_json::from_slice::<Value>(&preview).unwrap()["checkout_entries"], count);
        let restore = |opts: &[&str]| {
            let dest = if profile == "workspace" { "dirty" } else { "clean" };
            let mut args = vec!["restore", profile, pin.trim(), dest];
            args.extend_from_slice(opts);
            tool(root, &args)
        };
        let flag = "--max-checkout-entries";
        for value in ["-1", "", "+1", "18446744073709551616", &(count-1).to_string()] {
            assert!(!restore(&["--max-checkout-bytes", bytes, flag, value]).status.success());
        }
        assert!(!restore(&[flag, "8", flag, "9"]).status.success());
        assert!(!restore(&[flag]).status.success());
        ok(restore(&[flag, &count.to_string(), "--max-checkout-bytes", bytes]));
    }
    fs::remove_file(src.join("d/a/first")).unwrap();
    fs::remove_file(src.join("d/a/third")).unwrap();
    let pin = String::from_utf8(ok(tool(root, &["capture", "workspace", "src", "empty"]))).unwrap();
    ok(tool(root, &["restore", "empty", pin.trim(), "out", "--max-checkout-entries", "0"]));
    assert!(!root.join("out/d").exists());
}

#[test]
fn compare_uses_exact_selected_extra_bytes_after_source_loss() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let src = d.join("src");
    fixture(&src, "--object-format=sha256");
    let raw = OsStr::from_bytes(b"extra-\xff");
    fs::write(src.join(raw), b"selected").unwrap();
    let pin = String::from_utf8(ok(Command::new(env!("CARGO_BIN_EXE_bay-git-profile"))
        .current_dir(d).args(["capture", "workspace", "src", "work", "--untracked"])
        .arg(raw).output().unwrap())).unwrap();
    fs::remove_dir_all(src).unwrap();
    ok(tool(d, &["restore", "work", pin.trim(), "copy"]));
    let compare = || tool(d, &["compare", "work", pin.trim(), "copy"]);
    fs::write(d.join("copy").join(raw.to_string_lossy().as_ref()), b"selected").unwrap();
    ok(compare());
    fs::write(d.join("copy").join(raw), b"changed").unwrap();
    let mismatch = compare();
    assert!(!mismatch.status.success() && mismatch.stdout.is_empty());
}

#[test]
fn fixed_inventories_match_independent_reader_and_recover_without_source() {
    for (format, clean, dirty) in [
        ("sha1", "f749cd59b4ce9a99ec345cd4284c99d8c44d602de440d6ffd069ac5fa90db3e6", "431076ba8e7959265a2c69c8b3a6966f8a5c03464f2b6b7751b88e56227dda94"),
        ("sha256", "d4da92bb6cc26c2821b07e722a68b3070d0498b08ab43bc316cc8a2d9af0be8d", "c87629c0c2f7cf5e9bad9166eeb0f5d54441f8ce3ec5135221ba23dc653b387e"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let src = root.join("src");
        let name = OsStr::from_bytes(b"note-\xff");
        fs::create_dir(&src).unwrap();
        git(&src, &["init", "--template=", "-q", "-b", "main", &format!("--object-format={format}")]);
        let file = src.join(name);
        fs::write(&file, b"base\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        git(&src, &["add", "-A"]);
        git(&src, &["commit", "-qm", "root"]);
        git(&src, &["tag", "-a", "v1", "-m", "one"]);
        fs::write(&file, b"\0\xffstage").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        git(&src, &["add", "-A"]);
        let staged = git(&src, &["ls-files", "-sz"]);
        fs::write(&file, b"\0\xffwork").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let profiles = [("repository", clean), ("workspace", dirty)];
        for (profile, pin) in profiles {
            let bytes = ok(tool(root, &["capture", profile, "src", profile, "--ref", "refs/tags/v1"]));
            assert_eq!(bytes, format!("{pin}\n").as_bytes());
        }
        fs::remove_dir_all(src).unwrap();
        for (profile, pin) in profiles {
            let reader = |path: &str| Command::new("/usr/bin/python3")
                .arg("-I").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.py"))
                .args([format, profile, path]).current_dir(root).output().unwrap();
            assert_eq!(ok(reader(profile)), format!("{pin}\n").as_bytes());
            let target = format!("restored-{profile}");
            ok(tool(root, &["restore", profile, pin, &target]));
            let report: Value = serde_json::from_slice(&ok(tool(root, &["compare", profile, pin, &target]))).unwrap();
            assert_eq!(report["matches_selection"], true);
            assert!(!tool(root, &["compare", profile, "bad-pin", &target]).status.success());
            let repo = root.join(target);
            if profile == "workspace" {
                assert_eq!(git(&repo, &["ls-files", "-sz"]), staged);
                assert_eq!(fs::read(repo.join(name)).unwrap(), b"\0\xffwork");
                assert_eq!(fs::metadata(repo.join(name)).unwrap().permissions().mode() & 0o777, 0o640);
            } else {
                assert_eq!(fs::read(repo.join(name)).unwrap(), b"base\n");
                assert!(git(&repo, &["status", "--porcelain"]).is_empty());
            }
            let mut noncanonical = fs::read(root.join(profile)).unwrap();
            noncanonical.push(b'\n');
            let changed_pin = hex::encode(Sha256::digest(&noncanonical));
            fs::write(root.join("changed"), noncanonical).unwrap();
            assert!(!reader("changed").status.success());
            assert!(!tool(root, &["restore", "changed", &changed_pin, "bad"]).status.success());
            assert!(!root.join("bad").exists());
        }
    }
}

#[test]
fn publication_requires_an_exact_leaf_and_preserves_the_inventory_on_lost_output() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    fixture(&d.join("src"), "--object-format=sha1");
    let source = fs::File::open(d.join("src")).unwrap();
    source.set_modified(std::time::UNIX_EPOCH).unwrap();
    assert!(!tool(d, &["capture", "workspace", "src", "src/out"]).status.success());
    assert_eq!(source.metadata().unwrap().modified().unwrap(), std::time::UNIX_EPOCH);
    let args = ["capture", "workspace", "src", "./saved"];
    let blocked = fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_bay-git-profile")).current_dir(d)
        .args(args).stdout(blocked).output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8(result.stderr).unwrap().contains("inventory published"));
    let bytes = fs::read(d.join("saved")).unwrap();
    let pin = format!("{:x}", Sha256::digest(&bytes));
    assert!(!tool(d, &args).status.success());
    assert_eq!(fs::read(d.join("saved")).unwrap(), bytes);
    for target in ["unused/", "unused/.", "unused/./", "unused/.."] {
        for command in [["capture", "workspace", "src", target], ["inspect", "saved", &pin, target], ["restore", "saved", &pin, target]] {
            let refused = tool(d, &command);
            assert!(!refused.status.success() && refused.stdout.is_empty());
            assert!(!d.join("unused").exists());
        }
    }
    ok(tool(d, &["restore", "saved", &pin, "./recovered"]));
    assert_eq!(fs::read(d.join("recovered/note")).unwrap(), b"work\n");
}

#[test]
fn working_attributes_must_not_disappear_in_a_transfer() {
    use rustix::fs::{setxattr, XattrFlags};
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let src = d.join("src");
    fixture(&src, "--object-format=sha1");
    let attr = |p: &Path| setxattr(p, "user.bay", b"private-metadata", XattrFlags::empty()).unwrap();
    attr(&src.join("sub"));
    let rejected = tool(d, &["capture", "workspace", "src", "extra", "--untracked", "sub/u"]);
    assert!(!rejected.status.success() && !d.join("extra").exists());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("extended attributes"));
    let pin = String::from_utf8(ok(tool(d, &["capture", "workspace", "src", "work"]))).unwrap();
    attr(&src.join("note"));
    let rejected = tool(d, &["capture", "workspace", "src", "dirty"]);
    assert!(!rejected.status.success() && !d.join("dirty").exists());
    assert!(!String::from_utf8_lossy(&rejected.stderr).contains("private-metadata"));
    assert!(!tool(d, &["compare", "work", pin.trim(), "src"]).status.success());
    let repo = String::from_utf8(ok(tool(d, &["capture", "repository", "src", "history"]))).unwrap();
    ok(tool(d, &["restore", "history", repo.trim(), "checkout"]));
    attr(&d.join("checkout/note"));
    ok(tool(d, &["compare", "history", repo.trim(), "checkout"]));
    assert!(!tool(d, &["compare", "history", repo.trim(), "checkout", "--restored"]).status.success());
}

#[test]
fn fail_closed_before_publication() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let src = d.join("src");
    fixture(&src, "--object-format=sha256");
    let capture = ["capture", "workspace", "src", "out"];
    assert!(!tool(d, &["capture", "workspace", "src", "out", "--untracked", "ignored"]).status.success());
    let pin = String::from_utf8(ok(tool(d, &capture))).unwrap();
    ok(tool(d, &["restore", "out", pin.trim(), "selection"]));
    assert!(!d.join("selection/ignored").exists() && !d.join("selection/sub/u").exists());
    let bytes = fs::read(d.join("out")).unwrap();
    assert!(!tool(d, &["restore", "out", &"0".repeat(64), "bad"]).status.success());
    // Change a blob without changing its OID, retaining the exact wire order.
    let text = String::from_utf8(bytes).unwrap();
    let changed = text.replacen("686561640a", "686561640b", 1);
    assert_ne!(text, changed);
    fs::write(d.join("out"), &changed).unwrap();
    let changed_pin = hex::encode(Sha256::digest(&changed));
    assert!(!tool(d, &["restore", "out", &changed_pin, "bad"]).status.success());
    assert!(!d.join("bad").exists());
    fs::remove_file(d.join("out")).unwrap();
    fs::remove_file(src.join("link")).unwrap();
    symlink("../outside", src.join("link")).unwrap();
    assert!(!tool(d, &capture).status.success());
    fs::remove_file(src.join("link")).unwrap();
    fs::write(src.join(".git/shallow"), b"x").unwrap();
    assert!(!tool(d, &capture).status.success());
    fs::remove_file(src.join(".git/shallow")).unwrap();
    let oid = String::from_utf8(git(&src, &["rev-parse", "HEAD:note"])).unwrap();
    fs::remove_file(src.join(format!(".git/objects/{}/{}", &oid[..2], &oid.trim()[2..]))).unwrap();
    assert!(!tool(d, &capture).status.success());
    assert!(!d.join("out").exists());
}
