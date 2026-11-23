//! PORT OF go-src/internal/logger/target/console/console.go (160 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

use std::io::Write;

use crate::admin_types::logger::log;
use crate::internal::color;
use crate::internal::logger;

// Target implements loggerTarget to send log
// in plain or json format to the standard output.
pub struct Target {
    // parking_lot: a writer that panics while the lock is held must not poison the target for later entries
    output: parking_lot::Mutex<Box<dyn Write + Send>>,
}

impl Target {
    // Validate - validate if the tty can be written to
    pub fn ensure_valid(&self) -> Result<()> {
        Ok(())
    }

    // Endpoint returns the backend endpoint
    pub fn endpoint(&self) -> String {
        String::new()
    }

    pub fn string(&self) -> String {
        "console".to_string()
    }

    // Send log message 'e' to console
    pub fn deliver_entry(&self, log_entry: &dyn std::any::Any) -> Result<()> {
        let Some(entry) = log_entry.downcast_ref::<log::Entry>() else { return Err(anyhow!("Uexpected log entry structure")) };
        let mut out = self.output.lock();
        if logger::is_json() {
            return serde_json::to_string(&entry).map_err(Error::from).and_then(|log_json| writeln!(out, "{log_json}").map_err(Error::from));
        }

        if entry.level == logger::EVENT_KIND {
            return writeln!(out, "{}", entry.message).map_err(Error::from);
        }

        writeln!(out, "{}", format_plain(entry)).map_err(Error::from)
    }
}

// formatPlain renders an entry as the multi-line text the console prints.
fn format_plain(entry: &log::Entry) -> String {
    // an entry has no trace when no stack frames could be resolved (stripped binaries): print it without one
    let no_trace;
    let e_trace = match entry.trace.as_ref() {
        Some(value) => value,
        None => {
            no_trace = log::Trace { message: entry.message.clone(), ..Default::default() };
            &no_trace
        }
    };
    let time_string = "Time: ".to_string() + &entry.time.format(logger::TIME_FORMAT).to_string();
    let headers = [
        labeled("DeploymentID", &entry.deployment_id),
        labeled("RequestID", &entry.request_id),
        labeled("RemoteHost", &entry.remote_host),
        labeled("Host", &entry.host),
        labeled("UserAgent", &entry.user_agent),
    ]
    .concat();
    let msg = color::red_bold(&e_trace.message);
    format!(
        "\n{}\n{}{}\nError: {}{}\n{}",
        format_api(entry.api.as_ref()), time_string, headers, msg, format_tags(e_trace), format_source(&e_trace.source)
    )
}

// labeled is a "\nLabel: value" header line, empty when there is no value.
fn labeled(label: &str, value: &str) -> String {
    if value.is_empty() { String::new() } else { format!("\n{label}: {value}") }
}

// formatSource numbers the stack frames; no formatting is required for the first entry.
fn format_source(source: &[String]) -> String {
    let trace_length = source.len();
    let trace: Vec<String> =
        source.iter().enumerate().map(|(i, element)| format!("{:>8}: {}", trace_length - i, element)).collect();
    trace.join("\n")
}

// formatTags lists the non-empty trace variables on a line of their own, empty when the trace has none.
fn format_tags(e_trace: &log::Trace) -> String {
    if e_trace.variables.is_empty() {
        return String::new();
    }
    let mut tags: Vec<String> = Vec::new();
    for (key, value) in e_trace.variables.iter().filter(|(_, value)| *value != "") {
        // Go: fmt.Sprintf("%s=%#v", key, value) -- a string is quoted, other JSON scalars print bare
        tags.push(match value {
            serde_json::Value::String(sv) => format!("{key}={sv:?}"),
            other => format!("{key}={other}"),
        });
    }
    "\n       ".to_string() + &tags.join(", ")
}

fn format_api(api: Option<&log::API>) -> String {
    let Some(api) = api else { return "INTERNAL".to_string() };
    let api_string = "API: ".to_string() + &api.name;
    let arguments = api.args.as_ref().map(format_api_args).unwrap_or_default();
    if arguments.is_empty() { api_string } else { api_string + "(" + &arguments + ")" }
}

fn format_api_args(args: &log::Args) -> String {
    let mut buffer = String::new();
    if args.bucket != "" {
        buffer = buffer + "bucket=" + &args.bucket;
    }
    if args.object != "" {
        buffer = buffer + ", object=" + &args.object;
    }
    if args.version_id != "" {
        buffer = buffer + ", versionId=" + &args.version_id;
    }
    if !args.objects.is_empty() {
        buffer = buffer + ", multiObject=true, numberOfObjects=" + &args.objects.len().to_string();
    }
    buffer
}

// New initializes a new logger target
// which prints log directly in the standard
// output.
pub fn new(w: Box<dyn Write + Send>) -> Box<Target> {
    Box::new(Target { output: parking_lot::Mutex::new(w) })
}
