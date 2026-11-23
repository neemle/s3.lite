use crate::cmd::*;
use crate::prelude::*;
use crate::internal::jwt as xjwt;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::internal::{config, grid, logger};
use crate::admin_types;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use std::collections::HashMap;
use futures::future::{BoxFuture, FutureExt};
use crate::cmd::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use http::{Method, StatusCode};
use crate::cmd::storage_rest_server::drive_fault::DriveFault;

/// One drive error of the start-up: it is fatal when `exit` is set, else logged once with a hint.
pub(super) struct DriveErrorReport<'a> {
    pub(super) error: &'a anyhow::Error,
    pub(super) endpoint: &'a Endpoint,
    pub(super) exit: bool,
}

impl DriveErrorReport<'_> {
const BACKEND_FAILURE: &'static str = "Unable to initialize backend";

pub(super) fn log(&self) {
        match DriveFault::of(self.error) {
            DriveFault::XlBackend => logger::log_fatal(&anyhow::Error::from(config::err_invalid_xl_value(Some(self.error))), Self::BACKEND_FAILURE, &[]),
            DriveFault::UnsupportedDisk => self.fatal_with_hint(
                config::err_unsupported_backend(Some(self.error)),
                self.hint_for_drive(
                    format!("Drive '{}' does not support O_DIRECT flags, s3.lite erasure coding requires filesystems with O_DIRECT support", self.endpoint.path),
                    "Drives do not support O_DIRECT flags, s3.lite erasure coding requires filesystems with O_DIRECT support".to_string(),
                ),
            ),
            DriveFault::DiskNotDir => self.fatal_with_hint(
                config::err_unable_to_write_in_backend(Some(self.error)),
                self.hint_for_drive(
                    format!("Drive '{}' is not a directory, s3.lite erasure coding needs a directory", self.endpoint.path),
                    "Drives are not directories, s3.lite erasure coding needs directories".to_string(),
                ),
            ),
            DriveFault::DiskAccessDenied => self.access_denied(),
            DriveFault::FaultyDisk => self.logged_once_or_fatal(format!("Drive is faulty at {}, please replace the drive - drive will be offline", self.endpoint.string())),
            DriveFault::DiskFull => self.logged_once_or_fatal(format!("Drive is already full at {}, incoming I/O will fail - drive will be offline", self.endpoint.string())),
            DriveFault::InconsistentDisk => {
                if self.exit {
                    logger::log_fatal(self.error, Self::BACKEND_FAILURE, &[]);
                }
            }
            DriveFault::Unexpected => self.logged_once_or_fatal(format!("Drive {} returned an unexpected error: {}, please investigate - drive will be offline", self.endpoint.string(), self.error)),
        }
    }

/// The hint for an endpoint that names a drive, else the general one.
    fn hint_for_drive(&self, for_drive: String, general: String) -> String {
        if !self.endpoint.url.path.is_empty() || !self.endpoint.url.host.is_empty() { for_drive } else { general }
    }

fn fatal_with_hint(&self, error: config::Err, hint: String) {
        logger::log_fatal(&anyhow::Error::from(error.hint(hint)), Self::BACKEND_FAILURE, &[]);
    }

/// Without `exit` the message is logged once; with it the error ends the process.
    fn logged_once_or_fatal(&self, message: String) {
        if self.exit {
            logger::log_fatal(self.error, Self::BACKEND_FAILURE, &[]);
        } else {
            storage_log_once_if(&GLOBAL_CONTEXT, &anyhow::anyhow!(message), "log-fatal-errs", &[]);
        }
    }

/// Show a descriptive error with a hint about how to fix it.
    fn access_denied(&self) {
        // TODO(port): os/user.Current() -> environment lookup
        let username = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "<your-username>".to_string());
        let path = &self.endpoint.path;
        let hint = self.hint_for_drive(
            format!("Run the following command to add write permissions: `sudo chown -R {username} {path} && sudo chmod u+rxw {path}`"),
            format!("Run the following command to add write permissions: `sudo chown -R {username}. <path> && sudo chmod u+rxw <path>`"),
        );
        if self.exit {
            self.fatal_with_hint(config::err_unable_to_write_in_backend(Some(self.error)), hint);
        } else {
            storage_log_once_if(&GLOBAL_CONTEXT, &anyhow::anyhow!("Drive is not writable {}, {}", self.endpoint.string(), hint), "log-fatal-errs", &[]);
        }
    }
}
