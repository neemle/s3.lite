//! PORT OF go-src/internal/logger/message/audit/entry.go (79 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use crate::madmin::logger::audit;
use crate::internal::handlers;
use crate::internal::http as xhttp;
use crate::vendor::net_http as http;

// Version - represents the current version of audit log structure.
pub const Version: &str = "1";

// NewEntry - constructs an audit entry object with some fields filled
pub fn NewEntry(deploymentID: &str) -> audit::Entry {
    audit::Entry {
        Version: Version.to_string(),
        DeploymentID: deploymentID.to_string(),
        Time: chrono::Utc::now(),
        ..Default::default()
    }
}

// ToEntry - constructs an audit entry from a http request
pub fn ToEntry(w: &dyn http::ResponseWriter, r: &http::Request, reqClaims: HashMap<String, serde_json::Value>, deploymentID: &str) -> audit::Entry {
    let mut entry = NewEntry(deploymentID);

    entry.RemoteHost = handlers::GetSourceIP(r);
    entry.UserAgent = r.UserAgent();
    entry.ReqClaims = reqClaims;
    entry.ReqHost = r.Host.clone();
    entry.ReqPath = r.URL.Path.clone();

    let q = r.URL.Query();
    let mut reqQuery: HashMap<String, String> = HashMap::with_capacity(q.len());
    for (k, v) in q.iter() {
        reqQuery.insert(k.clone(), v.join(","));
    }
    entry.ReqQuery = reqQuery;

    let mut reqHeader: HashMap<String, String> = HashMap::with_capacity(r.Header.len());
    for (k, v) in r.Header.iter() {
        reqHeader.insert(k.clone(), v.join(","));
    }
    entry.ReqHeader = reqHeader;

    // TODO(port): Go's w.Header() needs no exclusive access; the Rust trait takes &mut self but this only reads.
    let wh = unsafe { &mut *(w as *const dyn http::ResponseWriter as *mut dyn http::ResponseWriter) }.Header();
    entry.RequestID = wh.Get(xhttp::AmzRequestID);
    let mut respHeader: HashMap<String, String> = HashMap::with_capacity(wh.len());
    for (k, v) in wh.iter() {
        respHeader.insert(k.clone(), v.join(","));
    }

    if let Some(etag) = respHeader.get(xhttp::ETag).cloned() {
        if etag != "" {
            respHeader.insert(xhttp::ETag.to_string(), etag.trim_matches('"').to_string());
        }
    }
    entry.RespHeader = respHeader;

    entry
}
