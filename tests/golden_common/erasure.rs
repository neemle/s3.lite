//! Object read through the Rust erasure primitives of the root crate (not usable from member crates).
#![allow(dead_code)]
use super::*;
use std::path::PathBuf;

use s3lite_types::cmd::{XlMetaV2, FileInfo, FileInfoRequest};
use s3lite_erasure::cmd::new_erasure;
use s3lite_types::reloc::erasure::HIGHWAY_HASH256_S;
use s3lite_ctx::Ctx;

/// read_erasure_object reads the latest version of one object from its per-drive directories (each holds
/// xl.meta and `<dataDir>/part.N`). Every shard block is bitrot-verified, then Reed-Solomon decoded block by
/// block; the drives may be given in any order and up to `parity` may be damaged or missing.
pub fn read_erasure_object(volume: &str, name: &str, dirs: &[PathBuf]) -> Result<(FileInfo, Vec<u8>), String> {
    let mut per_drive: Vec<(PathBuf, FileInfo)> = Vec::new();
    for d in dirs {
        let p = d.join("xl.meta");
        if !p.exists() {
            continue;
        }
        let mut x = XlMetaV2::default();
        x.load(&read(&p)).unwrap_or_else(|e| panic!("{}: {:#}", p.display(), e));
        let file_info = x.to_file_info_for(&FileInfoRequest { volume, path: name, version_id: "", incl_free_vers: false, all_parts: true }).unwrap_or_else(|e| panic!("{}: {:#}", p.display(), e));
        per_drive.push((d.clone(), file_info));
    }
    assert!(!per_drive.is_empty(), "no xl.meta found for {volume}/{name}");
    let file_info = per_drive[0].1.clone();
    let (k, m) = (file_info.erasure.data_blocks, file_info.erasure.parity_blocks);
    let e = new_erasure(&Ctx::background(), k, m, file_info.erasure.block_size).unwrap();
    let shard_size = e.shard_size() as usize;
    let mut out = Vec::new();
    for part in file_info.parts.iter() {
        // gather the verified shard stream of this part per shard index
        let mut shards: Vec<Option<Vec<u8>>> = vec![None; k + m];
        for (directory, dfi) in per_drive.iter() {
            if dfi.data_dir != file_info.data_dir {
                continue;
            }
            let f = directory.join(&file_info.data_dir).join(format!("part.{}", part.number));
            let Ok(raw) = std::fs::read(&f) else { continue };
            let mut data = Vec::new();
            let mut off = 0;
            let mut ok = true;
            while off < raw.len() {
                if off + 32 > raw.len() {
                    ok = false;
                    break;
                }
                let end = (off + 32 + shard_size).min(raw.len());
                let mut h = HIGHWAY_HASH256_S.new();
                h.write_from(&raw[off + 32..end]).unwrap();
                if h.sum(&[]) != raw[off..off + 32] {
                    ok = false;
                    break;
                }
                data.extend_from_slice(&raw[off + 32..end]);
                off = end;
            }
            if ok {
                shards[dfi.erasure.index - 1] = Some(data);
            }
        }
        // decode block by block
        let part_size = part.size as usize;
        let actual = part.size as usize;
        let blocks = actual.div_ceil(e.block_size as usize);
        let mut remaining = actual;
        for b in 0..blocks.max(if actual == 0 { 0 } else { 1 }) {
            let bsz = remaining.min(e.block_size as usize);
            let this_shard = bsz.div_ceil(k);
            let mut blk: Vec<Vec<u8>> = shards
                .iter()
                .map(|s| match s {
                    Some(d) if d.len() >= b * shard_size + this_shard => d[b * shard_size..b * shard_size + this_shard].to_vec(),
                    _ => Vec::new(),
                })
                .collect();
            let have = blk.iter().filter(|x| !x.is_empty()).count();
            if have < k {
                return Err(format!("part {} block {}: only {} of the {} needed shards are intact on the drives", part.number, b, have, k));
            }
            e.decode_data_blocks(&mut blk).map_err(|er| format!("RS decode part {} block {}: {:#}", part.number, b, er))?;
            let mut joined: Vec<u8> = blk[..k].concat();
            joined.truncate(bsz);
            out.extend_from_slice(&joined);
            remaining -= bsz;
        }
        let _ = part_size;
    }
    Ok((file_info, out))
}
