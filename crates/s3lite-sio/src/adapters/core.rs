use std::task::Context as TaskContext;
use std::io::Read;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use crate::format::{
    AEAD, Cipher, Config, DecCore, ERR_PACKAGE_OUT_OF_ORDER, ERR_PAYLOAD_TOO_SHORT,
    ERR_UNEXPECTED_DATA, ERR_UNEXPECTED_EOF, ERR_UNSUPPORTED_CIPHER, ERR_UNSUPPORTED_VERSION,
    EncCore, FINAL_FLAG, HEADER_SIZE, MAX_PAYLOAD_SIZE, SioError, TAG_SIZE, VERSION10, VERSION20,
    io_err,
};

pub(in super::super) enum Core {
    Enc(EncCore),
    Dec(DecCore),
}

impl Core {
pub(super) fn available(&self) -> &[u8] {
        match self {
            Core::Enc(encryptor) => encryptor.available(),
            Core::Dec(decryptor) => decryptor.available(),
        }
    }

pub(super) fn consume(&mut self, n: usize) {
        match self {
            Core::Enc(encryptor) => encryptor.consume(n),
            Core::Dec(decryptor) => decryptor.consume(n),
        }
    }

pub(super) fn drained(&self) -> bool {
        match self {
            Core::Enc(encryptor) => encryptor.drained(),
            Core::Dec(decryptor) => decryptor.drained(),
        }
    }

pub(super) fn feed(&mut self, data: &[u8]) -> std::result::Result<(), SioError> {
        match self {
            Core::Enc(encryptor) => {
                encryptor.feed(data);
                Ok(())
            }
            Core::Dec(decryptor) => decryptor.feed(data),
        }
    }

pub(super) fn finish(&mut self) -> std::result::Result<(), SioError> {
        match self {
            Core::Enc(encryptor) => {
                encryptor.finish();
                Ok(())
            }
            Core::Dec(decryptor) => decryptor.finish(),
        }
    }
}
