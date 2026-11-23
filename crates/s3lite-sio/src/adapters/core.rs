use crate::format::{
    DecCore,
    EncCore, SioError,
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
