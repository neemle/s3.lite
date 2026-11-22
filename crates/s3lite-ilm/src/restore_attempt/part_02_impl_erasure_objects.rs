use std::sync::Arc;
use s3lite_types::domain::types::ErasureError;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::ErasureServerPools;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::FileInfoOpts;
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use crate::RESTORE_FIELD_KEYS;
use s3lite_types::cmd::RawFileInfo;
use s3lite_types::domain::types::RequestError;
use s3lite_types::cmd::RestoreAttempt;
use s3lite_types::cmd::RestoreError;
use crate::RestoreGeneration;
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::Revision;
use s3lite_service_core::cmd::RevisionKey;
use s3lite_types::cmd::StorageError;
use s3lite_ports::cmd::TransitionOptions;
use s3lite_service_core::cmd::VersionQuorum;
use s3lite_types::cmd::XlMetaV2;
use s3lite_types::cmd::XlMetaV2ShallowVersion;
use anyhow::anyhow;
use s3lite_types::cmd::get_file_info;
use s3lite_types::cmd::is_err_bucket_not_found;
use s3lite_types::cmd::is_err_method_not_allowed;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::reloc::ilm::parse_restore_obj_status;
use s3lite_service_core::cmd::read_all_raw_file_info;
use crate::restore_neutral_revision;
use s3lite_types::cmd::restore_version_id;
use s3lite_erasure::cmd::shuffle_disks_and_parts_metadata;
use s3lite_service_core::cmd::storage_log_if;
use s3lite_types::cmd::to_object_err;
use s3lite_service_core::cmd::version_revision;
use s3lite_erasure::cmd::write_unique_file_info;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;

/// A version of an object: the address the restore code works on.
#[derive(Clone, Copy)]
pub struct VersionRef<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub version_id: &'a str,
}

/// The drives of a pool do not hold the version at all.
pub fn version_is_absent(error: &Error) -> bool {
    [StorageError::FileVersionNotFound, StorageError::FileNotFound].iter().any(|absent| s3lite_errkit::has(error, absent))
}

/// The object, its version or its bucket is gone: there is no marker to clear (no short circuit: every kind is asked).
pub fn version_is_gone(error: &Error) -> bool {
    is_err_object_not_found(error) | is_err_version_not_found(error) | is_err_method_not_allowed(error) | is_err_bucket_not_found(error)
}

impl VersionRef<'_> {
    /// `error` as the S3 API reports it for this version.
    pub fn object_err(&self, error: Error) -> Error {
        to_object_err(error, &[self.bucket, self.object, self.version_id])
    }
}

/// The revisions that the drives of a set hold of one version, and what each drive holds.
struct DriveRevisions {
    held: Vec<Option<RevisionKey>>,
    revisions: HashMap<RevisionKey, Revision>,
}

impl DriveRevisions {
    fn new(drive_count: usize) -> DriveRevisions {
        DriveRevisions { held: vec![None; drive_count], revisions: HashMap::new() }
    }

    fn record(&mut self, drive_index: usize, version: &XlMetaV2ShallowVersion, meta_v: u8, key: RevisionKey) {
        self.held[drive_index] = Some(key.clone());
        self.revisions.entry(key).or_insert_with(|| Revision { ver: version.clone(), meta_v, count: 0 }).count += 1;
    }

    /// The revision that a majority of the drives, and the read quorum of the version, hold.
    fn accepted(&self, reader: &GenerationReader<'_>) -> Option<RevisionKey> {
        let mut best: Option<(&RevisionKey, &Revision)> = None;
        for (key, revision) in self.revisions.iter() {
            if best.is_none_or(|(_, best_revision)| revision.count > best_revision.count) {
                best = Some((key, revision));
            }
        }
        let (key, revision) = best?;
        let drive_count = reader.disks.len();
        if revision.count < drive_count / 2 + 1 {
            return None;
        }
        let VersionRef { bucket, object, .. } = reader.version;
        let read_quorum = VersionQuorum { erasure: reader.erasure_objects, ctx: reader.ctx, object: ObjectRef::new(bucket, object), drive_count }.read_quorum(&revision.ver, revision.meta_v);
        (revision.count >= read_quorum).then(|| key.clone())
    }
}

