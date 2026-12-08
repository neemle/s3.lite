use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use crate::prelude::{Error, Result};
use crate::cmd::metacache_stream::metacache_stream_functions::mcs_eof;
use crate::cmd::metacache_stream::MetacacheReader;
use crate::cmd::metacache_stream::ReadFilter;

#[cfg(test)]
#[path = "metacache_reader_limit_tests.rs"]
mod limit_tests;

impl MetacacheReader {
// readN will return all the requested number of entries in order
    // or all if n < 0. Will return io.EOF if end of stream is reached. If requesting 0 objects nil error will
    // always be returned regardless of at end of stream. Use peek to determine if at end of stream. NOTE: the
    // reference returns (metaCacheEntriesSorted, error) where partial results accompany io.EOF; kept as a
    // tuple.
    pub fn read_n(&mut self, n: i32, filter: ReadFilter<'_>) -> (MetaCacheEntriesSorted, Option<Error>) {
        self.check_init();
        if n == 0 {
            return (MetaCacheEntriesSorted::default(), None);
        }
        if let Some(error) = self.stored_error() {
            return (MetaCacheEntriesSorted::default(), Some(error));
        }

        let mut res: MetaCacheEntries = MetaCacheEntries::default();
        if n > 0 {
            res = MetaCacheEntries(Vec::with_capacity(n as usize));
        }
        if let Err(err) = self.seek_prefix(filter.prefix) {
            return (MetaCacheEntriesSorted::default(), Some(err));
        }

        // seekPrefix peeked the first entry, so there is a current one.
        let mut cur = std::mem::take(&mut self.current);
        if filter.keeps_current(&mut cur) {
            res.push(cur);
        }

        let err = self.read_entries(n, &mut res, &filter);
        (MetaCacheEntriesSorted { entries: res, ..Default::default() }, err)
    }

// seekPrefix forwards to the entries with the prefix; io.EOF if the next entry does not have it.
    pub(super) fn seek_prefix(&mut self, prefix: &str) -> Result<()> {
        if prefix != "" {
            self.forward_to(prefix)?;
        }
        let next = self.peek()?;
        if !next.has_prefix(prefix) {
            return Err(mcs_eof());
        }
        Ok(())
    }

// readEntries appends the entries that pass the filter to res until it has n of them, or all if n < 0.
    // Returns the error that ended the stream early.
    pub(super) fn read_entries(&mut self, n: i32, res: &mut MetaCacheEntries, filter: &ReadFilter<'_>) -> Option<Error> {
        while n < 0 || res.len() < n as usize {
            if let Err(error) = self.expect_more(true) {
                return Some(error);
            }
            let mut metadata = match self.read_pooled_entry(filter.prefix) {
                Ok(metadata) => metadata,
                Err(error) => return Some(error),
            };
            if filter.keeps(&mut metadata) {
                res.push(metadata);
            }
        }
        None
    }
}

impl MetacacheReader {
// readFn will return all remaining objects
    // and provide a callback for each entry read in order
    // as long as true is returned on the callback.
    pub fn read_fn(&mut self, f: &mut dyn FnMut(MetaCacheEntry) -> bool) -> Result<()> {
        self.check_init();
        if let Some(error) = self.stored_error() {
            return Err(error);
        }
        if !self.current.name.is_empty() && !f(std::mem::take(&mut self.current)) {
            return Ok(());
        }
        loop {
            self.expect_more(false)?;
            let meta = self.read_entry_unpooled()?;
            // Send it!
            if !f(meta) {
                return Ok(());
            }
        }
    }

// skip n entries on the input stream.
    // If there are less entries left io.EOF is returned.
    pub fn skip(&mut self, n: i32) -> Result<()> {
        let mut n = n;
        self.check_init();
        if let Some(error) = self.stored_error() {
            return Err(error);
        }
        if n <= 0 {
            return Ok(());
        }
        if self.current.name != "" {
            n -= 1;
            self.current.name = String::new();
            self.current.metadata = Vec::new();
        }
        while n > 0 {
            self.expect_more(false)?;
            self.skip_value()?;
            self.skip_value()?;
            n -= 1;
        }
        Ok(())
    }

// Close and release resources.
    pub fn close(&mut self) -> Result<()> {
        let Some(closer) = self.closer.take() else { return Ok(()) };
        closer();
        self.creator = false;
        Ok(())
    }
}
