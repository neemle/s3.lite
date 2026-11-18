// Native S2/Snappy block encoder (stand-in for klauspost/compress/s2 encode_go.go).
//
// The output is a valid S2 block (or, in snappy mode, a valid Snappy block) that every Go decoder
// accepts. It is not byte-identical with the Go encoder (the Go encoders are hash-table heuristics
// whose output is not part of any on-disk contract: ETags and checksums are computed over the plain
// data), but it uses the same S2 extensions: repeat codes, copy offsets up to 4GiB, and the same
// emitLiteral/emitCopy/emitRepeat byte layouts.

/// Inputs shorter than this are only ever emitted as literals (Go: minNonLiteralBlockSize).
pub(super) const MIN_NON_LITERAL_BLOCK_SIZE: usize = 32;
/// Number of trailing input bytes never used as the start of a match (Go: inputMargin).
const INPUT_MARGIN: usize = 8;

const TAG_LITERAL: u8 = 0x00;
const TAG_COPY1: u8 = 0x01;
const TAG_COPY2: u8 = 0x02;
const TAG_COPY4: u8 = 0x03;

#[inline]
fn load32(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
}

#[inline]
fn load64(bytes: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3], bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]])
}

// emitLiteral appends lit as literal chunk(s).
pub(super) fn emit_literal(destination: &mut Vec<u8>, lit: &[u8]) {
    if lit.is_empty() {
        return;
    }
    let n = lit.len() - 1;
    if n < 60 {
        destination.push((n as u8) << 2 | TAG_LITERAL);
    } else if n < 1 << 8 {
        destination.extend_from_slice(&[60 << 2 | TAG_LITERAL, n as u8]);
    } else if n < 1 << 16 {
        destination.extend_from_slice(&[61 << 2 | TAG_LITERAL, n as u8, (n >> 8) as u8]);
    } else if n < 1 << 24 {
        destination.extend_from_slice(&[62 << 2 | TAG_LITERAL, n as u8, (n >> 8) as u8, (n >> 16) as u8]);
    } else {
        destination.extend_from_slice(&[63 << 2 | TAG_LITERAL, n as u8, (n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8]);
    }
    destination.extend_from_slice(lit);
}

// emitRepeat writes a repeat chunk. length must be at least 4 and < 1<<24.
fn emit_repeat(destination: &mut Vec<u8>, offset: usize, length: usize) {
    // Repeat offset, make length cheaper
    let mut length = length - 4;
    if length <= 4 {
        destination.extend_from_slice(&[(length as u8) << 2 | TAG_COPY1, 0]);
        return;
    }
    if length < 8 && offset < 2048 {
        // Encode WITH offset
        destination.extend_from_slice(&[((offset >> 8) as u8) << 5 | (length as u8) << 2 | TAG_COPY1, offset as u8]);
        return;
    }
    if length < (1 << 8) + 4 {
        length -= 4;
        destination.extend_from_slice(&[5 << 2 | TAG_COPY1, 0, length as u8]);
        return;
    }
    if length < (1 << 16) + (1 << 8) {
        length -= 1 << 8;
        destination.extend_from_slice(&[6 << 2 | TAG_COPY1, 0, length as u8, (length >> 8) as u8]);
        return;
    }
    const MAX_REPEAT: usize = (1 << 24) - 1;
    length -= 1 << 16;
    let mut left = 0usize;
    if length > MAX_REPEAT {
        left = length - MAX_REPEAT + 4;
        length = MAX_REPEAT - 4;
    }
    destination.extend_from_slice(&[7 << 2 | TAG_COPY1, 0, length as u8, (length >> 8) as u8, (length >> 16) as u8]);
    if left > 0 {
        emit_repeat(destination, offset, left);
    }
}

// emitCopyLongOffset writes a copy chunk for an offset of 64KiB or more (4 byte offsets).
fn emit_copy_long_offset(destination: &mut Vec<u8>, offset: usize, length: usize) {
    let mut length = length;
    if length > 64 {
        // Emit a length 64 copy, encoded as 5 bytes.
        destination.extend_from_slice(&[63 << 2 | TAG_COPY4, offset as u8, (offset >> 8) as u8, (offset >> 16) as u8, (offset >> 24) as u8]);
        length -= 64;
        if length >= 4 {
            // Emit remaining as repeats
            emit_repeat(destination, offset, length);
            return;
        }
    }
    if length == 0 {
        return;
    }
    // Emit a copy, offset encoded as 4 bytes.
    destination.extend_from_slice(&[((length - 1) as u8) << 2 | TAG_COPY4, offset as u8, (offset >> 8) as u8, (offset >> 16) as u8, (offset >> 24) as u8]);
}

// emitCopy writes a copy chunk. 1 <= offset <= u32::MAX, 4 <= length <= 1<<24.
fn emit_copy(destination: &mut Vec<u8>, offset: usize, length: usize) {
    let mut length = length;
    if offset >= 65536 {
        emit_copy_long_offset(destination, offset, length);
        return;
    }

    // Offset no more than 2 bytes.
    if length > 64 {
        if offset < 2048 {
            // emit 8 bytes as tagCopy1, rest as repeats.
            destination.extend_from_slice(&[((offset >> 8) as u8) << 5 | (8 - 4) << 2 | TAG_COPY1, offset as u8]);
            length -= 8;
        } else {
            // Emit a length 60 copy, encoded as 3 bytes.
            destination.extend_from_slice(&[59 << 2 | TAG_COPY2, offset as u8, (offset >> 8) as u8]);
            length -= 60;
        }
        // Emit remaining as repeats, at least 4 bytes remain.
        emit_repeat(destination, offset, length);
        return;
    }
    if length >= 12 || offset >= 2048 {
        // Emit the remaining copy, encoded as 3 bytes.
        destination.extend_from_slice(&[((length - 1) as u8) << 2 | TAG_COPY2, offset as u8, (offset >> 8) as u8]);
        return;
    }
    // Emit the remaining copy, encoded as 2 bytes.
    destination.extend_from_slice(&[((offset >> 8) as u8) << 5 | ((length - 4) as u8) << 2 | TAG_COPY1, offset as u8]);
}

// emitCopyNoRepeat writes a Snappy-compatible copy chunk (no repeat codes, offsets < 64KiB).
fn emit_copy_no_repeat(destination: &mut Vec<u8>, offset: usize, length: usize) {
    let mut length = length;
    while length > 64 {
        // Emit a length 60 copy, encoded as 3 bytes; at least 4 bytes remain.
        destination.extend_from_slice(&[59 << 2 | TAG_COPY2, offset as u8, (offset >> 8) as u8]);
        length -= 60;
    }
    if length >= 12 || offset >= 2048 {
        destination.extend_from_slice(&[((length - 1) as u8) << 2 | TAG_COPY2, offset as u8, (offset >> 8) as u8]);
        return;
    }
    destination.extend_from_slice(&[((offset >> 8) as u8) << 5 | ((length - 4) as u8) << 2 | TAG_COPY1, offset as u8]);
}

#[inline]
fn match_len(source: &[u8], left: usize, right: usize) -> usize {
    // a < b; counts equal bytes src[a+i] == src[b+i].
    let max = source.len() - right;
    let mut n = 0usize;
    while n + 8 <= max {
        let x = load64(source, left + n) ^ load64(source, right + n);
        if x != 0 {
            return n + (x.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    while n < max && source[left + n] == source[right + n] {
        n += 1;
    }
    n
}

/// The encoder's two hash tables (8 byte and 4 byte hashes), sized to the block; positions are verified on use, so no
/// sentinel is needed.
struct HashTables {
    long: Vec<u32>,
    short: Vec<u32>,
    bits: u32,
    short_bits: u32,
}

impl HashTables {
    fn new(len: usize) -> HashTables {
        let bits = (usize::BITS - (len - 1).leading_zeros()).clamp(8, 17);
        let short_bits = bits.min(15);
        HashTables { long: vec![0u32; 1 << bits], short: vec![0u32; 1 << short_bits], bits, short_bits }
    }

    #[inline]
    fn hash8(&self, value: u64) -> usize {
        (value.wrapping_mul(0xcf1b_bcdc_b7a5_6463) >> (64 - self.bits)) as usize
    }

    #[inline]
    fn hash4(&self, value: u32) -> usize {
        (value.wrapping_mul(0x1e35_a7bd) >> (32 - self.short_bits)) as usize
    }

    /// Records position `pos` (its 8 bytes are `v`) and returns what the long and the short table held before.
    #[inline]
    fn swap(&mut self, value: u64, pos: usize) -> [usize; 2] {
        let (hl, hs) = (self.hash8(value), self.hash4(value as u32));
        let previous = [self.long[hl] as usize, self.short[hs] as usize];
        self.long[hl] = pos as u32;
        self.short[hs] = pos as u32;
        previous
    }
}

/// The match finder and emitter state of one `encodeBlock` call.
struct BlockEncoder<'a> {
    src: &'a [u8],
    snappy: bool,
    /// last copy offset (S2 repeat)
    rep: usize,
    /// start of the input not yet emitted
    next_emit: usize,
    tbl: HashTables,
}

impl<'a> BlockEncoder<'a> {
    fn new(source: &'a [u8], snappy: bool) -> BlockEncoder<'a> {
        let mut tbl = HashTables::new(source.len());
        tbl.swap(load64(source, 0), 0);
        BlockEncoder { src: source, snappy, rep: 0, next_emit: 0, tbl }
    }

    /// Looks `c` up as a match start for position `s` and keeps it in `best` (candidate, length) when it is longer.
    #[inline]
    fn consider(&self, position: usize, candidate: usize, best: &mut (usize, usize)) {
        if candidate < position && load32(self.src, candidate) == load32(self.src, position) {
            let length = match_len(self.src, candidate, position);
            if length > best.1 + 1 || best.0 == usize::MAX {
                *best = (candidate, length);
            }
        }
    }

    /// Indexes position `s` and picks its match: the repeat offset first (S2 only), then the long and the short hash
    /// candidate. `(usize::MAX, 0)` when nothing matches.
    #[inline]
    fn candidate(&mut self, position: usize) -> (usize, usize) {
        let source = self.src;
        let [cl, cs] = self.tbl.swap(load64(source, position), position);
        let mut best = (usize::MAX, 0usize);
        if !self.snappy && self.rep > 0 && position >= self.rep && load32(source, position) == load32(source, position - self.rep) {
            best = (position - self.rep, match_len(source, position - self.rep, position));
        }
        self.consider(position, cl, &mut best);
        self.consider(position, cs, &mut best);
        best
    }

    /// Extends the match of `cand` and `s` backwards (not below `next_emit`): the new start and length.
    #[inline]
    fn extend_backwards(&self, position: usize, cand: usize, mlen: usize) -> (usize, usize) {
        let (mut match_start, mut candidate_position, mut mlen) = (position, cand, mlen);
        while match_start > self.next_emit && candidate_position > 0 && self.src[match_start - 1] == self.src[candidate_position - 1] {
            match_start -= 1;
            candidate_position -= 1;
            mlen += 1;
        }
        (match_start, mlen)
    }

    /// Emits the literals up to `m` and the match at `m`; returns the position after the match.
    #[inline]
    fn emit(&mut self, destination: &mut Vec<u8>, match_start: usize, offset: usize, mlen: usize) -> usize {
        emit_literal(destination, &self.src[self.next_emit..match_start]);
        if self.snappy {
            emit_copy_no_repeat(destination, offset, mlen);
        } else if offset == self.rep {
            emit_repeat(destination, offset, mlen);
        } else {
            emit_copy(destination, offset, mlen);
        }
        self.rep = offset;
        self.next_emit = match_start + mlen;
        self.next_emit
    }

    /// Indexes positions inside the match so later data can reference them.
    #[inline]
    fn index_match_tail(&mut self, position: usize, match_start: usize, s_limit: usize) {
        self.tbl.swap(load64(self.src, position - 2), position - 2);
        if match_start + 1 < s_limit {
            self.tbl.swap(load64(self.src, match_start + 1), match_start + 1);
        }
    }
}

// encodeBlock appends the compressed body (without the leading uvarint length) of src to dst.
// It returns false (leaving dst unspecified) if the block is not worth compressing, in which
// case the caller stores it uncompressed or as literals.
// snappy selects the Snappy-compatible subset (no repeat codes; src must be <= 64KiB).
pub(super) fn encode_block(destination: &mut Vec<u8>, source: &[u8], snappy: bool) -> bool {
    if source.len() < MIN_NON_LITERAL_BLOCK_SIZE {
        return false;
    }
    let start = destination.len();
    let limit = source.len() - (source.len() >> 5) - 5; // output must be at most this
    let mut enc = BlockEncoder::new(source, snappy);
    let s_limit = source.len() - INPUT_MARGIN;
    let mut position = 1usize;
    while position < s_limit {
        let (cand, mlen) = enc.candidate(position);
        if cand == usize::MAX || mlen < 4 || (position - cand >= 65536 && mlen < 8) {
            position += 1 + ((position - enc.next_emit) >> 7);
            continue;
        }
        let (match_start, mlen) = enc.extend_backwards(position, cand, mlen);
        position = enc.emit(destination, match_start, position - cand, mlen);
        if destination.len() - start > limit {
            return false;
        }
        if position >= s_limit {
            break;
        }
        enc.index_match_tail(position, match_start, s_limit);
    }
    emit_literal(destination, &source[enc.next_emit..]);
    destination.len() - start <= limit
}
