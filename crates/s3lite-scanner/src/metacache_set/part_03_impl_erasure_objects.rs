use std::sync::Arc;
use s3lite_types::cmd::DiskInfo;
use std::time::Duration;
use s3lite_service_core::cmd::ErasureObjects;
use anyhow::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_metacache::cmd::MetaCacheEntriesSorted;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::ObjectSnapshot;
use s3lite_service_core::cmd::ReadWindow;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use s3lite_service_core::cmd::common_value;
use s3lite_service_core::cmd::context_canceled;
use s3lite_metacache::cmd::get_metacache_block_info;
use s3lite_service_core::cmd::internal_log_if;
use s3lite_service_core::cmd::metacache_peer;
use s3lite_metacache::cmd::new_metacache_reader;
use s3lite_types::cmd::to_object_err;
use s3lite_ctx::Ctx;

// The metadata of one cache block as read from the set: the file info, its per-drive copies and the drives that answered.
struct BlockFiles {
    file_info: FileInfo,
    meta_arr: Vec<FileInfo>,
    online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
}

// Where the stream stands inside the cache blocks of a listing: the files of the loaded block, the block to read next
// and the block the files belong to (-1 when they have to be loaded again).
struct BlockCursor {
    files: BlockFiles,
    part_number: i32,
    loaded_part: i32,
}

// What a probe of one drive found for a block: the block, no block there (the drive says the file or its volume is not found),
// or another failure (a drive that is faulty, offline or busy says nothing about the block).
#[derive(PartialEq)]
enum Probe {
    Found,
    Missing,
    Failed,
}

fn is_missing_block(error: &Error) -> bool {
    s3lite_errkit::find::<_, StorageError>(error).is_some_and(|storage_error| matches!(storage_error, StorageError::FileNotFound | StorageError::FileVersionNotFound | StorageError::VolumeNotFound))
}

// The final outcome of the stream: the error it ends with, none when it simply stops.
struct Finished(Option<Error>);

// A step of the stream either goes around the loop again (after waiting, when it has to retry) or finishes it.
type Step = std::result::Result<(), Finished>;

// streamState holds the variables captured by the closures in streamMetadataParts, and the entries it has read so far.
struct MetadataPartStream<'a> {
    set: &'a ErasureObjects,
    ctx: &'a Ctx,
    options: ListPathOptions,
    peer: MetacachePeerRef,
    entries: MetaCacheEntriesSorted,
    retries: i32,
    last_state_check: Option<std::time::Instant>,
    next_probe_disk: usize,
    retry_other_error: bool,
    // The last state check found the scan of the cache finished: it has written all of its blocks.
    cache_finished: bool,
    // How many waits in a row followed a block that the drives report as not there.
    missing_in_a_row: i32,
    cursor: Option<BlockCursor>,
}

impl<'a> MetadataPartStream<'a> {
    const RETRY_DELAY: Duration = Duration::from_millis(50);
    const RETRY_DELAY_LONG: Duration = Duration::from_millis(250);
    // How often in a row a block of a cache whose scan has finished may be reported missing before the stream gives the cache up.
    const MISSING_OF_FINISHED_CACHE: i32 = 3;

    fn new(set: &'a ErasureObjects, ctx: &'a Ctx, options: ListPathOptions) -> Self {
        let peer = metacache_peer(set.deps.notify.notification_sys.rest_client_from_hash(&path_join(&[&options.bucket, &options.prefix])), &set.deps.metacache);
        Self {
            set,
            ctx,
            options,
            peer,
            entries: MetaCacheEntriesSorted::default(),
            retries: 0,
            last_state_check: None,
            next_probe_disk: 0,
            retry_other_error: false,
            cache_finished: false,
            missing_in_a_row: 0,
            cursor: None,
        }
    }

