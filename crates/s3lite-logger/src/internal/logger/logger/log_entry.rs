use crate::internal::logger::stack_trace::StackTrace;
use crate::internal::logger::utils::{AsLogErr, fmt_sprintf, is_ignored_error};
use s3lite_ctx::Ctx;
use crate::prelude::Error;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use highway::HighwayHash;
use crate::admin_types;
use crate::admin_types::logger::log;
use crate::internal::color;
use s3lite_time::Timestamp;
use crate::internal::logger::hooks::deployment_id;
use crate::internal::logger::reqinfo::{ReqInfo, request_info};
use crate::internal::logger::targets::{CONSOLE_TGT, system_targets};
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::logger::logger::constants::{ANON_FLAG, DISABLE_LOG, ERROR_FMT_FUNC, ERR_CRITICAL, EVENT_KIND, JSON_FLAG, MAGIC_HIGHWAY_HASH256_KEY, QUIET_FLAG};
use crate::internal::logger::logger::fatal_option::fatal_if_option;

/// The default rendering of a fatal error (the plain intro and error text), replaced by `register_error`.
pub fn default_error_format(intro_msg: &str, error: &Error, _json_flag: bool) -> String {
    format!("msg: {intro_msg}\n err:{error}")
}

// EnableQuiet - turns quiet option on.
pub fn enable_quiet() {
    color::turn_off(); // no colored outputs necessary in quiet mode.
    QUIET_FLAG.store(true, Ordering::SeqCst);
}

// EnableJSON - outputs logs in json format.
pub fn enable_json() {
    color::turn_off(); // no colored outputs necessary in JSON mode.
    JSON_FLAG.store(true, Ordering::SeqCst);
    QUIET_FLAG.store(true, Ordering::SeqCst);
}

// EnableAnonymous - turns anonymous flag
// to avoid printing sensitive information.
pub fn enable_anonymous() {
    ANON_FLAG.store(true, Ordering::SeqCst);
}

// IsJSON - returns true if jsonFlag is true
pub fn is_json() -> bool {
    JSON_FLAG.load(Ordering::SeqCst)
}

// RegisterError registers the specified rendering function. This latter
// will be called for a pretty rendering of fatal errors.
pub fn register_error(f: Arc<dyn Fn(&str, &Error, bool) -> String + Send + Sync>) {
    *ERROR_FMT_FUNC.write() = f;
}

// HashString - return the highway hash of the passed string
pub fn hash_string(input: &str) -> String {
    let key_words: [u64; 4] = std::array::from_fn(|word_index| {
        u64::from_le_bytes(std::array::from_fn(|byte_index| MAGIC_HIGHWAY_HASH256_KEY[word_index * 8 + byte_index]))
    });
    let hasher = highway::HighwayHasher::new(highway::Key(key_words));
    let digest = hasher.hash256(input.as_bytes()); // hh.Write([]byte(input)); hh.Sum(nil)
    hex::encode(digest.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<u8>>())
}

// LogAlwaysIf prints a detailed error message during
// the execution of the server.
pub fn log_always_if(ctx: &Ctx, subsystem: &str, error: impl AsLogErr, err_kind: &[&str]) {
    log_always_if_option(ctx, subsystem, error.as_log_err(), err_kind);
}

// The logic of `log_always_if` once the error argument is a plain option: one copy, whatever the argument type was.
pub(crate) fn log_always_if_option(ctx: &Ctx, subsystem: &str, error: Option<&Error>, err_kind: &[&str]) {
    let Some(error) = error else { return };
    log_if_error(ctx, subsystem, error, err_kind);
}

// LogIf prints a detailed error message during
// the execution of the server, if it is not an
// ignored error.
pub fn log_if(ctx: &Ctx, subsystem: &str, error: impl AsLogErr, err_kind: &[&str]) {
    log_if_option(ctx, subsystem, error.as_log_err(), err_kind);
}

// The logic of `log_if` once the error argument is a plain option.
pub(crate) fn log_if_option(ctx: &Ctx, subsystem: &str, error: Option<&Error>, err_kind: &[&str]) {
    let Some(error) = error.filter(|error| !is_ignored_error(error)) else { return };
    log_if_error(ctx, subsystem, error, err_kind);
}

// LogIfNot prints a detailed error message during
// the execution of the server, if it is not an ignored error (either internal or given).
pub fn log_if_not(ctx: &Ctx, subsystem: &str, err: Option<&Error>, ignored: &[&dyn s3lite_errkit::ErrMatch]) {
    let Some(error) = err.filter(|error| !is_ignored_error(error)) else { return };
    if ignored.iter().any(|ignore| ignore.matches(error)) {
        return;
    }
    log_if_error(ctx, subsystem, error, &[]);
}

pub(crate) fn err_to_entry(ctx: &Ctx, subsystem: &str, err: &Error, err_kind: &[&str]) -> log::Entry {
    let text: String;
    if ANON_FLAG.load(Ordering::SeqCst) {
        text = std::any::type_name::<Error>().to_string(); // reflect.TypeOf(err).String()
    } else {
        text = format!("{} ({})", err, std::any::type_name::<Error>());
    }
    let trace = Some(StackTrace::capture().trace(3)).filter(|trace| !trace.is_empty());
    build_log_entry(ctx, subsystem, &text, trace, err_kind)
}

pub(crate) fn log_to_entry(ctx: &Ctx, subsystem: &str, message: &str, err_kind: &[&str]) -> log::Entry {
    build_log_entry(ctx, subsystem, message, None, err_kind)
}

