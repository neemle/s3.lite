use anyhow::Result;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint,
    FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError,
    UpdateMetadataOpts, VolInfo, XlMetaV2,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

// Keep the unused surface of the storage port explicit. An unexpected call fails the test.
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

#[derive(Default)]
pub(super) enum Rename {
    #[default]
    Publish,
    PublishThenReadOnly,
    Refuse,
    LoseAcknowledgment,
}

#[derive(Default)]
pub(super) enum Check {
    #[default]
    CheckFiles,
    LostPart,
    Disconnected,
}

pub(super) struct RestoreDrive {
    state: Mutex<DriveState>,
    rename: Rename,
    check: Check,
    replaced_directory: String,
}

struct DriveState {
    online: bool,
    metadata: FileInfo,
    reconnect: Option<(usize, FileInfo)>,
    read_only: bool,
    staged: HashMap<String, Vec<u8>>,
    removed: Vec<(String, String)>,
    renamed: Vec<String>,
}

impl RestoreDrive {
    pub(super) fn new(metadata: FileInfo, rename: Rename, check: Check, replaced_directory: &str) -> Self {
        Self {
            state: Mutex::new(DriveState {
                online: true,
                metadata,
                reconnect: None,
                read_only: false,
                staged: HashMap::new(),
                removed: Vec::new(),
                renamed: Vec::new(),
            }),
            rename,
            check,
            replaced_directory: replaced_directory.into(),
        }
    }

    pub(super) fn metadata(&self) -> FileInfo {
        self.state.lock().unwrap().metadata.clone()
    }

    pub(super) fn disconnect(&self) {
        self.state.lock().unwrap().online = false;
    }

    pub(super) fn reconnect_with(&self, file: FileInfo, missed_convergence_reads: usize) {
        let mut state = self.state.lock().unwrap();
        state.online = false;
        state.reconnect = Some((missed_convergence_reads, file));
    }

    pub(super) fn replace_metadata(&self, file: FileInfo) {
        self.state.lock().unwrap().metadata = file;
    }

    pub(super) fn removed(&self) -> Vec<(String, String)> {
        self.state.lock().unwrap().removed.clone()
    }

    pub(super) fn renamed(&self) -> Vec<String> {
        self.state.lock().unwrap().renamed.clone()
    }

    pub(super) fn staged_paths(&self) -> Vec<String> {
        let mut paths: Vec<_> = self.state.lock().unwrap().staged.keys().cloned().collect();
        paths.sort();
        paths
    }
}

impl StorageAPI for RestoreDrive {
    fn string(&self) -> String {
        "restore unit drive".into()
    }

    fn is_online(&self) -> bool {
        self.state.lock().unwrap().online
    }

    fn last_conn(&self) -> Timestamp {
        unreachable!()
    }
    fn is_local(&self) -> bool {
        unreachable!()
    }
    fn hostname(&self) -> String {
        unreachable!()
    }
    fn endpoint(&self) -> Endpoint {
        unreachable!()
    }
    fn close(&self) -> Result<()> {
        unreachable!()
    }
    fn get_disk_id(&self) -> Result<String> {
        unreachable!()
    }
    fn set_disk_id(&self, _: &str) {
        unreachable!()
    }
    fn healing(&self) -> Option<HealingTracker> {
        unreachable!()
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        unreachable!()
    }

