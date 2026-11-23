use crate::cmd::*;
use crate::prelude::*;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_ctx::Ctx;

// isVolumeRootAlias reports whether p addresses the volume directory itself
// rather than something inside it, i.e. whether pathJoin(volumeDir, p)
// collapses back to volumeDir. That happens only for the empty string and for
// strings made up entirely of separators.
//
// Whitespace must NOT be treated as a separator here, even though
// hasBadPathComponent trims it when comparing a segment against "."/"..".
// path.Clean does not touch spaces, so pathJoin(volumeDir, "  ") is
// "volumeDir/  " - a real directory named two spaces, not the volume root. A
// whitespace-only object key is legal in S3 (IsValidObjectName accepts it) and
// is committed through RenameData on the PutObject path, so rejecting it here
// would fail those writes on every remote drive at once. See
// TestGuardAcceptsEveryLegalObjectName.
//
// Only the slash collapses a component, so only the empty string and strings of slashes alias the volume root;
// backslash, space and period are ordinary file name characters here.
pub(crate) fn is_volume_root_alias(path: &str) -> bool {
    path.bytes().all(|byte| byte == SLASH_SEPARATOR_CHAR as u8)
}

// guardErasureParams rejects a FileInfo from which no meaningful expected shard
// size can be derived, because "no meaningful size" degrades to "everything
// passes" rather than to an error.
//
// checkPart's only integrity test is "st.Size() < expectedSize". Whenever
// ShardFileSize yields 0, that comparison is false for every file that exists -
// including a truncated shard - so the part comes back reported healthy and a
// heal driven by the result skips a shard that actually needs repair. Two
// distinct inputs produce that 0:
//
//   - Unusable erasure parameters with a part of positive size. ShardFileSize
//     returns 0 early so the division cannot panic.
//
//   - A part of NEGATIVE size, with or without usable parameters: numShards
//     floors to 0 and ceilFrac of a negative numerator is 0, so the arithmetic
//     lands on 0 by itself. This one is easy to miss precisely because valid
//     erasure parameters do not save you from it.
//
// Parts of zero length are left alone - ShardFileSize legitimately returns 0
// for them, so they say nothing about whether the metadata is sound.
//
// This is the boundary check; ShardFileSize's own zero-value guard stays as the
// last line of defense against a panic.
pub(crate) fn guard_erasure_params(file_info: &FileInfo) -> Result<()> {
    // Negative sizes share their rule with the storage layer, which also has to
    // cope with metadata already on disk; keep the two from drifting apart by
    // asking the same predicate.
    if file_info.has_negative_part_size() {
        return Err(StorageError::FileCorrupt.into());
    }
    let usable = file_info.erasure.block_size > 0 && file_info.erasure.data_blocks > 0;
    for part in file_info.parts.iter() {
        if part.size > 0 && !usable {
            return Err(StorageError::FileCorrupt.into());
        }
    }
    Ok(())
}

// guardPaths rejects traversal in any of the supplied paths. The empty string
// is allowed: it legitimately names the volume root for listing operations,
// and an empty FileInfo.DataDir is normal for inline and transitioned objects.
//
// Callers pass the entire batch here before invoking storage, so a payload
// mixing a valid target with a malicious one is rejected whole and performs no
// partial work. (This returns on the first offending path; what matters is that
// it runs to a verdict before any element has been acted on.)
pub(crate) fn guard_paths(paths: &[&str]) -> Result<()> {
    for path in paths.iter() {
        if has_bad_path_component(path) {
            return Err(StorageError::FileAccessDenied.into());
        }
    }
    Ok(())
}

// guardObjectPaths is guardPaths plus a rejection of volume-root aliases. It
// applies to the destructive verbs only - rename and bulk delete - because
// those relocate or destroy the volume root when handed one, whereas reads and
// writes of the volume root merely fail on their own.
pub(crate) fn guard_object_paths(paths: &[&str]) -> Result<()> {
    for path in paths.iter() {
        if has_bad_path_component(path) || is_volume_root_alias(path) {
            return Err(StorageError::FileAccessDenied.into());
        }
    }
    Ok(())
}

// guardVersions validates every path-bearing field reachable through a
// DeleteVersions payload: the per-object name, and the DataDir of each version.
// DataDir is joined under the object directory, and may legitimately be empty
// for inline and transitioned objects, so it gets guardPaths - never
// guardObjectPaths.
pub(crate) fn guard_versions(versions: &[FileInfoVersions], options: &DeleteOptions) -> Result<()> {
    guard_paths(&[options.old_data_dir.as_str()])?;
    for object in versions.iter() {
        guard_paths(&[object.name.as_str()])?;
        for file_info in object.versions.iter() {
            guard_paths(&[file_info.data_dir.as_str()])?;
        }
    }
    Ok(())
}
