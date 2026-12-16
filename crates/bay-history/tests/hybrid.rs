use bay_history::{Result, materialize, save, usage};
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::time::Instant;
use uuid::Uuid;

// A small reproducible format probe, not a throughput threshold. Both versions
// must remain extractable, with the shared compressed source charged only once.
#[test]
fn shifted_binary_and_compressed_source_round_trip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = tmp.path().join(Uuid::new_v4().to_string());
    let project = ws.join("project");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&project)?;
    let source = b"pub fn next(x: u64) -> u64 { x.wrapping_add(1) }\n".repeat(8192);
    fs::write(project.join("lib.rs"), &source)?;
    let mut seed = 2026u32;
    let mut binary: Vec<u8> = (0..(2 << 20))
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect();
    fs::write(project.join("large.bin"), &binary)?;
    let start = Instant::now();
    save(&ws, "origin", None, None)?;
    let first = start.elapsed();
    binary.insert(30, 0xaa);
    fs::write(project.join("large.bin"), &binary)?;
    let start = Instant::now();
    let id = save(&ws, "on_stop", None, None)?;
    let second = start.elapsed();
    let used = usage(&ws)?;
    let raw_whole = source.len() + binary.len() * 2 - 1;
    let mut compressed_whole = zstd::bulk::compress(&source, 3)?.len();
    let mut extract = std::time::Duration::ZERO;
    for point in [id.as_str(), "origin"] {
        let dest = tmp.path().join(point);
        fs::DirBuilder::new().mode(0o700).create(&dest)?;
        let start = Instant::now();
        materialize(&ws, point, &dest)?;
        extract += start.elapsed();
        assert_eq!(fs::read(dest.join("lib.rs"))?, source);
        assert_eq!(fs::read(dest.join("large.bin"))?, binary);
        compressed_whole += zstd::bulk::compress(&binary, 3)?.len().min(binary.len());
        if point == id {
            binary.remove(30);
        }
    }
    assert!(used.charged_bytes < compressed_whole as u64);
    eprintln!(
        "whole raw {raw_whole} B, whole auto payload {compressed_whole} B, hybrid incl. manifests {} B; first {first:?}, shifted {second:?}, extract both {extract:?}",
        used.charged_bytes
    );
    Ok(())
}
