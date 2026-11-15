//! PORT OF go-src/cmd/storage-rest-server-guard.go (417 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::vendor::context::Context;

use crate::internal::ioutil as xioutil;
use crate::madmin;

// guardedStorage rejects filesystem paths that arrive from an internode
// payload and would resolve outside the volume they name.
//
// Why here and not in each handler: the global HTTP middleware validates only
// r.URL.Path and r.Form (query arguments), and r.Form is never populated from
// a request body. Paths carried in a msgpack body, or in a grid RPC frame on
// the long-lived /minio/grid/v1 websocket, therefore reach xlStorage
// unvalidated. Every storage-REST and grid handler obtains its StorageAPI from
// storageRESTServer.getStorage(), so wrapping that one call covers all of them
// at once, sees the nested struct fields a per-handler check tends to miss,
// and cannot drift out of sync as handlers are added.
//
// Scope, deliberately narrow:
//
//   - Only *path* arguments are checked here. Volume arguments are validated
//     at the sink by xlStorage.getVolDir, which additionally covers callers
//     that bypass this wrapper entirely (the peer-S3 bucket RPCs). Do not
//     conclude from the absence of a volume check here that volumes are inert.
//
//   - Local callers - the erasure layer talking to its own drives - are not
//     wrapped. Their object names already passed IsValidObjectName at the S3
//     boundary, so wrapping them would add cost and regression risk without
//     adding a control.
#[derive(Clone)]
pub struct guardedStorage {
    pub StorageAPI: Arc<dyn StorageAPI>, // embedded
}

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
// Three characters collapse a component on Windows but not on Unix, so the
// rule is platform-split and exercised from either platform through
// isVolumeRootAliasOn:
//
//   - Backslash is a separator on Windows only. path.Clean never treats it as
//     one, so on Unix "\\" names an ordinary file and is a legal S3 object key;
//     refusing it there would make a distributed cluster reject a write that a
//     single-node server accepts.
//
//   - Space and period are stripped from the end of a path component by the
//     Win32 normalisation layer. A component made only of those characters
//     therefore disappears and the path resolves to its parent - the volume
//     root. Go does not add the \\?\ prefix that would suppress this for the
//     short paths used here, so " " and "..." reach the syscall as an empty
//     component. On Unix they are ordinary filenames and legal object keys.
//
// Note the second point is reasoned from documented Win32 behavior, not from a
// Windows test run: CI is Linux-only, so TestIsVolumeRootAliasIsPlatformCorrect
// pins both branches of the predicate rather than the syscall behavior itself.
pub fn isVolumeRootAlias(p: &str) -> bool {
    isVolumeRootAliasOn(p, std::env::consts::OS == globalWindowsOSName)
}

