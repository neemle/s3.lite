//! The S2 stream index: a list of (compressed offset, uncompressed offset) entries that lets a reader start in the
//! middle of a stream, and the compact form stored with an object (`remove_index_headers` / `restore_index_headers`).
use crate::format::{
    append_varint, chunk_length, err_corrupt, err_eof, err_unexpected_eof, err_unsupported, read_varint, set_chunk_length, CHUNK_TYPE_INDEX, MAX_INDEX_ENTRIES,
    MIN_INDEX_DIST, S2_INDEX_HEADER, S2_INDEX_TRAILER, SKIPPABLE_FRAME_HEADER,
};
use anyhow::{anyhow, Result};

#[derive(Debug, Clone, Default)]
struct IndexInfo {
    compressed_offset: i64,
    uncompressed_offset: i64,
}

/// An S2 index.
#[derive(Debug, Clone, Default)]
pub struct Index {
    pub total_uncompressed: i64,
    pub total_compressed: i64,
    info: Vec<IndexInfo>,
    est_block_uncomp: i64,
}

/// Reads one varint off the front of `bytes`.
fn read_varint_advance(bytes: &mut &[u8]) -> Result<i64> {
    let (value, length) = read_varint(bytes).ok_or_else(err_corrupt)?;
    *bytes = &bytes[length..];
    Ok(value)
}

/// The delta-coded index offset `delta` resolved against the previous entry (None for the first one): the predicted
/// step is added to the previous offset, and the result has to be above it. It must not be negative.
fn resolve_offset(delta: i64, previous: Option<i64>, step: i64) -> Result<i64> {
    let mut offset = delta;
    if let Some(previous) = previous {
        offset += previous + step;
        if offset <= previous {
            return Err(err_corrupt());
        }
    }
    if offset < 0 {
        return Err(err_corrupt());
    }
    Ok(offset)
}

/// The body of an index chunk after its chunk header and the index header (the chunk length is validated).
fn index_chunk_body(bytes: &[u8]) -> Result<&[u8]> {
    if bytes.len() <= SKIPPABLE_FRAME_HEADER + S2_INDEX_HEADER.len() + S2_INDEX_TRAILER.len() {
        return Err(err_unexpected_eof());
    }
    if bytes[0] != CHUNK_TYPE_INDEX {
        return Err(err_corrupt());
    }
    let length = chunk_length(bytes);
    let body = &bytes[SKIPPABLE_FRAME_HEADER..];
    if body.len() < length {
        return Err(err_unexpected_eof());
    }
    if !body.starts_with(S2_INDEX_HEADER) {
        return Err(err_unsupported());
    }
    Ok(&body[S2_INDEX_HEADER.len()..])
}

impl Index {
    pub(crate) fn reset(&mut self, max_block: usize) {
        self.total_compressed = -1;
        self.total_uncompressed = -1;
        self.info.clear();
        self.est_block_uncomp = max_block as i64;
    }

    pub(crate) fn add(&mut self, compressed_offset: i64, uncompressed_offset: i64) {
        if let Some(latest) = self.info.last_mut() {
            if latest.uncompressed_offset == uncompressed_offset {
                // The uncompressed offset did not change: no new entry, only the start moves.
                latest.compressed_offset = compressed_offset;
                return;
            }
            if latest.compressed_offset > compressed_offset || latest.uncompressed_offset > uncompressed_offset {
                return;
            }
            if latest.uncompressed_offset + MIN_INDEX_DIST > uncompressed_offset {
                // Only add an entry if the distance is large enough.
                return;
            }
        }
        self.info.push(IndexInfo { compressed_offset, uncompressed_offset });
    }

    /// The offset at or before the wanted (uncompressed) offset; a negative offset counts from the end.
    /// Returns (compressed offset, uncompressed offset).
    pub fn find(&self, offset: i64) -> Result<(i64, i64)> {
        if self.total_uncompressed < 0 {
            return Err(err_corrupt());
        }
        let mut offset = offset;
        if offset < 0 {
            offset += self.total_uncompressed;
            if offset < 0 {
                return Err(anyhow!("s2: seek before start of file"));
            }
        }
        if offset > self.total_uncompressed {
            return Err(err_eof());
        }
        // the last entry that does not start behind the offset
        let after = self.info.partition_point(|entry| entry.uncompressed_offset <= offset);
        Ok(after.checked_sub(1).map_or((0, 0), |last| (self.info[last].compressed_offset, self.info[last].uncompressed_offset)))
    }

