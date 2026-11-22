use std::sync::Arc;
use crate::KnownEntry::Before;
use crate::KnownEntry::Converged;
use s3lite_types::domain::types::ErasureError;
use s3lite_service_core::cmd::ErasureObjects;
use anyhow::Error;
use s3lite_types::cmd::FileInfo;
use std::collections::HashSet;
use s3lite_types::reloc::locking::LockContext;
use s3lite_service_core::cmd::ObjRef;
use s3lite_ports::cmd::ObjectOptions;
use crate::KnownEntry::Published;
use crate::RESTORE_FIELD_KEYS;
use crate::RESTORE_INLINE_KEY;
use s3lite_types::cmd::RawFileInfo;
use s3lite_types::cmd::RenameOptions;
use crate::RestoreConvergence::RestoreCommitted;
use crate::RestoreConvergence::RestoreConverged;
use s3lite_types::cmd::RestoreError;
use crate::RestoreGeneration;
use crate::RestoreConvergence::RestoreIncomplete;
use crate::RestorePublication;
use crate::RestoreStage;
use crate::RestoreConvergence::RestoreStopped;
use anyhow::Result;
use s3lite_service_core::cmd::RevisionKey;
use s3lite_types::cmd::StorageError;
use crate::VersionRef;
use s3lite_types::cmd::XlMetaV2;
use anyhow::anyhow;
use s3lite_types::reloc::ilm::completed_restore_obj;
use s3lite_erasure::cmd::count_errs;
use s3lite_service_core::cmd::count_online_disks;
use s3lite_service_core::prelude::default_vec;
use crate::file_info_revision;
use s3lite_service_core::cmd::read_all_raw_file_info;
use crate::restore_same_content;
use s3lite_erasure::cmd::shuffle_disks;
use crate::sleep_unless_cancelled;
use s3lite_service_core::cmd::storage_log_if;
use s3lite_types::cmd::to_object_err;
use s3lite_service_core::cmd::version_revision;
use s3lite_erasure::cmd::write_unique_file_info;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;

/// Takes the object lock of the version and returns its release.
pub type RestoreLockFn = Arc<dyn Fn(Ctx) -> BoxFuture<'static, Result<(LockContext, Box<dyn FnOnce() + Send>)>> + Send + Sync>;

/// Tells, under the object lock, whether the version still lives in the set.
pub type RestorePlacedFn = Arc<dyn Fn(Ctx) -> BoxFuture<'static, Result<()>> + Send + Sync>;

// restorePublished is the entry a commit publishes on the drive in slot s:
// the version as the commit read it on that drive, with the staged data
// directory and a completed restore. Restore fields are written alike on
// every drive: the request POST recorded, or for a direct caller the one
// the authoritative generation auth holds.
pub fn restore_published(base: &FileInfo, auth: &FileInfo, state: &RestoreStage, slot: usize) -> FileInfo {
    let mut file_info = base.clone();
    file_info.metadata = base.metadata.clone();
    for field_key in RESTORE_FIELD_KEYS.iter() {
        file_info.metadata.remove(*field_key);
    }
    // An earlier restore may have inlined the data, and expiring that copy
    // leaves the inline marker behind; this copy lives in its data directory.
    file_info.metadata.remove(RESTORE_INLINE_KEY);
    file_info.metadata.insert(xhttp::AMZ_RESTORE.to_string(), completed_restore_obj(state.expiry).string());
    if state.request {
        file_info.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), state.days.to_string());
        file_info.metadata.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), state.date.clone());
    } else {
        for field_key in [xhttp::AMZ_RESTORE_EXPIRY_DAYS, xhttp::AMZ_RESTORE_REQUEST_DATE] {
            if let Some(value) = auth.metadata.get(field_key) {
                file_info.metadata.insert(field_key.to_string(), value.clone());
            }
        }
    }
    file_info.data_dir = state.data_dir.clone();
    file_info.data = Default::default();
    file_info.parts = base.parts.clone();
    file_info.erasure.index = (slot + 1) as _;
    // The staged parts use the default streaming bitrot algorithm.
    file_info.erasure.checksums = Default::default();
    file_info
}

