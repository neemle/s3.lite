use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::pkg::sync::errgroup;
use crate::restore_stage::restore_owner::{check_stageable, check_staged_drive, drop_failed_slots};
use crate::restore_stage::restore_stage::RestoreStage;

/// A restore staging that passed its checks: the version to stage, the drives of its set and the erasure coding to use.
pub struct StagePlan<'a> {
    pub(super) erasure_objects: &'a ErasureObjects,
    pub(super) ctx: &'a Ctx,
    pub(super) bucket: &'a str,
    pub(super) object: &'a str,
    pub(super) file_info: FileInfo,
    pub(super) disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) erasure: Erasure,
    pub(super) write_quorum: usize,
    pub(super) state: RestoreStage,
}

impl<'a> StagePlan<'a> {
pub(super) async fn prepare(erasure_objects: &'a ErasureObjects, ctx: &'a Ctx, bucket: &'a str, object: &'a str, options: &ObjectOptions) -> Result<StagePlan<'a>> {
        let Some(request) = options.transition.restore_request.clone() else {
            return Err(anyhow!(RequestError::InvalidArgument.to_string()));
        };
        let version = VersionRef { bucket, object, version_id: &options.version_id };
        let generation = erasure_objects.read_restore_generation(ctx, version).await?;
        let file_info = generation.fi.clone();
        if file_info.deleted {
            return Err(to_object_err(RequestError::MethodNotAllowed.into(), &[bucket, object]));
        }
        let disks = erasure_objects.get_disks();
        check_stageable(&file_info, disks.len(), bucket, object)?;
        let erasure = new_erasure(ctx, file_info.erasure.data_blocks as usize, file_info.erasure.parity_blocks as usize, file_info.erasure.block_size)?.with_pool(erasure_objects.deps.byte_pool.clone());
        let write_quorum = file_info.write_quorum(erasure_objects.default_w_quorum() as isize) as usize;
        let state = RestoreStage::new(&file_info, &request, options);
        Ok(StagePlan { erasure_objects, ctx, bucket, object, file_info, disks, erasure, write_quorum, state })
    }

