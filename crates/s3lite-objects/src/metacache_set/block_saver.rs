use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use crate::prelude::Duration;
use s3lite_ctx::Ctx;
use crate::internal::{color, hash};
use crate::metacache_set::meta_cache_rpc::MetaCacheRPC;

#[cfg(test)]
mod block_saver_tests;

// Writes the blocks of a listing as objects of the set, and keeps the first block's metadata up to date.
pub(super) struct BlockSaver {
    pub(super) set: Arc<ErasureObjects>,
    pub(super) listing: Arc<MetaCacheRPC>,
    pub(super) ctx: Ctx,
}

impl BlockSaver {
const RETRY_DELAY: Duration = Duration::from_millis(200);

const MAX_TRIES: i32 = 5;

pub(super) async fn save_block(&self, block: &mut MetacacheBlock) -> Result<()> {
        let options = &self.listing.options;
        // if the block is 0 bytes and its a first block skip it.
        // skip only this for Transient caches.
        if block.data.is_empty() && block.n == 0 && options.transient {
            return Ok(());
        }
        options.debugln(&[&(color::green("saveMetaCacheStream:") + " saving block"), &block.n, &"to", &options.object_path(block.n)]);
        self.put_block(block).await?;
        if block.n == 0 {
            return Ok(());
        }
        self.update_first_block_metadata(block).await
    }

async fn put_block(&self, block: &MetacacheBlock) -> Result<()> {
        let size = block.data.len() as i64;
        let reader = hash::new_reader(&self.ctx, Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(block.data.clone())))), hash::Options { size, actual_size: size, ..Default::default() });
        bug_log_if(&self.ctx, reader.as_ref().err(), &[]);
        let object_options = ObjectOptions { user_defined: block.header_kv(), ..Default::default() };
        // A reader of a block cannot be refused (the size is the one of the data), so the failure of making it is the failure of the put.
        let put = futures::TryFutureExt::and_then(futures::future::ready(reader), |reader| async move {
            let mut put_reader = new_put_obj_reader(Arc::new(reader));
            self.set.put_metacache_object(&self.listing.options.object_path(block.n), &mut put_reader, object_options).await
        })
        .await;
        if let Err(err) = put {
            self.listing.set_err(&err.to_string()).await;
            self.listing.cancel.cancel();
            return Err(err);
        }
        Ok(())
    }

// Update block 0 metadata.
    async fn update_first_block_metadata(&self, block: &MetacacheBlock) -> Result<()> {
        let set = &self.set;
        let mut retries: i32 = 0;
        loop {
            let file_info = FileInfo { metadata: block.header_kv().into_iter().collect(), ..Default::default() };
            let updated = set.update_object_meta_with_opts(ObjectRef::new(set.sys().meta(), &self.listing.options.object_path(0)), &file_info, &set.get_disks(), UpdateMetadataOpts { no_persistence: true, ..Default::default() }).await;
            let Err(err) = updated else {
                return Ok(());
            };
            if s3lite_errkit::find::<_, ObjectNotFound>(&err).is_some() || s3lite_errkit::find::<_, StorageError>(&err).is_some() {
                return Err(err);
            }
            if s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_none() {
                internal_log_if(&self.ctx, Some(&err), &[]);
            }
            if retries >= Self::MAX_TRIES {
                return Err(err);
            }
            retries += 1;
            tokio::time::sleep(Self::RETRY_DELAY).await;
        }
    }
}
