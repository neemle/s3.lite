
/// jsonSplitSize is the size of each block.
/// Blocks will read this much and find the first following newline.
/// 128KB appears to be a very reasonable default.
pub(crate) const JSON_SPLIT_SIZE: usize = 128 << 10;

/// S3 Select allows up to 1 MiB per input record.
pub(crate) const MAX_CHARS_PER_RECORD: usize = 1 << 20;