// restoreUnrestored is the entry a convergence writes on the drive in slot s:
// the version as the commit read it, with no restore fields, so that its tier
// copy serves reads again and a later POST can restore it.
pub fn restore_unrestored(base: &FileInfo, slot: usize) -> FileInfo {
    let mut file_info = base.clone();
    file_info.metadata = base.metadata.clone();
    for field_key in RESTORE_FIELD_KEYS.iter() {
        file_info.metadata.remove(*field_key);
    }
    file_info.metadata.remove(RESTORE_INLINE_KEY);
    file_info.data = Default::default();
    file_info.erasure.index = (slot + 1) as _;
    file_info
}

/// A staged copy that a commit publishes: where, what it was staged for and under which options.
pub struct RestoreCommit<'a> {
    pub obj: ObjRef<'a>,
    pub state: &'a RestoreStage,
    pub options: &'a ObjectOptions,
    pub placed: &'a RestorePlacedFn,
}

/// What a commit writes where: the publication it may have to converge, the drive and the entry of every slot.
struct PublishPlan {
    publication: RestorePublication,
    targets: Vec<Option<Arc<dyn StorageAPI>>>,
    files: Vec<FileInfo>,
}

impl PublishPlan {
    /// Plans the drive at `drive_index`, which holds the shard of `slot`.
    fn plan_drive(&mut self, commit: &RestoreCommit<'_>, generation: &RestoreGeneration, drive_index: usize, slot: usize) -> Result<()> {
        if let Some(revision) = &generation.revs[drive_index] {
            self.publication.before[slot] = Some(revision.clone());
            self.publication.any_before.insert(revision.clone());
        }
        let unrestored = restore_unrestored(&generation.fi, slot);
        let unrestored_key = file_info_revision(&unrestored)?;
        self.publication.conv[slot] = unrestored;
        // The unrestored entry has no restore header: its flag never varies.
        self.publication.conv_keys.insert(unrestored_key);
        if generation.disks[drive_index].is_none() || !commit.state.staged[slot] {
            return Ok(());
        }
        let file_info = restore_published(&generation.drives[drive_index], &generation.fi, commit.state, slot);
        self.publication.published.insert(file_info_revision(&file_info)?);
        self.targets[slot] = generation.disks[drive_index].clone();
        self.files[slot] = file_info;
        Ok(())
    }
}

