//! The BZIP2 reader of S3 Select: github.com/cosnicolaou/pbzip2 (scanner + block decompressor + reassembly) run
//! sequentially. In the reference the scanner and the decompression workers run ahead of the reader; here the scanner
//! runs a few blocks ahead and the blocks are decoded on demand, which gives the observable order of the reference
//! pipeline: an error of the scanner (a stream that is cut, a trailer that is missing) is found before any data is
//! read, a damaged block fails after the blocks before it were delivered, a bad stream CRC after the data of its last
//! block. DOS-83.
mod bitstream;
mod block;
#[cfg(test)]
mod corner_tests;
mod scanner;

use super::comperr::CompErr;
use block::decompress_block;
use scanner::{CompressedBlock, Scanner};
use std::collections::VecDeque;
use std::io::Read;

// blocks the scanner is ahead of the reader (the queues of the reference pipeline are of the order of the number of
// workers)
const SCAN_AHEAD: usize = 8;

fn update_stream_crc(stream_crc: u32, block_crc: u32) -> u32 {
    (stream_crc << 1 | stream_crc >> 31) ^ block_crc
}

pub(crate) struct Bzip2Reader {
    sc: Scanner<Box<dyn Read + Send>>,
    queue: VecDeque<CompressedBlock>,
    scan_done: bool,
    stream_crc: u32,
    cur: Vec<u8>,
    pos: usize,
    // an error that follows the data just handed out (the stream CRC)
    pending: Option<String>,
    sticky: Option<CompErr>,
}

impl Bzip2Reader {
    pub fn new(source: Box<dyn Read + Send>) -> Bzip2Reader {
        Bzip2Reader {
            sc: Scanner::new(source),
            queue: VecDeque::new(),
            scan_done: false,
            stream_crc: 0,
            cur: Vec::new(),
            pos: 0,
            pending: None,
            sticky: None,
        }
    }

    // the scanner runs ahead; its error (if any) is the reader's error from then on
    fn run_ahead(&mut self, want: usize) {
        while self.queue.len() < want && !self.scan_done {
            self.scan_one();
        }
    }

    // the next block of the scanner, or the end of the scan (with its error, if it has one)
    fn scan_one(&mut self) {
        if self.sc.scan() {
            self.queue.push_back(self.sc.block.clone());
            return;
        }
        self.scan_done = true;
        self.sticky = self.sc.err.clone().map(CompErr::Other);
    }

    // tryMergeBlocks: a block magic inside the data of a block splits it in two; the two are glued together and
    // decoded again
    fn try_merge(&mut self, min: &mut CompressedBlock) -> bool {
        self.run_ahead(1);
        let Some(next) = self.queue.front() else { return false };
        let mut bw = bitstream::BitWriter::new(&min.data, (min.size_in_bits + min.bit_offset as i64).max(0) as usize);
        bw.append(&bitstream::BLOCK_MAGIC, 0, 48);
        bw.append(&next.data, next.bit_offset, next.size_in_bits.max(0) as usize);
        let (data, bits) = bw.data();
        min.data = data;
        min.size_in_bits = bits as i64;
        if decompress_block(min.stream_block_size, &min.data, min.bit_offset as u32)
            .err
            .is_some()
        {
            return false;
        }
        self.queue.pop_front();
        true
    }

    // the data of the next block in order; None at the end of the stream
    fn next_block(&mut self) -> Result<Option<Vec<u8>>, CompErr> {
        // (an error of the scanner is the error of the reader: `read` sees it before it asks for a block)
        self.run_ahead(SCAN_AHEAD);
        let Some(mut min) = self.queue.pop_front() else {
            return Ok(None);
        };
        let mut decompressed = decompress_block(min.stream_block_size, &min.data, min.bit_offset as u32);
        if let Some(error) = decompressed.err.clone() {
            if !self.try_merge(&mut min) {
                return Err(CompErr::Other(error));
            }
            decompressed = decompress_block(min.stream_block_size, &min.data, min.bit_offset as u32);
        }
        self.stream_crc = update_stream_crc(self.stream_crc, min.crc);
        if min.eos {
            if self.stream_crc != min.stream_crc {
                self.pending = Some(format!(
                    "mismatched stream CRCs: calculated=0x{:08x} != stored=0x{:08x}",
                    self.stream_crc, min.stream_crc
                ));
            }
            self.stream_crc = 0;
        }
        Ok(Some(decompressed.data))
    }
}

impl Bzip2Reader {
    // the error of the reader from now on
    fn fail(&mut self, error: CompErr) -> std::io::Error {
        self.sticky = Some(error.clone());
        error.into_io()
    }
}

impl Read for Bzip2Reader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.run_ahead(SCAN_AHEAD);
        if let Some(error) = self.sticky.clone() {
            return Err(error.into_io());
        }
        loop {
            if self.pos < self.cur.len() {
                let n = buffer.len().min(self.cur.len() - self.pos);
                buffer[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if let Some(error) = self.pending.take() {
                return Err(self.fail(CompErr::Other(error)));
            }
            match self.next_block() {
                Ok(Some(data)) => {
                    self.cur = data;
                    self.pos = 0;
                }
                Ok(None) => return Ok(0),
                Err(error) => return Err(self.fail(error)),
            }
        }
    }
}
