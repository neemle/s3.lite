use super::*;

#[async_trait]
impl StorageAPI for Drive {
    fn string(&self) -> String {
        self.endpoint.string()
    }

    fn is_online(&self) -> bool {
        true
    }

    fn last_conn(&self) -> Timestamp {
        panic!("unexpected last_conn")
    }

    fn is_local(&self) -> bool {
        self.endpoint.is_local
    }

    fn hostname(&self) -> String {
        self.endpoint.hostname()
    }

    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    fn close(&self) -> Result<()> {
        self.closed.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn get_disk_id(&self) -> Result<String> {
        Ok(self.id.lock().unwrap().clone())
    }

    fn set_disk_id(&self, id: &str) {
        *self.id.lock().unwrap() = id.to_owned();
    }

    fn healing(&self) -> Option<HealingTracker> {
        panic!("unexpected healing")
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (
            self.endpoint.pool_idx as isize,
            self.endpoint.set_idx as isize,
            self.endpoint.disk_idx as isize,
        )
    }

    async fn disk_info(&self, _: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        assert!(options.no_op);
        Ok(self.info.clone())
    }

    async fn write_all(&self, _: &Ctx, volume: String, path: String, data: Vec<u8>) -> Result<()> {
        if let Some(error) = &self.write_error {
            return Err(error.clone().into());
        }
        self.files.lock().unwrap().insert((volume, path), data);
        Ok(())
    }

    async fn read_all(&self, _: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        if let Some(error) = &self.read_error {
            return Err(error.clone().into());
        }
        self.files
            .lock()
            .unwrap()
            .get(&(volume, path))
            .cloned()
            .ok_or_else(|| StorageError::FileNotFound.into())
    }

    async fn rename_file(&self, _: &Ctx, mv: RenameMove) -> Result<()> {
        if let Some(error) = &self.rename_error {
            return Err(error.clone().into());
        }
        let mut files = self.files.lock().unwrap();
        let data = files.remove(&path_key(mv.src)).ok_or(StorageError::FileNotFound)?;
        files.insert(path_key(mv.dst), data);
        Ok(())
    }

    async fn delete(&self, _: &Ctx, volume: String, path: String, _: DeleteOptions) -> Result<()> {
        if let Some(object) = path
            .strip_suffix(XL_STORAGE_FORMAT_FILE)
            .and_then(|prefix| prefix.strip_suffix('/'))
        {
            self.versions.lock().unwrap().remove(&(volume, object.to_owned()));
        } else {
            self.files.lock().unwrap().remove(&(volume, path));
        }
        Ok(())
    }

    async fn create_file(&self, ctx: &Ctx, _: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        if let Some(error) = &self.write_error {
            return Err(error.clone().into());
        }
        let mut data = Vec::new();
        if let Err(error) = source.reader.read_to_end(&mut data).await {
            self.aborted.notify_one();
            return Err(error.into());
        }
        if source.size >= 0 {
            assert_eq!(data.len() as i64, source.size);
        }
        self.write_all(ctx, path.volume, path.path, data).await
    }

    async fn read_file_stream(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        let data = self.read_all(ctx, path.volume, path.path).await?;
        let mut reader = Cursor::new(data);
        reader.set_position(offset as u64);
        Ok(Box::new(reader.take(length as u64)))
    }

    async fn read_file(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        destination: FileSlice<'_>,
        verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        let data = self.read_all(ctx, path.volume, path.path).await?;
        let verifier = verifier.expect("whole-shard read supplies the recorded hash");
        let mut hash = verifier.algorithm.new();
        hash.write_from(&data)?;
        if hash.sum(&[]) != verifier.sum {
            return Err(StorageError::FileCorrupt.into());
        }
        let start = destination.offset as usize;
        let end = start + destination.buf.len();
        let chunk = data.get(start..end).ok_or(StorageError::LessData)?;
        destination.buf.copy_from_slice(chunk);
        Ok(chunk.len() as i64)
    }

    async fn write_metadata(&self, _: &Ctx, _: String, path: StoragePath, info: FileInfo) -> Result<()> {
        if let Some(error) = &self.write_error {
            return Err(error.clone().into());
        }
        self.versions.lock().unwrap().insert(path_key(path), info);
        Ok(())
    }

    async fn read_version(&self, _: &Ctx, loc: VersionLoc, _: ReadOptions) -> Result<FileInfo> {
        let versions = self.versions.lock().unwrap();
        let info = versions.get(&path_key(loc.path)).ok_or(StorageError::FileNotFound)?;
        if !loc.version_id.is_empty() && loc.version_id != info.version_id {
            return Err(StorageError::FileVersionNotFound.into());
        }
        Ok(info.clone())
    }

    async fn check_parts(&self, _: &Ctx, _: String, _: String, info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.checks.lock().unwrap().push(info);
        if let Some(error) = self.check_error {
            return Err(error.into());
        }
        Ok(Box::new(CheckPartsResp {
            results: self.part_status.clone(),
        }))
    }

    async fn verify_file(&self, _: &Ctx, _: String, _: String, info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.verifications.lock().unwrap().push(info);
        Ok(Box::new(CheckPartsResp {
            results: self.part_status.clone(),
        }))
    }

    async fn ns_scanner(&self, _: &Ctx, _: DataUsageCache, _: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("unexpected ns_scanner")
    }

    async fn make_vol(&self, _: &Ctx, _: String) -> Result<()> {
        panic!("unexpected make_vol")
    }

    async fn make_vol_bulk(&self, _: &Ctx, _: Vec<String>) -> Result<()> {
        panic!("unexpected make_vol_bulk")
    }

    async fn list_vols(&self, _: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("unexpected list_vols")
    }

    async fn stat_vol(&self, _: &Ctx, _: String) -> Result<VolInfo> {
        panic!("unexpected stat_vol")
    }

    async fn delete_vol(&self, _: &Ctx, _: String, _: bool) -> Result<()> {
        panic!("unexpected delete_vol")
    }

    async fn walk_dir(&self, _: &Ctx, _: WalkDirOptions, _: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        panic!("unexpected walk_dir")
    }

    async fn delete_version(&self, _: &Ctx, _: StoragePath, _: FileInfo, _: DeleteVersionOpts) -> Result<()> {
        panic!("unexpected delete_version")
    }

    async fn delete_versions(
        &self,
        _: &Ctx,
        _: String,
        _: Vec<FileInfoVersions>,
        _: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected delete_versions")
    }

    async fn delete_bulk(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<()> {
        panic!("unexpected delete_bulk")
    }

    async fn update_metadata(&self, _: &Ctx, _: StoragePath, _: FileInfo, _: UpdateMetadataOpts) -> Result<()> {
        panic!("unexpected update_metadata")
    }

    async fn read_xl(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<RawFileInfo> {
        panic!("unexpected read_xl")
    }

    async fn rename_data(&self, _: &Ctx, _: RenameMove, _: FileInfo, _: RenameOptions) -> Result<RenameDataResp> {
        panic!("unexpected rename_data")
    }

    async fn list_dir(&self, _: &Ctx, _: String, _: StoragePath, _: isize) -> Result<Vec<String>> {
        panic!("unexpected list_dir")
    }

    async fn append_file(&self, _: &Ctx, _: String, _: String, _: Vec<u8>) -> Result<()> {
        panic!("unexpected append_file")
    }

    async fn rename_part(&self, _: &Ctx, _: RenameMove, _: Vec<u8>, _: String) -> Result<()> {
        panic!("unexpected rename_part")
    }

    async fn stat_info_file(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected stat_info_file")
    }

    async fn read_parts(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("unexpected read_parts")
    }

    async fn clean_abandoned_data(&self, _: &Ctx, _: String, _: String) -> Result<()> {
        panic!("unexpected clean_abandoned_data")
    }
}
