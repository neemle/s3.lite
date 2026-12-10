//! Part checks, part metadata, stat of files (with patterns), renames of files and parts, and the listing edges.
use s3lite_admin_types as admin_types;
use crate::common::*;
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use s3lite_types::cmd::{
    CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND, ObjectPartInfo,
    StorageError as SE,
};
use s3lite_types::domain::types::PeerError;
use std::sync::Arc;

mod part_checks_and_renames;
mod volume_lists_and_metadata_reads;

fn cancelled() -> s3lite_ctx::Ctx {
    let context = s3lite_ctx::Ctx::background().child();
    context.cancel();
    context
}

fn mv(src_volume: &str, src: &str, dst_volume: &str, dst: &str) -> RenameMove {
    RenameMove { src: StoragePath::new(src_volume, src), dst: StoragePath::new(dst_volume, dst) }
}
