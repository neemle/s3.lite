use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::pkg::net as xnet;
use std::io::{BufRead, IsTerminal};
use std::sync::atomic::Ordering;
use s3lite_api::internal::{auth, color, config, handlers, kms, logger};
use s3lite_api::pkg::{certs, console, env};
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_api::domain::kernel::units;
use s3lite_api::s3_client::pkg::set;
use s3lite_api::kms_go::kes;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

/// What the check of the default key needs of the KMS.
pub(crate) trait DefaultKeyStore {
    /// Asks the KMS for a data key under its default key; the error when it cannot give one.
    async fn probe_default_key(&self) -> Option<Error>;
    /// Creates the default key; the error when it cannot.
    async fn create_default_key(&self) -> Option<Error>;
}

impl DefaultKeyStore for kms::KMS {
    async fn probe_default_key(&self) -> Option<Error> {
        self.generate_key(&mut kms::GenerateKeyRequest::default()).await.err()
    }

    async fn create_default_key(&self) -> Option<Error> {
        self.create_key(&kms::CreateKeyRequest { name: self.default_key.clone(), ..Default::default() }).await.err()
    }
}
