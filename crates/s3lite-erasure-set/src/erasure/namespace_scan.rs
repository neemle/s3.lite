use std::sync::Arc;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::ObjectIO;
use s3lite_admin_types as admin_types;
use rand::RngExt;
use rand::seq::SliceRandom;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;



impl ErasureObjects {
    fn shared_object_io(&self) -> Arc<dyn ObjectIO> {
        Arc::new(self.clone())
    }
}






