use crate::cmd::*;
use s3lite_api::prelude::*;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::http as xhttp;
use s3lite_api::s3_client as s3c;
use s3lite_api::internal::{auth, color, config, logger};
use s3lite_api::internal::config::api;
use s3lite_api::pkg::{certs, env};
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::sync::atomic::Ordering;

/// The warnings collected during boot, printed at the end of the startup so they are more noticeable. Clones share the list.
#[derive(Clone, Default)]
pub(crate) struct BootWarnings(pub(super) Arc<PLMutex<Vec<String>>>);

impl BootWarnings {
pub(crate) fn push(&self, warning: &str) {
        self.0.lock().push(color::yellow_bold(warning));
    }

pub(crate) fn print(&self) {
        for warning in self.0.lock().iter() {
            logger::warning(warning, &[]);
        }
    }

#[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<String> {
        self.0.lock().clone()
    }
}
