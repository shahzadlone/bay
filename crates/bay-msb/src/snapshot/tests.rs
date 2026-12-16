use super::*;
use serde_json::{Value, json};
use std::fs;

const CAP: u64 = 2 << 30;
const SNAP: &str = "snap_0102030405060708090a0b0c0d0e0f10";
const LAYER: &str = "layer_0102030405060708090a0b0c0d0e0f10";

fn descriptor(p: &Project) -> Value {
    json!({
        "schema":"microsandbox.snapshot/1", "scope":"file", "snapshot_id":SNAP,
        "requires":[], "extensions":{}, "capture":{
            "consistency":"crash-consistent", "created_at":"2026-02-01T00:00:00Z", "source_lineage":p.vm
        },
        "image":{"reference":inspect::image_name(p), "manifest_digest":format!("sha256:{}", "b".repeat(64))},
        "root_disk":{"layout":"managed"}, "state":{
            "kind":"file", "filesystem":"ext4", "disk_format":"raw", "virtual_size":CAP, "head":LAYER,
            "layers":[{"layer_id":LAYER,"backing":null,"format":"raw","virtual_size":CAP,
                "payload":{"file_kind":"regular","integrity":{"algorithm":"msb-file-merkle-blake3-v1",
                    "logical_size":CAP,"leaf_size":65536,"root":format!("blake3:{}", "c".repeat(64))}}
            }]
        }
    })
}

#[test]
fn rejects_foreign_images_unsafe_resources_and_incomplete_layer_graphs() -> Result<()> {
    let p = crate::tests::project();
    let check = |v| serde_json::from_value::<Descriptor>(v)?.files(&p);
    check(descriptor(&p))?;
    for (path, bad) in [
        ("/image/reference", json!("other:latest")),
        ("/state/virtual_size", json!(4_u64 << 30)),
        ("/state/head", json!("outside")),
        ("/state/layers/0/format", json!("qcow2")),
        ("/state/layers/0/backing", json!("/host/path")),
        ("/state/layers/0/payload/integrity/leaf_size", json!(1)),
        ("/extensions", json!({"mounts":["/host"]})),
    ] {
        let mut d = descriptor(&p);
        *d.pointer_mut(path).unwrap() = bad;
        assert!(check(d).is_err(), "{path}");
    }
    let mut d = descriptor(&p);
    d["network"] = json!({"enabled":true});
    assert!(check(d).is_err());
    Ok(())
}

fn json_file(tar: &mut tar::Builder<Vec<u8>>, name: &str, bytes: &[u8]) -> Result<()> {
    let mut h = Header::new_gnu();
    h.set_size(bytes.len() as u64);
    h.set_cksum();
    tar.append_data(&mut h, name, bytes)?;
    Ok(())
}

#[test]
fn requires_exact_boot_inventory_and_tar_termination_without_expanding_sparse_holes() -> Result<()>
{
    let p = crate::tests::project();
    let desc = serde_json::to_vec(&descriptor(&p))?;
    let path = format!("snapshots/{SNAP}/snapshot.json");
    let raw = format!("layers/{LAYER}.raw");
    let mut tar = tar::Builder::new(Vec::new());
    json_file(&mut tar, &path, &desc)?;
    let mut h = Header::new_gnu();
    h.set_entry_type(tar::EntryType::GNUSparse);
    h.set_size(0);
    let gnu = h.as_gnu_mut().unwrap();
    gnu.set_real_size(CAP);
    gnu.sparse[0].set_offset(CAP);
    gnu.sparse[0].set_length(0);
    tar.append_data(&mut h, &raw, io::empty())?;
    let digest = format!("sha256:{:x}", Sha256::digest(&desc));
    let manifest = json!({"schema":"microsandbox.snapshot-archive/1","head":SNAP,"completeness":"boot-complete",
        "requires":["msb-archive-member-blake3-v1"],"extensions":{},
        "members":[{"snapshot_id":SNAP,"descriptor_path":path,"descriptor_digest":digest}],
        "entries":[{"path":raw,"owner_snapshot":SNAP,"included":true,"kind":"file-payload","apparent_size":CAP},
                   {"path":path,"owner_snapshot":SNAP,"included":true,"kind":"snapshot-descriptor","apparent_size":desc.len()}]
    });
    json_file(&mut tar, "archive.json", &serde_json::to_vec(&manifest)?)?;
    let mut bytes = tar.into_inner()?;
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("disk.msb");
    fs::write(&file, zstd::encode_all(&bytes[..], 1)?)?;
    let (base, expanded) = check(&file, &p)?;
    assert_eq!(base, format!("sha256:{}", "b".repeat(64)));
    assert!(expanded > CAP);
    let mut wrong = p.clone();
    wrong.disk_gib = 4;
    assert!(check(&file, &wrong).is_err());
    bytes.push(1);
    assert!(inspect_tar(&mut &bytes[..], &p).is_err());
    bytes.pop();
    let at = bytes
        .windows(digest.len())
        .position(|w| w == digest.as_bytes())
        .unwrap();
    bytes[at] = b'X';
    assert!(inspect_tar(&mut &bytes[..], &p).is_err());
    Ok(())
}
