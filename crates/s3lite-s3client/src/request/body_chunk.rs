use bytes::Bytes;

pub(super) type BodyChunk = std::result::Result<Bytes, std::io::Error>;
