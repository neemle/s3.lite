//! Public-API contract of s3lite-grid: the handler id table, handler registration, the payload codec macros as a
//! downstream crate uses them, and payload decoding of corrupt input.
//!
//! The wire formats themselves are pinned byte for byte in grid_wire.rs / grid_transport.rs; this file pins what a
//! service crate relies on when it registers a handler or a payload type on the transport.

macro_rules! each_registered_payload {
    ($f:ident) => {{
        use s3lite_types::cmd as types_cmd;
        $f::<types_cmd::BucketStats>("BucketStats");
        $f::<types_cmd::BucketStatsMap>("BucketStatsMap");
        $f::<types_cmd::bucket_options::BucketOptions>("BucketOptions");
        $f::<types_cmd::CheckPartsHandlerParams>("CheckPartsHandlerParams");
        $f::<types_cmd::CheckPartsResp>("CheckPartsResp");
        $f::<types_cmd::DeleteFileHandlerParams>("DeleteFileHandlerParams");
        $f::<types_cmd::DeleteVersionHandlerParams>("DeleteVersionHandlerParams");
        $f::<types_cmd::DiskInfo>("DiskInfo");
        $f::<types_cmd::DiskInfoOptions>("DiskInfoOptions");
        $f::<types_cmd::FileInfo>("FileInfo");
        $f::<types_cmd::ListDirResult>("ListDirResult");
        $f::<types_cmd::MetadataHandlerParams>("MetadataHandlerParams");
        $f::<types_cmd::RawFileInfo>("RawFileInfo");
        $f::<types_cmd::ReadAllHandlerParams>("ReadAllHandlerParams");
        $f::<types_cmd::RenameDataHandlerParams>("RenameDataHandlerParams");
        $f::<types_cmd::RenameDataInlineHandlerParams>("RenameDataInlineHandlerParams");
        $f::<types_cmd::RenameDataResp>("RenameDataResp");
        $f::<types_cmd::RenameFileHandlerParams>("RenameFileHandlerParams");
        $f::<types_cmd::RenamePartHandlerParams>("RenamePartHandlerParams");
        $f::<types_cmd::VolInfo>("VolInfo");
        $f::<types_cmd::WriteAllHandlerParams>("WriteAllHandlerParams");
        $f::<s3lite_rpc_proto::cmd::NsScannerOptions>("nsScannerOptions");
        $f::<s3lite_rpc_proto::cmd::NsScannerResp>("nsScannerResp");
        $f::<MSS>("MSS");
        $f::<Bytes>("Bytes");
        $f::<URLValues>("URLValues");
        $f::<NoPayload>("NoPayload");
    }};
}

mod serde_payload;
mod msgp_payload;
mod handler_are;
mod constants;

use serde_payload::{SerdePayload};
use msgp_payload::{MsgpPayload};
use constants::{HANDLER_NAMES};

use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::catch_panic;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

s3lite_grid::impl_round_tripper_serde!(SerdePayload);

s3lite_grid::impl_round_tripper_msgp!(MsgpPayload);
