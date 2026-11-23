use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;

pub struct CaseInsensitiveMap<'a>(pub &'a HashMap<String, String>);

impl<'a> CaseInsensitiveMap<'a> {
    /// Lookup map entry case insensitively.
    pub fn lookup(&self, key: &str) -> (String, bool) {
        let metadata = self.0;
        if metadata.is_empty() {
            return ("".to_string(), false);
        }
        for k in [
            key.to_string(),
            key.to_lowercase(),
            xhttp::hdr::canonical_key(key),
        ] {
            if let Some(value) = metadata.get(&k) {
                return (value.clone(), true);
            }
        }
        ("".to_string(), false)
    }
}