    fn canceled_error(&self) -> Error {
        anyhow::Error::from(self.ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))
    }

    // Runs the stream to its end; the entries read are in `self.entries`.
    async fn run(&mut self) -> Option<Error> {
        loop {
            if context_canceled(self.ctx) {
                return self.ctx.err().map(Into::into);
            }
            let step = if self.cursor.is_none() { self.open_first_part().await } else { self.read_next_block().await };
            if let Err(Finished(error)) = step {
                return error;
            }
        }
    }

    // retryWait (closure in Go)
    // `missing`: the wait follows a block that the drives report as not there (not one they could not read).
    async fn retry_wait(&mut self, missing: bool) -> Step {
        if context_canceled(self.ctx) {
            return Err(Finished(Some(self.canceled_error())));
        }
        // A failed producer cannot publish another block. Check on the first
        // failure, then at most once per retry interval while it is still running.
        if self.last_state_check.is_none_or(|checked| checked.elapsed() >= Self::RETRY_DELAY_LONG) {
            self.last_state_check = Some(std::time::Instant::now());
            match self.options.check_metacache_state(self.ctx, &self.peer).await {
                Ok(finished) => self.cache_finished = finished,
                Err(err) => return Err(Finished(Some(anyhow!("remote listing canceled: {err}")))),
            }
        }
        // A finished scan has written every block, so a block that the drives keep reporting as not there (the cache was
        // cleaned away, its drives were replaced) will not appear: give the cache up, the caller lists in place. Go waits here
        // until the cache record is a minute old (about 80 s), which is longer than most clients wait. Blocks that cannot be
        // read (drives faulty or offline) are waited for as before.
        self.missing_in_a_row = if missing { self.missing_in_a_row + 1 } else { 0 };
        if self.cache_finished && self.missing_in_a_row >= Self::MISSING_OF_FINISHED_CACHE {
            return Err(Finished(Some(anyhow!("listing cache {} is finished but its blocks cannot be read", self.options.id))));
        }
        self.retries += 1;
        let delay = if self.retries == 1 { Self::RETRY_DELAY } else { Self::RETRY_DELAY_LONG };
        tokio::select! {
            _ = self.ctx.cancelled() => Err(Finished(Some(self.canceled_error()))),
            _ = tokio::time::sleep(delay) => Ok(()),
        }
    }

    // Probe one online disk per retry, rotating so a missing replica cannot
    // pin the reader to one disk. A miss only delays the next probe: it never
    // establishes absence or replaces the quorum read after a probe succeeds.
    // This bounds missing-block I/O without sleeping once for every disk.
    // probePart (closure in Go)
    async fn probe_part(&mut self, part: i32) -> Probe {
        let disks = self.set.get_disks();
        for _ in 0..disks.len() {
            if context_canceled(self.ctx) {
                return Probe::Failed;
            }
            let index = self.next_probe_disk % disks.len();
            self.next_probe_disk = index + 1;
            let Some(disk) = disks[index].as_ref().filter(|disk| disk.is_online()) else {
                continue;
            };
            let location = VersionLoc { origvolume: String::new(), path: StoragePath::new(self.set.sys().meta().to_string(), self.options.object_path(part)), version_id: String::new() };
            return match disk.read_version(self.ctx, location, ReadOptions::default()).await {
                Ok(_) => Probe::Found,
                Err(error) if is_missing_block(&error) => Probe::Missing,
                Err(_) => Probe::Failed,
            };
        }
        Probe::Failed
    }

    async fn read_block_files(&self, part: i32) -> Result<BlockFiles> {
        let (file_info, meta_arr, online_disks) = self.set.get_object_file_info(self.set.sys().meta(), &self.options.object_path(part), &ObjectOptions::default(), true).await?;
        Ok(BlockFiles { file_info, meta_arr, online_disks })
    }

    // Loads the metadata of the first block and starts the cursor there. All operations are performed without locks,
    // so we must be careful and allow for failures.
    async fn open_first_part(&mut self) -> Step {
        if self.retries > 0 && !self.retry_other_error {
            let probe = self.probe_part(0).await;
            if probe != Probe::Found {
                return self.retry_wait(probe == Probe::Missing).await;
            }
        }
        // Load first part metadata...
        // Read metadata associated with the object from all disks.
        self.retry_other_error = false;
        let files = match self.read_block_files(0).await {
            Ok(files) => files,
            Err(err) => return self.first_part_unreadable(err).await,
        };

        let (part_number, find_error) = self.options.find_first_part(&files.file_info);
        match find_error {
            Some(error) if s3lite_errkit::is_unexpected_eof(&error) => return self.retry_wait(false).await,
            Some(error) if s3lite_errkit::is_stream_end(&error) => return Err(Finished(Some(anyhow::Error::new(s3lite_errkit::StreamEnd)))),
            _ => {}
        }
        // We got a stream to start at.
        self.cursor = Some(BlockCursor { files, part_number, loaded_part: 0 });
        Ok(())
    }

    async fn first_part_unreadable(&mut self, err: Error) -> Step {
        let object_error = to_object_err(err, &[self.set.sys().meta(), &self.options.object_path(0)]);
        if s3lite_errkit::find::<_, ObjectNotFound>(&object_error).is_some() {
            return self.retry_wait(true).await;
        }
        if s3lite_errkit::find::<_, InsufficientReadQuorum>(&object_error).is_some() {
            return self.retry_wait(false).await;
        }
        // Allow one fast retry for other errors.
        if self.retries > 0 {
            return Err(Finished(Some(anyhow!("reading first part metadata: {object_error}"))));
        }
        self.retry_other_error = true;
        self.retry_wait(false).await
    }

    // Loads the metadata of the block the cursor has moved on to; false when the stream has to go around again first.
    async fn load_block(&mut self, cursor: &mut BlockCursor) -> std::result::Result<bool, Finished> {
        if self.retries > 0 {
            let probe = self.probe_part(cursor.part_number).await;
            if probe != Probe::Found {
                self.retry_wait(probe == Probe::Missing).await?;
                return Ok(false);
            }
        }
        // Load partN metadata...
        let files = match self.read_block_files(cursor.part_number).await {
            Ok(files) => files,
            Err(error) => {
                let object_error = to_object_err(error, &[self.set.sys().meta(), &self.options.object_path(cursor.part_number)]);
                self.retry_wait(s3lite_errkit::find::<_, ObjectNotFound>(&object_error).is_some()).await?;
                return Ok(false);
            }
        };
        cursor.files = files;
        cursor.loaded_part = cursor.part_number;
        let block_info = get_metacache_block_info(&cursor.files.file_info, cursor.part_number);
        internal_log_if(self.ctx, block_info.as_ref().err(), &[]);
        if block_info.is_ok_and(|info| info.past_prefix(&self.options.prefix)) {
            return Err(Finished(Some(anyhow::Error::new(s3lite_errkit::StreamEnd))));
        }
        Ok(true)
    }

    // Streams one cache block through the filter into the entries.
    async fn read_next_block(&mut self) -> Step {
        let Some(mut cursor) = self.cursor.take() else {
            return Ok(());
        };
        let step = self.advance(&mut cursor).await;
        if step.is_ok() {
            self.cursor = Some(cursor);
        }
        step
    }

    async fn advance(&mut self, cursor: &mut BlockCursor) -> Step {
        if cursor.part_number != cursor.loaded_part && !self.load_block(cursor).await? {
            return Ok(());
        }
        let (listed, error) = self.filter_block(cursor).await;
        self.entries.entries.extend(listed.entries.0);
        let limit = self.options.limit;
        if limit > 0 && self.entries.len() as i32 > limit {
            self.entries.truncate(limit as usize);
            return Err(Finished(None));
        }
        let Some(error) = error else {
            // We stopped within the listing, we are done for now...
            return Err(Finished(None));
        };
        if s3lite_errkit::is_stream_end(&error) {
            return self.finish_block(cursor);
        }
        self.block_failed(cursor, error).await
    }

    // The reader runs on a blocking thread, the writer on this task; the reader going away (done with
    // the listing, or failed) closes the pipe and stops the writer.
    async fn filter_block(&self, cursor: &BlockCursor) -> (MetaCacheEntriesSorted, Option<Error>) {
        let (pipe_reader, mut pipe_writer) = s3lite_rt::io::pipe(16);
        let reader_options = self.options.clone();
        let handle = tokio::task::spawn_blocking(move || {
            let mut temporary = new_metacache_reader(Box::new(s3lite_rt::io::BlockOnRead(pipe_reader)));
            let (listed, error) = temporary.filter(reader_options);
            let _ = temporary.close(); // Go ignores the returned error
            (listed, error)
        });
        let files = &cursor.files;
        let write_result = self.set.get_object_with_file_info(ObjectRef::new(self.set.sys().meta(), &self.options.object_path(cursor.part_number)), ReadWindow { start_offset: 0, length: files.file_info.size }, &mut pipe_writer, ObjectSnapshot { file_info: &files.file_info, meta_arr: files.meta_arr.clone(), online_disks: files.online_disks.clone() }).await;
        pipe_writer.finish(write_result.err().map(s3lite_errkit::Shared::into_io)).await;
        handle.await.unwrap()
    }

    // The filter failed on a block: wait and read it again, or give the error up.
    async fn block_failed(&mut self, cursor: &mut BlockCursor, error: Error) -> Step {
        let object_error = to_object_err(error, &[self.set.sys().meta(), &self.options.object_path(cursor.part_number)]);
        let mut missing = false;
        if s3lite_errkit::find::<_, ObjectNotFound>(&object_error).is_some() {
            // Read the block again after the wait.
            missing = true;
        } else if s3lite_errkit::find::<_, InsufficientReadQuorum>(&object_error).is_some() {
            cursor.loaded_part = -1;
        } else {
            internal_log_if(self.ctx, Some(&object_error), &[]);
            return Err(Finished(Some(object_error)));
        }
        self.retry_wait(missing).await
    }

    // We finished at the end of the block.
    // And should not expect any more results.
    fn finish_block(&mut self, cursor: &mut BlockCursor) -> Step {
        let block_info = get_metacache_block_info(&cursor.files.file_info, cursor.part_number);
        internal_log_if(self.ctx, block_info.as_ref().err(), &[]);
        let more = match block_info {
            Ok(info) if !info.eos => !info.ended_prefix(&self.options.prefix),
            // We are done and there are no more parts.
            _ => false,
        };
        if !more {
            // Nothing more for prefix.
            return Err(Finished(Some(anyhow::Error::new(s3lite_errkit::StreamEnd))));
        }
        cursor.part_number += 1;
        self.retries = 0;
        self.missing_in_a_row = 0;
        Ok(())
    }
}

impl ErasureObjects {
    pub async fn stream_metadata_parts(&self, ctx: &Ctx, options: ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let mut stream = MetadataPartStream::new(self, ctx, options);
        let error = stream.run().await;
        (stream.entries, error)
    }
}



pub fn calc_common_writes_deletes(infos: &[DiskInfo], read_quorum: i32) -> (u64, u64) {
    let common_write = common_value(infos.iter().map(|info| info.metrics.total_writes), read_quorum);
    let common_delete = common_value(infos.iter().map(|info| info.metrics.total_deletes), read_quorum);
    (common_write, common_delete)
}