    /// Thins the entries out to stay below `MAX_INDEX_ENTRIES`.
    pub(crate) fn reduce(&mut self) {
        if (self.info.len() as i64) < MAX_INDEX_ENTRIES && self.est_block_uncomp >= MIN_INDEX_DIST {
            return;
        }
        // Algorithm, keep 1, remove removeN entries...
        let mut remove_n = (self.info.len() as i64 + 1) / MAX_INDEX_ENTRIES;
        // Each block should be at least 1MB, but don't reduce below 1000 entries.
        while self.est_block_uncomp * (remove_n + 1) < MIN_INDEX_DIST && (self.info.len() as i64) / (remove_n + 1) > 1000 {
            remove_n += 1;
        }
        let step = remove_n as usize + 1;
        self.info = std::mem::take(&mut self.info).into_iter().step_by(step).collect();
        // Update the max block estimate.
        self.est_block_uncomp += self.est_block_uncomp * remove_n;
    }

    /// Whether the uncompressed offsets are not just multiples of the block size estimate (and so have to be stored).
    fn has_irregular_uncompressed(&self) -> bool {
        let Some(first) = self.info.first() else {
            return false;
        };
        first.uncompressed_offset != 0
            || self.info.windows(2).any(|pair| pair[1].uncompressed_offset != pair[0].uncompressed_offset + self.est_block_uncomp)
    }

    fn append_uncompressed_offsets(&self, bytes: &mut Vec<u8>) {
        let mut previous = None;
        for info in &self.info {
            let delta = info.uncompressed_offset - previous.map_or(0, |previous: i64| previous + self.est_block_uncomp);
            append_varint(bytes, delta);
            previous = Some(info.uncompressed_offset);
        }
    }

    fn append_compressed_offsets(&self, bytes: &mut Vec<u8>) {
        let mut predicted_size = self.est_block_uncomp / 2;
        let mut previous = None;
        for info in &self.info {
            let mut delta = info.compressed_offset;
            if let Some(previous) = previous {
                delta -= previous + predicted_size;
                // Update compressed size prediction, with half the error.
                predicted_size += delta / 2;
            }
            append_varint(bytes, delta);
            previous = Some(info.compressed_offset);
        }
    }

    /// Serializes the index (with chunk headers) after the totals are known.
    pub(crate) fn append_to(&mut self, uncompressed_total: i64, compressed_total: i64) -> Vec<u8> {
        self.reduce();
        let mut bytes = vec![CHUNK_TYPE_INDEX, 0, 0, 0];
        bytes.extend_from_slice(S2_INDEX_HEADER);
        append_varint(&mut bytes, uncompressed_total);
        append_varint(&mut bytes, compressed_total);
        append_varint(&mut bytes, self.est_block_uncomp);
        append_varint(&mut bytes, self.info.len() as i64);
        let has_uncompressed = self.has_irregular_uncompressed();
        bytes.push(has_uncompressed as u8);
        if has_uncompressed {
            self.append_uncompressed_offsets(&mut bytes);
        }
        self.append_compressed_offsets(&mut bytes);
        // The total size, including the 4 byte size and the trailer.
        let total = (bytes.len() + 4 + S2_INDEX_TRAILER.len()) as u32;
        bytes.extend_from_slice(&total.to_le_bytes());
        bytes.extend_from_slice(S2_INDEX_TRAILER);
        let length = bytes.len() - SKIPPABLE_FRAME_HEADER;
        set_chunk_length(&mut bytes, length);
        bytes
    }

    /// The index fields after the header: the totals and the entry count (the entries are allocated, not read yet).
    /// Returns the flag of whether the uncompressed offsets are stored.
    fn load_fields(&mut self, bytes: &mut &[u8]) -> Result<u8> {
        let value = read_varint_advance(bytes)?;
        if value < 0 {
            return Err(err_corrupt());
        }
        self.total_uncompressed = value;
        // Total compressed size is -1 when unknown (e.g. padded streams).
        self.total_compressed = read_varint_advance(bytes)?;
        self.est_block_uncomp = read_varint_advance(bytes)?;
        if self.est_block_uncomp < 0 {
            return Err(err_corrupt());
        }
        let entries = read_varint_advance(bytes)?;
        if !(0..=MAX_INDEX_ENTRIES).contains(&entries) {
            return Err(err_corrupt());
        }
        self.info = vec![IndexInfo::default(); entries as usize];
        let Some((&has_uncompressed, rest)) = bytes.split_first() else {
            return Err(err_unexpected_eof());
        };
        *bytes = rest;
        if has_uncompressed > 1 {
            return Err(err_corrupt());
        }
        Ok(has_uncompressed)
    }