/// Reads the authoritative generation of one version from the drives of a set.
struct GenerationReader<'a> {
    erasure_objects: &'a ErasureObjects,
    ctx: &'a Ctx,
    version: VersionRef<'a>,
    disks: Vec<Option<Arc<dyn StorageAPI>>>,
    raws: Vec<RawFileInfo>,
}

impl GenerationReader<'_> {
    /// What each drive holds of the version: its full revision, and its revision without the restore fields; and the
    /// number of drives that do not hold the version.
    fn scan(&self, errs: &[Option<Error>], version_uuid: [u8; 16]) -> (DriveRevisions, DriveRevisions, usize) {
        let drive_count = self.disks.len();
        let (mut full, mut neutral) = (DriveRevisions::new(drive_count), DriveRevisions::new(drive_count));
        let mut absent = 0usize;
        for (index, error) in errs.iter().enumerate() {
            if let Some(error) = error {
                absent += usize::from(s3lite_errkit::has(error, &StorageError::FileNotFound) || s3lite_errkit::has(error, &StorageError::VolumeNotFound));
                continue;
            }
            let mut xl = XlMetaV2::default();
            if xl.load_or_convert(self.raws[index].buf.as_deref().unwrap_or(&[])).is_err() {
                continue;
            }
            let Some(version) = xl.versions.iter().find(|version| version.header.version_id == version_uuid && !version.header.free_version()) else {
                absent += 1;
                continue;
            };
            full.record(index, version, xl.meta_v, version_revision(version, xl.meta_v));
            if let Some(neutral_key) = restore_neutral_revision(version, xl.meta_v) {
                neutral.record(index, version, xl.meta_v, neutral_key);
            }
        }
        (full, neutral, absent)
    }

    /// Notes the attempt whose ongoing marker the drive holds.
    fn note_ongoing(generation: &mut RestoreGeneration, file_info: &FileInfo) {
        let marker = file_info.metadata.get(xhttp::AMZ_RESTORE).cloned().unwrap_or_default();
        if parse_restore_obj_status(&marker).is_ok_and(|state| state.ongoing()) {
            generation.ongoing.insert(file_info.metadata.get(RESTORE_ATTEMPT_KEY).cloned().unwrap_or_default(), true);
        }
    }

    /// The generation that the drives holding `best_key` agree on.
    fn assemble(&self, best_key: &RevisionKey, held: &[Option<RevisionKey>], mut generation: RestoreGeneration) -> Result<RestoreGeneration> {
        let VersionRef { bucket, object, version_id } = self.version;
        // A drive that holds the revision has an entry that parsed when the drives were scanned.
        let holders = held.iter().enumerate().filter(|(_, drive_key)| drive_key.as_ref() == Some(best_key)).filter_map(|(index, _)| {
            let options = FileInfoOpts { data: true, ..Default::default() };
            get_file_info(self.raws[index].buf.as_deref().unwrap_or(&[]), bucket, object, version_id, options).ok().map(|file_info| (index, file_info))
        });
        for (index, file_info) in holders {
            generation.drives[index] = file_info.clone();
            generation.disks[index] = self.disks[index].clone();
            if generation.split {
                Self::note_ongoing(&mut generation, &file_info);
            }
            if !generation.fi.is_valid() {
                generation.fi = file_info;
            }
        }
        // A delete marker is valid as it is.
        generation.fi.is_valid().then_some(()).ok_or(ErasureError::ReadQuorum)?;
        if generation.split {
            for key in RESTORE_FIELD_KEYS.iter() {
                generation.fi.metadata.remove(*key);
            }
        }
        Ok(generation)
    }
}