    fn read_xl<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        volume: String,
        path: String,
        read_data: bool,
    ) -> BoxFuture<'a, Result<RawFileInfo>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            assert_eq!(
                (volume, path),
                (state.metadata.volume.clone(), state.metadata.name.clone())
            );
            if !read_data && let Some((missed, file)) = state.reconnect.take() {
                if missed == 0 {
                    state.metadata = file;
                    state.online = true;
                } else {
                    state.reconnect = Some((missed - 1, file));
                }
            }
            if !state.online {
                return Err(StorageError::DiskNotFound.into());
            }
            let mut metadata = XlMetaV2::default();
            metadata.add_version(state.metadata.clone())?;
            Ok(RawFileInfo {
                buf: Some(metadata.append_to(Vec::new())?),
            })
        })
    }

    fn rename_data<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        mv: RenameMove,
        file: FileInfo,
        _: RenameOptions,
    ) -> BoxFuture<'a, Result<RenameDataResp>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            assert_eq!(
                (mv.dst.volume, mv.dst.path),
                (state.metadata.volume.clone(), state.metadata.name.clone())
            );
            state.renamed.push(mv.src.path);
            if matches!(self.rename, Rename::Refuse) {
                return Err(StorageError::DiskNotFound.into());
            }
            state.metadata = file;
            state.read_only = matches!(self.rename, Rename::PublishThenReadOnly);
            if matches!(self.rename, Rename::LoseAcknowledgment) {
                return Err(StorageError::DiskNotFound.into());
            }
            Ok(RenameDataResp {
                old_data_dir: self.replaced_directory.clone(),
                ..Default::default()
            })
        })
    }

    fn write_metadata<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        _: String,
        path: StoragePath,
        mut file: FileInfo,
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            assert_eq!(
                (&path.volume, &path.path),
                (&state.metadata.volume, &state.metadata.name)
            );
            if state.read_only {
                return Err(StorageError::DiskAccessDenied.into());
            }
            file.volume = path.volume;
            file.name = path.path;
            state.metadata = file;
            Ok(())
        })
    }

    fn create_file<'s, 'c, 'source, 'a>(
        &'s self,
        _: &'c Ctx,
        origvolume: String,
        path: StoragePath,
        source: FileSource<'source>,
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        'source: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let mut bytes = Vec::new();
            source.reader.read_to_end(&mut bytes).await?;
            if bytes.len() as i64 != source.size {
                return Err(StorageError::LessData.into());
            }
            let mut state = self.state.lock().unwrap();
            assert_eq!(origvolume, state.metadata.volume);
            state.staged.insert(path.path, bytes);
            Ok(())
        })
    }

    fn check_parts<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        _: String,
        path: String,
        file: FileInfo,
    ) -> BoxFuture<'a, Result<Box<CheckPartsResp>>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            if matches!(self.check, Check::Disconnected) {
                return Err(StorageError::DiskNotFound.into());
            }
            let state = self.state.lock().unwrap();
            let results = file
                .parts
                .iter()
                .map(|part| {
                    let part_path = format!("{path}/{}/part.{}", file.data_dir, part.number);
                    if (matches!(self.check, Check::LostPart) && part.number == 1)
                        || !state.staged.contains_key(&part_path)
                    {
                        CHECK_PART_FILE_NOT_FOUND
                    } else {
                        CHECK_PART_SUCCESS
                    }
                })
                .collect();
            Ok(Box::new(CheckPartsResp { results }))
        })
    }

    fn delete<'s, 'c, 'a>(
        &'s self,
        _: &'c Ctx,
        volume: String,
        path: String,
        options: DeleteOptions,
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            if !state.online {
                return Err(StorageError::DiskNotFound.into());
            }
            assert!(options.recursive);
            let prefix = format!("{path}/");
            state.staged.retain(|name, _| !name.starts_with(&prefix));
            state.removed.push((volume, path));
            Ok(())
        })
    }

    unexpected_calls! {
        fn disk_info(_options: DiskInfoOptions) -> Result<DiskInfo>;
        fn ns_scanner(_cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache>;
        fn make_vol(_volume: String) -> Result<()>;
        fn make_vol_bulk(_volumes: Vec<String>) -> Result<()>;
        fn list_vols() -> Result<Vec<VolInfo>>;
        fn stat_vol(_volume: String) -> Result<VolInfo>;
        fn delete_vol(_volume: String, _force: bool) -> Result<()>;
        fn delete_version(_path: StoragePath, _file: FileInfo, _opts: DeleteVersionOpts) -> Result<()>;
        fn delete_versions(
            _volume: String, _versions: Vec<FileInfoVersions>, _opts: DeleteOptions
        ) -> Vec<Option<anyhow::Error>>;
        fn delete_bulk(_volume: String, _paths: Vec<String>) -> Result<()>;
        fn update_metadata(_path: StoragePath, _file: FileInfo, _opts: UpdateMetadataOpts) -> Result<()>;
        fn read_version(_loc: VersionLoc, _opts: ReadOptions) -> Result<FileInfo>;
        fn list_dir(_origvolume: String, _path: StoragePath, _count: isize) -> Result<Vec<String>>;
        fn append_file(_volume: String, _path: String, _bytes: Vec<u8>) -> Result<()>;
        fn read_file_stream(_path: StoragePath, _offset: i64, _len: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>>;
        fn rename_file(_mv: RenameMove) -> Result<()>;
        fn rename_part(_mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()>;
        fn verify_file(_volume: String, _path: String, _file: FileInfo) -> Result<Box<CheckPartsResp>>;
        fn stat_info_file(_volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>>;
        fn read_parts(_bucket: String, _paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>>;
        fn clean_abandoned_data(_volume: String, _path: String) -> Result<()>;
        fn write_all(_volume: String, _path: String, _bytes: Vec<u8>) -> Result<()>;
        fn read_all(_volume: String, _path: String) -> Result<Vec<u8>>;
    }

    fn walk_dir<'s, 'c, 'writer, 'a>(
        &'s self,
        _: &'c Ctx,
        _: WalkDirOptions,
        _: &'writer mut (dyn AsyncWrite + Unpin + Send),
    ) -> BoxFuture<'a, Result<()>>
    where
        's: 'a,
        'c: 'a,
        'writer: 'a,
        Self: 'a,
    {
        panic!("unexpected drive walk")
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
