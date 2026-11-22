use s3lite_service_core::cmd::Rule;
use std::sync::LazyLock;
use s3lite_auth::auth;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use crate::internal::event;
use s3lite_hash::internal::hash;
use s3lite_kernel::internal::ioutil;
use s3lite_ctx::Ctx;




// A row that matches a sentinel error value.
macro_rules! by_value {
    ($sentinel:expr => $code:expr) => {
        Rule { matches: |probe| probe.has(&$sentinel), code: $code }
    };
}

// A row that matches an error type.
macro_rules! by_type {
    ($typed:ty => $code:expr) => {
        Rule { matches: |probe| probe.is_typed::<$typed>(), code: $code }
    };
}