impl ErasureObjects {
    /// Checks that the commit may publish over the generation the drives hold.
    fn check_commit_allowed(&self, generation: &RestoreGeneration, commit: &RestoreCommit<'_>) -> Result<()> {
        let ObjRef { bucket, object } = commit.obj;
        // The staged copy was read from a version that is no delete marker and has the layout the drives of the set need;
        // the same content means the same layout here, and the placed hook has checked that the attempt still owns it.
        if !restore_same_content(&commit.state.fi, &generation.fi) {
            // Replaced, or its tier copy or layout changed since the download.
            return Err(InvalidObjectState { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
        }
        Ok(())
    }

    /// The publication a commit may have to converge: nothing is known yet of the entries of the drives.
    fn new_publication(&self, commit: &RestoreCommit<'_>, generation: &RestoreGeneration, drive_count: usize) -> RestorePublication {
        let ObjRef { bucket, object } = commit.obj;
        let state = commit.state;
        RestorePublication {
            bucket: bucket.to_string(),
            object: object.to_string(),
            version_id: state.version_id.clone(),
            data_dir: state.data_dir.clone(),
            attempt: commit.options.transition.attempt.as_deref().cloned(),
            quorum: generation.fi.write_quorum(self.default_w_quorum() as isize) as usize,
            dist: generation.fi.erasure.distribution.to_vec(),
            before: vec![None; drive_count],
            conv: vec![FileInfo::default(); drive_count],
            // The null version has no UUID.
            uv: uuid::Uuid::parse_str(&state.version_id).map_or([0u8; 16], |id| *id.as_bytes()),
            ..Default::default()
        }
    }

    /// Decides, for every drive, the entry it holds before the commit, the one the commit writes there and the one a
    /// convergence writes there.
    fn plan_publication(&self, commit: &RestoreCommit<'_>, generation: &RestoreGeneration) -> Result<PublishPlan> {
        let drive_count = self.get_disks().len();
        let publication = self.new_publication(commit, generation, drive_count);
        let mut plan = PublishPlan { publication, targets: vec![None; drive_count], files: vec![FileInfo::default(); drive_count] };
        for (drive_index, slot_number) in generation.fi.erasure.distribution.iter().enumerate() {
            // The distribution of the staged layout lists every slot of the set once (see check_stageable).
            plan.plan_drive(commit, generation, drive_index, slot_number - 1)?;
        }
        Ok(plan)
    }

    /// Publishes the staged entry on every target drive with RenameData; returns the error and the replaced data
    /// directory of each slot.
    async fn rename_staged(&self, ctx: &Ctx, commit: &RestoreCommit<'_>, plan: &PublishPlan) -> (Vec<Option<Error>>, Vec<String>) {
        let drive_count = plan.targets.len();
        let mut errs: Vec<Option<Error>> = default_vec(drive_count);
        let mut replaced: Vec<String> = vec![String::new(); drive_count];
        let sys = self.sys().clone();
        let mut renames = Vec::new();
        for (slot, disk) in plan.targets.iter().enumerate() {
            let Some(disk) = disk.clone() else {
                errs[slot] = Some(StorageError::DiskNotFound.into());
                continue;
            };
            let (ctx, tmp_id, file, sys) = (ctx.clone(), commit.state.tmp_id.clone(), plan.files[slot].clone(), sys.clone());
            let destination = StoragePath::new(commit.obj.bucket.to_string(), commit.obj.object.to_string());
            renames.push(async move {
                let response = disk.rename_data(&ctx, RenameMove { src: StoragePath::new(sys.tmp().to_string(), tmp_id), dst: destination }, file, RenameOptions::default()).await;
                (slot, response)
            });
        }
        for (slot, response) in futures::future::join_all(renames).await {
            match response {
                Ok(response) => replaced[slot] = response.old_data_dir,
                Err(error) => errs[slot] = Some(error),
            }
        }
        (errs, replaced)
    }

    // The data directory of the replaced entry, which held a former restored
    // copy, goes only when every drive that published reports the same one:
    // RenameData reports none where another version shares it, and then the
    // directory stays everywhere. It goes only from the drives that reported
    // it.
    async fn remove_replaced_data_dir(&self, commit: &RestoreCommit<'_>, plan: &PublishPlan, errs: &[Option<Error>], replaced: &[String]) {
        let published: Vec<usize> = (0..plan.targets.len()).filter(|slot| errs[*slot].is_none()).collect();
        let reported: HashSet<&String> = published.iter().map(|slot| &replaced[*slot]).collect();
        // One directory that all agree on, a former one (no short circuit in the test of the name).
        let agreed = reported.iter().next().filter(|_| reported.len() == 1).filter(|old| !old.is_empty() & (old.as_str() != commit.state.data_dir));
        let mut cleanup: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; plan.targets.len()];
        for slot in &published {
            cleanup[*slot] = plan.targets[*slot].clone();
        }
        let removal = agreed.map(|old| self.commit_rename_data_dir(ObjectRef::new(commit.obj.bucket, commit.obj.object), old, &cleanup, 1));
        let _ = futures::future::OptionFuture::from(removal).await;
    }

    /// Reads the version again and plans the publication; an error here means nothing was published.
    async fn prepare_commit(&self, ctx: &Ctx, commit: &RestoreCommit<'_>) -> Result<PublishPlan> {
        let ObjRef { bucket, object } = commit.obj;
        (commit.placed)(ctx.clone()).await?;
        let version = VersionRef { bucket, object, version_id: &commit.state.version_id };
        let generation = self.read_restore_generation(ctx, version).await?;
        self.check_commit_allowed(&generation, commit)?;
        let plan = self.plan_publication(commit, &generation)?;
        if count_online_disks(&plan.targets) < plan.publication.quorum {
            return Err(to_object_err(ErasureError::WriteQuorum.into(), &[bucket, object]));
        }
        Ok(plan)
    }

    // commitRestore publishes a staged copy while the caller holds the object
    // lock. It reads the version again, checks that the attempt still owns it and
    // that it still has the content the copy was staged for, then publishes the
    // copy on every staged drive that holds the version, with RenameData on each
    // drive, as heal does: never through erasure renameData, whose undo of a
    // replaced version could delete the new data and keep metadata that points
    // at it.
    //
    // It returns nil when the copy reached a write quorum. Otherwise it returns
    // an error, and a publication when some drive may already have the copy; the
    // caller must then converge, see convergeRestore.
    pub async fn commit_restore(&self, ctx: &Ctx, commit: &RestoreCommit<'_>) -> (Option<RestorePublication>, Option<Error>) {
        let ObjRef { bucket, object } = commit.obj;
        let plan = match self.prepare_commit(ctx, commit).await {
            Err(error) => return (None, Some(VersionRef { bucket, object, version_id: &commit.state.version_id }.object_err(error))),
            Ok(plan) => plan,
        };
        let (errs, replaced) = self.rename_staged(ctx, commit, &plan).await;
        if count_errs(&errs, None) < plan.publication.quorum {
            return (Some(plan.publication), Some(to_object_err(ErasureError::WriteQuorum.into(), &[bucket, object])));
        }
        self.remove_replaced_data_dir(commit, &plan, &errs, &replaced).await;
        if count_errs(&errs, None) < plan.targets.len() {
            self.add_partial(bucket, object, &commit.state.version_id);
        }
        (None, None)
    }
}

// restoreConvergence is the outcome of one convergence pass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RestoreConvergence {
    // restoreIncomplete: the drives are not settled yet; try again.
    RestoreIncomplete = 0,
    // restoreConverged: every drive that holds the version holds it
    // unrestored again.
    RestoreConverged,
    // restoreCommitted: the copy reached a write quorum after all, such as
    // when a drive applied a publication whose answer was lost.
    RestoreCommitted,
    // restoreStopped: some drive holds an entry that neither this attempt
    // nor the version before it wrote: someone else changed the version.
    RestoreStopped,
}

