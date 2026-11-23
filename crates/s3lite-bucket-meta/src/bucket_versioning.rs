//! PORT OF go-src/cmd/bucket-versioning.go (83 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::runtime;
use s3lite_service_core::cmd::hub_ports::HostPorts;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::cmd::BucketMetaSlot;
use crate::cmd::BucketVersioningSys;



/// NewBucketVersioningSys - creates new versioning system.
pub fn new_bucket_versioning_sys_over(metadata: BucketMetaSlot, runtime: HostPorts<'static>) -> BucketVersioningSys {
    BucketVersioningSys { meta: metadata, rt: runtime }
}

