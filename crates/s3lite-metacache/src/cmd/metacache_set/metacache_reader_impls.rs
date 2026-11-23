use s3lite_time::Timestamp;
use crate::cmd::metacache::{Metacache, SCAN_STATE_STARTED};
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use crate::cmd::metacache_stream::{
    METACACHE_STREAM_VERSION, MetacacheBlock, MetacacheReader, ReadFilter, new_metacache_reader,
};
use crate::host::{DefaultMetacacheHost, MetacacheHost};
use crate::peer::MetacachePeerRef;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{lifecycle, versioning};
use crate::internal::bucket::object::lock;
use crate::pkg::console;
use futures::future::BoxFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc::Receiver;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::erasure::WalkDirOptions;
use anyhow::anyhow;
use crate::cmd::metacache_set::list_path_options::ListPathOptions;
use crate::cmd::metacache_set::metacache_list::lists_entry;

impl MetacacheReader {
// filter will apply the options and return the number of objects requested by the limit.
    // Will return io.EOF if there are no more entries with the same filter.
    // The last entry can be used as a marker to resume the listing.
    // NOTE: returns (entries, err) tuple like Go; entries accompany io.EOF.
    pub fn filter(&mut self, options: ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let entries = MetaCacheEntriesSorted::default();
        // Forward to prefix, if any
        if let Err(err) = self.forward_to(&options.prefix) {
            return (entries, Some(err));
        }
        if options.marker != ""
            && let Err(err) = self.forward_to(&options.marker) {
                return (entries, Some(err));
            }
        options.debugln(&[&"forwarded to ", &options.prefix, &"marker:", &options.marker, &"sep:", &options.separator]);

        // We should not need to filter more.
        if options.recursive {
            let filter = ReadFilter {
                incl_deleted: options.incl_deleted,
                incl_dirs: options.include_directories,
                incl_versions: options.versioned,
                prefix: &options.prefix,
            };
            return self.read_n(options.limit, filter);
        }
        self.filter_non_recursive(&options, entries)
    }

// filterNonRecursive collects the entries directly in the listed directory, up to the limit of the options.
    fn filter_non_recursive(
        &mut self,
        options: &ListPathOptions,
        mut entries: MetaCacheEntriesSorted,
    ) -> (MetaCacheEntriesSorted, Option<Error>) {
        entries.entries = MetaCacheEntries(Vec::with_capacity(options.limit.max(0) as usize));
        let mut past_prefix = false;
        let res = self.read_fn(&mut |mut entry: MetaCacheEntry| -> bool {
            if options.prefix != "" && !entry.name.starts_with(&options.prefix) {
                // We are past the prefix, don't continue.
                past_prefix = true;
                return false;
            }
            if !lists_entry(options, &mut entry) {
                return true;
            }
            entries.entries.push(entry);
            (entries.len() as i32) < options.limit
        });
        let is_eof = match &res {
            Err(error) => s3lite_errkit::is_stream_end(error),
            Ok(_) => false,
        };
        if is_eof || past_prefix || self.next_eof() {
            return (entries, Some(anyhow::Error::new(s3lite_errkit::StreamEnd)));
        }
        (entries, res.err())
    }
}
