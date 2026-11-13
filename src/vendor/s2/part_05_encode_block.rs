// Native S2/Snappy block encoder (stand-in for klauspost/compress/s2 encode_go.go).
//
// The output is a valid S2 block (or, in snappy mode, a valid Snappy block) that every Go decoder
// accepts. It is not byte-identical with the Go encoder (the Go encoders are hash-table heuristics
// whose output is not part of any on-disk contract: ETags and checksums are computed over the plain
// data), but it uses the same S2 extensions: repeat codes, copy offsets up to 4GiB, and the same
// emitLiteral/emitCopy/emitRepeat byte layouts.
use super::*;

/// Inputs shorter than this are only ever emitted as literals (Go: minNonLiteralBlockSize).
pub(super) const minNonLiteralBlockSize: usize = 32;
/// Number of trailing input bytes never used as the start of a match (Go: inputMargin).
const inputMargin: usize = 8;

const tagLiteral: u8 = 0x00;
const tagCopy1: u8 = 0x01;
const tagCopy2: u8 = 0x02;
const tagCopy4: u8 = 0x03;

#[inline]
fn load32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

#[inline]
fn load64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4], b[i + 5], b[i + 6], b[i + 7]])
}

// emitLiteral appends lit as literal chunk(s).
pub(super) fn emitLiteral(dst: &mut Vec<u8>, lit: &[u8]) {
    if lit.is_empty() {
        return;
    }
    let n = lit.len() - 1;
    if n < 60 {
        dst.push((n as u8) << 2 | tagLiteral);
    } else if n < 1 << 8 {
        dst.extend_from_slice(&[60 << 2 | tagLiteral, n as u8]);
    } else if n < 1 << 16 {
        dst.extend_from_slice(&[61 << 2 | tagLiteral, n as u8, (n >> 8) as u8]);
    } else if n < 1 << 24 {
        dst.extend_from_slice(&[62 << 2 | tagLiteral, n as u8, (n >> 8) as u8, (n >> 16) as u8]);
    } else {
        dst.extend_from_slice(&[63 << 2 | tagLiteral, n as u8, (n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8]);
    }
    dst.extend_from_slice(lit);
}

// emitRepeat writes a repeat chunk. length must be at least 4 and < 1<<24.
fn emitRepeat(dst: &mut Vec<u8>, offset: usize, length: usize) {
    // Repeat offset, make length cheaper
    let mut length = length - 4;
    if length <= 4 {
        dst.extend_from_slice(&[(length as u8) << 2 | tagCopy1, 0]);
        return;
    }
    if length < 8 && offset < 2048 {
        // Encode WITH offset
        dst.extend_from_slice(&[((offset >> 8) as u8) << 5 | (length as u8) << 2 | tagCopy1, offset as u8]);
        return;
    }
    if length < (1 << 8) + 4 {
        length -= 4;
        dst.extend_from_slice(&[5 << 2 | tagCopy1, 0, length as u8]);
        return;
    }
    if length < (1 << 16) + (1 << 8) {
        length -= 1 << 8;
        dst.extend_from_slice(&[6 << 2 | tagCopy1, 0, length as u8, (length >> 8) as u8]);
        return;
    }
    const maxRepeat: usize = (1 << 24) - 1;
    length -= 1 << 16;
    let mut left = 0usize;
    if length > maxRepeat {
        left = length - maxRepeat + 4;
        length = maxRepeat - 4;
    }
    dst.extend_from_slice(&[7 << 2 | tagCopy1, 0, length as u8, (length >> 8) as u8, (length >> 16) as u8]);
    if left > 0 {
        emitRepeat(dst, offset, left);
    }
}

// emitCopy writes a copy chunk. 1 <= offset <= u32::MAX, 4 <= length <= 1<<24.
fn emitCopy(dst: &mut Vec<u8>, offset: usize, length: usize) {
    let mut length = length;
    if offset >= 65536 {
        if length > 64 {
            // Emit a length 64 copy, encoded as 5 bytes.
            dst.extend_from_slice(&[63 << 2 | tagCopy4, offset as u8, (offset >> 8) as u8, (offset >> 16) as u8, (offset >> 24) as u8]);
            length -= 64;
            if length >= 4 {
                // Emit remaining as repeats
                emitRepeat(dst, offset, length);
                return;
            }
        }
        if length == 0 {
            return;
        }
        // Emit a copy, offset encoded as 4 bytes.
        dst.extend_from_slice(&[((length - 1) as u8) << 2 | tagCopy4, offset as u8, (offset >> 8) as u8, (offset >> 16) as u8, (offset >> 24) as u8]);
        return;
    }

    // Offset no more than 2 bytes.
    if length > 64 {
        if offset < 2048 {
            // emit 8 bytes as tagCopy1, rest as repeats.
            dst.extend_from_slice(&[((offset >> 8) as u8) << 5 | (8 - 4) << 2 | tagCopy1, offset as u8]);
            length -= 8;
        } else {
            // Emit a length 60 copy, encoded as 3 bytes.
            dst.extend_from_slice(&[59 << 2 | tagCopy2, offset as u8, (offset >> 8) as u8]);
            length -= 60;
        }
        // Emit remaining as repeats, at least 4 bytes remain.
        emitRepeat(dst, offset, length);
        return;
    }
    if length >= 12 || offset >= 2048 {
        // Emit the remaining copy, encoded as 3 bytes.
        dst.extend_from_slice(&[((length - 1) as u8) << 2 | tagCopy2, offset as u8, (offset >> 8) as u8]);
        return;
    }
    // Emit the remaining copy, encoded as 2 bytes.
    dst.extend_from_slice(&[((offset >> 8) as u8) << 5 | ((length - 4) as u8) << 2 | tagCopy1, offset as u8]);
}

// emitCopyNoRepeat writes a Snappy-compatible copy chunk (no repeat codes, offsets < 64KiB).
fn emitCopyNoRepeat(dst: &mut Vec<u8>, offset: usize, length: usize) {
    let mut length = length;
    while length > 64 {
        // Emit a length 60 copy, encoded as 3 bytes; at least 4 bytes remain.
        dst.extend_from_slice(&[59 << 2 | tagCopy2, offset as u8, (offset >> 8) as u8]);
        length -= 60;
    }
    if length >= 12 || offset >= 2048 {
        dst.extend_from_slice(&[((length - 1) as u8) << 2 | tagCopy2, offset as u8, (offset >> 8) as u8]);
        return;
    }
    dst.extend_from_slice(&[((offset >> 8) as u8) << 5 | ((length - 4) as u8) << 2 | tagCopy1, offset as u8]);
}

#[inline]
fn matchLen(src: &[u8], a: usize, b: usize) -> usize {
    // a < b; counts equal bytes src[a+i] == src[b+i].
    let max = src.len() - b;
    let mut n = 0usize;
    while n + 8 <= max {
        let x = load64(src, a + n) ^ load64(src, b + n);
        if x != 0 {
            return n + (x.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    while n < max && src[a + n] == src[b + n] {
        n += 1;
    }
    n
}

// encodeBlock appends the compressed body (without the leading uvarint length) of src to dst.
// It returns false (leaving dst unspecified) if the block is not worth compressing, in which
// case the caller stores it uncompressed or as literals.
// snappy selects the Snappy-compatible subset (no repeat codes; src must be <= 64KiB).
pub(super) fn encodeBlock(dst: &mut Vec<u8>, src: &[u8], snappy: bool) -> bool {
    if src.len() < minNonLiteralBlockSize {
        return false;
    }
    let start = dst.len();
    let limit = src.len() - (src.len() >> 5) - 5; // output must be at most this
    // hash tables sized to the block (positions are verified, so no sentinel is needed).
    let bits = (usize::BITS - (src.len() - 1).leading_zeros()).clamp(8, 17);
    let short_bits = bits.min(15);
    let mut long_tbl = vec![0u32; 1 << bits];
    let mut short_tbl = vec![0u32; 1 << short_bits];
    let hash8 = |v: u64| (v.wrapping_mul(0xcf1b_bcdc_b7a5_6463) >> (64 - bits)) as usize;
    let hash4 = |v: u32| (v.wrapping_mul(0x1e35_a7bd) >> (32 - short_bits)) as usize;

    let s_limit = src.len() - inputMargin;
    let mut s = 1usize;
    let mut next_emit = 0usize;
    let mut rep = 0usize; // last copy offset (S2 repeat)
    long_tbl[hash8(load64(src, 0))] = 0;
    short_tbl[hash4(load32(src, 0))] = 0;

    while s < s_limit {
        let cv = load64(src, s);
        let hl = hash8(cv);
        let hs = hash4(cv as u32);
        let cl = long_tbl[hl] as usize;
        let cs = short_tbl[hs] as usize;
        long_tbl[hl] = s as u32;
        short_tbl[hs] = s as u32;

        // Candidate selection: repeat offset first (S2 only), then long, then short hash.
        let mut cand = usize::MAX;
        let mut mlen = 0usize;
        if !snappy && rep > 0 && s >= rep && load32(src, s) == load32(src, s - rep) {
            cand = s - rep;
            mlen = matchLen(src, cand, s);
        }
        if cl < s && load32(src, cl) == cv as u32 {
            let l = matchLen(src, cl, s);
            if l > mlen + 1 || cand == usize::MAX {
                cand = cl;
                mlen = l;
            }
        }
        if cs < s && load32(src, cs) == cv as u32 {
            let l = matchLen(src, cs, s);
            if l > mlen + 1 || cand == usize::MAX {
                cand = cs;
                mlen = l;
            }
        }
        if cand == usize::MAX || mlen < 4 || (s - cand >= 65536 && mlen < 8) {
            s += 1 + ((s - next_emit) >> 7);
            continue;
        }

        // Extend backwards.
        let mut m = s;
        let mut c = cand;
        while m > next_emit && c > 0 && src[m - 1] == src[c - 1] {
            m -= 1;
            c -= 1;
            mlen += 1;
        }
        let offset = m - c;
        emitLiteral(dst, &src[next_emit..m]);
        if snappy {
            emitCopyNoRepeat(dst, offset, mlen);
        } else if offset == rep {
            emitRepeat(dst, offset, mlen);
        } else {
            emitCopy(dst, offset, mlen);
        }
        rep = offset;
        s = m + mlen;
        next_emit = s;
        if dst.len() - start > limit {
            return false;
        }
        if s >= s_limit {
            break;
        }
        // Index positions inside the match so later data can reference them.
        let t = s - 2;
        let v = load64(src, t);
        long_tbl[hash8(v)] = t as u32;
        short_tbl[hash4(v as u32)] = t as u32;
        if m + 1 < s_limit {
            let v = load64(src, m + 1);
            long_tbl[hash8(v)] = (m + 1) as u32;
            short_tbl[hash4(v as u32)] = (m + 1) as u32;
        }
    }
    emitLiteral(dst, &src[next_emit..]);
    dst.len() - start <= limit
}
