use anyhow::{Result, anyhow};
use crate::erasure_multipart::{MULTIPART_META_BUCKET, MULTIPART_META_OBJECT, multipart_upload_info};
use crate::erasure_multipart_listing::part_01_time_is_zero::{
    ErasureObjectsErasureMultipartListing1, MultipartScan, MultipartScanSet,
    multipart_legacy_identity, start_multipart_scan,
};
use s3lite_erasure::cmd::{
    OBJECT_OP_IGNORED_ERRS, ReadAt, VersionSource, list_online_disks, object_quorum_from_meta,
    pick_valid_file_info, read_all_file_info, reduce_read_quorum_errs,
};
use s3lite_kernel::domain::kernel::workers;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, etag, timestamp_is_zero};
use s3lite_service_core::cmd::batch_types::BatchMetricsView;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration, SiteReplicationDiagnostics};
use s3lite_service_core::cmd::pools_types::MultipartListingError;
use s3lite_types::cmd::{FileInfo, MultipartInfo, SlowDown, to_object_err};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::erasure::multipart_upload_time;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::{disk, mod_time};
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;

pub type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;

/// The info of a candidate upload, whether it counts as an open upload, and whether it is a legacy upload without identity.
pub type CandidateRead = (MultipartInfo, bool, bool);

/// The read of one candidate upload directory (`<hash>/<upload uuid>`) from all drives of a set.
pub struct CandidateReader<'a> {
    set: &'a ErasureObjects,
    scan: &'a MultipartScan,
    bucket: &'a str,
    candidate: &'a str,
    sha_dir: &'a str,
    upload_uuid: &'a str,
}

impl<'a> CandidateReader<'a> {
    fn new(set: &'a ErasureObjects, scan: &'a MultipartScan, bucket: &'a str, candidate: &'a str) -> Result<Self> {
        // strings.Cut(candidate, SlashSeparator)
        let (sha_dir, upload_uuid) = candidate.split_once(SLASH_SEPARATOR).unwrap_or((candidate, ""));
        if sha_dir.is_empty() || upload_uuid.is_empty() || upload_uuid.contains(SLASH_SEPARATOR) {
            return Err(MultipartListingError::MultipartListingIdentity.into());
        }
        Ok(Self { set, scan, bucket, candidate, sha_dir, upload_uuid })
    }

    fn check_not_cancelled(&self) -> Result<()> {
        if self.scan.ctx.err().is_some() { Err(SlowDown {}.into()) } else { Ok(()) }
    }

    async fn read(&self, source: Option<&dyn StorageAPI>) -> Result<CandidateRead> {
        if self.is_of_other_bucket(source).await {
            return Ok((MultipartInfo::default(), false, false));
        }
        self.check_not_cancelled()?;
        // defer func() { <-s.metadataSlots }() -- the permit is dropped on return
        let _permit = tokio::select! {
            permit = self.scan.metadata_slots.acquire() => permit.unwrap(),
            _ = self.scan.ctx.cancelled() => {
                return Err(SlowDown {}.into());
            }
        };
        let disks = (self.set.get_disks)();
        let (metadata, mut errs) = read_all_file_info(&self.scan.ctx, &disks, &VersionSource { origbucket: self.bucket, bucket: self.set.sys().multipart(), object: self.candidate, version_id: "", read_data: false, healing: false }).await;
        if self.scan.preflight
            && let Some(oldest_legacy) = self.legacy_diagnosis(&metadata, &mut errs)?
        {
            return Ok((oldest_legacy, false, true));
        }
        self.certify(&disks, &metadata, &mut errs)
    }

    /// Checks the hash before using even a single source drive to exclude another bucket.
    async fn is_of_other_bucket(&self, source: Option<&dyn StorageAPI>) -> bool {
        let Some(source) = source else {
            return false;
        };
        if self.scan.preflight || self.bucket.is_empty() {
            return false;
        }
        let location = VersionLoc { origvolume: self.bucket.to_string(), path: StoragePath::new(self.set.sys().multipart().to_string(), self.candidate.to_string()), version_id: String::new() };
        let Ok(file_info) = source.read_version(&self.scan.ctx, location, ReadOptions::default()).await else {
            return false;
        };
        let (stored_bucket, _, valid) = self.set.multipart_identity(&file_info, self.sha_dir);
        valid && stored_bucket != self.bucket
    }

