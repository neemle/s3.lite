//! The collaborators site replication reads from its `SrDeps` (the context slices it was built over), named by what they are.
#![warn(unused_must_use)]
use s3lite_iam::{AuthPorts, iam_sys};
use s3lite_service_core::cmd::{BucketMetadataHandle, IamHandle, Svc};
use s3lite_service_core::cmd::hub_ports::NotificationHandle;
use s3lite_service_core::cmd::site_replication_types::SrDeps;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use std::sync::Arc;

pub trait SrDepsPorts {
    fn iam_sys(&self) -> &'static Svc<dyn IamHandle>;
    fn bucket_metadata_sys(&self) -> &'static Svc<dyn BucketMetadataHandle>;
    fn notification_sys(&self) -> &'static Svc<dyn NotificationHandle>;
    fn dns_config(&self) -> &'static Svc<dyn crate::internal::config::dns::Store>;
    fn object_layer(&self) -> Option<Arc<dyn s3lite_ports::ports::object::ObjectLayer>>;
}

impl SrDepsPorts for SrDeps {
    fn iam_sys(&self) -> &'static Svc<dyn IamHandle> {
        &self.iam.iam_sys
    }
    fn bucket_metadata_sys(&self) -> &'static Svc<dyn BucketMetadataHandle> {
        &self.buckets.bucket_metadata_sys
    }
    fn notification_sys(&self) -> &'static Svc<dyn NotificationHandle> {
        &self.notify.notification_sys
    }
    fn dns_config(&self) -> &'static Svc<dyn crate::internal::config::dns::Store> {
        self.cfg.dns
    }
    fn object_layer(&self) -> Option<Arc<dyn s3lite_ports::ports::object::ObjectLayer>> {
        self.infra.object_layer()
    }
}
