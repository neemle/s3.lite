use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_api::internal::dsync::{LockArgs, LockResp};
use s3lite_api::internal::grid::{Array, Bytes, MSS, RoundTripper};
use crate::canon_sized::table;
use crate::check::Check;

/// What the captured payloads of every handler gave: payloads checked, failure texts, handlers without a Rust mapping.
#[derive(Default)]
pub(super) struct Tally {
    pub(super) checked: usize,
    pub(super) failures: Vec<String>,
    pub(super) unmapped: Vec<String>,
}

impl Tally {
fn check_frame(&mut self, name: &str, kind: &str, frame: &[u8], check: Check) {
        self.checked += 1;
        if let Err(error) = check(frame) {
            self.failures.push(format!("{} {}: {}\n   {}", name, kind, error, hex::encode(frame)));
        }
    }

fn check_requests(&mut self, name: &str, entry: &serde_json::Value, request: Check) {
        for req_hex in entry["req"].as_array().unwrap() {
            let frame = hex::decode(req_hex.as_str().unwrap()).unwrap();
            self.check_frame(name, "request", &frame, request);
        }
    }

fn check_responses(&mut self, name: &str, entry: &serde_json::Value, response: Check) {
        for req_hex in entry["resp"].as_array().unwrap() {
            let flags = req_hex["flags"].as_u64().unwrap();
            if flags & 8 != 0 {
                continue; // PayloadIsErr: an error string, not a typed payload
            }
            let frame = hex::decode(req_hex["payload"].as_str().unwrap()).unwrap();
            if frame.is_empty() {
                continue;
            }
            self.check_frame(name, "response", &frame, response);
        }
    }

fn check_streams(&mut self, name: &str, entry: &serde_json::Value, stream: Check) {
        for req_hex in entry["stream"].as_array().unwrap() {
            let frame = hex::decode(req_hex["payload"].as_str().unwrap()).unwrap();
            if frame.is_empty() || req_hex["flags"].as_u64().unwrap() & 8 != 0 {
                continue;
            }
            self.check_frame(name, "stream message", &frame, stream);
        }
    }

pub(super) fn check_handler(&mut self, entry: &serde_json::Value) {
        let name = entry["handler"].as_str().unwrap();
        let Some((request, response, stream)) = table(name) else {
            self.unmapped.push(name.to_string());
            return;
        };
        self.check_requests(name, entry, request);
        self.check_responses(name, entry, response);
        self.check_streams(name, entry, stream);
    }
}
