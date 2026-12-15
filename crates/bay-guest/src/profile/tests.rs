use super::*;

const ONE: &[u8] = br#"{"version":1,"files":[{"from":"rc","to":".vimrc","mode":"managed","text":"old\u003c\u0026\u003e"},{"from":"prefs","to":"dir/prefs","mode":"seed","text":"initial"}]}"#;
const TWO: &[u8] = br#"{"version":1,"files":[{"from":"rc","to":".vimrc","mode":"managed","text":"new"},{"from":"prefs","to":"dir/prefs","mode":"seed","text":"upstream"},{"from":"skill","to":"new/skill","mode":"managed","text":"added"}]}"#;

#[test]
fn canonical_digest_and_drift_fence_the_active_pointer() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    assert!(apply(home, Some(&digest(TWO)), ONE).is_err());
    for invalid in [
        r#"{"version":1, "files":[]}"#,
        r#"{"version":1,"files":[{"from":"a","to":".bay/config","mode":"seed","text":""}]}"#,
        r#"{"version":1,"files":[{"from":"a","to":"b","mode":"managed","text":"password=synthetic"}]}"#,
        r#"{"version":1,"files":[{"from":"a","to":"../outside","mode":"seed","text":""}]}"#,
    ] {
        assert!(apply(home, None, invalid.as_bytes()).is_err());
    }
    assert!(!home.join(STATE).try_exists()?);
    apply(home, Some(&digest(ONE)), ONE)?;
    assert_eq!(fs::read(home.join(".vimrc"))?, b"old<&>");
    let outside = tempfile::tempdir()?;
    symlink(outside.path(), home.join("new"))?;
    assert!(apply(home, None, TWO).is_err());
    assert_eq!(fs::read(home.join(".vimrc"))?, b"old<&>");
    assert!(!outside.path().join("skill").try_exists()?);
    fs::remove_file(home.join("new"))?;
    fs::remove_file(home.join(".vimrc"))?;
    fs::write(home.join(".vimrc"), b"private")?;
    assert!(apply(home, None, TWO).is_err());
    assert_eq!(fs::read(home.join(".vimrc"))?, b"private");
    Ok(())
}

#[test]
fn upgrades_and_rollback_never_overwrite_or_recreate_private_seeds() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    apply(home, None, ONE)?;
    assert_eq!(fs::read(home.join("dir/prefs"))?, b"initial");
    fs::write(home.join("dir/prefs"), "private")?;
    apply(home, None, TWO)?;
    assert_eq!(fs::read(home.join("dir/prefs"))?, b"private");
    assert_eq!(fs::read(home.join(".vimrc"))?, b"new");
    assert_eq!(fs::read(home.join("new/skill"))?, b"added");
    fs::remove_file(home.join("dir/prefs"))?;
    apply(home, None, ONE)?;
    assert_eq!(fs::read(home.join(".vimrc"))?, b"old<&>");
    assert!(!home.join("dir/prefs").try_exists()?);
    assert!(optional(home.join("new/skill").symlink_metadata())?.is_none());
    Ok(())
}

#[test]
fn replay_completes_interrupted_activation_before_another_request() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let state = Dir::absolute(&home.join(STATE), true)?;
    let id = digest(ONE);
    stage(&state, &id, ONE, &parse(ONE)?)?;
    state.replace("pending", format!("\n{id}").as_bytes(), 0o600)?;
    symlink(managed_link(".vimrc"), home.join(".vimrc"))?;
    apply(home, None, TWO)?;
    assert_eq!(fs::read(home.join("dir/prefs"))?, b"initial");
    assert_eq!(fs::read(home.join(".vimrc"))?, b"new");
    assert!(!state.path().join("pending").try_exists()?);
    Ok(())
}
