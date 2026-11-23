//! PORT OF go-src/internal/grid/types.go (712 lines)

#![warn(unused_must_use)]

#[macro_export]
macro_rules! impl_round_tripper_inherent {
    ($($t:ty),* $(,)?) => {$(
        impl $crate::internal::grid::RoundTripper for $t {
            fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> $crate::__private::Result<&'a [u8]> { <$t>::unmarshal_msg(self, bytes) }
            fn marshal_msg(&self, bytes: Vec<u8>) -> $crate::__private::Result<Vec<u8>> { <$t>::marshal_msg(self, bytes) }
            fn msgsize(&self) -> usize { <$t>::msgsize(self) }
            fn as_recycler(&mut self) -> Option<&mut dyn $crate::internal::grid::Recycler> { Some(self) }
        }
    )*};
}

#[macro_export]
macro_rules! impl_round_tripper_serde {
    ($($t:ty),* $(,)?) => {$(
        impl $crate::internal::grid::RoundTripper for $t {
            fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> $crate::__private::Result<&'a [u8]> { $crate::internal::grid::rt_serde_unmarshal(self, bytes) }
            fn marshal_msg(&self, bytes: Vec<u8>) -> $crate::__private::Result<Vec<u8>> { $crate::internal::grid::rt_serde_marshal(self, bytes) }
            fn msgsize(&self) -> usize { $crate::internal::grid::rt_serde_size(self) }
        }
    )*};
}

// Payload types with a faithful msgp codec (the ports of the *_gen.go bodies, see msgp_gen.py): the inherent
// MarshalMsg / UnmarshalMsg are used, so the bytes are what Go writes for these types. Msgsize is only a capacity
// hint (the codecs do not port it).
#[macro_export]
macro_rules! impl_round_tripper_msgp {
    ($($t:ty),* $(,)?) => {$(
        impl $crate::internal::grid::RoundTripper for $t {
            fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> $crate::__private::Result<&'a [u8]> { <$t>::unmarshal_msg(self, bytes) }
            fn marshal_msg(&self, bytes: Vec<u8>) -> $crate::__private::Result<Vec<u8>> { <$t>::marshal_msg(self, bytes) }
            fn msgsize(&self) -> usize { 0 }
        }
    )*};
}

mod recycler;
mod mss;
mod bytes_msgp;
mod constants;
mod bytes;
mod url_values;
mod json_pool;
mod json;
mod no_payload;
mod array_of;
mod array;
mod hash_map_impls;
mod bucket_bandwidth_report_impls;

pub use recycler::Recycler;
pub use mss::MSS;
pub use bytes_msgp::{
    new_array_of, new_bytes, new_bytes_with, new_bytes_with_copy_of, new_json_pool, new_mss,
    new_mss_with, new_no_payload, new_url_values, new_url_values_with, rt_serde_marshal,
    rt_serde_size, rt_serde_unmarshal,
};
pub(crate) use bytes_msgp::{
    msgp_append_array_header, msgp_append_bytes, msgp_append_map_header, msgp_append_nil,
    msgp_append_string, msgp_bounded_count, msgp_is_nil, msgp_read_array_header_bytes,
    msgp_read_bytes_zc, msgp_read_map_header_bytes, msgp_read_nil_bytes, msgp_read_string_bytes,
    new_bytes_cap,
};
pub(crate) use constants::{
    MSGP_ARRAY_HEADER_SIZE, MSGP_MAP_HEADER_SIZE, MSGP_NIL_SIZE, MSGP_STRING_PREFIX_SIZE,
    MSS_POOL, URL_VALUES_POOL,
};
pub use bytes::Bytes;
pub use url_values::URLValues;
pub use json_pool::JSONPool;
pub use json::JSON;
pub use no_payload::NoPayload;
pub use array_of::ArrayOf;
pub use array::Array;
pub use s3lite_urlkit::s3_escape as url_QueryEscape;
pub use s3lite_urlkit::Values as url_Values;

use bytes_msgp::{msgp_skip_value};

use parking_lot::Mutex as PMutex;
use s3lite_types::cmd::byte_pool::{MAX_BUFFER_SIZE, get_byte_buffer, get_byte_buffer_cap, put_byte_buffer};
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use crate::internal::bpool;
use crate::internal::grid::handlers::RoundTripper;

impl_round_tripper_inherent!(MSS, crate::internal::grid::Bytes, URLValues, NoPayload);

impl_round_tripper_msgp!(
    s3lite_types::cmd::BucketStats,
    s3lite_types::cmd::BucketStatsMap,
    s3lite_types::cmd::BucketInfo,
    s3lite_types::cmd::bucket_options::BucketOptions,
    s3lite_types::cmd::CheckPartsHandlerParams,
    s3lite_types::cmd::CheckPartsResp,
    s3lite_types::cmd::DeleteFileHandlerParams,
    s3lite_types::cmd::DeleteVersionHandlerParams,
    s3lite_types::cmd::DiskInfo,
    s3lite_types::cmd::DiskInfoOptions,
    s3lite_types::cmd::FileInfo,
    s3lite_types::cmd::ListDirResult,
    s3lite_types::cmd::MetadataHandlerParams,
    s3lite_types::cmd::RawFileInfo,
    s3lite_types::cmd::ReadAllHandlerParams,
    s3lite_types::cmd::RenameDataHandlerParams,
    s3lite_types::cmd::RenameDataInlineHandlerParams,
    s3lite_types::cmd::RenameDataResp,
    s3lite_types::cmd::RenameFileHandlerParams,
    s3lite_types::cmd::RenamePartHandlerParams,
    s3lite_types::cmd::VolInfo,
    s3lite_types::cmd::WriteAllHandlerParams,
    s3lite_rpc_proto::cmd::NsScannerOptions,
    s3lite_rpc_proto::cmd::NsScannerResp,
    s3lite_metacache::cmd::ListPathOptions,
);

// Types whose msgp codec is not ported yet: rmp-serde named maps. LockArgs / LockResp are plain map(5) / map(2)
// structs of primitives, which rmp-serde writes and reads under the same keys as the Go codec (readable by Go: the
// decoder ignores order and missing keys); realtimeMetrics and BucketBandwidthReport embed admin_types / bandwidth types
// that still use serde and are not Go compatible (fine between Rust nodes).
impl_round_tripper_serde!(
    crate::internal::dsync::LockArgs,
    crate::internal::dsync::LockResp,
    s3lite_metacache::cmd::metacache::Metacache,
);
