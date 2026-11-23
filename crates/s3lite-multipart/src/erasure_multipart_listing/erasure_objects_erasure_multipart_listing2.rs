use crate::prelude::*;
use crate::*;
use tokio::sync::mpsc;
use crate::erasure_multipart_listing::multipart_scan::MultipartScan;
use crate::erasure_multipart_listing::multipart_scan_set::MultipartScanSet;
use crate::erasure_multipart_listing::disk_list::DiskList;
use crate::erasure_multipart_listing::candidate_read::CandidateRead;
use crate::erasure_multipart_listing::candidate_reader::CandidateReader;
use crate::erasure_multipart_listing::scan_progress::ScanProgress;
use crate::erasure_multipart_listing::scan_candidate::ScanCandidate;
use crate::erasure_multipart_listing::scan_jobs::ScanJobs;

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
