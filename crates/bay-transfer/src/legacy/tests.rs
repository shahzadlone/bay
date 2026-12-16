use std::io::Cursor;

use sha2::{Digest, Sha256};

use super::{go_arch, verify};
use crate::stream::{Reader, Sealer, Version};
use crate::{Error, Inventory, Result};

fn manifest() -> String {
    let image = format!("{:x}", Sha256::digest(b"base"));
    let disk = format!("{:x}", Sha256::digest(b"disk"));
    let project = format!(
        r#"{{"id":"alpha","generation":3,"image":"{image}","disk_snapshot":"{disk}","memory_mib":768,"cpus":1,"guest_cwd":"/work/repo","entry_kind":"shell"}}"#
    );
    let second = project.replace("alpha", "bravo");
    let arch = go_arch();
    format!(
        r#"{{"version":1,"source_owner":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","architecture":"{arch}","snapshot_format":"microsandbox/0.8.4:file-disk","root_disk_mib":2048,"restore_network":"off","projects":[{project},{second}],"objects":[{{"kind":"I","bytes":4,"sha256":"{image}"}},{{"kind":"S","bytes":4,"sha256":"{disk}"}}]}}"#
    )
}

fn check(metadata: &str, trailing: &[u8]) -> Result<Inventory> {
    let mut bytes = Vec::new();
    let key = [17; 32];
    let mut stream = Sealer::new(&mut bytes, &key, Version::Legacy)?;
    for (tag, body) in [
        (b'I', b"base".as_slice()),
        (b'S', b"disk"),
        (b'M', metadata.as_bytes()),
    ] {
        stream.write(&[tag])?;
        stream.write(&(body.len() as u64).to_be_bytes())?;
        stream.write(body)?;
    }
    stream.write(trailing)?;
    stream.finish()?;
    verify(Reader::new(&mut Cursor::new(bytes), &key)?)
}

#[test]
fn legacy_inventory_checks_payloads_and_canonical_encoding() -> Result<()> {
    let meta = manifest();
    assert_eq!(
        serde_json::to_string(&check(&meta, b"")?)?,
        r#"{"kind":"backup","projects":["alpha","bravo"]}"#
    );
    assert!(matches!(
        check(&meta.replace("\"bytes\":4", "\"bytes\":3"), b""),
        Err(Error::Inventory)
    ));
    assert!(matches!(check(&meta, b"extra"), Err(Error::Trailing)));
    for invalid in [
        format!("{meta}\n"),
        meta.replace("bravo", "alpha"),
        meta.replace("alpha", "../bad"),
        meta.replace("\"off\"", "\"balanced\""),
        meta.replace("\"cpus\":1", "\"cpus\":17"),
        meta.replace("\"cpus\":1", "\"cpus\":1,\"cpus\":1"),
        meta.replace("\"guest_cwd\"", "\"disk_gib\":3,\"guest_cwd\""),
        meta.replace("/work/repo", "/work/repo/../home"),
        meta.replace(
            "\"entry_kind\"",
            "\"public_remote\":\"https://user@example.org/r\",\"entry_kind\"",
        ),
        meta.replace(
            "\"shell\"",
            "\"omp\",\"conversations\":{\"pi\":\"--session\"}",
        ),
        meta.replace(
            "\"shell\"",
            "\"omp\",\"entry_cwds\":{\"omp\":\"/work/repo/other\"}",
        ),
        meta.replace("\"shell\"", "\"shell\",\"authority\":true"),
    ] {
        assert!(check(&invalid, b"").is_err());
    }
    Ok(())
}
