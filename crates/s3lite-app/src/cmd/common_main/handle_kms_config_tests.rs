use anyhow::Error;
use crate::cmd::*;
use s3lite_api::prelude::*;
use crate::testkit::{fresh_app, Environment};
use std::sync::Arc;
use crate::cmd::App;
use s3lite_api::internal::kms;
use super::*;
use crate::testkit::{TempDir};
use std::sync::Mutex;
use std::collections::{HashMap, VecDeque};
use s3lite_api::admin_types;
use super::handle_root::get_tls_config_with_listing;

mod kms_config_keys;
mod kms_config_certs;
use kms_config_keys::{PRIVATE_KEY, PUBLIC_CERTIFICATE};
pub(crate) use kms_config_keys::{app_with_mac_replies};
use kms_config_certs::{certs_directory, write_pair};
