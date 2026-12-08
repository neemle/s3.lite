use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use s3lite_time::Timestamp;
use crate::erasure_object::info_version::{all_drives_answered, file_info_from_raw, g14_ignored_targets, missing_version_error, object_metadata_quorums, pick_latest_quorum_files_info};
use crate::erasure_object::dangling_evidence::DanglingEvidence;
use crate::erasure_object::disk_slots::DiskSlots;
use crate::erasure_object::disk_responses::DiskResponses;
use crate::erasure_object::object_quorum::ObjectQuorum;
use crate::erasure_object::quorum_outcome::QuorumOutcome;

#[cfg(test)]
#[path = "latest_version_quorum_tests.rs"]
mod latest_version_quorum_tests;

// One metadata lookup of an object on all disks of a set, shared by the disk reads and the quorum evaluation.
pub(super) struct FileInfoLookup {
    pub(super) objects: ErasureObjects,
    pub(super) bucket: String,
    pub(super) object: String,
    pub(super) version_id: String,
    pub(super) read_data: bool,
    pub(super) incl_free_versions: bool,
    pub(super) fast_get_obj_info: bool,
    pub(super) disks: DiskSlots,
    pub(super) responses: std::sync::Mutex<DiskResponses>,
}

impl FileInfoLookup {
pub(super) fn new(objects: &ErasureObjects, object: ObjectRef<'_>, options: &ObjectOptions, read_data: bool) -> Self {
        let disks = objects.get_disks();
        FileInfoLookup {
            objects: objects.clone(),
            bucket: object.bucket.to_string(),
            object: object.object.to_string(),
            version_id: options.version_id.clone(),
            read_data,
            incl_free_versions: options.incl_free_versions,
            fast_get_obj_info: options.fast_get_obj_info,
            responses: std::sync::Mutex::new(DiskResponses::pending(objects.set_drive_count)),
            disks,
        }
    }

// Starts reading all disks. The first channel receives one flag per disk when its read is
    // done and closes when all are done; a file info sent on the second one is checked for missing blocks.
    pub(super) fn spawn_reads(self: &Arc<Self>) -> (tokio::sync::mpsc::UnboundedReceiver<bool>, tokio::sync::mpsc::Sender<FileInfo>) {
        let (done_tx, done_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        // closed (dropped) when the lookup returns, like `defer xioutil.SafeClose(mrfCheck)`
        let (mrf_check_tx, mut mrf_check_rx) = tokio::sync::mpsc::channel::<FileInfo>(1);
        let lookup = self.clone();
        tokio::spawn(async move {
            lookup.read_all_disks(done_tx).await;
            if let Some(file_info) = mrf_check_rx.recv().await {
                lookup.heal_missing_blocks(file_info);
            }
        });
        (done_rx, mrf_check_tx)
    }

// Ask for all disks first; `done_tx` is dropped once all reads are done.
    async fn read_all_disks(self: &Arc<Self>, done_tx: tokio::sync::mpsc::UnboundedSender<bool>) {
        let mut reads = Vec::new();
        for (index, disk) in self.disks.iter().enumerate() {
            match disk.as_ref().filter(|disk| disk.is_online()) {
                Some(disk) => reads.push(tokio::spawn(self.clone().read_and_report(disk.clone(), index, done_tx.clone()))),
                None => {
                    let _ = done_tx.send(false);
                }
            }
        }
        futures::future::join_all(reads).await;
    }

async fn read_and_report(self: Arc<Self>, disk: Arc<dyn StorageAPI>, index: usize, done_tx: tokio::sync::mpsc::UnboundedSender<bool>) {
        let (raw_file_info, answer) = self.read_disk(&disk).await;
        let succeeded = self.responses.lock().unwrap().record(index, raw_file_info, answer);
        let _ = done_tx.send(succeeded);
    }

async fn read_disk(&self, disk: &Arc<dyn StorageAPI>) -> (RawFileInfo, Result<FileInfo>) {
        if !self.version_id.is_empty() {
            // Read a specific version ID
            let location = VersionLoc { origvolume: String::new(), path: StoragePath::new(self.bucket.clone(), self.object.clone()), version_id: self.version_id.clone() };
            let options = ReadOptions { read_data: self.read_data, incl_free_versions: self.incl_free_versions, healing: false, ..Default::default() };
            return (RawFileInfo::default(), disk.read_version(&GLOBAL_CONTEXT, location, options).await);
        }
        // Read the latest version
        match disk.read_xl(&GLOBAL_CONTEXT, self.bucket.clone(), self.object.clone(), self.read_data).await {
            Ok(raw_file_info) => {
                let answer = file_info_from_raw(&raw_file_info, &self.bucket, &self.object, self.read_data, self.incl_free_versions);
                (raw_file_info, answer)
            }
            Err(error) => (RawFileInfo::default(), Err(error)),
        }
    }

// If missing metadata can be reconstructed, attempt to reconstruct.
    // Additionally do not heal delete markers inline, let them be
    // healed upon regular heal process.
    fn heal_missing_blocks(&self, file_info: FileInfo) {
        if file_info.deleted {
            return;
        }
        let missing_blocks = {
            let responses = self.responses.lock().unwrap();
            // if one of the disk is offline, return right here no need
            // to attempt a heal on the object.
            if count_errs(&responses.errs, Some(&StorageError::DiskNotFound)) > 0 {
                return;
            }
            let missing = [&StorageError::FileNotFound as &dyn s3lite_errkit::ErrMatch, &StorageError::FileVersionNotFound, &StorageError::FileCorrupt];
            responses.errs.iter().flatten().filter(|error| is_err(error, &missing)).count()
        };
        if missing_blocks > 0 && missing_blocks < file_info.erasure.data_blocks {
            self.objects.deps.heal.add_partial_op(PartialOperation {
                bucket: file_info.volume.clone(),
                object: file_info.name.clone(),
                version_id: file_info.version_id,
                queued: Timestamp::now(),
                set_index: self.objects.set_index as isize,
                pool_index: self.objects.pool_index as isize,
                ..Default::default()
            });
        }
    }

// minDisks value is only to reduce the number of calls
    // to the disks; this value is not accurate because we do
    // not know the storage class of the object yet
    fn min_disks(&self) -> usize {
        let set_drive_count = self.objects.set_drive_count;
        let parity = self.objects.deps.storage_class.snapshot().get_parity_for_sc("") as isize;
        let data_drives = if parity > -1 && parity < set_drive_count as isize { (set_drive_count as isize - parity) as usize } else { set_drive_count - self.objects.default_parity_count };
        let min_disks = data_drives.max(1);
        // when data and parity are same we must atleast
        // wait for response from 1 extra drive to avoid
        // split-brain.
        if min_disks == set_drive_count / 2 { min_disks + 1 } else { min_disks }
    }

// Whether enough disks answered with not found to conclude that the object is missing.
    fn missing_on_quorum(&self, min_disks: usize) -> bool {
        let responses = self.responses.lock().unwrap();
        count_errs(&responses.errs, Some(&StorageError::FileNotFound)) >= min_disks || count_errs(&responses.errs, Some(&StorageError::FileVersionNotFound)) >= min_disks
    }

// Waits for the disk answers until the metadata reaches read quorum (or the answers prove the object missing).
    pub(super) async fn wait_for_quorum(&self, done_rx: &mut tokio::sync::mpsc::UnboundedReceiver<bool>) -> QuorumOutcome {
        let min_disks = self.min_disks();
        let mut outcome = QuorumOutcome::default();
        let mut valid_resp: usize = 0;
        while let Some(success) = done_rx.recv().await {
            outcome.total_resp += 1;
            valid_resp += usize::from(success);
            if outcome.total_resp >= min_disks && self.fast_get_obj_info && self.missing_on_quorum(min_disks) {
                outcome.error = Some(missing_version_error(&self.version_id));
                break;
            }
            let all_answered = outcome.total_resp >= self.objects.set_drive_count;
            if !all_answered && (!self.fast_get_obj_info || valid_resp < min_disks) {
                continue;
            }
            outcome.adopt(self.evaluate(outcome.total_resp));
            if outcome.is_complete() {
                break;
            }
        }
        outcome
    }

pub(super) fn evaluate(&self, total_resp: usize) -> Result<ObjectQuorum> {
        let mut guard = self.responses.lock().unwrap();
        let responses = &mut *guard;
        // when its a versioned bucket and empty versionID - at totalResp == setDriveCount
        // we must use rawFileInfo to resolve versions to figure out the latest version.
        if self.version_id.is_empty() && total_resp == self.objects.set_drive_count {
            let metadata = pick_latest_quorum_files_info(&responses.raw_file_infos, &mut responses.errs, ObjectRef::new(&self.bucket, &self.object), self.read_data, self.incl_free_versions);
            return self.calc_quorum(&metadata, &mut responses.errs);
        }
        self.calc_quorum(&responses.file_infos, &mut responses.errs)
    }

fn calc_quorum(&self, meta_arr: &Vec<FileInfo>, errs: &mut Vec<Option<Error>>) -> Result<ObjectQuorum> {
        let (read_quorum, _) = object_metadata_quorums(meta_arr, errs, self.objects.default_parity_count as i64)?;
        if let Some(error) = reduce_read_quorum_errs(&GLOBAL_CONTEXT, errs, &g14_ignored_targets(), read_quorum) {
            return Err(error);
        }
        let (online_disks, mod_time, etag) = list_online_disks(&self.disks, meta_arr, errs, read_quorum);
        let file_info = pick_valid_file_info(&GLOBAL_CONTEXT, meta_arr, mod_time, &etag, read_quorum)?;
        let online_meta = meta_arr.iter().zip(&online_disks).map(|(meta, disk)| if disk.is_some() { meta.clone() } else { FileInfo::default() }).collect();
        Ok(ObjectQuorum { file_info, online_meta, online_disks, mod_time, etag })
    }

// The error of a read that did not reach quorum.
    pub(super) async fn read_failure(&self, error: Error, total_resp: usize, options: &ObjectOptions) -> Error {
        let (meta_arr, errs) = {
            let mut responses = self.responses.lock().unwrap();
            // The reference shares the errs slice with the still-running reader tasks (and the MRF check): share each failure
            // instead of taking it.
            (responses.file_infos.clone(), s3lite_errkit::share_slots(&mut responses.errs))
        };
        let mut error = error;
        // We can only look for dangling if we received all the responses, if we did
        // not we simply ignore it, since we can't tell for sure if its dangling object.
        if total_resp == self.objects.set_drive_count {
            let evidence = DanglingEvidence { meta_arr: &meta_arr, errs: &errs, data_errs_by_part: None };
            error = self.objects.resolve_dangling(error, ObjectRef::new(&self.bucket, &self.object), evidence, options).await;
        }
        // when we have insufficient read quorum and inconsistent metadata return
        // file not found, since we can't possibly have a way to recover this object
        // anyway. That holds only when every drive answered: a drive that is
        // offline or not yet reconnected may hold the copies that make quorum,
        // and a 404 for an existing object is final to clients.
        let inconsistent = s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some_and(|quorum| quorum.type_ == RQ_INCONSISTENT_META);
        if inconsistent && all_drives_answered(&errs) {
            error = missing_version_error(&self.version_id);
        }
        to_object_err(error, &[&self.bucket, &self.object])
    }

pub(super) fn check_distribution(&self, quorum: &ObjectQuorum) -> Result<()> {
        let file_info = &quorum.file_info;
        if file_info.deleted || file_info.erasure.distribution.len() == quorum.online_disks.len() {
            return Ok(());
        }
        let disk_names: Vec<Option<String>> = quorum.online_disks.iter().map(|disk| disk.as_ref().map(|disk| disk.string())).collect();
        let error = anyhow!("unexpected file distribution ({:?}) from online disks ({:?}), looks like backend disks have been manually modified refusing to heal {}/{}({})",
            file_info.erasure.distribution, disk_names, self.bucket, self.object, self.version_id);
        storage_log_once_if(&GLOBAL_CONTEXT, &error, "get-object-file-info-manually-modified", &[]);
        Err(to_object_err(error, &[&self.bucket, &self.object, &self.version_id]))
    }
}