impl ErasureObjects {
    /// The version ID that `version` addresses: an empty one addresses the latest version, as a direct restore may.
    async fn resolve_restore_version_id(&self, version: VersionRef<'_>) -> Result<String> {
        if !version.version_id.is_empty() {
            return Ok(version.version_id.to_string());
        }
        let options = ObjectOptions {
            no_lock: true,
            transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest::default())), ..Default::default() },
            ..Default::default()
        };
        let (file_info, _, _) = self.get_object_file_info(version.bucket, version.object, &options, false).await?;
        Ok(restore_version_id(&file_info.version_id))
    }

    // readRestoreGeneration selects the authoritative generation of a version,
    // or fails closed: a revision that only some drives hold, such as one a
    // failed metadata update left behind, is never selected. An empty version ID
    // addresses the latest version, as a direct restore may.
    pub async fn read_restore_generation(&self, ctx: &Ctx, version: VersionRef<'_>) -> Result<RestoreGeneration> {
        let version_id = self.resolve_restore_version_id(version).await?;
        let version = VersionRef { version_id: &version_id, ..version };
        let mut version_uuid: [u8; 16] = [0u8; 16];
        if version_id != NULL_VERSION_ID {
            version_uuid = uuid::Uuid::parse_str(&version_id).ok().map(|id| *id.as_bytes()).ok_or(StorageError::FileVersionNotFound)?;
        }
        let disks = self.get_disks();
        let drive_count = disks.len();
        let (raws, errs) = read_all_raw_file_info(&disks, version.bucket, version.object, true).await;
        let reader = GenerationReader { erasure_objects: self, ctx, version, disks, raws };
        let (full, neutral, absent) = reader.scan(&errs, version_uuid);
        let generation = RestoreGeneration {
            drives: vec![FileInfo::default(); drive_count],
            disks: vec![None; drive_count],
            revs: full.held.clone(),
            ..Default::default()
        };
        if let Some(best_key) = full.accepted(&reader) {
            return reader.assemble(&best_key, &full.held, generation);
        }
        let Some(best_key) = neutral.accepted(&reader) else {
            // The drives that do not hold the version outnumber the ones that disagree.
            return Err(if absent >= drive_count / 2 + 1 { StorageError::FileVersionNotFound.into() } else { ErasureError::ReadQuorum.into() });
        };
        reader.assemble(&best_key, &neutral.held, RestoreGeneration { split: true, ongoing: HashMap::new(), ..generation })
    }

    // updateRestoreStatus rewrites the restore fields of one stored version. It
    // selects the authoritative generation of the version, see
    // readRestoreGeneration, patches only the restore fields onto exactly that
    // generation, keeping every other field and its ModTime, and writes it back
    // only to the drives that hold it. The caller holds the object lock. update
    // edits the metadata in place, or returns an error, RestoreError::RestoreUnchanged to
    // write nothing; ongoing names the attempts whose ongoing marker the
    // generation holds. A failed read never removes the version, and a failed
    // write puts the generation it read back.
    pub async fn update_restore_status(&self, ctx: &Ctx, version: VersionRef<'_>, update: &mut (dyn FnMut(&ObjectInfo, &mut HashMap<String, String>, &HashMap<String, bool>) -> Result<()> + Send)) -> (ObjectInfo, Option<Error>) {
        let VersionRef { bucket, object, version_id } = version;
        let generation = match self.read_restore_generation(ctx, version).await {
            Err(error) => return (ObjectInfo::default(), Some(version.object_err(error))),
            Ok(generation) => generation,
        };
        let mut file_info = generation.fi.clone();
        let object_info = file_info.to_object_info(self.deps.cfg, bucket, object, false);
        if file_info.deleted {
            return (object_info, Some(to_object_err(RequestError::MethodNotAllowed.into(), &[bucket, object])));
        }
        let mut ongoing = generation.ongoing.clone();
        if !generation.split && object_info.restore_ongoing {
            ongoing = HashMap::from([(object_info.user_defined.get(RESTORE_ATTEMPT_KEY).cloned().unwrap_or_default(), true)]);
        }
        let mut metadata = file_info.metadata.clone();
        if let Err(error) = update(&object_info, &mut metadata, &ongoing) {
            return (object_info, Some(error));
        }
        let writer = GenerationWriter { ctx, erasure_objects: self, generation: &generation, file_info: &file_info, bucket, object };
        if let Some(error) = writer.write(&|_: &FileInfo| metadata.clone()).await {
            // Without the read generation back, its drives could hold two
            // revisions and no quorum for either. A split that stays differs
            // only in restore fields, which the next write or reset resolves.
            if let Some(put_back_error) = writer.write(&|drive: &FileInfo| drive.metadata.clone()).await {
                storage_log_if(ctx, Some(&anyhow!("Unable to put back the restore status of {bucket}/{object}({version_id}): {put_back_error}")), &[]);
            }
            return (object_info, Some(to_object_err(error, &[bucket, object])));
        }
        file_info.metadata = metadata;
        (file_info.to_object_info(self.deps.cfg, bucket, object, false), None)
    }

    // clearRestoreStatus makes a version retryable again while the attempt still
    // owns its ongoing marker. It never brings back an earlier completed status:
    // POST only starts a restore when that restored copy is gone.
    pub async fn clear_restore_status(&self, ctx: &Ctx, version: VersionRef<'_>, attempt: Option<&RestoreAttempt>) -> Result<()> {
        let (_, error) = self.update_restore_status(ctx, version, &mut |object_info: &ObjectInfo, metadata: &mut HashMap<String, String>, ongoing: &HashMap<String, bool>| -> Result<()> {
            if attempt.is_some_and(|attempt| !attempt.targets(object_info)) {
                return Err(anyhow::Error::new(RestoreError::RestoreUnchanged));
            }
            let attempt_id = attempt.map(|attempt| attempt.id.clone()).unwrap_or_default();
            // Clear only this attempt's marker. Where drives disagree, another
            // attempt's marker may be the acknowledged one: leave that to it,
            // or to a later POST, which takes it over under the lock.
            if *ongoing != HashMap::from([(attempt_id, true)]) {
                return Err(anyhow::Error::new(RestoreError::RestoreUnchanged));
            }
            for key in [xhttp::AMZ_RESTORE, xhttp::AMZ_RESTORE_EXPIRY_DAYS, xhttp::AMZ_RESTORE_REQUEST_DATE, RESTORE_ATTEMPT_KEY] {
                metadata.remove(key);
            }
            Ok(())
        }).await;
        match error {
            Some(error) if !s3lite_errkit::has(&error, &RestoreError::RestoreUnchanged) => Err(error),
            _ => Ok(()),
        }
    }
}

