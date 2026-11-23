use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::lz4frame::constants::{ERR_CONTENT_SIZE, ERR_FRAME_CHECKSUM};
use crate::internal::s3select::lz4frame::listed_plain::{listed, plain, unexpected_eof};
use crate::internal::s3select::lz4frame::st::St;
use crate::internal::s3select::lz4frame::blk::Blk;
use crate::internal::s3select::lz4frame::lz4_reader::Lz4Reader;

impl Lz4Reader {
// Frame.CloseR
    pub(super) fn close_frame(&mut self) -> Result<(), CompErr> {
        if self.frame.legacy() {
            return Ok(());
        }
        if self.frame.content_checksum() {
            let want = self.read_u32().map_err(unexpected_eof)?;
            let checksum = self.frame.checksum.sum32();
            if checksum != want {
                return Err(listed(format!(
                    "{ERR_FRAME_CHECKSUM}: got {checksum:x}; expected {want:x}"
                )));
            }
        }
        if self.frame.has_size() && self.frame.size != self.frame.content_size {
            return Err(plain(format!(
                "{}: got {}; expected {}",
                ERR_CONTENT_SIZE, self.frame.size, self.frame.content_size
            )));
        }
        Ok(())
    }

// Reader.Reset: the frame is done, the next one starts
    pub(super) fn reset_frame(&mut self) {
        self.frame.magic = 0;
        self.frame.content_size = 0;
        self.st = St::New;
        self.sticky = None;
        self.data = Vec::new();
        self.idx = 0;
    }

// _State.next / check: the sticky error of the reader
    pub(super) fn fail(&mut self, error: &CompErr, tmpl: &str) {
        let text = tmpl.replace("{}", &error.to_string());
        self.sticky = Some(match error {
            CompErr::Eof => CompErr::Eof,
            CompErr::Listed(_) => CompErr::Listed(text),
            _ => CompErr::Other(text),
        });
        self.st = St::Error;
    }

// after the end of a frame: its trailer and the next frame's header
    pub(super) fn next_frame(&mut self) -> Result<(), CompErr> {
        self.close_frame().inspect_err(|error| {
            self.fail(error, "{}[readState]");
        })?;
        self.reset_frame();
        self.start()
    }

// init + state transition
    pub(super) fn start(&mut self) -> Result<(), CompErr> {
        match self.init() {
            Ok(()) => {
                self.st = St::Read;
                Ok(())
            }
            Err(error) => {
                self.fail(&error, "newState: {}");
                Err(error)
            }
        }
    }

// one pass of Read's loop: data into buf[n..]; Err when the stream ends or breaks
    pub(super) fn fill_once(&mut self, buffer: &mut [u8], n: usize) -> Result<usize, CompErr> {
        loop {
            match self.read_block(&mut buffer[n..]) {
                Ok(k) => return Ok(k),
                Err(Blk::EndOfStream) => self.next_frame()?,
                Err(Blk::Err(CompErr::Eof)) => {
                    let result = self.close_frame();
                    self.reset_frame();
                    let error = result.err().unwrap_or(CompErr::Eof);
                    self.fail(&error, "{}[readState]");
                    return Err(error);
                }
                Err(Blk::Err(error)) => {
                    self.fail(&error, "{}[readState]");
                    return Err(error);
                }
            }
        }
    }

// the part of the current block that is left, as far as `dst` takes it
    pub(super) fn take_buffered(&mut self, destination: &mut [u8]) -> usize {
        let bn = destination.len().min(self.data.len() - self.idx);
        destination[..bn].copy_from_slice(&self.data[self.idx..self.idx + bn]);
        self.idx = if self.idx + bn == self.data.len() {
            0
        } else {
            self.idx + bn
        };
        bn
    }

// Reader.Read: (bytes, error); the buffer is filled across blocks
    pub(super) fn read_go(&mut self, buffer: &mut [u8]) -> (usize, Option<CompErr>) {
        if self.st == St::Error {
            return (0, self.sticky.clone());
        }
        if self.st == St::New
            && let Err(error) = self.start() {
                return (0, Some(error));
            }
        let mut n = 0;
        while n < buffer.len() {
            let mut bn = 0;
            if self.idx == 0 {
                match self.fill_once(buffer, n) {
                    Ok(k) => bn = k,
                    Err(error) => return (n, Some(error)),
                }
            }
            if bn == 0 {
                bn = self.take_buffered(&mut buffer[n..]);
            }
            n += bn;
        }
        (n, None)
    }
}
