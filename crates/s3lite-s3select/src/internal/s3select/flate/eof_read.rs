use std::io::{BufRead, BufReader, Read};
use crate::internal::s3select::flate::br::Br;
use crate::internal::s3select::flate::f_err::FErr;
use crate::internal::s3select::flate::huff::Huff;

// noEOF: io.EOF becomes io.ErrUnexpectedEOF
pub(super) fn no_eof(error: FErr) -> FErr {
    if error == FErr::Eof {
        FErr::UnexpectedEof
    } else {
        error
    }
}

/// bufio.Reader.ReadByte
pub(crate) fn read_byte(reader: &mut Br) -> Result<u8, FErr> {
    loop {
        match reader.fill_buf() {
            Ok([]) => return Err(FErr::Eof),
            Ok(buffer) => {
                let byte = buffer[0];
                reader.consume(1);
                return Ok(byte);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(FErr::Io(error.to_string())),
        }
    }
}

/// io.ReadFull: (bytes read, error); io.EOF for nothing read, io.ErrUnexpectedEOF for a short read.
pub(crate) fn read_full(reader: &mut Br, buffer: &mut [u8]) -> (usize, Option<FErr>) {
    let mut n = 0;
    while n < buffer.len() {
        match reader.read(&mut buffer[n..]) {
            Ok(0) => return (n, Some(if n == 0 { FErr::Eof } else { FErr::UnexpectedEof })),
            Ok(k) => n += k,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return (n, Some(FErr::Io(error.to_string()))),
        }
    }
    (n, None)
}

pub(super) fn fixed_decoder() -> Huff {
    let mut bits = [0i32; 288];
    bits[..144].iter_mut().for_each(|length| *length = 8);
    bits[144..256].iter_mut().for_each(|length| *length = 9);
    bits[256..280].iter_mut().for_each(|length| *length = 7);
    bits[280..].iter_mut().for_each(|length| *length = 8);
    let mut huffman = Huff::new();
    huffman.init(&bits);
    huffman
}