    /// Without stored offsets every entry is one block estimate behind the next, which is what a zero delta resolves to.
    fn load_uncompressed_offsets(&mut self, bytes: &mut &[u8], has_uncompressed: u8) -> Result<()> {
        for index in 0..self.info.len() {
            let delta = if has_uncompressed == 0 { 0 } else { read_varint_advance(bytes)? };
            let previous = index.checked_sub(1).map(|position| self.info[position].uncompressed_offset);
            self.info[index].uncompressed_offset = resolve_offset(delta, previous, self.est_block_uncomp)?;
        }
        Ok(())
    }

    fn load_compressed_offsets(&mut self, bytes: &mut &[u8]) -> Result<()> {
        // Initial compressed size estimate.
        let mut predicted_size = self.est_block_uncomp / 2;
        for index in 0..self.info.len() {
            let delta = read_varint_advance(bytes)?;
            let previous = index.checked_sub(1).map(|position| self.info[position].compressed_offset);
            self.info[index].compressed_offset = resolve_offset(delta, previous, predicted_size)?;
            if index > 0 {
                // Update compressed size prediction, with half the error.
                predicted_size += delta / 2;
            }
        }
        Ok(())
    }

    /// Loads a binary index (with chunk headers). The remaining bytes are returned.
    pub fn load(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut bytes = index_chunk_body(bytes)?;
        let has_uncompressed = self.load_fields(&mut bytes)?;
        self.load_uncompressed_offsets(&mut bytes, has_uncompressed)?;
        self.load_compressed_offsets(&mut bytes)?;
        if bytes.len() < 4 + S2_INDEX_TRAILER.len() {
            return Err(err_unexpected_eof());
        }
        // Skip the size, check the trailer.
        let after_size = &bytes[4..];
        if !after_size.starts_with(S2_INDEX_TRAILER) {
            return Err(err_corrupt());
        }
        Ok(after_size[S2_INDEX_TRAILER.len()..].to_vec())
    }
}

/// Trims the headers and trailers from a given index (a saving of 20 bytes). Returns an empty vector (nil in the
/// reference) when the index is not valid.
pub fn remove_index_headers(bytes: &[u8]) -> Vec<u8> {
    const MIN_CHUNK_LEN: usize = S2_INDEX_HEADER.len() + S2_INDEX_TRAILER.len() + 4;
    if bytes.len() <= SKIPPABLE_FRAME_HEADER + MIN_CHUNK_LEN || bytes[0] != CHUNK_TYPE_INDEX {
        return Vec::new();
    }
    let length = chunk_length(bytes);
    let body = &bytes[SKIPPABLE_FRAME_HEADER..];
    // The chunk has to be complete and long enough to hold what is trimmed off below.
    if body.len() < length || length < MIN_CHUNK_LEN {
        return Vec::new();
    }
    let body = &body[..length];
    let Some(body) = body.strip_prefix(S2_INDEX_HEADER).and_then(|rest| rest.strip_suffix(S2_INDEX_TRAILER)) else {
        return Vec::new();
    };
    // The 4 byte size before the trailer goes as well.
    body[..body.len() - 4].to_vec()
}

/// Restores the headers that `remove_index_headers` removed. No error checking is performed on the input.
pub fn restore_index_headers(input: &[u8]) -> Vec<u8> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut buffer: Vec<u8> = Vec::with_capacity(SKIPPABLE_FRAME_HEADER + S2_INDEX_HEADER.len() + input.len() + 4 + S2_INDEX_TRAILER.len());
    buffer.extend_from_slice(&[CHUNK_TYPE_INDEX, 0, 0, 0]);
    buffer.extend_from_slice(S2_INDEX_HEADER);
    buffer.extend_from_slice(input);
    // The total size, including the 4 byte size and the trailer.
    let total = (buffer.len() + 4 + S2_INDEX_TRAILER.len()) as u32;
    buffer.extend_from_slice(&total.to_le_bytes());
    buffer.extend_from_slice(S2_INDEX_TRAILER);
    let length = buffer.len() - SKIPPABLE_FRAME_HEADER;
    set_chunk_length(&mut buffer, length);
    buffer
}
