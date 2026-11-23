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

#[derive(Clone, Default, Debug)]
pub(crate) struct EnvKV {
    pub key: String,
    pub value: String,
    pub skip: bool,
}
