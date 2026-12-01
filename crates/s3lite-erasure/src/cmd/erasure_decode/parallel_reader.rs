use crate::cmd::bitrot::ReadAt;
use crate::cmd::erasure_encode::WrappedErr;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use crate::prelude::{Error, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use crate::cmd::erasure_decode::ReaderAtShared;
use crate::cmd::erasure_decode::finished_read::FinishedRead;
use crate::cmd::erasure_decode::read_outcome::ReadOutcome;
use crate::cmd::erasure_decode::read_future::ReadFuture;
use crate::cmd::erasure_decode::reads_in_flight::ReadsInFlight;
use crate::cmd::erasure_decode::read_round::ReadRound;

// Reads in parallel from readers.
pub(crate) struct ParallelReader {
    pub(super) readers: Vec<Option<ReaderAtShared>>,
    pub(super) data_blocks: usize,
    pub(super) offset: i64,
    pub(super) shard_size: i64,
    pub(super) shard_file_size: i64,
    pub(super) buf: Vec<Vec<u8>>,
    pub(super) reader_to_buf: Vec<usize>,
}

impl ParallelReader {
// preferReaders can mark readers as preferred.
    // These will be chosen before others.
    pub(super) fn prefer_readers(&mut self, prefer: &[bool]) {
        // next is the next non-preferred index.
        let mut next = 0;
        for (i, ok) in prefer.iter().enumerate() {
            if !*ok || self.readers[i].is_none() {
                continue;
            }
            if i != next {
                // Move reader with index i to index next.
                // Do this by swapping next and i
                self.readers.swap(next, i);
                self.reader_to_buf.swap(next, i);
            }
            next += 1;
        }
    }

// Returns if buf can be erasure decoded.
    fn can_decode(&self, buffer: &[Vec<u8>]) -> bool {
        buffer.iter().filter(|shard| !shard.is_empty()).count() >= self.data_blocks
    }

// Read reads from readers in parallel. Returns the shards of the next block (at least `data_blocks` of them are
    // present) and the damage the reads ran into when the block could still be served: a missing shard file
    // (`FileNotFound`) takes precedence over a corrupt one (`FileCorrupt`), so the caller can heal.
    pub async fn read_into(&mut self, destination: Vec<Vec<u8>>) -> Result<(Vec<Vec<u8>>, Option<Error>)> {
        let new_buf = self.reset_bufs(destination);

        // The last shard of the file may be shorter than the others.
        self.shard_size = self.shard_size.min(self.shard_file_size - self.offset);

        let mut round = ReadRound { new_buf, disks_not_found: 0, bitrot_heal: false, missing_parts_heal: false };
        // Read in parallel from p.dataBlocks readers; every failed read brings the next reader in.
        let mut in_flight: ReadsInFlight = FuturesUnordered::new();
        let mut next_reader = 0;
        while next_reader < self.data_blocks.min(self.readers.len()) {
            in_flight.push(self.start_read(next_reader));
            next_reader += 1;
        }
        while let Some(finished) = in_flight.next().await {
            let failed = self.finish_read(&mut round, finished);
            if failed && next_reader < self.readers.len() {
                in_flight.push(self.start_read(next_reader));
                next_reader += 1;
            }
        }
        self.finish_round(round)
    }

// The buffers the next Read fills: `dst` emptied, or fresh ones when its length does not match the readers.
    fn reset_bufs(&self, destination: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        if destination.len() != self.readers.len() {
            return vec![Vec::new(); self.readers.len()];
        }
        let mut cleared = destination;
        for shard in cleared.iter_mut() {
            shard.clear();
        }
        cleared
    }

// go func(i int) { ... }(readerIndex): the read of reader `i` as a future that owns its buffer. A reader that
    // fails is closed.
    fn start_read(&mut self, index: usize) -> ReadFuture {
        let reader = self.readers[index].clone();
        let buf_idx = self.reader_to_buf[index];
        let mut buffer = std::mem::take(&mut self.buf[buf_idx]);
        let shard_size = self.shard_size as usize;
        let offset = self.offset;
        Box::pin(async move {
            let Some(reader) = reader else {
                return FinishedRead { index, buf_idx, buffer, outcome: ReadOutcome::NoReader };
            };
            // For the last shard, the shardsize might be less than previous shard sizes.
            // Hence the following statement ensures that the buffer size is reset to the right size
            // (the first read on a disk allocates it, later reads reuse it).
            buffer.resize(shard_size, 0);
            let mut guard = reader.lock().await;
            let outcome = match read_shard(guard.as_mut(), &mut buffer, offset).await {
                Ok(()) => ReadOutcome::Read,
                Err(error) => {
                    guard.close().await;
                    ReadOutcome::Failed(error)
                }
            };
            FinishedRead { index, buf_idx, buffer, outcome }
        })
    }

// Completion handler for one finished goroutine (the body of the Go goroutine after ReadAt): whether another
    // reader has to be tried.
    fn finish_read(&mut self, round: &mut ReadRound, finished: FinishedRead) -> bool {
        let FinishedRead { index, buf_idx, buffer, outcome } = finished;
        self.buf[buf_idx] = buffer;
        match outcome {
            // Since reader is nil, trigger another read.
            ReadOutcome::NoReader => true,
            ReadOutcome::Failed(error) => {
                round.note_read_error(&error);
                self.readers[index] = None;
                // Since ReadAt returned error, trigger another read.
                true
            }
            ReadOutcome::Read => {
                round.new_buf[buf_idx] = self.buf[buf_idx].clone();
                false
            }
        }
    }

// The result of a Read once every started read has completed.
    fn finish_round(&mut self, round: ReadRound) -> Result<(Vec<Vec<u8>>, Option<Error>)> {
        let ReadRound { new_buf, disks_not_found, bitrot_heal, missing_parts_heal } = round;
        if !self.can_decode(&new_buf) {
            // If we cannot decode, just return read quorum error.
            // fmt.Errorf("%w (offline-disks=%d/%d)", ErasureError::ReadQuorum, ...): the sentinel stays reachable (errors.Is)
            let message = format!("{} (offline-disks={}/{})", ErasureError::ReadQuorum, disks_not_found, self.readers.len());
            return Err(anyhow::Error::new(WrappedErr { msg: message, err: Some(anyhow::Error::new(ErasureError::ReadQuorum)) }));
        }
        self.offset += self.shard_size;
        let damage = match (missing_parts_heal, bitrot_heal) {
            (true, _) => Some(StorageError::FileNotFound),
            (false, true) => Some(StorageError::FileCorrupt),
            (false, false) => None,
        };
        Ok((new_buf, damage.map(anyhow::Error::from)))
    }
}

// A successful partial read must not count towards quorum until the full shard is available.
async fn read_shard(reader: &mut dyn ReadAt, buffer: &mut [u8], offset: i64) -> Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = reader.read_at(&mut buffer[filled..], offset + filled as i64).await?;
        if read == 0 {
            return Err(StorageError::FileCorrupt.into());
        }
        filled += read;
    }
    Ok(())
}
