use std::sync::atomic::Ordering;
use s3lite_api::internal::config;
use s3lite_api::pkg::env;
use crate::cmd::common_main::env_handle::handle_domain_env;
use crate::cmd::common_main::env_handle::handle_fso_sync_env;
use crate::cmd::common_main::env_handle::handle_root_disk_threshold_env;
use crate::cmd::common_main::env_handle::handle_server_url_env;
use crate::cmd::common_main::env_handle::read_secret_file;
use s3lite_api::pkg::net as xnet;
use super::*;
use crate::testkit::{fresh_app, Environment, TempDir};

mod read_from_secret_files;
mod vendor_name_environment;
use read_from_secret_files::{clean_environment};
