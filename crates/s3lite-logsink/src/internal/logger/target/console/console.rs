//! PORT OF go-src/internal/logger/target/console/console.go (160 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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
    pub fn Validate(&self) -> Result<()> {
        Ok(())
    }

    // Endpoint returns the backend endpoint
    pub fn Endpoint(&self) -> String {
        String::new()
    }

    pub fn String(&self) -> String {
        "console".to_string()
    }

    // Send log message 'e' to console
    pub fn Send(&self, e: &dyn std::any::Any) -> Result<()> {
        let Some(entry) = e.downcast_ref::<log::Entry>() else { return Err(anyhow!("Uexpected log entry structure")) };
        let mut out = self.output.lock();
        if logger::IsJSON() {
            let logJSON = serde_json::to_string(&entry)?;
            writeln!(out, "{logJSON}")?;
            return Ok(());
        }

        if entry.Level == logger::EventKind {
            writeln!(out, "{}", entry.Message)?;
            return Ok(());
        }

        writeln!(out, "{}", formatPlain(entry))?;
        Ok(())
    }
}

// formatPlain renders an entry as the multi-line text the console prints.
fn formatPlain(entry: &log::Entry) -> String {
    // an entry has no trace when no stack frames could be resolved (stripped binaries): print it without one
    let noTrace;
    let eTrace = match entry.Trace.as_ref() {
        Some(t) => t,
        None => {
            noTrace = log::Trace { Message: entry.Message.clone(), ..Default::default() };
            &noTrace
        }
    };
    let timeString = "Time: ".to_string() + &entry.Time.format(logger::TimeFormat).to_string();
    let headers = [
        labeled("DeploymentID", &entry.DeploymentID),
        labeled("RequestID", &entry.RequestID),
        labeled("RemoteHost", &entry.RemoteHost),
        labeled("Host", &entry.Host),
        labeled("UserAgent", &entry.UserAgent),
    ]
    .concat();
    let msg = color::RedBold(&eTrace.Message);
    format!(
        "\n{}\n{}{}\nError: {}{}\n{}",
        formatAPI(entry.API.as_ref()), timeString, headers, msg, formatTags(eTrace), formatSource(&eTrace.Source)
    )
}

// labeled is a "\nLabel: value" header line, empty when there is no value.
fn labeled(label: &str, value: &str) -> String {
    if value.is_empty() { String::new() } else { format!("\n{label}: {value}") }
}

// formatSource numbers the stack frames; no formatting is required for the first entry.
fn formatSource(source: &[String]) -> String {
    let traceLength = source.len();
    let trace: Vec<String> =
        source.iter().enumerate().map(|(i, element)| format!("{:>8}: {}", traceLength - i, element)).collect();
    trace.join("\n")
}

// formatTags lists the non-empty trace variables on a line of their own, empty when the trace has none.
fn formatTags(eTrace: &log::Trace) -> String {
    if eTrace.Variables.is_empty() {
        return String::new();
    }
    let mut tags: Vec<String> = Vec::new();
    for (key, value) in eTrace.Variables.iter().filter(|(_, value)| *value != "") {
        // Go: fmt.Sprintf("%s=%#v", key, value) -- a string is quoted, other JSON scalars print bare
        tags.push(match value {
            serde_json::Value::String(sv) => format!("{key}={sv:?}"),
            other => format!("{key}={other}"),
        });
    }
    "\n       ".to_string() + &tags.join(", ")
}

fn formatAPI(api: Option<&log::API>) -> String {
    let Some(api) = api else { return "INTERNAL".to_string() };
    let apiString = "API: ".to_string() + &api.Name;
    let a = api.Args.as_ref().map(formatAPIArgs).unwrap_or_default();
    if a.is_empty() { apiString } else { apiString + "(" + &a + ")" }
}

fn formatAPIArgs(args: &log::Args) -> String {
    let mut a = String::new();
    if args.Bucket != "" {
        a = a + "bucket=" + &args.Bucket;
    }
    if args.Object != "" {
        a = a + ", object=" + &args.Object;
    }
    if args.VersionID != "" {
        a = a + ", versionId=" + &args.VersionID;
    }
    if !args.Objects.is_empty() {
        a = a + ", multiObject=true, numberOfObjects=" + &args.Objects.len().to_string();
    }
    a
}

// New initializes a new logger target
// which prints log directly in the standard
// output.
pub fn New(w: Box<dyn Write + Send>) -> Box<Target> {
    Box::new(Target { output: parking_lot::Mutex::new(w) })
}
