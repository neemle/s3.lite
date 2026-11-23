use crate::internal::s3select::bzip2pb::block::tree_read::{inverse_bwt, read_block};
use crate::internal::s3select::bzip2pb::block::bit_reader::BitReader;
use crate::internal::s3select::bzip2pb::block::crc::Crc;
use crate::internal::s3select::bzip2pb::block::decoded::Decoded;

// readFromBlock to the end: the run length decoding of the bytes in tt
fn run_length_decode(tt: &[u32], mut t_pos: u32) -> Vec<u8> {
    let (mut out, mut byte_repeats, mut last): (Vec<u8>, u32, i32) = (Vec::new(), 0, -1);
    for _ in 0..tt.len() {
        let value = tt[t_pos as usize];
        let byte = value as u8;
        t_pos = value >> 8;
        if byte_repeats == 3 {
            byte_repeats = 0;
            if byte > 0 {
                out.extend(std::iter::repeat_n(last as u8, byte as usize));
                last = -1;
            }
            continue;
        }
        if last == byte as i32 {
            byte_repeats += 1;
        } else {
            last = byte as i32;
            byte_repeats = 0;
        }
        out.push(byte);
    }
    out
}

/// NewBlockReader(blockSize, src, start) read to the end (io.ReadAll).
pub(crate) fn decompress_block(block_size: usize, source: &[u8], start: u32) -> Decoded {
    if source.is_empty() {
        return Decoded {
            data: Vec::new(),
            err: None,
        };
    }
    let mut br = BitReader::new(source);
    br.read_bits64(start);
    let (mut blk, n) = match read_block(&mut br, block_size) {
        Ok(x) => x,
        Err(error) => {
            return Decoded {
                data: Vec::new(),
                err: Some(error),
            }
        }
    };
    let t_pos = inverse_bwt(&mut blk.tt[..n], blk.orig_ptr, &mut blk.counts);
    let data = run_length_decode(&blk.tt[..n], t_pos);
    let mut crc = Crc::default();
    crc.update(&data);
    let error = (crc.val != blk.want_crc).then(|| "block checksum mismatch".to_string());
    Decoded { data, err: error }
}
