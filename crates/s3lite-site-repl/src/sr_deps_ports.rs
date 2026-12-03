//! The collaborators site replication reads from its `SrDeps` (the context slices it was built over), named by what they are.
#![warn(unused_must_use)]
use super::*;
use std::sync::Arc;

pub trait SrDepsPorts {
    fn iam_sys(&self) -> &'static Svc<dyn IamHandle>;
    fn bucket_metadata_sys(&self) -> &'static Svc<dyn BucketMetadataHandle>;
    fn notification_sys(&self) -> &'static Svc<dyn NotificationHandle>;
    fn dns_config(&self) -> &'static Svc<dyn crate::internal::config::dns::Store>;
    fn object_layer(&self) -> Option<Arc<dyn s3lite_ports::ports::object::ObjectLayer>>;
}

#[cfg(test)]
#[path = "sr_deps_ports_tests.rs"]
mod tests;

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