/// What a publication knows about an entry that a drive holds.
pub enum KnownEntry {
    Published,
    Converged,
    Before,
}

impl RestorePublication {
    /// Sorts an entry of the drive in `slot` into what this publication knows; any other entry stops it.
    pub fn known_entry(&self, key: &RevisionKey, slot: usize) -> Result<KnownEntry> {
        if self.published.contains(key) {
            return Ok(KnownEntry::Published);
        }
        if self.conv_keys.contains(key) {
            return Ok(KnownEntry::Converged);
        }
        // A drive that held no entry before the commit may hold one that the other drives held.
        let held_before = match self.before[slot].as_ref() {
            Some(before) => before == key,
            None => self.any_before.contains(key),
        };
        held_before.then_some(KnownEntry::Before).ok_or_else(|| anyhow::Error::new(RestoreError::RestoreSuperseded))
    }

    /// The revision of the entry that a drive holds of the version; none for a drive that cannot be read, holds no
    /// readable entry or does not hold the version.
    fn drive_revision(&self, raw: &RawFileInfo, error: &Option<Error>) -> Option<RevisionKey> {
        error.is_none().then_some(())?;
        let mut xl = XlMetaV2::default();
        xl.load_or_convert(raw.buf.as_deref().unwrap_or(&[])).ok()?;
        let version = xl.versions.iter().find(|version| (version.header.version_id == self.uv) & !version.header.free_version())?;
        Some(version_revision(version, xl.meta_v))
    }

    // classify reads the entry of the version on every drive and sorts it into
    // the slot of its drive: held tells which slots hold an entry this
    // publication knows, published and converged count the drives that hold
    // what the commit and the convergence write. A drive that cannot be read is
    // left out. An entry the publication does not know stops it.
    pub async fn classify(&self, _ctx: &Ctx, disks: &Vec<Option<Arc<dyn StorageAPI>>>) -> Result<(Vec<bool>, usize, usize)> {
        let (raws, errs) = read_all_raw_file_info(disks, &self.bucket, &self.object, false).await;
        let mut held = vec![false; disks.len()];
        let mut published = 0usize;
        let mut converged = 0usize;
        for (drive_index, (raw, error)) in raws.iter().zip(&errs).enumerate() {
            let Some(revision) = self.drive_revision(raw, error) else { continue };
            let slot = self.dist[drive_index] - 1;
            match self.known_entry(&revision, slot)? {
                KnownEntry::Published => published += 1,
                KnownEntry::Converged => converged += 1,
                KnownEntry::Before => {}
            }
            held[slot] = true;
        }
        Ok((held, published, converged))
    }
}

