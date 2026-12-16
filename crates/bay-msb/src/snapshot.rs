//! Inspect MSB's boot-complete file-disk archive before native import. Never
//! extract a tar path; native Merkle verification runs in a separate MSB_HOME.
#[cfg(test)]
mod tests;

use crate::{Error, Result, image, inspect, require};
use bay_core::Project;
use serde::{Deserialize, de::IgnoredAny};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Read},
    path::Path,
};
use tar::{GnuExtSparseHeader, Header};

pub(super) const MAX_EXPANDED: u64 = 10 << 30;
const MAX_ARCHIVE: u64 = 8 << 30;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Descriptor {
    schema: String,
    scope: String,
    snapshot_id: String,
    parent: Option<String>,
    requires: Vec<IgnoredAny>,
    extensions: HashMap<String, IgnoredAny>,
    capture: Capture,
    image: Image,
    root_disk: Root,
    state: State,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    consistency: String,
    #[serde(rename = "created_at")]
    _created_at: String,
    #[serde(rename = "source_checkpoint")]
    _checkpoint: Option<String>,
    #[serde(rename = "source_lineage")]
    _lineage: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    reference: String,
    manifest_digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    layout: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    kind: String,
    filesystem: String,
    head: String,
    disk_format: String,
    virtual_size: u64,
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    layer_id: String,
    format: String,
    backing: Option<String>,
    virtual_size: u64,
    payload: Payload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    file_kind: String,
    integrity: Integrity,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Integrity {
    algorithm: String,
    root: String,
    leaf_size: u64,
    logical_size: u64,
}

#[derive(Deserialize)]
struct Archive {
    schema: String,
    head: String,
    completeness: String,
    members: [Member; 1],
    entries: Vec<Entry>,
    extensions: HashMap<String, IgnoredAny>,
    requires: [String; 1],
}

#[derive(Deserialize)]
struct Member {
    snapshot_id: String,
    descriptor_path: String,
    descriptor_digest: String,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    owner_snapshot: String,
    kind: String,
    included: bool,
    apparent_size: u64,
}

fn identifier(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|suffix| {
        suffix.len() == 32
            && suffix
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

impl Descriptor {
    fn files(&self, project: &Project) -> Result<HashMap<String, u64>> {
        let cap = u64::from(project.disk_size_gib()) << 30;
        let state = &self.state;
        require(
            self.schema == "microsandbox.snapshot/1"
                && self.scope == "file"
                && identifier(&self.snapshot_id, "snap_")
                && self
                    .parent
                    .as_ref()
                    .is_none_or(|id| identifier(id, "snap_"))
                && self.requires.is_empty()
                && self.extensions.is_empty()
                && self.capture.consistency == "crash-consistent"
                && self.image.reference == inspect::image_name(project)
                && self
                    .image
                    .manifest_digest
                    .strip_prefix("sha256:")
                    .is_some_and(bay_core::valid_digest)
                && self.root_disk.layout == "managed"
                && state.kind == "file"
                && state.filesystem == "ext4"
                && state.virtual_size == cap
                && (1..=64).contains(&state.layers.len()),
            "snapshot does not match the managed disk, base image or supported MSB format",
        )?;
        let mut files = HashMap::new();
        let mut ids = HashSet::new();
        let mut previous = None;
        for layer in &state.layers {
            let raw = previous.is_none();
            let check = &layer.payload.integrity;
            let name = format!("layers/{}.{}", layer.layer_id, layer.format);
            require(
                identifier(&layer.layer_id, "layer_")
                    && ids.insert(&layer.layer_id)
                    && layer.format == if raw { "raw" } else { "qcow2" }
                    && layer.backing.as_ref() == previous
                    && layer.virtual_size == cap
                    && layer.payload.file_kind == "regular"
                    && check.algorithm == "msb-file-merkle-blake3-v1"
                    && check
                        .root
                        .strip_prefix("blake3:")
                        .is_some_and(bay_core::valid_digest)
                    && check.leaf_size == 65536
                    && (1..=cap + (64 << 20)).contains(&check.logical_size)
                    && (!raw || check.logical_size == cap),
                "unexpected snapshot layer graph or integrity record",
            )?;
            files.insert(name, check.logical_size);
            previous = Some(&layer.layer_id);
        }
        require(
            previous == Some(&state.head)
                && state.layers.last().unwrap().format == state.disk_format,
            "invalid snapshot head",
        )?;
        Ok(files)
    }
}

// Read headers directly so neither a long-name extension nor a list of sparse
// extents can cause an unbounded allocation before the size/type checks.
fn header(input: &mut dyn Read) -> Result<Header> {
    let mut h = Header::new_old();
    input.read_exact(h.as_mut_bytes())?;
    let checksum = h.cksum()?;
    h.set_cksum();
    require(h.cksum()? == checksum, "bad snapshot tar checksum")?;
    Ok(h)
}

fn skip(input: &mut dyn Read, bytes: u64) -> Result<()> {
    require(
        io::copy(&mut input.take(bytes), &mut io::sink())? == bytes,
        "truncated snapshot tar",
    )
}

fn metadata(input: &mut dyn Read, h: &Header, max: u64) -> Result<Vec<u8>> {
    let n = h.entry_size()?;
    require(
        h.entry_type().is_file() && (1..=max).contains(&n),
        "invalid or oversized snapshot metadata",
    )?;
    let mut bytes = vec![0; n as usize];
    input.read_exact(&mut bytes)?;
    skip(input, n.next_multiple_of(512) - n)?;
    Ok(bytes)
}

fn payload(input: &mut dyn Read, h: &Header, size: u64) -> Result<()> {
    let encoded = h.entry_size()?;
    require(
        h.size()? == size && encoded <= size,
        "unexpected snapshot payload capacity",
    )?;
    if h.entry_type().is_gnu_sparse() {
        let mut more = h
            .as_gnu()
            .ok_or(Error::Refused("invalid sparse header"))?
            .is_extended();
        // Native import verifies the sparse ranges against the Merkle tree.
        while more {
            let mut extension = GnuExtSparseHeader::new();
            input.read_exact(extension.as_mut_bytes())?;
            more = extension.is_extended();
        }
    } else {
        require(h.entry_type().is_file(), "non-file snapshot payload")?;
    }
    skip(input, encoded.next_multiple_of(512))
}

fn inspect_tar(input: &mut dyn Read, p: &Project) -> Result<(String, u64)> {
    let h = header(input)?;
    let descriptor = metadata(input, &h, 1 << 20)?;
    let d: Descriptor = serde_json::from_slice(&descriptor)?;
    let mut files = d.files(p)?;
    let path = format!("snapshots/{}/snapshot.json", d.snapshot_id);
    require(
        h.path_bytes() == path.as_bytes(),
        "invalid snapshot descriptor path",
    )?;
    let mut seen = HashMap::new();
    let mut expanded = descriptor.len() as u64;
    while !files.is_empty() {
        let h = header(input)?;
        let name = h.path_bytes();
        let (name, size) = std::str::from_utf8(&name)
            .ok()
            .and_then(|name| files.remove_entry(name))
            .ok_or(Error::Refused("duplicate or unexpected snapshot member"))?;
        expanded += size;
        require(
            expanded <= MAX_EXPANDED,
            "snapshot exceeds expanded disk limit",
        )?;
        payload(input, &h, size)?;
        seen.insert(name, size);
    }
    let h = header(input)?;
    require(
        h.path_bytes() == b"archive.json".as_slice(),
        "missing snapshot archive manifest",
    )?;
    let bytes = metadata(input, &h, 8 << 20)?;
    expanded += bytes.len() as u64;
    let a: Archive = serde_json::from_slice(&bytes)?;
    let [member] = a.members;
    require(
        expanded <= MAX_EXPANDED
            && a.schema == "microsandbox.snapshot-archive/1"
            && a.head == d.snapshot_id
            && a.completeness == "boot-complete"
            && a.extensions.is_empty()
            && a.requires == ["msb-archive-member-blake3-v1"]
            && member.snapshot_id == d.snapshot_id
            && member.descriptor_path == path
            && member.descriptor_digest == format!("sha256:{:x}", Sha256::digest(&descriptor)),
        "inconsistent snapshot archive manifest",
    )?;
    seen.insert(path.clone(), descriptor.len() as u64);
    for entry in a.entries {
        let kind = if entry.path == path {
            "snapshot-descriptor"
        } else {
            "file-payload"
        };
        require(
            entry.included
                && entry.kind == kind
                && entry.owner_snapshot == d.snapshot_id
                && seen.remove(&entry.path) == Some(entry.apparent_size),
            "inconsistent snapshot inventory",
        )?;
    }
    let mut end = [0; 1024];
    input.read_exact(&mut end)?;
    require(
        seen.is_empty() && end == [0; 1024] && input.read(&mut [0])? == 0,
        "incomplete or trailing snapshot data",
    )?;
    Ok((d.image.manifest_digest, expanded))
}

pub(super) fn check(path: &Path, p: &Project) -> Result<(String, u64)> {
    let (file, _) = image::input(path, MAX_ARCHIVE)?;
    let mut decoder = zstd::Decoder::new(file)?;
    decoder.window_log_max(27)?;
    let mut tar = decoder.take(MAX_ARCHIVE + 1);
    let result = inspect_tar(&mut tar, p)?;
    require(tar.limit() != 0, "snapshot exceeds decompression limit")?;
    Ok(result)
}