/// Writes the restore status of one generation back to the drives that hold it.
struct GenerationWriter<'a> {
    ctx: &'a Ctx,
    erasure_objects: &'a ErasureObjects,
    generation: &'a RestoreGeneration,
    file_info: &'a FileInfo,
    bucket: &'a str,
    object: &'a str,
}

impl GenerationWriter<'_> {
    // write := func(meta func(FileInfo) map[string]string) error { ... } of updateRestoreStatus
    async fn write(&self, metadata_of: &(dyn Fn(&FileInfo) -> HashMap<String, String> + Sync)) -> Option<Error> {
        let generation = self.generation;
        let mut metadata_per_drive: Vec<FileInfo> = vec![FileInfo::default(); generation.drives.len()];
        for (index, drive) in generation.drives.iter().enumerate() {
            if generation.disks[index].is_none() {
                continue;
            }
            let mut drive = drive.clone();
            // A version that is restored lives in the tier: its entry never carries inline data.
            drive.data = Default::default();
            drive.metadata = metadata_of(&drive);
            metadata_per_drive[index] = drive;
        }
        // The write assigns each drive its slot as erasure index: order the
        // drives by the version's distribution first.
        let (disks, metadata_per_drive) = shuffle_disks_and_parts_metadata(&generation.disks, &metadata_per_drive, self.file_info);
        let write_quorum = self.file_info.write_quorum(self.erasure_objects.default_w_quorum() as isize) as i64;
        let (_, error) = write_unique_file_info(self.ctx, &disks, MetaTarget { origbucket: "", bucket: self.bucket, prefix: self.object, quorum: write_quorum }, &metadata_per_drive).await;
        error
    }
}

impl ErasureServerPools {
    // restoreLock is the object lock that restores and their status updates
    // share: the lock every write of the object takes.
    pub fn restore_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_object_ns_lock(bucket, object)
    }
}
pub use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
