use anyhow::Result;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo, XlMetaV2,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

// The listing storage double fails explicitly on any operation outside the test's read path.
macro_rules! unexpected_calls {
    ($(fn $name:ident($($parameter:ident: $kind:ty),*) -> $output:ty;)+) => {
        $(
            fn $name<'s, 'c, 'a>(&'s self, _ctx: &'c Ctx, $($parameter: $kind),*) -> BoxFuture<'a, $output>
            where
                's: 'a,
                'c: 'a,
                Self: 'a,
            {
                panic!("unexpected drive call: {}", stringify!($name));
            }
        )+
    };
}

pub(super) struct ListingDisk {
    pub(super) file: Option<FileInfo>,
    pub(super) walk: Option<Arc<Vec<u8>>>,
    pub(super) read_error: StorageError,
    pub(super) has_volume: bool,
    pub(super) has_space: bool,
    pub(super) cache_writes: Option<Arc<CacheWrites>>,
    pub(super) walk_limit: Option<Arc<AtomicI32>>,
    pub(super) cancel_during_read: Option<Ctx>,
}

#[derive(Default)]
pub(super) struct CacheWrites {
    pub(super) refuse: bool,
    pub(super) objects: Mutex<Vec<(StoragePath, FileInfo)>>,
}

impl ListingDisk {
    fn stored_file(&self, volume: &str, path: &str) -> Result<FileInfo> {
        if let Some(file) = self
            .file
            .as_ref()
            .filter(|file| file.volume == volume && file.name == path)
        {
            return Ok(file.clone());
        }
        if let Some(cache) = &self.cache_writes {
            let objects = cache.objects.lock().unwrap();
            if let Some((_, file)) = objects
                .iter()
                .rev()
                .find(|(saved_path, _)| saved_path.volume == volume && saved_path.path == path)
            {
                return Ok(file.clone());
            }
        }
        Err(self.read_error.clone().into())
    }
}

impl StorageAPI for ListingDisk {
    fn string(&self) -> String {
        "listing drive".into()
    }
    fn is_online(&self) -> bool {
        true
    }
    fn is_local(&self) -> bool {
        true
    }
    fn last_conn(&self) -> Timestamp {
        Timestamp::default()
    }
    fn get_disk_id(&self) -> Result<String> {
        Ok("listing-drive".into())
    }
    fn hostname(&self) -> String {
        String::new()
    }
    fn endpoint(&self) -> Endpoint {
        unreachable!()
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn set_disk_id(&self, _: &str) {
        unreachable!()
    }
    fn healing(&self) -> Option<HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (0, 0, 0)
    }

    fn disk_info<'s, 'c, 'a>(&'s self, _: &'c Ctx, _: DiskInfoOptions) -> BoxFuture<'a, Result<DiskInfo>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let total = if self.has_space { 1 << 30 } else { 0 };
            Ok(DiskInfo {
                total,
                ..Default::default()
            })
        })
    }

    fn stat_vol<'s, 'c, 'a>(&'s self, _: &'c Ctx, volume: String) -> BoxFuture<'a, Result<VolInfo>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            if !self.has_volume {
                return Err(StorageError::VolumeNotFound.into());
            }
            Ok(VolInfo {
                name: volume,
                ..Default::default()
            })
        })
    }

    fn read_xl<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        volume: String,
        path: String,
        _: bool,
    ) -> BoxFuture<'a, Result<RawFileInfo>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            if let Some(request) = &self.cancel_during_read {
                request.cancel();
            }
            let file = self.stored_file(&volume, &path)?;
            let mut metadata = XlMetaV2::default();
            metadata.add_version(file)?;
            Ok(RawFileInfo {
                buf: Some(metadata.append_to(Vec::new())?),
            })
        })
    }

    fn read_version<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        loc: VersionLoc,
        _: ReadOptions,
    ) -> BoxFuture<'a, Result<FileInfo>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move { self.stored_file(&loc.path.volume, &loc.path.path) })
    }

    fn walk_dir<'s, 'c, 'w, 'a>(
        &'s self,
        _: &'c Ctx,
        options: WalkDirOptions,
        writer: &'w mut (dyn AsyncWrite + Unpin + Send),
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        'w: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            if let Some(limit) = &self.walk_limit {
                limit.store(options.limit, Ordering::SeqCst);
            }
            writer
                .write_all(self.walk.as_deref().expect("unexpected drive walk"))
                .await
                .map_err(Into::into)
        })
    }

    fn create_file<'s, 'c, 'source, 'a>(
        &'s self,
        _: &'c Ctx,
        _: String,
        _: StoragePath,
        _: FileSource<'source>,
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        'source: 'a,
        Self: 'a,
    {
        panic!("unexpected drive file create")
    }

    fn write_metadata<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        _: String,
        path: StoragePath,
        file: FileInfo,
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let cache = self.cache_writes.as_ref().expect("unexpected metacache write");
            if cache.refuse {
                return Err(StorageError::DiskFull.into());
            }
            cache.objects.lock().unwrap().push((path, file));
            Ok(())
        })
    }

    unexpected_calls! {
        fn ns_scanner(_cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache>;
        fn make_vol(_volume: String) -> Result<()>;
        fn make_vol_bulk(_volumes: Vec<String>) -> Result<()>;
        fn list_vols() -> Result<Vec<VolInfo>>;
        fn delete_vol(_volume: String, _force: bool) -> Result<()>;
        fn delete_version(_path: StoragePath, _file: FileInfo, _opts: DeleteVersionOpts) -> Result<()>;
        fn delete_versions(
            _volume: String, _versions: Vec<FileInfoVersions>, _opts: DeleteOptions
        ) -> Vec<Option<anyhow::Error>>;
        fn delete_bulk(_volume: String, _paths: Vec<String>) -> Result<()>;
        fn update_metadata(_path: StoragePath, _file: FileInfo, _opts: UpdateMetadataOpts) -> Result<()>;
        fn list_dir(_origvolume: String, _path: StoragePath, _count: isize) -> Result<Vec<String>>;
        fn append_file(_volume: String, _path: String, _bytes: Vec<u8>) -> Result<()>;
        fn read_file_stream(_path: StoragePath, _offset: i64, _len: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>>;
        fn check_parts(_volume: String, _path: String, _file: FileInfo) -> Result<Box<CheckPartsResp>>;
        fn delete(_volume: String, _path: String, _options: DeleteOptions) -> Result<()>;
        fn rename_data(_mv: RenameMove, _file: FileInfo, _opts: RenameOptions) -> Result<RenameDataResp>;
        fn rename_file(_mv: RenameMove) -> Result<()>;
        fn rename_part(_mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()>;
        fn verify_file(_volume: String, _path: String, _file: FileInfo) -> Result<Box<CheckPartsResp>>;
        fn stat_info_file(_volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>>;
        fn read_parts(_bucket: String, _paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>>;
        fn clean_abandoned_data(_volume: String, _path: String) -> Result<()>;
        fn write_all(_volume: String, _path: String, _bytes: Vec<u8>) -> Result<()>;
        fn read_all(_volume: String, _path: String) -> Result<Vec<u8>>;
    }

    fn read_file<'s, 'c, 'slice, 'verifier, 'a>(
        &'s self,
        _: &'c Ctx,
        _: StoragePath,
        _: FileSlice<'slice>,
        _: Option<&'verifier mut BitrotVerifier>,
    ) -> BoxFuture<'a, Result<i64>>
    where
        's: 'a,
        'c: 'a,
        'verifier: 'a,
        'slice: 'a,
        Self: 'a,
    {
        panic!("unexpected drive file read")
    }
}
