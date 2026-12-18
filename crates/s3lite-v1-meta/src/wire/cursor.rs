use s3lite_msgp as msgp;
use s3lite_stored_model::MetadataError;

type Read<'record, T> = fn(&'record [u8]) -> anyhow::Result<(T, &'record [u8])>;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Cursor<'record> {
    rest: &'record [u8],
}

impl<'record> Cursor<'record> {
    pub(crate) fn new(rest: &'record [u8]) -> Self {
        Self { rest }
    }

    pub(crate) fn rest(&self) -> &'record [u8] {
        self.rest
    }

    fn take<T>(&mut self, read: Read<'record, T>) -> Result<T, MetadataError> {
        let (value, rest) = read(self.rest).map_err(|_| MetadataError::Corrupt("value"))?;
        self.rest = rest;
        Ok(value)
    }

    pub(crate) fn int(&mut self) -> Result<i64, MetadataError> {
        self.take(msgp::read_int64_bytes)
    }

    pub(crate) fn uint(&mut self) -> Result<u64, MetadataError> {
        self.take(msgp::read_uint64_bytes)
    }


    /// The checksum of a block, read as the loader of the server reads it: a value that is no unsigned 32 bit integer is
    /// refused with the words of the reader.
    pub(crate) fn checksum(&mut self) -> Result<u32, MetadataError> {
        let (value, rest) = msgp::read_uint32_bytes(self.rest).map_err(|error| MetadataError::Refused(error.to_string()))?;
        self.rest = rest;
        Ok(value)
    }
    pub(crate) fn byte(&mut self) -> Result<u8, MetadataError> {
        self.take(msgp::read_uint8_bytes)
    }

    pub(crate) fn binary(&mut self) -> Result<&'record [u8], MetadataError> {
        self.take(msgp::read_bytes_zc)
    }

    pub(crate) fn fixed<const LENGTH: usize>(&mut self) -> Result<[u8; LENGTH], MetadataError> {
        self.binary()?.try_into().map_err(|_| MetadataError::Corrupt("length"))
    }

    pub(crate) fn text(&mut self) -> Result<&'record [u8], MetadataError> {
        self.take(msgp::read_map_key_zc)
    }

    pub(crate) fn array(&mut self) -> Result<u32, MetadataError> {
        self.take(msgp::read_array_header_bytes)
    }

    pub(crate) fn map(&mut self) -> Result<u32, MetadataError> {
        self.take(msgp::read_map_header_bytes)
    }

    pub(crate) fn nil(&mut self) -> bool {
        let found = msgp::is_nil(self.rest);
        if found {
            self.rest = &self.rest[1..];
        }
        found
    }

    pub(crate) fn raw(&mut self) -> Result<&'record [u8], MetadataError> {
        let after = msgp::skip(self.rest).map_err(|_| MetadataError::Corrupt("value"))?;
        let item = &self.rest[..self.rest.len() - after.len()];
        self.rest = after;
        Ok(item)
    }
}
