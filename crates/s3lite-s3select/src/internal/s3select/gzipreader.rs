//! The gzip reader of S3 Select (github.com/klauspost/pgzip as used by progress.go): the header is read eagerly by
//! `NewReader`, so a bad header (`ErrHeader`) or an input that ends inside it is known before the first record. The
//! members of a multi-member file are read by the read-ahead goroutine of pgzip, here run on demand: the data is cut
//! into blocks of 1 MiB, at most 4 blocks are outstanding, and a block that ends with an error other than
//! io.ErrUnexpectedEOF reaches the reader without its data (Read drops `read.b` of an error message). The deflate
//! stream is decoded by `flate::Inflate`, a port of klauspost/compress/flate, so the offsets of "flate: corrupt input"
//! are Go's. DOS-83.
use super::comperr::CompErr;
use super::flate::{read_full as flate_read_full, Br, FErr, Inflate};
use std::collections::VecDeque;
use std::io::{BufReader, Read};

// pgzip defaultBlockSize / defaultBlocks
const BLOCK_SIZE: usize = 1 << 20;
const BLOCKS: usize = 4;

fn comp_err(e: FErr) -> CompErr {
    match e {
        FErr::Eof => CompErr::Eof,
        FErr::UnexpectedEof => CompErr::UnexpectedEof,
        other => CompErr::Flate(other.to_string()),
    }
}

// io.ReadFull: an empty read at the end of the input is io.EOF, a short one io.ErrUnexpectedEOF
fn read_full(r: &mut Br, buffer: &mut [u8]) -> Result<(), CompErr> {
    match flate_read_full(r, buffer).1 {
        None => Ok(()),
        Some(e) => Err(comp_err(e)),
    }
}

fn read_byte(r: &mut Br) -> Result<u8, CompErr> {
    super::flate::read_byte(r).map_err(comp_err)
}

// The FEXTRA field is read and dropped in fixed chunks (same io.ReadFull errors as one big read, no buffer of n bytes).
fn skip_extra(r: &mut Br, n: usize) -> Result<(), CompErr> {
    let mut chunk = [0u8; 4096];
    let mut left = n;
    while left > 0 {
        let k = left.min(chunk.len());
        read_full(r, &mut chunk[..k])?;
        left -= k;
    }
    Ok(())
}

// readString: a NUL terminated string of at most 512 bytes
fn skip_string(r: &mut Br) -> Result<(), CompErr> {
    for _ in 0..512 {
        if read_byte(r)? == 0 {
            return Ok(());
        }
    }
    Err(CompErr::Header)
}

fn read2(r: &mut Br) -> Result<u32, CompErr> {
    let mut b = [0u8; 2];
    read_full(r, &mut b)?;
    Ok(b[0] as u32 | (b[1] as u32) << 8)
}

/// readHeader: the fixed 10 bytes, the optional extra field, name and comment, and the header CRC. Like pgzip the CRC
/// only covers the fixed part.
fn read_header(r: &mut Br) -> Result<(), CompErr> {
    let mut hdr = [0u8; 10];
    read_full(r, &mut hdr)?;
    if hdr[0] != 0x1f || hdr[1] != 0x8b || hdr[2] != 8 {
        return Err(CompErr::Header);
    }
    let flg = hdr[3];
    let mut crc = flate2::Crc::new();
    crc.update(&hdr);
    if flg & 4 != 0 {
        // the extra field is skipped through a small buffer: its 16 bit length never sizes an allocation
        let n = read2(r)?;
        skip_extra(r, n as usize)?;
    }
    if flg & 8 != 0 {
        skip_string(r)?;
    }
    if flg & 16 != 0 {
        skip_string(r)?;
    }
    if flg & 2 != 0 && read2(r)? != crc.sum() & 0xFFFF {
        return Err(CompErr::Header);
    }
    Ok(())
}

// what the read-ahead goroutine sends: a block and the error that ended it (io.EOF at the end of the stream)
struct Msg {
    b: Vec<u8>,
    err: Option<CompErr>,
}

/// Reader over a (multi-member) gzip stream whose first header was already validated.
pub struct GzipReader {
    r: Br,
    dec: Inflate,
    crc: flate2::Crc,
    // the goroutine: false once it sent its last message
    running: bool,
    queue: VecDeque<Msg>,
    current: Vec<u8>,
    roff: usize,
    holding: bool,
    started: bool,
    last_block: bool,
    err: Option<CompErr>,
}

