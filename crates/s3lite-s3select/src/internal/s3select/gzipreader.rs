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

fn comp_err(error: FErr) -> CompErr {
    match error {
        FErr::Eof => CompErr::Eof,
        FErr::UnexpectedEof => CompErr::UnexpectedEof,
        FErr::Corrupt(offset) => CompErr::Flate(format!("flate: corrupt input before offset {offset}")),
        FErr::Io(message) => CompErr::Flate(message),
    }
}

/// The header of a gzip member as it is read off the shared input: every read is an io.ReadFull of that reader.
struct HeaderReader<'a> {
    reader: &'a mut Br,
}

impl<'a> HeaderReader<'a> {
    fn new(reader: &'a mut Br) -> HeaderReader<'a> {
        HeaderReader { reader }
    }

    // io.ReadFull: an empty read at the end of the input is io.EOF, a short one io.ErrUnexpectedEOF
    fn read_full(&mut self, buffer: &mut [u8]) -> Result<(), CompErr> {
        match flate_read_full(self.reader, buffer).1 {
            None => Ok(()),
            Some(error) => Err(comp_err(error)),
        }
    }

    fn read_byte(&mut self) -> Result<u8, CompErr> {
        super::flate::read_byte(self.reader).map_err(comp_err)
    }

    // The FEXTRA field is read and dropped in fixed chunks (same io.ReadFull errors as one big read, no buffer of n bytes).
    fn skip_extra(&mut self, length: usize) -> Result<(), CompErr> {
        let mut chunk = [0u8; 4096];
        let mut left = length;
        while left > 0 {
            let part = left.min(chunk.len());
            self.read_full(&mut chunk[..part])?;
            left -= part;
        }
        Ok(())
    }

    // readString: a NUL terminated string of at most 512 bytes
    fn skip_string(&mut self) -> Result<(), CompErr> {
        for _ in 0..512 {
            if self.read_byte()? == 0 {
                return Ok(());
            }
        }
        Err(CompErr::Header)
    }

    // a little endian 16 bit field
    fn read_u16(&mut self) -> Result<u32, CompErr> {
        let mut bytes = [0u8; 2];
        self.read_full(&mut bytes)?;
        Ok(bytes[0] as u32 | (bytes[1] as u32) << 8)
    }

    /// readHeader: the fixed 10 bytes, the optional extra field, name and comment, and the header CRC. Like pgzip the CRC
    /// only covers the fixed part.
    fn read_header(&mut self) -> Result<(), CompErr> {
        let mut fixed = [0u8; 10];
        self.read_full(&mut fixed)?;
        if fixed[0] != 0x1f || fixed[1] != 0x8b || fixed[2] != 8 {
            return Err(CompErr::Header);
        }
        let flags = fixed[3];
        let mut crc = flate2::Crc::new();
        crc.update(&fixed);
        if flags & 4 != 0 {
            // the extra field is skipped through a small buffer: its 16 bit length never sizes an allocation
            let length = self.read_u16()?;
            self.skip_extra(length as usize)?;
        }
        if flags & 8 != 0 {
            self.skip_string()?;
        }
        if flags & 16 != 0 {
            self.skip_string()?;
        }
        if flags & 2 != 0 && self.read_u16()? != crc.sum() & 0xFFFF {
            return Err(CompErr::Header);
        }
        Ok(())
    }
}

// what the read-ahead goroutine sends: a block and the error that ended it (io.EOF at the end of the stream)
struct Msg {
    data: Vec<u8>,
    err: Option<CompErr>,
}

/// Reader over a (multi-member) gzip stream whose first header was already validated.
pub(crate) struct GzipReader {
    reader: Br,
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
pub(crate) fn gzip_new_reader(reader: Box<dyn Read + Send>) -> Result<GzipReader, CompErr> {
    let mut br = BufReader::with_capacity(4096, reader);
    HeaderReader::new(&mut br).read_header()?;
    Ok(GzipReader {
        reader: br,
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
        if let Err(error) = HeaderReader::new(&mut self.reader).read_full(&mut tail) {
            return Some(if error == CompErr::Eof { CompErr::UnexpectedEof } else { error });
        }
        let crc32 = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
        let isize = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
        if self.crc.sum() != crc32 || self.crc.amount() != isize {
            return Some(CompErr::Checksum);
        }
        match HeaderReader::new(&mut self.reader).read_header() {
            Ok(()) => {
                self.crc = flate2::Crc::new();
                self.dec.reset();
                None
            }
            Err(error) => Some(error),
        }
    }

    // io.ReadFull(decomp, buf) with the special cases of the goroutine for io.ErrUnexpectedEOF, then the trailer at the
    // end of a member (a member that goes on with another one carries no error)
    fn fill_block(&mut self) -> Msg {
        let mut buffer = vec![0u8; BLOCK_SIZE];
        let (n, mut error) = self.dec.read_full(&mut self.reader, &mut buffer);
        if error == Some(FErr::UnexpectedEof) {
            error = if n > 0 {
                None
            } else {
                self.dec.read(&mut self.reader, &mut []).1
            };
            error = error.filter(|error| *error != FErr::Eof);
        }
        buffer.truncate(n);
        self.crc.update(&buffer);
        let mut error = error.map(comp_err);
        if error == Some(CompErr::Eof) {
            error = self.member_end();
        }
        Msg { data: buffer, err: error }
    }

    // the goroutine's loop up to the next message (an empty block without error is not sent)
    fn produce(&mut self) {
        loop {
            let message = self.fill_block();
            if message.err.is_none() && message.data.is_empty() {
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
            Some(error) => return Err(error),
            None => {}
        }
        self.holding = true;
        self.current = message.data;
        self.roff = 0;
        Ok(())
    }

    // z.Read
    fn pgzip_read(&mut self, buffer: &mut [u8]) -> Result<usize, CompErr> {
        if let Some(error) = &self.err {
            return Err(error.clone());
        }
        // (the block that ends the stream has no data: the end is a block of its own)
        if buffer.is_empty() || self.last_block {
            return Ok(0);
        }
        self.started = true;
        if self.current.is_empty()
            && let Err(error) = self.next_message() {
                self.err = Some(error.clone());
                return Err(error);
            }
        let avail = &self.current[self.roff..];
        let n = avail.len().min(buffer.len());
        buffer[..n].copy_from_slice(&avail[..n]);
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
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.pgzip_read(buffer).map_err(CompErr::into_io)
    }
}