    /// The diagnostic counts even a single readable legacy copy; the oldest one is returned. It does not
    /// gate listing; unreadable copies still prevent a complete diagnosis.
    fn legacy_diagnosis(&self, metadata: &[FileInfo], errs: &mut [Option<Error>]) -> Result<Option<MultipartInfo>> {
        let mut oldest: Option<MultipartInfo> = None;
        let native_id = multipart_upload_time(self.upload_uuid).is_some();
        for (file_info, err_slot) in metadata.iter().zip(errs.iter_mut()) {
            let Some(info) = self.legacy_copy(file_info, err_slot, native_id)? else {
                continue;
            };
            if oldest.as_ref().is_none_or(|known| info.initiated < known.initiated) {
                oldest = Some(info);
            }
        }
        Ok(oldest)
    }

    /// The upload a drive holds when its copy is a legacy one; none when the copy is not legacy or was not found.
    fn legacy_copy(&self, file_info: &FileInfo, err_slot: &mut Option<Error>, native_id: bool) -> Result<Option<MultipartInfo>> {
        if let Some(err) = err_slot.take() {
            if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) {
                return Err(err);
            }
            *err_slot = Some(err);
            return Ok(None);
        }
        let (stored_bucket, stored_object, valid) = self.set.multipart_identity(file_info, self.sha_dir);
        let is_legacy = multipart_legacy_identity(file_info);
        if !is_legacy && (!valid || !native_id) {
            return Err(anyhow::Error::new(MultipartListingError::MultipartListingIdentity));
        }
        Ok(is_legacy.then(|| multipart_upload_info(&self.set.deps.node.deployment_id(), &stored_bucket, &stored_object, self.upload_uuid, file_info.mod_time)))
    }

    /// Picks the upload the quorum of the drives agrees on.
    fn certify(&self, disks: &DiskList, metadata: &[FileInfo], errs: &mut Vec<Option<Error>>) -> Result<CandidateRead> {
        let ctx = &self.scan.ctx;
        let (read_quorum, _) = object_quorum_from_meta(ctx, metadata, errs, self.set.default_parity_count as i64)?;
        let (_, mod_time, etag) = list_online_disks(disks, metadata, errs, read_quorum);
        if let Some(err) = reduce_read_quorum_errs(ctx, errs, &OBJECT_OP_IGNORED_ERRS, read_quorum) {
            return Err(err);
        }
        let file_info = pick_valid_file_info(ctx, metadata, mod_time, &etag, read_quorum)?;
        // The generic metadata quorum does not compare these identity fields.
        // Contradictory readable copies cannot certify a historical upload: picking
        // a copy with missing fields must not silently hide a new-format record.
        let legacy = multipart_legacy_identity(&file_info);
        let (stored_bucket, stored_object, valid) = self.set.multipart_identity(&file_info, self.sha_dir);
        for (other, err) in metadata.iter().zip(errs.iter()) {
            if err.is_some() || !other.is_valid() {
                continue;
            }
            let identity_differs = other.metadata.get(MULTIPART_META_BUCKET).cloned().unwrap_or_default() != stored_bucket || other.metadata.get(MULTIPART_META_OBJECT).cloned().unwrap_or_default() != stored_object;
            if multipart_legacy_identity(other) != legacy || (!legacy && identity_differs) {
                return Err(anyhow!("{}: inconsistent copies at {}", MultipartListingError::MultipartListingIdentity, self.candidate));
            }
        }
        let info = multipart_upload_info(&self.set.deps.node.deployment_id(), &stored_bucket, &stored_object, self.upload_uuid, file_info.mod_time);
        if legacy {
            return Ok((info, false, true));
        }
        if !valid || multipart_upload_time(self.upload_uuid).is_none() {
            return Err(anyhow!("{}: {}", MultipartListingError::MultipartListingIdentity, self.candidate));
        }
        if !self.bucket.is_empty() && self.bucket != stored_bucket {
            return Ok((MultipartInfo::default(), false, false));
        }
        Ok((info, true, false))
    }
}

/// The work of the scan workers of one set: the first error, the report of the set and the uploads found.
pub struct ScanProgress {
    error: Option<Error>,
    report: MultipartScanSet,
    uploads: Vec<MultipartInfo>,
}

impl ScanProgress {
    fn record(&mut self, read: Result<CandidateRead>, preflight: bool) {
        let (upload, found, legacy) = match read {
            Ok(read) => read,
            // The candidate vanished while it was read.
            Err(err) if s3lite_errkit::has(&err, &StorageError::FileNotFound) || s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) => return,
            Err(err) => {
                if self.error.is_none() {
                    self.error = Some(err);
                }
                return;
            }
        };
        if legacy {
            self.report.legacy_uploads += 1;
            if timestamp_is_zero(&self.report.oldest_legacy) || upload.initiated < self.report.oldest_legacy {
                self.report.oldest_legacy = upload.initiated;
            }
        } else if found && !preflight {
            self.uploads.push(upload);
        }
    }
}