/// pgzip.NewReader: reads the header eagerly.
pub fn gzip_new_reader(r: Box<dyn Read + Send>) -> Result<GzipReader, CompErr> {
    let mut br = BufReader::with_capacity(4096, r);
    read_header(&mut br)?;
    Ok(GzipReader {
        r: br,
        dec: Inflate::new(),
        crc: flate2::Crc::new(),
        running: true,
        queue: VecDeque::new(),
        current: Vec::new(),
        roff: 0,
        holding: false,
        started: false,
        last_block: false,
        err: None,
    })
}

impl GzipReader {
    // the end of a member's deflate data: trailer check, then the next member's header (the end of the goroutine's
    // loop body)
    fn member_end(&mut self) -> Option<CompErr> {
        let mut tail = [0u8; 8];
        if let Err(e) = read_full(&mut self.r, &mut tail) {
            return Some(if e == CompErr::Eof { CompErr::UnexpectedEof } else { e });
        }
        let crc32 = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
        let isize = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
        if self.crc.sum() != crc32 || self.crc.amount() != isize {
            return Some(CompErr::Checksum);
        }
        match read_header(&mut self.r) {
            Ok(()) => {
                self.crc = flate2::Crc::new();
                self.dec.reset();
                None
            }
            Err(e) => Some(e),
        }
    }

    // io.ReadFull(decomp, buf) with the special cases of the goroutine for io.ErrUnexpectedEOF, then the trailer at the
    // end of a member (a member that goes on with another one carries no error)
    fn fill_block(&mut self) -> Msg {
        let mut buffer = vec![0u8; BLOCK_SIZE];
        let (n, mut error) = self.dec.read_full(&mut self.r, &mut buffer);
        if error == Some(FErr::UnexpectedEof) {
            error = if n > 0 {
                None
            } else {
                self.dec.read(&mut self.r, &mut []).1
            };
            error = error.filter(|e| *e != FErr::Eof);
        }
        buffer.truncate(n);
        self.crc.update(&buffer);
        let mut error = error.map(comp_err);
        if error == Some(CompErr::Eof) {
            error = self.member_end();
        }
        Msg { b: buffer, err: error }
    }

    // the goroutine's loop up to the next message (an empty block without error is not sent)
    fn produce(&mut self) {
        loop {
            let message = self.fill_block();
            if message.err.is_none() && message.b.is_empty() {
                continue;
            }
            if message.err.is_some() {
                self.running = false;
            }
            self.queue.push_back(message);
            return;
        }
    }

    // the goroutine runs ahead while a block buffer is free
    fn run_ahead(&mut self) {
        while self.running && self.queue.len() + usize::from(self.holding) < BLOCKS {
            self.produce();
        }
    }

    // the next message of the goroutine becomes the current block (an error message ends the reader, its data is
    // dropped)
    fn next_message(&mut self) -> Result<(), CompErr> {
        self.run_ahead();
        let message = self.queue.pop_front().expect("message");
        match message.err {
            Some(CompErr::Eof) => self.last_block = true,
            Some(e) => return Err(e),
            None => {}
        }
        self.holding = true;
        self.current = message.b;
        self.roff = 0;
        Ok(())
    }

    // z.Read
    fn pgzip_read(&mut self, p: &mut [u8]) -> Result<usize, CompErr> {
        if let Some(e) = &self.err {
            return Err(e.clone());
        }
        if p.is_empty() || (self.last_block && self.current.is_empty()) {
            return Ok(0);
        }
        self.started = true;
        if self.current.is_empty() && !self.last_block
            && let Err(e) = self.next_message() {
                self.err = Some(e.clone());
                return Err(e);
            }
        let avail = &self.current[self.roff..];
        let n = avail.len().min(p.len());
        p[..n].copy_from_slice(&avail[..n]);
        if n == avail.len() {
            self.current = Vec::new();
            self.roff = 0;
            self.holding = false;
        } else {
            self.roff += n;
        }
        Ok(n)
    }
}

impl Read for GzipReader {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.pgzip_read(p).map_err(CompErr::into_io)
    }
}