pub(crate) fn build_log_entry(ctx: &Ctx, subsystem: &str, message: &str, trace: Option<Vec<String>>, err_kind: &[&str]) -> log::Entry {
    // if ek, ok := errKind[0].(admin_types.LogKind); ok
    let log_kind: &str = err_kind.first().copied().unwrap_or(admin_types::LOG_KIND_ERROR);

    let request = request_info(ctx);
    let anonymous = ANON_FLAG.load(Ordering::SeqCst);

    let tags = request_tags(&request, anonymous);

    // Get the cause for the Error
    let deployment_id = if request.deployment_id == "" { deployment_id() } else { request.deployment_id.clone() };

    let (args, remote_host) = caller_identity(&request, anonymous);

    let mut entry = log::Entry {
        deployment_id,
        level: log_kind.to_string(),
        remote_host,
        host: request.host.clone(),
        request_id: request.request_id.clone(),
        user_agent: request.user_agent.clone(),
        time: Timestamp::now(),
        api: Some(log::API { name: entry_api_name(&request, subsystem), args: Some(args) }),
        ..Default::default()
    };

    if let Some(trace) = trace {
        entry.trace = Some(log::Trace { message: message.to_string(), source: trace, variables: tags });
    } else {
        entry.message = message.to_string();
    }

    entry
}

// Copy tags (the read lock is held while they are copied); anonymous mode drops the tag values.
fn request_tags(request: &ReqInfo, anonymous: bool) -> HashMap<String, serde_json::Value> {
    if anonymous {
        HashMap::new()
    } else {
        request.r_lock().iter().map(|entry| (entry.key.clone(), serde_json::Value::String(entry.val.clone()))).collect()
    }
}

// The arguments of the request and the remote host. Anonymous mode hashes what identifies the caller.
fn caller_identity(request: &ReqInfo, anonymous: bool) -> (log::Args, String) {
    let mut args = request_args(request);
    let mut remote_host = request.remote_host.clone();
    if anonymous {
        args.bucket = hash_string(&args.bucket);
        args.object = hash_string(&args.object);
        remote_host = hash_string(&remote_host);
        for object in &mut args.objects {
            object.object_name = hash_string(&object.object_name);
        }
    }
    (args, remote_host)
}

// entryAPIName is the API of the request, or SYSTEM (qualified by the subsystem) when it has none.
fn entry_api_name(request: &ReqInfo, subsystem: &str) -> String {
    if request.api != "" {
        return request.api.clone();
    }
    let mut api = "SYSTEM".to_string();
    if subsystem != "" {
        api += &(".".to_string() + subsystem);
    }
    api
}

fn request_args(request: &ReqInfo) -> log::Args {
    let objects: Vec<log::ObjectVersion> = request
        .objects
        .iter()
        .map(|ov| log::ObjectVersion { object_name: ov.object_name.clone(), version_id: ov.version_id.clone() })
        .collect();
    log::Args {
        bucket: request.bucket_name.get(),
        object: request.object_name.get(),
        version_id: request.version_id.get(),
        objects,
    }
}

// consoleLogIf prints a detailed error message during
// the execution of the server.
pub(crate) fn console_log_if(ctx: &Ctx, subsystem: &str, err: &Error, err_kind: &[&str]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    let console = CONSOLE_TGT.read().clone();
    if let Some(console) = console {
        let entry = err_to_entry(ctx, subsystem, err, err_kind);
        let _ = console.deliver_entry(ctx, &entry);
    }
}

// logIf prints a detailed error message during
// the execution of the server.
pub(crate) fn log_if_error(ctx: &Ctx, subsystem: &str, err: &Error, err_kind: &[&str]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    let entry = err_to_entry(ctx, subsystem, err, err_kind);
    send_log(ctx, entry);
}

pub(crate) fn send_log(ctx: &Ctx, entry: log::Entry) {
    // Iterate over all logger targets to send the log entry
    for target in system_targets().iter() {
        if let Err(error) = target.deliver_entry(ctx, &entry) {
            let console = CONSOLE_TGT.read().clone();
            if let Some(console) = console {
                // Sending to the console never fails
                let _ = console.deliver_entry(
                    ctx,
                    &err_to_entry(
                        ctx,
                        "logging",
                        &anyhow!("unable to send log event to Logger target ({}): {}", target.string(), error),
                        &[entry.level.as_str()],
                    ),
                );
            }
        }
    }
}

// Event sends a event log to  log targets
pub fn event(ctx: &Ctx, subsystem: &str, message: &str, args: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    let entry = log_to_entry(ctx, subsystem, &fmt_sprintf(message, args), &[EVENT_KIND]);
    send_log(ctx, entry);
}

// CriticalIf logs the provided error on the console. It fails the
// current go-routine by causing a `panic(ErrCritical)`.
pub fn critical_if(ctx: &Ctx, error: impl AsLogErr, err_kind: &[&str]) {
    critical_if_option(ctx, error.as_log_err(), err_kind);
}

fn critical_if_option(ctx: &Ctx, error: Option<&Error>, err_kind: &[&str]) {
    if error.is_some() {
        log_if_option(ctx, "", error, err_kind);
        std::panic::panic_any(ERR_CRITICAL);
    }
}

// FatalIf is similar to Fatal() but it ignores passed nil error
pub fn fatal_if(error: impl AsLogErr, message: impl AsRef<str>, data: &[&dyn std::fmt::Display]) {
    fatal_if_option(error.as_log_err(), message.as_ref(), data);
}

#[cfg(test)]
#[path = "log_entry_tests.rs"]
mod tests;