/// An upload directory to read, with the drive that listed it.
pub struct ScanCandidate {
    path: String,
    source: Arc<dyn StorageAPI>,
}

pub type ScanJobs = tokio::sync::Mutex<mpsc::Receiver<ScanCandidate>>;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipartListing2 {
    async fn read_multipart_upload_candidate(&self, scan: &MultipartScan, bucket: &str, candidate: &str, source: Option<&dyn StorageAPI>) -> Result<CandidateRead>;
    async fn scan_multipart_uploads(&self, scan: &MultipartScan, bucket: &str, pool_idx: i64, set_idx: i64) -> Result<Vec<MultipartInfo>>;
    async fn scan_set(&self, scan: &MultipartScan, bucket: &str, report: &mut MultipartScanSet) -> Result<Vec<MultipartInfo>>;
    /// Counts the drives that were scanned and lists the others in the report; returns the last SlowDown error.
    fn record_drive_errors(report: &mut MultipartScanSet, drive_errs: Vec<Option<Error>>) -> Option<Error>;
    /// The upload directories each online drive lists, and the error of each drive that could not list them.
    async fn list_candidates(&self, scan: &MultipartScan, bucket: &str, disks: &DiskList) -> (HashMap<String, Arc<dyn StorageAPI>>, Vec<Option<Error>>);
    async fn run_scan_workers(&self, scan: &MultipartScan, bucket: &str, candidates: HashMap<String, Arc<dyn StorageAPI>>, progress: &parking_lot::Mutex<ScanProgress>);
    /// Hands the candidates to the workers until all are taken or the scan is cancelled; closes the jobs afterwards.
    async fn dispatch_candidates(scan: &MultipartScan, candidates: &HashMap<String, Arc<dyn StorageAPI>>, jobs_sender: mpsc::Sender<ScanCandidate>);
    async fn scan_worker(&self, scan: &MultipartScan, bucket: &str, jobs: &ScanJobs, progress: &parking_lot::Mutex<ScanProgress>);
}

impl ErasureObjectsErasureMultipartListing2 for ErasureObjects {
    async fn read_multipart_upload_candidate(&self, scan: &MultipartScan, bucket: &str, candidate: &str, source: Option<&dyn StorageAPI>) -> Result<CandidateRead> {
        if scan.ctx.err().is_some() {
            return Err(SlowDown {}.into());
        }
        let reader = CandidateReader::new(self, scan, bucket, candidate)?;
        reader.read(source).await
    }

    async fn scan_multipart_uploads(&self, scan: &MultipartScan, bucket: &str, pool_idx: i64, set_idx: i64) -> Result<Vec<MultipartInfo>> {
        let mut report = MultipartScanSet { pool: pool_idx, set: set_idx, drives: self.set_drive_count as i64, ..Default::default() };
        let scanned = self.scan_set(scan, bucket, &mut report).await;
        // deferred: record the report
        if let Err(err) = &scanned {
            report.error = err.to_string();
        }
        scan.sets.lock().push(report);
        scanned
    }

    async fn scan_set(&self, scan: &MultipartScan, bucket: &str, report: &mut MultipartScanSet) -> Result<Vec<MultipartInfo>> {
        let disks = (self.get_disks)();
        let (candidates, drive_errs) = self.list_candidates(scan, bucket, &disks).await;
        let slow_down = Self::record_drive_errors(report, drive_errs);
        report.candidates = candidates.len() as i64;
        if let Some(err) = slow_down {
            return Err(err);
        }
        // A successful scan must intersect every metadata read quorum, including
        // records left with R copies by a partially failed cancellation.
        if report.scanned_drives < (self.set_drive_count as i64) / 2 + 1 {
            return Err(to_object_err(ErasureError::ReadQuorum.into(), &[bucket]));
        }

        // mu guards the first error, the report and the uploads (shared between the workers)
        let progress = parking_lot::Mutex::new(ScanProgress { error: None, report: std::mem::take(report), uploads: Vec::new() });
        self.run_scan_workers(scan, bucket, candidates, &progress).await;
        let ScanProgress { error, report: scanned_report, uploads } = progress.into_inner();
        *report = scanned_report;
        if scan.ctx.err().is_some() {
            return Err(SlowDown {}.into());
        }
        error.map_or(Ok(uploads), Err)
    }