pub fn isVolumeRootAliasOn(p: &str, windows: bool) -> bool {
    for c in p.bytes() {
        if c == SlashSeparatorChar as u8 {
            continue;
        }
        if windows && (c == b'\\' || c == b' ' || c == b'.') {
            continue;
        }
        return false;
    }
    true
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
pub fn guardErasureParams(fi: &FileInfo) -> Result<()> {
    // Negative sizes share their rule with the storage layer, which also has to
    // cope with metadata already on disk; keep the two from drifting apart by
    // asking the same predicate.
    if fi.HasNegativePartSize() {
        return Err(StorageError::FileCorrupt.into());
    }
    let usable = fi.Erasure.BlockSize > 0 && fi.Erasure.DataBlocks > 0;
    for p in fi.Parts.iter() {
        if p.Size > 0 && !usable {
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
pub fn guardPaths(paths: &[&str]) -> Result<()> {
    for p in paths.iter() {
        if hasBadPathComponent(p) {
            return Err(StorageError::FileAccessDenied.into());
        }
    }
    Ok(())
}

// guardObjectPaths is guardPaths plus a rejection of volume-root aliases. It
// applies to the destructive verbs only - rename and bulk delete - because
// those relocate or destroy the volume root when handed one, whereas reads and
// writes of the volume root merely fail on their own.
pub fn guardObjectPaths(paths: &[&str]) -> Result<()> {
    for p in paths.iter() {
        if hasBadPathComponent(p) || isVolumeRootAlias(p) {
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
pub fn guardVersions(versions: &[FileInfoVersions], opts: &DeleteOptions) -> Result<()> {
    guardPaths(&[opts.OldDataDir.as_str()])?;
    for v in versions.iter() {
        guardPaths(&[v.Name.as_str()])?;
        for fi in v.Versions.iter() {
            guardPaths(&[fi.DataDir.as_str()])?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Metadata operations
// ---------------------------------------------------------------------------

impl guardedStorage {
    pub async fn DeleteVersion(&self, ctx: &Context, volume: String, path: String, fi: FileInfo, forceDelMarker: bool, opts: DeleteOptions) -> Result<()> {
        guardPaths(&[path.as_str(), fi.DataDir.as_str(), opts.OldDataDir.as_str()])?;
        self.StorageAPI.DeleteVersion(ctx, StoragePath::new(volume, path), fi, DeleteVersionOpts { forceDelMarker, opts }).await
    }

    pub async fn DeleteVersions(&self, ctx: &Context, volume: String, versions: Vec<FileInfoVersions>, opts: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        if let Err(err) = guardVersions(&versions, &opts) {
            // The whole batch is refused: validating every element before acting on
            // any of it is what stops a payload mixing a valid target with a
            // malicious one from performing a partial delete.
            let mut errs: Vec<Option<anyhow::Error>> = Vec::with_capacity(versions.len());
            for i in 0..versions.len() {
                errs.push(Some(OwnedErr(&err)));
            }
            return errs;
        }
        self.StorageAPI.DeleteVersions(ctx, volume, versions, opts).await
    }

    pub async fn DeleteBulk(&self, ctx: &Context, volume: String, paths: Vec<String>) -> Result<()> {
        let refs: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
        guardObjectPaths(&refs)?;
        self.StorageAPI.DeleteBulk(ctx, volume, paths).await
    }

    pub async fn WriteMetadata(&self, ctx: &Context, origvolume: String, volume: String, path: String, fi: FileInfo) -> Result<()> {
        guardPaths(&[path.as_str(), fi.DataDir.as_str()])?;
        self.StorageAPI.WriteMetadata(ctx, origvolume, StoragePath::new(volume, path), fi).await
    }

    pub async fn UpdateMetadata(&self, ctx: &Context, volume: String, path: String, fi: FileInfo, opts: UpdateMetadataOpts) -> Result<()> {
        guardPaths(&[path.as_str(), fi.DataDir.as_str()])?;
        self.StorageAPI.UpdateMetadata(ctx, StoragePath::new(volume, path), fi, opts).await
    }

    pub async fn ReadVersion(&self, ctx: &Context, origvolume: String, volume: String, path: String, versionID: String, opts: ReadOptions) -> Result<FileInfo> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.ReadVersion(ctx, VersionLoc { origvolume, path: StoragePath::new(volume, path), versionID }, opts).await
    }

    pub async fn ReadXL(&self, ctx: &Context, volume: String, path: String, readData: bool) -> Result<RawFileInfo> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.ReadXL(ctx, volume, path, readData).await
    }

    pub async fn RenameData(&self, ctx: &Context, srcVolume: String, srcPath: String, fi: FileInfo, dstVolume: String, dstPath: String, opts: RenameOptions) -> Result<RenameDataResp> {
        guardObjectPaths(&[srcPath.as_str(), dstPath.as_str()])?;
        // DataDir is empty for inline and transitioned objects, so it must not be
        // held to the non-empty rule above.
        guardPaths(&[fi.DataDir.as_str()])?;
        self.StorageAPI.RenameData(ctx, RenameMove { src: StoragePath::new(srcVolume, srcPath), dst: StoragePath::new(dstVolume, dstPath) }, fi, opts).await
    }

    // ---------------------------------------------------------------------------
    // File operations
    // ---------------------------------------------------------------------------

    pub async fn ListDir(&self, ctx: &Context, origvolume: String, volume: String, dirPath: String, count: isize) -> Result<Vec<String>> {
        guardPaths(&[dirPath.as_str()])?;
        self.StorageAPI.ListDir(ctx, origvolume, StoragePath::new(volume, dirPath), count).await
    }

    pub async fn ReadFile(&self, ctx: &Context, volume: String, path: String, offset: i64, buf: &mut [u8], verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.ReadFile(ctx, StoragePath::new(volume, path), FileSlice { offset, buf }, verifier).await
    }

    pub async fn AppendFile(&self, ctx: &Context, volume: String, path: String, buf: Vec<u8>) -> Result<()> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.AppendFile(ctx, volume, path, buf).await
    }

    pub async fn CreateFile(&self, ctx: &Context, origvolume: String, volume: String, path: String, size: i64, reader: &mut (dyn AsyncRead + Unpin + Send)) -> Result<()> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.CreateFile(ctx, origvolume, StoragePath::new(volume, path), FileSource { size, reader }).await
    }

    pub async fn ReadFileStream(&self, ctx: &Context, volume: String, path: String, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.ReadFileStream(ctx, StoragePath::new(volume, path), offset, length).await
    }

    pub async fn RenameFile(&self, ctx: &Context, srcVolume: String, srcPath: String, dstVolume: String, dstPath: String) -> Result<()> {
        guardObjectPaths(&[srcPath.as_str(), dstPath.as_str()])?;
        self.StorageAPI.RenameFile(ctx, RenameMove { src: StoragePath::new(srcVolume, srcPath), dst: StoragePath::new(dstVolume, dstPath) }).await
    }

    pub async fn RenamePart(&self, ctx: &Context, srcVolume: String, srcPath: String, dstVolume: String, dstPath: String, meta: Vec<u8>, skipParent: String) -> Result<()> {
        guardObjectPaths(&[srcPath.as_str(), dstPath.as_str()])?;
        guardPaths(&[skipParent.as_str()])?;
        self.StorageAPI.RenamePart(ctx, RenameMove { src: StoragePath::new(srcVolume, srcPath), dst: StoragePath::new(dstVolume, dstPath) }, meta, skipParent).await
    }

    pub async fn CheckParts(&self, ctx: &Context, volume: String, path: String, fi: FileInfo) -> Result<Box<CheckPartsResp>> {
        guardPaths(&[path.as_str(), fi.DataDir.as_str()])?;
        guardErasureParams(&fi)?;
        self.StorageAPI.CheckParts(ctx, volume, path, fi).await
    }

    pub async fn Delete(&self, ctx: &Context, volume: String, path: String, opts: DeleteOptions) -> Result<()> {
        guardPaths(&[path.as_str(), opts.OldDataDir.as_str()])?;
        self.StorageAPI.Delete(ctx, volume, path, opts).await
    }

    pub async fn VerifyFile(&self, ctx: &Context, volume: String, path: String, fi: FileInfo) -> Result<Box<CheckPartsResp>> {
        guardPaths(&[path.as_str(), fi.DataDir.as_str()])?;
        guardErasureParams(&fi)?;
        self.StorageAPI.VerifyFile(ctx, volume, path, fi).await
    }

    pub async fn StatInfoFile(&self, ctx: &Context, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.StatInfoFile(ctx, volume, path, glob).await
    }

    // ReadParts is a read, so it gets guardPaths rather than guardObjectPaths: the
    // volume-root alias rule exists because rename and delete *relocate or destroy*
    // the root, whereas a read of it merely fails to find part.N. Applying the
    // stricter rule here would widen the false-positive surface for no gain.
    pub async fn ReadParts(&self, ctx: &Context, bucket: String, partMetaPaths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        let refs: Vec<&str> = partMetaPaths.iter().map(|s| s.as_str()).collect();
        guardPaths(&refs)?;
        self.StorageAPI.ReadParts(ctx, bucket, partMetaPaths).await
    }

    pub async fn CleanAbandonedData(&self, ctx: &Context, volume: String, path: String) -> Result<()> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.CleanAbandonedData(ctx, volume, path).await
    }

    pub async fn WriteAll(&self, ctx: &Context, volume: String, path: String, b: Vec<u8>) -> Result<()> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.WriteAll(ctx, volume, path, b).await
    }

    pub async fn ReadAll(&self, ctx: &Context, volume: String, path: String) -> Result<Vec<u8>> {
        guardPaths(&[path.as_str()])?;
        self.StorageAPI.ReadAll(ctx, volume, path).await
    }

    // ---------------------------------------------------------------------------
    // Directory walks and scanning
    // ---------------------------------------------------------------------------

    pub async fn WalkDir(&self, ctx: &Context, opts: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        // FilterPrefix and ForwardTo are only string-compared against readDir
        // output, they never reach a path join.
        guardPaths(&[opts.Bucket.as_str(), opts.BaseDir.as_str()])?;
        self.StorageAPI.WalkDir(ctx, opts, wr).await
    }

    // NSScanner is the one StorageAPI method that reaches the filesystem without
    // passing through getVolDir: the scanner joins cache.Info.Name onto drivePath
    // directly (see scanFolder). It is therefore guarded here rather than at the
    // sink. Today an unregistered bucket name is also rejected further down by
    // globalBucketObjectLockSys, but that is a lookup in an unrelated subsystem,
    // not a containment boundary.
    pub async fn NSScanner(
        &self,
        ctx: &Context,
        cache: dataUsageCache,
        updates: Option<mpsc::Sender<dataUsageEntry>>,
        scanMode: madmin::HealScanMode,
        shouldSleep: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<dataUsageCache> {
        if let Err(err) = guardPaths(&[cache.Info.Name.as_str()]) {
            // The caller blocks until updates is closed; NSScanner owns closing it.
            drop(updates); // xioutil.SafeClose(updates)
            return Err(err);
        }
        self.StorageAPI.NSScanner(ctx, cache, NSScannerOpts { updates, scanMode, shouldSleep }).await
    }
}

// Go struct embedding: promoted StorageAPI methods (DiskInfo, GetDiskID, MakeVol, ...)
// resolve through Deref to the wrapped StorageAPI.
impl std::ops::Deref for guardedStorage {
    type Target = Arc<dyn StorageAPI>;
    fn deref(&self) -> &Self::Target {
        &self.StorageAPI
    }
}
