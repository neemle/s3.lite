use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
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

// Redis constants
pub(crate) const REDIS_FORMAT: &str = "format";

pub(crate) const REDIS_ADDRESS: &str = "address";

pub(crate) const REDIS_PASSWORD: &str = "password";

pub(crate) const REDIS_USER: &str = "user";

pub(crate) const REDIS_KEY: &str = "key";

pub(crate) const REDIS_QUEUE_DIR: &str = "queue_dir";

pub(crate) const REDIS_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ENV_REDIS_ENABLE: &str = "S3LITE_NOTIFY_REDIS_ENABLE";

pub(crate) const ENV_REDIS_FORMAT: &str = "S3LITE_NOTIFY_REDIS_FORMAT";

pub(crate) const ENV_REDIS_ADDRESS: &str = "S3LITE_NOTIFY_REDIS_ADDRESS";

pub(crate) const ENV_REDIS_PASSWORD: &str = "S3LITE_NOTIFY_REDIS_PASSWORD";

pub(crate) const ENV_REDIS_USER: &str = "S3LITE_NOTIFY_REDIS_USER";

pub(crate) const ENV_REDIS_KEY: &str = "S3LITE_NOTIFY_REDIS_KEY";

pub(crate) const ENV_REDIS_QUEUE_DIR: &str = "S3LITE_NOTIFY_REDIS_QUEUE_DIR";

pub(crate) const ENV_REDIS_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_REDIS_QUEUE_LIMIT";