impl ErasureObjects {
    // convergeRestore settles a publication while the caller holds the object
    // lock. When every drive still holds what the version held before the commit,
    // what the commit wrote, or what an earlier pass wrote, it either finds the
    // copy on a write quorum, or writes the unrestored version to every drive
    // that holds the version. It deletes no directory: an unreferenced staged
    // directory is left to abandoned-data cleanup. Any other entry stops it, so
    // that it never overwrites what someone else wrote between two passes.
    pub async fn converge_restore(&self, ctx: &Ctx, publication: &RestorePublication) -> (RestoreConvergence, Option<Error>) {
        match self.converge_checked(ctx, publication).await {
            Ok(settled) => settled,
            Err(error) => (RestoreStopped, Some(error)),
        }
    }

    /// One pass; an error means that a drive holds an entry the publication does not know.
    async fn converge_checked(&self, ctx: &Ctx, publication: &RestorePublication) -> Result<(RestoreConvergence, Option<Error>)> {
        let disks = self.get_disks();
        let (held, published, _) = publication.classify(ctx, &disks).await?;
        if published >= publication.quorum {
            self.add_partial(&publication.bucket, &publication.object, &publication.version_id);
            return Ok((RestoreCommitted, None));
        }
        let mut slots = shuffle_disks(&disks, &publication.dist);
        let mut files: Vec<FileInfo> = vec![FileInfo::default(); slots.len()];
        for (slot, drive_held) in held.iter().enumerate() {
            if *drive_held {
                files[slot] = publication.conv[slot].clone();
            } else {
                slots[slot] = None;
            }
        }
        let (_, write_error) = write_unique_file_info(ctx, &slots, MetaTarget { origbucket: "", bucket: &publication.bucket, prefix: &publication.object, quorum: publication.quorum as i64 }, &files).await;

        let (held, published, converged) = publication.classify(ctx, &disks).await?;
        let holding = held.iter().filter(|drive_held| **drive_held).count();
        if published == 0 && ((converged == holding) & (converged >= publication.quorum)) {
            return Ok((RestoreConverged, None));
        }
        Ok((RestoreIncomplete, Some(write_error.unwrap_or(ErasureError::WriteQuorum.into()))))
    }

    /// One convergence pass under the object lock, taken afresh.
    async fn converge_under_lock(&self, publication: &RestorePublication, lock: &RestoreLockFn) -> Result<(RestoreConvergence, Option<Error>)> {
        let ctx = GLOBAL_CONTEXT.with_timeout(*self.deps.ilm.restore_cleanup_timeout.read());
        let pass = match lock(ctx.clone()).await {
            Err(error) => Err(error),
            Ok((lock_context, unlock)) => {
                let outcome = self.converge_restore(&lock_context.context(), publication).await;
                unlock();
                Ok(outcome)
            }
        };
        ctx.cancel();
        pass
    }

    // recoverRestorePublication retries a convergence in memory, for a bounded
    // time, each pass under the object lock taken afresh. A restart loses the
    // retries; the version then stays as the drives hold it, see the design's
    // excluded residuals.
    pub fn recover_restore_publication(&self, publication: RestorePublication, lock: RestoreLockFn) {
        let erasure_objects = self.clone();
        tokio::spawn(async move { erasure_objects.converge_with_retries(&publication, &lock).await });
    }

    async fn converge_with_retries(&self, publication: &RestorePublication, lock: &RestoreLockFn) {
        let mut last_error: Option<Error> = Some(anyhow::Error::new(RestoreError::RestoreNotConverged));
        let delays = self.deps.ilm.restore_publication_delays.read().clone();
        for delay in delays {
            if !sleep_unless_cancelled(&self.deps.ilm.restore_shutdown, delay).await {
                return;
            }
            let (outcome, error) = match self.converge_under_lock(publication, lock).await {
                Ok(pass) => pass,
                Err(lock_error) => {
                    last_error = Some(lock_error);
                    continue;
                }
            };
            last_error = error;
            if matches!(outcome, RestoreConverged | RestoreCommitted) {
                return;
            }
            if outcome == RestoreStopped {
                break;
            }
        }
        self.log_restore_not_converged(publication, last_error.as_ref());
    }

    pub fn log_restore_not_converged(&self, publication: &RestorePublication, error: Option<&Error>) {
        let attempt = publication.attempt.as_ref().map(|attempt| attempt.id.clone()).unwrap_or_default();
        storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("{}: {}/{}({}), attempt {:?}, data dir {}: {}",
            RestoreError::RestoreNotConverged, publication.bucket, publication.object, publication.version_id, attempt, publication.data_dir,
            error.map(ToString::to_string).unwrap_or("<nil>".to_string()))), &[]);
    }
}