    /// Counts the drives that were scanned and lists the others in the report; returns the last SlowDown error.
    fn record_drive_errors(report: &mut MultipartScanSet, drive_errs: Vec<Option<Error>>) -> Option<Error> {
        let mut slow_down: Option<Error> = None;
        for (index, err) in drive_errs.into_iter().enumerate() {
            let Some(err) = err else {
                report.scanned_drives += 1;
                continue;
            };
            report.uncovered_drives.push(index as i64);
            if s3lite_errkit::find::<_, SlowDown>(&err).is_some() {
                slow_down = Some(err);
            }
        }
        slow_down
    }

    /// The upload directories each online drive lists, and the error of each drive that could not list them.
    async fn list_candidates(&self, scan: &MultipartScan, bucket: &str, disks: &DiskList) -> (HashMap<String, Arc<dyn StorageAPI>>, Vec<Option<Error>>) {
        let listings = disks.iter().map(|disk| async move {
            match disk {
                Some(disk) if disk.is_online() => scan.list_upload_dirs(&**disk, bucket, self.sys()).await.map(|paths| (disk.clone(), paths)),
                _ => Err(StorageError::DiskNotFound.into()),
            }
        });
        // candidateMu is not needed: results are merged after all drive scans complete.
        let mut candidates: HashMap<String, Arc<dyn StorageAPI>> = HashMap::new();
        let mut errs: Vec<Option<Error>> = Vec::with_capacity(disks.len());
        for listed in futures::future::join_all(listings).await {
            match listed {
                Ok((disk, paths)) => {
                    errs.push(None);
                    candidates.extend(paths.into_iter().map(|path| (path, disk.clone())));
                }
                Err(err) => errs.push(Some(err)),
            }
        }
        (candidates, errs)
    }

    async fn run_scan_workers(&self, scan: &MultipartScan, bucket: &str, candidates: HashMap<String, Arc<dyn StorageAPI>>, progress: &parking_lot::Mutex<ScanProgress>) {
        let (jobs_sender, jobs_receiver) = mpsc::channel::<ScanCandidate>(1);
        let jobs: ScanJobs = tokio::sync::Mutex::new(jobs_receiver);
        let workers = (0..std::cmp::min(16, candidates.len())).map(|_| self.scan_worker(scan, bucket, &jobs, progress));
        futures::join!(futures::future::join_all(workers), Self::dispatch_candidates(scan, &candidates, jobs_sender)); // wg.Wait()
    }

    /// Hands the candidates to the workers until all are taken or the scan is cancelled; closes the jobs afterwards.
    async fn dispatch_candidates(scan: &MultipartScan, candidates: &HashMap<String, Arc<dyn StorageAPI>>, jobs_sender: mpsc::Sender<ScanCandidate>) {
        for (path, source) in candidates {
            let is_sent = tokio::select! {
                sent = jobs_sender.send(ScanCandidate { path: path.clone(), source: source.clone() }) => sent.is_ok(),
                _ = scan.ctx.cancelled() => false,
            };
            if !is_sent {
                break;
            }
        }
        // close(jobs): the sender drops here
    }

    async fn scan_worker(&self, scan: &MultipartScan, bucket: &str, jobs: &ScanJobs, progress: &parking_lot::Mutex<ScanProgress>) {
        loop {
            let next = jobs.lock().await.recv().await;
            let Some(candidate) = next else { break }; // for c := range jobs
            let stopped = progress.lock().error.is_some();
            if stopped || scan.ctx.err().is_some() {
                continue;
            }
            let read = self.read_multipart_upload_candidate(scan, bucket, &candidate.path, Some(&*candidate.source)).await;
            progress.lock().record(read, scan.preflight);
        }
    }
}

// scanStoredMultipartUploads reads the open uploads of `bucket` from the drives of the given sets (pool, set index and
// the set). The scan budget and the admission slot are those of one request (see startMultipartScan).
pub async fn scan_stored_multipart_uploads(slots: &'static tokio::sync::Semaphore, ctx: &Ctx, bucket: &str, sets: &[(i64, i64, &ErasureObjects)]) -> Result<Vec<MultipartInfo>> {
    let scan = start_multipart_scan(slots, ctx, false).await?;
    let mut all: Vec<MultipartInfo> = Vec::new();
    let mut failure: Option<Error> = None;
    for (pool, set, erasure_set) in sets {
        match erasure_set.scan_multipart_uploads(&scan, bucket, *pool, *set).await {
            Ok(mut uploads) => all.append(&mut uploads),
            Err(err) => {
                failure = Some(err);
                break;
            }
        }
    }
    scan.close();
    failure.map_or(Ok(all), Err)
}

