//! Object read through the Rust erasure primitives of the root crate (not usable from member crates).
#![allow(dead_code)]
use super::*;
use std::path::PathBuf;

use s3lite_types::cmd::{XlMetaV2, FileInfo, FileInfoRequest, ObjectPartInfo};
use s3lite_erasure::cmd::{new_erasure, Erasure};
use s3lite_types::reloc::erasure::HIGHWAY_HASH256_S;
use s3lite_ctx::Ctx;

/// The verified shard stream of one `part.N` file (32-byte HighwayHash256S per shard block), or `None` when a
/// block is truncated or its bitrot checksum does not match.
fn verified_shard_stream(raw: &[u8], shard_size: usize) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut off = 0;
    while off < raw.len() {
        if off + 32 > raw.len() {
            return None;
        }
        let end = (off + 32 + shard_size).min(raw.len());
        let mut highway_hash256_s = HIGHWAY_HASH256_S.new();
        highway_hash256_s.write_from(&raw[off + 32..end]).unwrap();
        if highway_hash256_s.sum(&[]) != raw[off..off + 32] {
            return None;
        }
        data.extend_from_slice(&raw[off + 32..end]);
        off = end;
    }
    Some(data)
}

/// Reads and decodes the xl.meta of every drive directory that has one.
fn load_drive_file_infos(volume: &str, name: &str, dirs: &[PathBuf]) -> Vec<(PathBuf, FileInfo)> {
    let mut per_drive: Vec<(PathBuf, FileInfo)> = Vec::new();
    for drive_dir in dirs {
        let meta_path = drive_dir.join("xl.meta");
        if !meta_path.exists() {
            continue;
        }
        let mut x = XlMetaV2::default();
        x.load(&read(&meta_path)).unwrap_or_else(|error| panic!("{}: {:#}", meta_path.display(), error));
        let file_info = x.to_file_info_for(&FileInfoRequest { volume, path: name, version_id: "", incl_free_vers: false, all_parts: true }).unwrap_or_else(|error| panic!("{}: {:#}", meta_path.display(), error));
        per_drive.push((drive_dir.clone(), file_info));
    }
    per_drive
}

/// Gathers the verified shard stream of one part per shard index.
fn gather_part_shards(per_drive: &[(PathBuf, FileInfo)], file_info: &FileInfo, part: &ObjectPartInfo, shard_size: usize) -> Vec<Option<Vec<u8>>> {
    let shard_count = file_info.erasure.data_blocks + file_info.erasure.parity_blocks;
    let mut shards: Vec<Option<Vec<u8>>> = vec![None; shard_count];
    for (directory, dfi) in per_drive.iter() {
        if dfi.data_dir != file_info.data_dir {
            continue;
        }
        let f = directory.join(&file_info.data_dir).join(format!("part.{}", part.number));
        let Ok(raw) = std::fs::read(&f) else { continue };
        if let Some(data) = verified_shard_stream(&raw, shard_size) {
            shards[dfi.erasure.index - 1] = Some(data);
        }
    }
    shards
}

/// Reed-Solomon decoding of one part from its gathered shard streams, block by block.
struct PartDecoder<'a> {
    erasure: &'a Erasure,
    data_blocks: usize,
    shard_size: usize,
    part_number: usize,
    shards: Vec<Option<Vec<u8>>>,
}

impl PartDecoder<'_> {
    /// The slice of every shard that belongs to block `index` (empty when the shard is missing or too short).
    fn block_shards(&self, index: usize, this_shard: usize) -> Vec<Vec<u8>> {
        let shard_size = self.shard_size;
        self.shards
            .iter()
            .map(|shard| match shard {
                Some(drive_dir) if drive_dir.len() >= index * shard_size + this_shard => drive_dir[index * shard_size..index * shard_size + this_shard].to_vec(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn decode_block(&self, index: usize, bsz: usize) -> Result<Vec<u8>, String> {
        let k = self.data_blocks;
        let mut blk = self.block_shards(index, bsz.div_ceil(k));
        let have = blk.iter().filter(|x| !x.is_empty()).count();
        if have < k {
            return Err(format!("part {} block {}: only {} of the {} needed shards are intact on the drives", self.part_number, index, have, k));
        }
        self.erasure.decode_data_blocks(&mut blk).map_err(|er| format!("RS decode part {} block {}: {:#}", self.part_number, index, er))?;
        let mut joined: Vec<u8> = blk[..k].concat();
        joined.truncate(bsz);
        Ok(joined)
    }

    fn decode(&self, actual: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let block_size = self.erasure.block_size as usize;
        let blocks = actual.div_ceil(block_size);
        let mut remaining = actual;
        for index in 0..blocks.max(if actual == 0 { 0 } else { 1 }) {
            let bsz = remaining.min(block_size);
            out.extend_from_slice(&self.decode_block(index, bsz)?);
            remaining -= bsz;
        }
        Ok(out)
    }
}

/// read_erasure_object reads the latest version of one object from its per-drive directories (each holds
/// xl.meta and `<dataDir>/part.N`). Every shard block is bitrot-verified, then Reed-Solomon decoded block by
/// block; the drives may be given in any order and up to `parity` may be damaged or missing.
pub fn read_erasure_object(volume: &str, name: &str, dirs: &[PathBuf]) -> Result<(FileInfo, Vec<u8>), String> {
    let per_drive = load_drive_file_infos(volume, name, dirs);
    assert!(!per_drive.is_empty(), "no xl.meta found for {volume}/{name}");
    let file_info = per_drive[0].1.clone();
    let (k, parity_blocks) = (file_info.erasure.data_blocks, file_info.erasure.parity_blocks);
    let erasure = new_erasure(&Ctx::background(), k, parity_blocks, file_info.erasure.block_size).unwrap();
    let shard_size = erasure.shard_size().unwrap() as usize;
    let mut out = Vec::new();
    for part in file_info.parts.iter() {
        let shards = gather_part_shards(&per_drive, &file_info, part, shard_size);
        let decoder = PartDecoder { erasure: &erasure, data_blocks: k, shard_size, part_number: part.number, shards };
        out.extend_from_slice(&decoder.decode(part.size as usize)?);
    }
    Ok((file_info, out))
}
