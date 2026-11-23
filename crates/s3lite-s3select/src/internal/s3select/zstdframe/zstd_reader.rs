use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use xxhash_rust::xxh64::Xxh64;
use zstd::stream::raw::Operation;
use crate::internal::s3select::zstdframe::constants::{FCS_UNKNOWN, MAX_COMPRESSED_BLOCK};
use crate::internal::s3select::zstdframe::other_libzstd::{other, zstd_err};
use crate::internal::s3select::zstdframe::frame::Frame;
use crate::internal::s3select::zstdframe::hdr::Hdr;

/// A zstd stream reader with klauspost's framing.
pub(crate) struct ZstdReader {
    inner: Box<dyn Read + Send>,
    dec: zstd::stream::raw::Decoder<'static>,
    frame: Option<Frame>,
    out: Vec<u8>,
    pos: usize,
    // the error that follows the data in `out`
    pending: Option<CompErr>,
    sticky: Option<CompErr>,
}

impl ZstdReader {
/// zstd.NewReader(r, WithDecoderMaxWindow(64 MiB)): nothing is read yet
    pub fn new(reader: impl Read + Send + 'static) -> ZstdReader {
        let mut dec = zstd::stream::raw::Decoder::new().expect("libzstd allocates a decoder");
        // (a window log libzstd accepts)
        let _ = dec.set_parameter(zstd::zstd_safe::DParameter::WindowLogMax(26));
        ZstdReader {
            inner: Box::new(reader),
            dec,
            frame: None,
            out: Vec::new(),
            pos: 0,
            pending: None,
            sticky: None,
        }
    }

// readerWrapper.readSmall / readBig: io.ReadFull, an end of the input is io.ErrUnexpectedEOF
    fn read_small(&mut self, n: usize) -> Result<Vec<u8>, CompErr> {
        let mut buffer = vec![0u8; n];
        let mut got = 0;
        while got < n {
            match self.inner.read(&mut buffer[got..]) {
                Ok(0) => return Err(CompErr::UnexpectedEof),
                Ok(k) => got += k,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => {
                    return Err(CompErr::from_io(&error)
                        .cloned()
                        .unwrap_or_else(|| CompErr::Other(error.to_string())))
                }
            }
        }
        Ok(buffer)
    }

// the magic of the next frame, skippable frames are skipped; io.EOF when nothing is left
    fn read_magic(&mut self) -> Result<[u8; 4], CompErr> {
        loop {
            let first = self.read_small(1).map_err(|_| CompErr::Eof)?;
            let rest = self.read_small(3)?;
            let signal = [first[0], rest[0], rest[1], rest[2]];
            if signal[1..4] != [0x2a, 0x4d, 0x18] || signal[0] & 0xf0 != 0x50 {
                return Ok(signal);
            }
            let n = self.read_small(4)?;
            let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
            self.skip(n)?;
        }
    }

// readerWrapper.skipN
    fn skip(&mut self, n: usize) -> Result<(), CompErr> {
        let mut left = n;
        while left > 0 {
            let k = left.min(8192);
            self.read_small(k)?;
            left -= k;
        }
        Ok(())
    }

// frameDec.reset: the frame header
    fn read_frame(&mut self) -> Result<Frame, CompErr> {
        let signal = self.read_magic()?;
        if signal != [0x28, 0xb5, 0x2f, 0xfd] {
            return Err(CompErr::ZstdMagicMismatch);
        }
        let fhd = self.read_small(1)?[0];
        let single = fhd & (1 << 5) != 0;
        if fhd & (1 << 3) != 0 {
            return Err(other("reserved bit set on frame header"));
        }
        let window = if single { 0 } else { self.read_window()? };
        let dict = self.read_small(if fhd & 3 == 3 { 4 } else { (fhd & 3) as usize })?;
        let fcs_size = if fhd >> 6 == 0 {
            usize::from(single)
        } else {
            1 << (fhd >> 6)
        };
        let fcs = self.read_small(fcs_size)?;
        Hdr {
            fhd,
            single,
            window,
            dict,
            fcs,
        }
        .into_frame()
    }

// the window descriptor
    fn read_window(&mut self) -> Result<u64, CompErr> {
        let wd = self.read_small(1)?[0];
        let base = 1u64 << (10 + (wd >> 3));
        Ok(base + (base / 8) * (wd & 7) as u64)
    }

// blockDec.reset: (last, the block as it is on the stream: header and data)
    fn read_block_raw(&mut self, window: u64) -> Result<(bool, Vec<u8>), CompErr> {
        let hdr = self.read_small(3)?;
        let bh = hdr[0] as u32 | (hdr[1] as u32) << 8 | (hdr[2] as u32) << 16;
        let (last, typ, mut csize) = (bh & 1 != 0, (bh >> 1) & 3, (bh >> 3) as usize);
        match typ {
            3 => return Err(other("invalid input: reserved block type encountered")),
            1 | 0 if csize > MAX_COMPRESSED_BLOCK || csize as u64 > window => {
                return Err(CompErr::ZstdWindowSizeExceeded)
            }
            2 if csize > MAX_COMPRESSED_BLOCK || csize as u64 > window => {
                return Err(other("invalid input: compressed size too big"))
            }
            2 if csize < 2 => return Err(CompErr::ZstdBlockTooSmall),
            1 => csize = 1,
            _ => {}
        }
        let mut block = hdr;
        block.extend(self.read_small(csize)?);
        Ok((last, block))
    }

// libzstd decodes the bytes of a block (the frame header goes in with the first one)
    fn decode(&mut self, bytes: &[u8]) -> Result<Vec<u8>, CompErr> {
        use zstd::zstd_safe::{InBuffer, OutBuffer};
        let (mut out, mut obuf) = (Vec::new(), vec![0u8; MAX_COMPRESSED_BLOCK + 1]);
        let mut input = InBuffer::around(bytes);
        while input.pos < bytes.len() {
            let mut output = OutBuffer::around(&mut obuf[..]);
            self.dec.run(&mut input, &mut output).map_err(|error| zstd_err(&error))?;
            let n = output.pos();
            out.extend_from_slice(&obuf[..n]);
        }
        Ok(out)
    }

// the checksum that follows the last block of a frame that has one
    fn read_checksum(&mut self, last: bool) -> Result<Option<u32>, CompErr> {
        if !(last && self.frame.as_ref().expect("frame").has_crc) {
            return Ok(None);
        }
        let checksum = self.read_small(4)?;
        Ok(Some(u32::from_le_bytes([checksum[0], checksum[1], checksum[2], checksum[3]])))
    }

// one block: its data and the error that follows it
    fn next_block(&mut self) -> Result<(Vec<u8>, Option<CompErr>), CompErr> {
        if self.frame.is_none() {
            self.frame = Some(self.read_frame()?);
        }
        let window = self.frame.as_ref().expect("frame").window;
        let (last, bytes) = self.read_block_raw(window)?;
        let want_crc = self.read_checksum(last)?;
        let out = match self.decode_block(window, bytes) {
            Ok(out) => out,
            Err(error) => {
                if last {
                    self.frame = None;
                }
                self.drain();
                return Err(error);
            }
        };
        let error = self.check_block(&out, last, want_crc);
        if last {
            self.frame = None;
            // (resetting the session of the decoder cannot fail)
            let _ = self.dec.reinit();
        }
        if error.is_some() {
            self.drain();
        }
        Ok((out, error))
    }

// the content of a block (the frame header goes in with the first one); a block may not decode to more than the
    // window
    fn decode_block(&mut self, window: u64, mut block: Vec<u8>) -> Result<Vec<u8>, CompErr> {
        let mut input = std::mem::take(&mut self.frame.as_mut().expect("frame").header);
        input.append(&mut block);
        let out = self.decode(&input)?;
        let max_block = window.min(MAX_COMPRESSED_BLOCK as u64);
        if out.len() as u64 > max_block {
            return Err(CompErr::Other(format!(
                "output bigger than max block size ({max_block})"
            )));
        }
        Ok(out)
    }

// After a block that does not decode or does not check the stream decoder of klauspost reads on: its goroutine
    // parses the frames and blocks up to the end of the input (or the first damage in the framing) before the error is
    // reported.
    fn drain(&mut self) {
        loop {
            let window = match self.frame.as_ref() {
                Some(f) => f.window,
                None => match self.read_frame() {
                    Ok(f) => {
                        let w = f.window;
                        self.frame = Some(f);
                        w
                    }
                    Err(_) => return,
                },
            };
            match self.read_block_raw(window) {
                Ok((true, _)) if !self.skip_checksum() => return,
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

// the end of a frame in `drain`: its checksum is read over; false when the input ends there
    fn skip_checksum(&mut self) -> bool {
        let has_crc = self.frame.as_ref().is_some_and(|f| f.has_crc);
        self.frame = None;
        !has_crc || self.read_small(4).is_ok()
    }

// the frame size, then the checksum of the frame
    fn check_block(&mut self, out: &[u8], last: bool, want_crc: Option<u32>) -> Option<CompErr> {
        let f = self.frame.as_mut().expect("frame");
        f.decoded += out.len() as u64;
        if f.decoded > f.fcs {
            return Some(other("frame size exceeded"));
        }
        if last && f.fcs != FCS_UNKNOWN && f.decoded != f.fcs {
            return Some(other("frame size does not match size on stream"));
        }
        if f.has_crc {
            f.crc.update(out);
        }
        match want_crc {
            Some(w) if f.crc.digest() as u32 != w => Some(other("CRC check failed")),
            _ => None,
        }
    }
}

impl ZstdReader {
// what the reader says once the data is used up: the error that follows it (kept from then on), or the end of the
    // input
    fn finish(&mut self, error: CompErr) -> std::io::Result<usize> {
        self.sticky = Some(error.clone());
        if error == CompErr::Eof {
            Ok(0)
        } else {
            Err(error.into_io())
        }
    }
}

impl Read for ZstdReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if self.pos < self.out.len() {
                let n = buffer.len().min(self.out.len() - self.pos);
                buffer[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if let Some(error) = self.pending.take().or_else(|| self.sticky.clone()) {
                return self.finish(error);
            }
            match self.next_block() {
                Ok((data, error)) => (self.out, self.pos, self.pending) = (data, 0, error),
                Err(error) => self.pending = Some(error),
            }
        }
    }
}
