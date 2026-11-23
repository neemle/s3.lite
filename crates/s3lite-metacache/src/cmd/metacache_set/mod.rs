//! PORT OF go-src/cmd/metacache-set.go (1250 lines): the data half (listPathOptions, the cache reader, listPathRaw).
//! The `erasureObjects` half (streamMetadataParts, listPath, saveMetaCacheStream) stays in the root crate, stem
//! `cmd::metacache_set_erasure`, until the engine crate exists.

#![warn(unused_must_use)]

mod list_path_options;
mod list_path_options_set_host;
mod gather_results_fn;
mod gathered_results;
mod gathered_sender;
mod gathered_receiver;
mod metacache_list;
mod constants;
mod metacache_reader_impls;
mod list_path_raw_options;
mod disk;
mod pipe_writer;
mod fallback_disks;
mod raw_listing;
mod raw_round;

pub use list_path_options::ListPathOptions;
pub(crate) use gather_results_fn::GatherResultsFn;
pub use metacache_list::{get_metacache_block_info, list_path_raw, metacache_prefix_for_id};
pub use constants::METACACHE_PREFIX;
pub use list_path_raw_options::ListPathRawOptions;

use gathered_results::{GatheredResults};
use gathered_sender::{GatheredSender};
use gathered_receiver::{GatheredReceiver};
use metacache_list::{await_results, list_path_raw_inner, lists_entry};
use disk::{Disk};
use pipe_writer::{PipeWriter};
use fallback_disks::{FallbackDisks};
use raw_listing::{RawListing};
use raw_round::{RawRound};
