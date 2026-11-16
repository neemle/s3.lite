//! Object read through the Rust erasure primitives of the root crate (not usable from member crates).
#![allow(dead_code)]
use super::*;
use std::path::{Path, PathBuf};

use s3lite_types::cmd::{xlMetaV2, FileInfo};
use s3lite_erasure::cmd::NewErasure;
use s3lite_types::reloc::erasure::HighwayHash256S;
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
        let mut x = xlMetaV2::default();
        x.Load(&read(&p)).unwrap_or_else(|e| panic!("{}: {:#}", p.display(), e));
        let fi = x.ToFileInfo(volume, name, "", false, true).unwrap_or_else(|e| panic!("{}: {:#}", p.display(), e));
        per_drive.push((d.clone(), fi));
    }
    assert!(!per_drive.is_empty(), "no xl.meta found for {}/{}", volume, name);
    let fi = per_drive[0].1.clone();
    let (k, m) = (fi.Erasure.DataBlocks, fi.Erasure.ParityBlocks);
    let e = NewErasure(&Ctx::background(), k, m, fi.Erasure.BlockSize).unwrap();
    let shard_size = e.ShardSize() as usize;
    let mut out = Vec::new();
    for part in fi.Parts.iter() {
        // gather the verified shard stream of this part per shard index
        let mut shards: Vec<Option<Vec<u8>>> = vec![None; k + m];
        for (dir, dfi) in per_drive.iter() {
            if dfi.DataDir != fi.DataDir {
                continue;
            }
            let f = dir.join(&fi.DataDir).join(format!("part.{}", part.Number));
            let raw = match std::fs::read(&f) {
                Ok(r) => r,
                Err(_) => continue,
            };
            let mut data = Vec::new();
            let mut off = 0;
            let mut ok = true;
            while off < raw.len() {
                if off + 32 > raw.len() {
                    ok = false;
                    break;
                }
                let end = (off + 32 + shard_size).min(raw.len());
                let mut h = HighwayHash256S.New();
                h.Write(&raw[off + 32..end]).unwrap();
                if h.Sum(&[]) != raw[off..off + 32] {
                    ok = false;
                    break;
                }
                data.extend_from_slice(&raw[off + 32..end]);
                off = end;
            }
            if ok {
                shards[dfi.Erasure.Index - 1] = Some(data);
            }
        }
        // decode block by block
        let part_size = part.Size as usize;
        let actual = part.Size as usize;
        let blocks = (actual + e.blockSize as usize - 1) / e.blockSize as usize;
        let mut remaining = actual;
        for b in 0..blocks.max(if actual == 0 { 0 } else { 1 }) {
            let bsz = remaining.min(e.blockSize as usize);
            let this_shard = (bsz + k - 1) / k;
            let mut blk: Vec<Vec<u8>> = shards
                .iter()
                .map(|s| match s {
                    Some(d) if d.len() >= b * shard_size + this_shard => d[b * shard_size..b * shard_size + this_shard].to_vec(),
                    _ => Vec::new(),
                })
                .collect();
            let have = blk.iter().filter(|x| !x.is_empty()).count();
            if have < k {
                return Err(format!("part {} block {}: only {} of the {} needed shards are intact on the drives", part.Number, b, have, k));
            }
            e.DecodeDataBlocks(&mut blk).map_err(|er| format!("RS decode part {} block {}: {:#}", part.Number, b, er))?;
            let mut joined: Vec<u8> = blk[..k].concat();
            joined.truncate(bsz);
            out.extend_from_slice(&joined);
            remaining -= bsz;
        }
        let _ = part_size;
    }
    Ok((fi, out))
}
