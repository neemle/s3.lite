use crate::internal::logger::stack_trace::StackTrace;
use crate::internal::logger::utils::{AsLogErr, fmt_sprintf, is_ignored_error};
use s3lite_ctx::Ctx;
use crate::prelude::Error;
use std::sync::{Arc, LazyLock};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use highway::HighwayHash;
use crate::admin_types;
use crate::admin_types::logger::log;
use crate::internal::color;
use s3lite_time::Timestamp;
use crate::internal::logger::console::fatal;
use crate::internal::logger::hooks::deployment_id;
use crate::internal::logger::reqinfo::{ReqInfo, request_info};
use crate::internal::logger::targets::{CONSOLE_TGT, system_targets};
use anyhow::anyhow;
use std::collections::HashMap;

pub(super) fn fatal_if_option(error: Option<&Error>, message: &str, data: &[&dyn std::fmt::Display]) {
    let Some(error) = error else { return };
    fatal(error, message, data);
}
