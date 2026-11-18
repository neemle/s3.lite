//! The errors the Go decompressors of S3 Select report and the way `Open` tells them apart (select.go: gzip.ErrHeader,
//! gzip.ErrChecksum, zstd.Err*, ... are `errInvalidCompression`; everything else, io.EOF included, is passed on as it
//! is). The Rust codecs report io::Error values of their own; the adapters of progress.rs turn them into `CompErr` so
//! that the texts (`cause(...)`) and the classification are Go's. DOS-83.

/// A decompressor error with Go's identity and text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompErr {
    /// io.EOF
    Eof,
    /// io.ErrUnexpectedEOF
    UnexpectedEof,
    /// gzip.ErrHeader
    Header,
    /// gzip.ErrChecksum
    Checksum,
    /// flate.CorruptInputError and the other deflate errors
    Flate(String),
    /// zstd.ErrMagicMismatch
    ZstdMagicMismatch,
    /// zstd.ErrWindowSizeExceeded
    ZstdWindowSizeExceeded,
    /// zstd.ErrUnknownDictionary
    ZstdUnknownDictionary,
    /// zstd.ErrBlockTooSmall
    ZstdBlockTooSmall,
    /// zstd.ErrWindowSizeTooSmall
    ZstdWindowSizeTooSmall,
    /// a decompressor error that is not one of the sentinels select.go checks
    Other(String),
    /// one of the sentinels (lz4.Err*) with its full text
    Listed(String),
}

impl std::fmt::Display for CompErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompErr::Eof => f.write_str("EOF"),
            CompErr::UnexpectedEof => f.write_str("unexpected EOF"),
            CompErr::Header => f.write_str("gzip: invalid header"),
            CompErr::Checksum => f.write_str("gzip: invalid checksum"),
            CompErr::ZstdMagicMismatch => f.write_str("invalid input: magic number mismatch"),
            CompErr::ZstdWindowSizeExceeded => f.write_str("window size exceeded"),
            CompErr::ZstdUnknownDictionary => f.write_str("unknown dictionary"),
            CompErr::ZstdBlockTooSmall => f.write_str("block too small"),
            CompErr::ZstdWindowSizeTooSmall => f.write_str("invalid input: window size was too small"),
            CompErr::Flate(message) | CompErr::Other(message) | CompErr::Listed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CompErr {}

impl CompErr {
    /// The io::Error handed on through `Read`; EOF and unexpected EOF keep the kind the csv/json readers recognise as
    /// io.EOF (the Go splitters treat both alike).
    pub fn into_io(self) -> std::io::Error {
        let kind = match self {
            CompErr::Eof | CompErr::UnexpectedEof => std::io::ErrorKind::UnexpectedEof,
            _ => std::io::ErrorKind::InvalidData,
        };
        std::io::Error::new(kind, self)
    }

    /// The `CompErr` inside an io::Error, if it carries one.
    pub fn from_io(error: &std::io::Error) -> Option<&CompErr> {
        error.get_ref().and_then(|i| i.downcast_ref::<CompErr>())
    }

    /// errors.Is(err, one of the sentinels of select.go's list) for the gzip and zstd readers.
    pub(crate) fn is_listed_sentinel(&self) -> bool {
        !matches!(self, CompErr::Eof | CompErr::UnexpectedEof | CompErr::Flate(_) | CompErr::Other(_))
    }
}
