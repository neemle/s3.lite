
/// One drive's view of an object: its file info and the inline data (the erasure shard with its bitrot hash).
pub(super) type DriveEntry = (s3lite_types::cmd::FileInfo, Option<Vec<u8>>);
