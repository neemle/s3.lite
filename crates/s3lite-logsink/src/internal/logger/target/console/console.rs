//! PORT OF go-src/internal/logger/target/console/console.go (160 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Write;

use crate::madmin::logger::log;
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
        let entry = match e.downcast_ref::<log::Entry>() {
            Some(entry) => entry,
            None => return Err(anyhow!("Uexpected log entry structure")),
        };
        let mut out = self.output.lock();
        if logger::IsJSON() {
            let logJSON = serde_json::to_string(&entry)?;
            writeln!(out, "{}", logJSON)?;
            return Ok(());
        }

        if entry.Level == logger::EventKind {
            writeln!(out, "{}", entry.Message)?;
            return Ok(());
        }

        // an entry has no trace when no stack frames could be resolved (stripped binaries): print it without one
        let noTrace;
        let eTrace = match entry.Trace.as_ref() {
            Some(t) => t,
            None => {
                noTrace = log::Trace { Message: entry.Message.clone(), ..Default::default() };
                &noTrace
            }
        };
        let traceLength = eTrace.Source.len();
        let mut trace: Vec<String> = vec![String::new(); traceLength];

        // Add a sequence number and formatting for each stack trace
        // No formatting is required for the first entry
        for (i, element) in eTrace.Source.iter().enumerate() {
            trace[i] = format!("{:>8}: {}", traceLength - i, element);
        }

        let mut tagString = String::new();
        for (key, value) in eTrace.Variables.iter() {
            if value != "" {
                if tagString != "" {
                    tagString += ", ";
                }
                // Go: fmt.Sprintf("%s=%#v", key, value) -- a string is quoted, other JSON scalars print bare
                match value {
                    serde_json::Value::String(sv) => tagString += &format!("{}={:?}", key, sv),
                    other => tagString += &format!("{}={}", key, other),
                }
            }
        }

        let mut apiString: String;
        if let Some(api) = &entry.API {
            apiString = "API: ".to_string() + &api.Name;
            if let Some(args) = &api.Args {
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
                if args.Objects.len() > 0 {
                    a = a + ", multiObject=true, numberOfObjects=" + &args.Objects.len().to_string();
                }
                if a.len() > 0 {
                    apiString += &("(".to_string() + &a + ")");
                }
            }
        } else {
            apiString = "INTERNAL".to_string();
        }
        let timeString = "Time: ".to_string() + &entry.Time.format(logger::TimeFormat).to_string();

        let mut deploymentID = String::new();
        if entry.DeploymentID != "" {
            deploymentID = "\nDeploymentID: ".to_string() + &entry.DeploymentID;
        }

        let mut requestID = String::new();
        if entry.RequestID != "" {
            requestID = "\nRequestID: ".to_string() + &entry.RequestID;
        }

        let mut remoteHost = String::new();
        if entry.RemoteHost != "" {
            remoteHost = "\nRemoteHost: ".to_string() + &entry.RemoteHost;
        }

        let mut host = String::new();
        if entry.Host != "" {
            host = "\nHost: ".to_string() + &entry.Host;
        }

        let mut userAgent = String::new();
        if entry.UserAgent != "" {
            userAgent = "\nUserAgent: ".to_string() + &entry.UserAgent;
        }

        if eTrace.Variables.len() > 0 {
            tagString = "\n       ".to_string() + &tagString;
        }

        let msg = color::RedBold(&eTrace.Message);
        let output = format!(
            "\n{}\n{}{}{}{}{}{}\nError: {}{}\n{}",
            apiString, timeString, deploymentID, requestID, remoteHost, host, userAgent,
            msg, tagString, trace.join("\n")
        );

        writeln!(out, "{}", output)?;
        Ok(())
    }
}

// New initializes a new logger target
// which prints log directly in the standard
// output.
pub fn New(w: Box<dyn Write + Send>) -> Box<Target> {
    Box::new(Target { output: parking_lot::Mutex::new(w) })
}
