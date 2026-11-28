use super::*;

impl StorageAPI for MemoryDrive {
    fn string(&self) -> String {
        format!("multipart-drive-{}", self.index)
    }
    fn is_online(&self) -> bool {
        self.online.load(Ordering::SeqCst)
    }
    fn last_conn(&self) -> Timestamp {
        Timestamp::default()
    }
    fn is_local(&self) -> bool {
        self.endpoint.is_local
    }
    fn hostname(&self) -> String {
        String::new()
    }
    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn get_disk_id(&self) -> Result<String> {
        Ok(self.string())
    }
    fn set_disk_id(&self, _id: &str) {
        panic!("multipart must not change disk identity")
    }
    fn healing(&self) -> Option<HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (0, 0, self.index as isize)
    }

    storage_method!(disk_info(drive, _options: DiskInfoOptions) -> Result<DiskInfo> {
        Ok(DiskInfo { healing: drive.healing, ..Default::default() })
    });

    storage_method!(stat_vol(drive, volume: String) -> Result<VolInfo> {
        let contents = drive.contents.lock().unwrap();
        let created = contents.volume_times.get(&volume).copied().ok_or(StorageError::VolumeNotFound)?;
        Ok(VolInfo { name: volume, created, ..Default::default() })
    });

    storage_method!(write_metadata(drive, _original: String, path: StoragePath, info: FileInfo) -> Result<()> {
        if let Some(DriveFault::WriteMetadata(error)) = *drive.fault.lock().unwrap() {
            return Err(error.into());
        }
        drive.contents.lock().unwrap().metadata.insert((path.volume, path.path), info);
        Ok(())
    });

    fn read_version<'drive, 'ctx, 'future>(
        &'drive self,
        ctx: &'ctx Ctx,
        location: VersionLoc,
        _options: ReadOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FileInfo>> + Send + 'future>>
    where
        'drive: 'future,
        'ctx: 'future,
        Self: 'future,
    {
        Box::pin(async move {
            match *self.fault.lock().unwrap() {
                Some(DriveFault::ReadMetadata(error)) => return Err(error.into()),
                Some(DriveFault::CancelMetadataRead) => ctx.cancel(),
                Some(DriveFault::CancelDuringMetadataQuorum) => {
                    return Err(CancelDuringTally(ctx.clone()).into());
                }
                _ => {}
            }
            self.metadata(&location.path.volume, &location.path.path).ok_or_else(|| StorageError::FileNotFound.into())
        })
    }

    storage_method!(read_xl(drive, volume: String, path: String, _read_data: bool) -> Result<RawFileInfo> {
        if let Some(DriveFault::ReadMetadata(error)) = *drive.fault.lock().unwrap() {
            return Err(error.into());
        }
        let file = drive.metadata(&volume, &path).ok_or(StorageError::FileNotFound)?;
        let (_, bytes) = XlMetaV2::encode_file_info(XlMetaSettings::default(), file)?;
        Ok(RawFileInfo { buf: Some(bytes) })
    });

    storage_method!(list_dir(drive, _original: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        match *drive.fault.lock().unwrap() {
            Some(DriveFault::ListDirectory(error)) => return Err(error.into()),
            Some(DriveFault::ListSubdirectory(error)) if !directory.path.is_empty() => return Err(error.into()),
            _ => {}
        }
        let mut names = drive.contents.lock().unwrap().directory_entries(&directory);
        if names.is_empty() {
            return Err(StorageError::FileNotFound.into());
        }
        if count >= 0 {
            names.truncate(count as usize);
        }
        Ok(names)
    });

    storage_method!(create_file<'reader>(
        drive, _original: String, path: StoragePath, source: FileSource<'reader>
    ) -> Result<()> {
        let shard_finish = drive.shard_finish.lock().unwrap().clone();
        if let Some(finish) = &shard_finish
            && !finish.succeeds
        {
            finish.first_close.cancelled().await;
            return Err(StorageError::FileAccessDenied.into());
        }
        let mut contents = Vec::new();
        source.reader.read_to_end(&mut contents).await?;
        if let Some(finish) = shard_finish {
            finish.first_close.cancel();
        }
        drive.contents.lock().unwrap().files.insert((path.volume, path.path), contents);
        Ok(())
    });

    storage_method!(rename_part(drive, paths: RenameMove, metadata: Vec<u8>, parent: String) -> Result<()> {
        let mut contents = drive.contents.lock().unwrap();
        let parent = (paths.dst.volume.clone(), parent);
        match *drive.fault.lock().unwrap() {
            Some(DriveFault::RenamePart(error)) => return Err(error.into()),
            Some(DriveFault::UploadRemovedBeforeRename) => { contents.metadata.remove(&parent); }
            _ => {}
        }
        if !contents.metadata.contains_key(&parent) {
            return Err(PeerError::UploadIDNotFound.into());
        }
        let data = contents.files.remove(&(paths.src.volume, paths.src.path)).ok_or(StorageError::FileNotFound)?;
        contents.files.insert((paths.dst.volume.clone(), format!("{}.meta", paths.dst.path)), metadata);
        contents.files.insert((paths.dst.volume, paths.dst.path), data);
        Ok(())
    });

    storage_method!(read_parts(drive, volume: String, paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        if let Some(DriveFault::ReadPartMetadata(error)) = *drive.fault.lock().unwrap() {
            return Err(error.into());
        }
        let contents = drive.contents.lock().unwrap();
        Ok(paths.into_iter().map(|path| {
            let bytes = contents.files.get(&(volume.clone(), path))?;
            let mut info = Box::<ObjectPartInfo>::default();
            info.unmarshal_msg(bytes).ok()?;
            Some(info)
        }).collect())
    });

    storage_method!(rename_data(
        drive, paths: RenameMove, info: FileInfo, _options: RenameOptions
    ) -> Result<RenameDataResp> {
        if let Some(DriveFault::RenameObject(error)) = *drive.fault.lock().unwrap() {
            return Err(error.into());
        }
        let mut contents = drive.contents.lock().unwrap();
        if contents.metadata.remove(&(paths.src.volume.clone(), paths.src.path.clone())).is_none() {
            return Err(StorageError::FileNotFound.into());
        }
        let source = format!("{}/", paths.src.path);
        let moved: Vec<_> = contents.files.keys().filter(|(volume, path)| {
            volume == &paths.src.volume && path.starts_with(&source)
        }).cloned().collect();
        for key in moved {
            let path = format!("{}/{}", paths.dst.path, key.1.strip_prefix(&source).unwrap());
            let data = contents.files.remove(&key).unwrap();
            contents.files.insert((paths.dst.volume.clone(), path), data);
        }
        let version_id = info.version_id.clone();
        let previous = contents.metadata.insert((paths.dst.volume, paths.dst.path), info);
        let old_data_dir = previous.filter(|file| file.version_id == version_id)
            .map_or_else(String::new, |file| file.data_dir);
        if matches!(*drive.fault.lock().unwrap(), Some(DriveFault::OfflineAfterRename)) {
            drive.set_online(false);
        }
        Ok(RenameDataResp { old_data_dir, ..Default::default() })
    });

    storage_method!(delete_bulk(drive, volume: String, paths: Vec<String>) -> Result<()> {
        let mut contents = drive.contents.lock().unwrap();
        for path in paths {
            contents.files.remove(&(volume.clone(), path));
        }
        Ok(())
    });

    storage_method!(delete(drive, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        if !volume.starts_with('.') && let Some(DriveFault::RemovePreviousData(error)) = *drive.fault.lock().unwrap() {
            return Err(error.into());
        }
        let mut contents = drive.contents.lock().unwrap();
        let prefix = format!("{path}/");
        let keep = |candidate_volume: &str, candidate_path: &str| {
            candidate_volume != volume
                || (candidate_path != path && (!options.recursive || !candidate_path.starts_with(&prefix)))
        };
        contents.metadata.retain(|(volume, path), _| keep(volume, path));
        contents.files.retain(|(volume, path), _| keep(volume, path));
        Ok(())
    });

    unsupported_storage_methods! {
        ns_scanner(_cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache>;
        make_vol(_volume: String) -> Result<()>;
        make_vol_bulk(_volumes: Vec<String>) -> Result<()>;
        list_vols() -> Result<Vec<VolInfo>>;
        delete_vol(_volume: String, _force_delete: bool) -> Result<()>;
        walk_dir<'writer>(
            _options: WalkDirOptions, _writer: &'writer mut (dyn AsyncWrite + Unpin + Send)
        ) -> Result<()>;
        delete_version(_path: StoragePath, _info: FileInfo, _delete: DeleteVersionOpts) -> Result<()>;
        delete_versions(
            _volume: String, _versions: Vec<FileInfoVersions>, _options: DeleteOptions
        ) -> Vec<Option<anyhow::Error>>;
        update_metadata(_path: StoragePath, _info: FileInfo, _options: UpdateMetadataOpts) -> Result<()>;
        read_file<'buffer, 'verifier>(
            _path: StoragePath, _dest: FileSlice<'buffer>, _verifier: Option<&'verifier mut BitrotVerifier>
        ) -> Result<i64>;
        append_file(_volume: String, _path: String, _bytes: Vec<u8>) -> Result<()>;
        read_file_stream(_path: StoragePath, _offset: i64, _length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>>;
        rename_file(_paths: RenameMove) -> Result<()>;
        check_parts(_volume: String, _path: String, _info: FileInfo) -> Result<Box<CheckPartsResp>>;
        verify_file(_volume: String, _path: String, _info: FileInfo) -> Result<Box<CheckPartsResp>>;
        stat_info_file(_volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>>;
        clean_abandoned_data(_volume: String, _path: String) -> Result<()>;
        write_all(_volume: String, _path: String, _bytes: Vec<u8>) -> Result<()>;
        read_all(_volume: String, _path: String) -> Result<Vec<u8>>;
    }
}
