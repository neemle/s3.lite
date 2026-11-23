use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::path::Path;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Webhook constants
pub(crate) const WEBHOOK_ENDPOINT: &str = "endpoint";

pub(crate) const WEBHOOK_AUTH_TOKEN: &str = "auth_token";

pub(crate) const WEBHOOK_QUEUE_DIR: &str = "queue_dir";

pub(crate) const WEBHOOK_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const WEBHOOK_CLIENT_CERT: &str = "client_cert";

pub(crate) const WEBHOOK_CLIENT_KEY: &str = "client_key";

pub const ENV_WEBHOOK_ENABLE: &str = "S3LITE_NOTIFY_WEBHOOK_ENABLE";

pub const ENV_WEBHOOK_ENDPOINT: &str = "S3LITE_NOTIFY_WEBHOOK_ENDPOINT";

pub const ENV_WEBHOOK_AUTH_TOKEN: &str = "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN";

pub(crate) const ENV_WEBHOOK_QUEUE_DIR: &str = "S3LITE_NOTIFY_WEBHOOK_QUEUE_DIR";

pub(crate) const ENV_WEBHOOK_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_WEBHOOK_QUEUE_LIMIT";

pub(crate) const ENV_WEBHOOK_CLIENT_CERT: &str = "S3LITE_NOTIFY_WEBHOOK_CLIENT_CERT";

pub(crate) const ENV_WEBHOOK_CLIENT_KEY: &str = "S3LITE_NOTIFY_WEBHOOK_CLIENT_KEY";
