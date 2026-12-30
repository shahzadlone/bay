mod transfer;

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::{
    import, keygen, storage,
    stream::{Sealer, Version},
    verify,
};

// A key holder can author arbitrary entries, even with matching payload hashes
// and a valid authentication tag. Build records without the capture guards.
struct Builder {
    body: Vec<u8>,
    catalog: Catalog,
}

impl Builder {
    fn new() -> Result<Self> {
        Self::for_id(Uuid::new_v4())
    }

    fn for_id(id: Uuid) -> Result<Self> {
        let mut body = id.as_bytes().to_vec();
        body.push(0);
        let mut builder = Self {
            body,
            catalog: Catalog::new(id, false)?,
        };
        let config = portable(
            format!("id = '{id}'\nschema = 1\n[workspace]\nmode = 'copy'\n").as_bytes(),
            &builder.catalog,
            false,
        )?;
        builder.record(b'F', b"bay.toml", &config);
        builder.record(b'F', b"bay.lock", &config);
        builder.record(b'D', b"project", b"");
        Ok(builder)
    }

    fn record(&mut self, kind: u8, name: &[u8], data: &[u8]) {
        let mode = match kind {
            b'D' => 0o700,
            b'L' => 0o777,
            _ => 0o600,
        };
        let node = Node {
            kind,
            attributes: Attributes {
                mode,
                seconds: 1_700_000_000,
                nanos: 0,
            },
            size: data.len() as u64,
            links: u32::from(kind == b'F'),
        };
        let header = node.header(name.len() as u8);
        self.body.extend_from_slice(&header);
        self.body.extend_from_slice(name);
        self.catalog.hash.update(header);
        self.catalog.hash.update(name);
        self.catalog.entries += 1;
        if kind != b'D' {
            self.body.extend_from_slice(data);
            let hash = Sha256::digest(data);
            self.body.extend_from_slice(&hash);
            self.catalog.hash.update(hash);
            self.catalog.bytes += node.size;
        }
    }

    fn plaintext(mut self, wrong_inventory: bool) -> Result<Vec<u8>> {
        for name in [b"home".as_slice(), b"history"] {
            self.body.push(b'E');
            self.catalog.hash.update(b"E");
            self.record(b'D', name, b"");
        }
        self.body.push(b'E');
        self.catalog.hash.update(b"E");
        if wrong_inventory {
            self.catalog.bytes += 1;
        }
        let manifest = self.catalog.manifest()?;
        self.body.push(b'M');
        self.body
            .extend_from_slice(&(manifest.len() as u32).to_be_bytes());
        self.body.extend_from_slice(&manifest);
        Ok(self.body)
    }

    fn finish(self, key: &[u8; 32], wrong_inventory: bool) -> Result<Vec<u8>> {
        let mut wire = Vec::new();
        let mut sealer = Sealer::new(&mut wire, key, Version::Workspace)?;
        sealer.write(&self.plaintext(wrong_inventory)?)?;
        sealer.finish()?;
        Ok(wire)
    }
}

#[test]
fn incremental_rechecks_target_identity_and_inventory_even_with_valid_tags() -> Result<()> {
    let tmp = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let root = tmp.path().join("absent-registry");
    let key_path = tmp.path().join("key");
    keygen(&root, &key_path)?;
    let key = storage::key(&key_path)?;
    let base = tmp.path().join("base");
    let delta = tmp.path().join("delta");
    let out = tmp.path().join("full");
    let id = Uuid::new_v4();
    let wire = Builder::for_id(id)?.finish(&key, false)?;
    fs::write(&base, &wire)?;
    let mut unsafe_tree = Builder::for_id(id)?;
    unsafe_tree.record(b'F', b"../../outside", b"unsafe");
    for (body, wrong_digest) in [
        (Builder::new()?.plaintext(false)?, false),
        (unsafe_tree.plaintext(false)?, false),
        (Builder::for_id(id)?.plaintext(true)?, false),
        (Builder::for_id(id)?.plaintext(false)?, true),
    ] {
        let mut file = fs::File::create(&delta)?;
        let mut recipe = Sealer::new(&mut file, &key, Version::Incremental)?;
        recipe.write(&Sha256::digest(&wire))?;
        recipe.write(&(body.len() as u32).to_be_bytes())?;
        recipe.write(&body)?;
        recipe.write(&0u32.to_be_bytes())?;
        let mut digest = Sha256::digest(&body);
        digest[0] ^= u8::from(wrong_digest);
        recipe.write(&digest)?;
        recipe.finish()?;
        assert!(
            crate::materialize_incremental(&root, &key_path, &base, &delta, &out, None, true)
                .is_err()
        );
        assert!(crate::preview_incremental(&root, &key_path, &base, &delta, &out, None).is_err());
        assert!(!out.exists() && !root.exists() && !tmp.path().join("outside").exists());
    }
    Ok(())
}

#[test]
fn no_path_escape_duplicate_or_bad_inventory_even_for_authenticated_input() -> Result<()> {
    let tmp = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let root = tmp.path().join("absent-registry");
    let key_path = tmp.path().join("private");
    keygen(&root, &key_path)?;
    let key = storage::key(&key_path)?;
    let archive = tmp.path().join("archive");
    let out = tmp.path().join("review");
    let escape = tmp.path().join("outside");
    let mut valid = Builder::new()?;
    valid.record(b'F', b"safe", b"normal file");
    fs::write(&archive, valid.finish(&key, false)?)?;
    assert_eq!(verify(&key_path, &archive)?.kind, "backup");
    let admin = tmp.path().join(".GiT");
    assert!(matches!(
        import(&root, &key_path, &archive, &admin),
        Err(Error::GitDestination)
    ));
    assert!(!admin.exists());
    fs::create_dir(&admin)?;
    let alias = tmp.path().join("alias");
    std::os::unix::fs::symlink(&admin, &alias)?;
    for dest in [admin.join("review/."), alias.join("review")] {
        assert!(matches!(
            import(&root, &key_path, &archive, &dest),
            Err(Error::GitDestination)
        ));
    }
    assert!(fs::read_dir(admin)?.next().is_none());
    for (kind, name, body) in [
        (b'F', b"../../outside".as_slice(), b"untrusted".as_slice()),
        (b'F', b"/outside", b"untrusted"),
        (b'L', b"symlink", b"../../outside"),
        (b'L', b"symlink", b"/etc"),
        (b'F', b"same", b"replacement"),
        (b'F', b"valid", b"incorrect inventory"),
    ] {
        let mut forged = Builder::new()?;
        if name == b"same" {
            forged.record(b'F', name, b"original");
        }
        forged.record(kind, name, body);
        fs::write(&archive, forged.finish(&key, name == b"valid")?)?;
        assert!(verify(&key_path, &archive).is_err());
        assert!(import(&root, &key_path, &archive, &out).is_err());
        assert!(!out.exists() && !escape.exists() && !root.exists());
    }
    Ok(())
}