/// Erasure-codes the parts, one after the other, into the tmp volume of the drives in `slots` (a drive that fails to
    /// write a part drops out), and checks that the tier copy ends with the last part.
    async fn encode_parts(&self, tier_reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin), slots: &mut Vec<Option<Arc<dyn StorageAPI>>>, buffer: &mut [u8]) -> Result<()> {
        let (bucket, object) = (self.bucket, self.object);
        for part in self.file_info.parts.iter() {
            let part_path = path_join(&[&self.state.tmp_id, &self.state.data_dir, &format!("part.{}", part.number)]);
            let mut writers = self.part_writers(slots, part.size, &part_path)?;
            let mut part_reader = tokio::io::AsyncReadExt::take(&mut *tier_reader, part.size.max(0) as u64);
            let encoded = self.erasure.encode_value(self.ctx, &mut part_reader, EncodeSink { writers: &mut writers, quorum: self.write_quorum as i64 }, buffer).await;
            // A file that a drive failed to complete shows in the check of the staged parts; the quorum of the writers
            // is what the encoding itself needs.
            close_bitrot_writers(&mut writers).await;
            let written = encoded.map_err(|error| to_object_err(error, &[bucket, object]))?;
            if written != part.size {
                return Err(IncompleteBody { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
            }
            drop_failed_slots(slots, &writers);
        }
        self.check_end_of_copy(tier_reader).await
    }

/// The writers that put one part, shard by shard, on the drives of `slots`.
    fn part_writers(&self, slots: &[Option<Arc<dyn StorageAPI>>], part_size: i64, part_path: &str) -> Result<Vec<Option<ShardWriter>>> {
        let deps = &self.erasure_objects.deps;
        let (length, shard_size) = (self.erasure.shard_file_size(part_size)?, self.erasure.shard_size()?);
        Ok(slots
            .iter()
            .map(|disk| {
                disk.as_ref().map(|disk| {
                    new_bitrot_writer(disk.clone(), &ShardFileSpec { origvolume: self.bucket, volume: self.erasure_objects.sys().tmp(), file_path: part_path, length, shard_size }, self.erasure.shard_io(deps.engine.drive_max_timeout()))
                })
            })
            .collect())
    }

/// The tier copy must end with the last part.
    async fn check_end_of_copy(&self, tier_reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<()> {
        let mut extra = [0u8; 1];
        let trailing = tokio::io::AsyncReadExt::read(tier_reader, &mut extra).await.unwrap_or(0); // io.ReadFull
        if trailing != 0 {
            return Err(InvalidObjectState { bucket: self.bucket.to_string(), object: self.object.to_string(), ..Default::default() }.into());
        }
        Ok(())
    }

// A tmp volume that was moved away and recreated by a later part lacks the
    // earlier parts: find them before anything is published. CheckParts sees a
    // part that is present and not shorter than its shards; a staged drive
    // that wrote every part without an error has exactly that.
    async fn check_staged_parts(&mut self, slots: &[Option<Arc<dyn StorageAPI>>]) -> Result<()> {
        let mut check = self.file_info.clone();
        check.data_dir = self.state.data_dir.clone();
        let group = errgroup::with_n_errs(slots.len());
        let sys = self.erasure_objects.sys().clone();
        for (slot_index, disk) in slots.iter().enumerate() {
            let Some(disk) = disk.clone() else { continue };
            group.spawn(check_staged_drive(disk, self.ctx.clone(), sys.tmp().to_string(), self.state.tmp_id.clone(), check.clone()), slot_index);
        }
        let errs = group.wait().await;
        self.state.staged = slots.iter().zip(&errs).map(|(slot, error)| slot.is_some() && error.is_none()).collect();
        if self.state.staged.iter().filter(|staged| **staged).count() < self.write_quorum {
            return Err(to_object_err(ErasureError::WriteQuorum.into(), &[self.bucket, self.object]));
        }
        Ok(())
    }

/// Stages the whole tier copy: the parts, then the check that every staged drive holds them.
    async fn stage_tier_copy(&mut self, tier_reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<()> {
        let block_size = self.file_info.erasure.block_size as usize;
        let mut buffer = vec![0u8; block_size];

        // Slots follow the erasure distribution: the drive in slot s gets shard
        // s+1 of every part, and the commit gives it erasure index s+1.
        let distribution: Vec<usize> = self.file_info.erasure.distribution.to_vec();
        let mut slots = shuffle_disks(&self.disks, &distribution);
        match self.encode_parts(tier_reader, &mut slots, &mut buffer).await {
            Ok(()) => self.check_staged_parts(&slots).await,
            Err(error) => Err(error),
        }
    }

pub(super) async fn stage(&mut self, options: &ObjectOptions) -> Result<()> {
        // The tier copy is the encoded stream of the parts, encrypted or
        // compressed as stored: the parts get exactly these bytes back.
        let deps = &self.erasure_objects.deps;
        let object_info = self.file_info.to_object_info(&HostDecrypter(deps.host), self.bucket, self.object, options.versioned || options.version_suspended);
        let no_headers = ::http::HeaderMap::default();
        let read = TransitionedObjectRead {
            config: deps.host,
            tiers: deps.tiers,
            ctx: self.ctx,
            object: ObjectRef::new(self.bucket, self.object),
            range: None,
            headers: &no_headers,
            info: &object_info,
            options: options.clone(),
        };
        let mut tier_copy = read.open().await.map_err(|error| to_object_err(error, &[self.bucket, self.object]))?;
        let staged = self.stage_tier_copy(&mut tier_copy.reader).await;
        let _ = tier_copy.close();
        staged
    }
}

#[cfg(test)]
mod staging_unit_tests;
