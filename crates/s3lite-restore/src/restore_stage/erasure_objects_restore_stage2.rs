use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::restore_stage::restore_owner::restore_same_content;
use crate::restore_stage::restore_publication::RestorePublication;
use crate::restore_stage::restore_commit::RestoreCommit;
use crate::restore_stage::publish_plan::PublishPlan;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsRestoreStage2 {
    /// Checks that the commit may publish over the generation the drives hold.
    fn check_commit_allowed(&self, generation: &RestoreGeneration, commit: &RestoreCommit<'_>) -> Result<()>;
    /// The publication a commit may have to converge: nothing is known yet of the entries of the drives.
    fn new_publication(&self, commit: &RestoreCommit<'_>, generation: &RestoreGeneration, drive_count: usize) -> RestorePublication;
    /// Decides, for every drive, the entry it holds before the commit, the one the commit writes there and the one a
    /// convergence writes there.
    fn plan_publication(&self, commit: &RestoreCommit<'_>, generation: &RestoreGeneration) -> Result<PublishPlan>;
    /// Publishes the staged entry on every target drive with RenameData; returns the error and the replaced data
    /// directory of each slot.
    async fn rename_staged(&self, ctx: &Ctx, commit: &RestoreCommit<'_>, plan: &PublishPlan) -> (Vec<Option<Error>>, Vec<String>);
    // The data directory of the replaced entry, which held a former restored
    // copy, goes only when every drive that published reports the same one:
    // RenameData reports none where another version shares it, and then the
    // directory stays everywhere. It goes only from the drives that reported
    // it.
    async fn remove_replaced_data_dir(&self, commit: &RestoreCommit<'_>, plan: &PublishPlan, errs: &[Option<Error>], replaced: &[String]);
    /// Reads the version again and plans the publication; an error here means nothing was published.
    async fn prepare_commit(&self, ctx: &Ctx, commit: &RestoreCommit<'_>) -> Result<PublishPlan>;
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
    async fn commit_restore(&self, ctx: &Ctx, commit: &RestoreCommit<'_>) -> (Option<RestorePublication>, Option<Error>);
}

impl ErasureObjectsRestoreStage2 for ErasureObjects {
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
    async fn commit_restore(&self, ctx: &Ctx, commit: &RestoreCommit<'_>) -> (Option<RestorePublication>, Option<Error>) {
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
