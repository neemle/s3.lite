//! PORT OF go-src/cmd/metacache-marker.go (90 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// markerTagVersion is the marker version.
// Should not need to be updated unless a fundamental change is made to the marker format.
pub const markerTagVersion: &str = "v2";

impl listPathOptions {
    // parseMarker will parse a marker possibly encoded with encodeMarker
    pub fn parseMarker(&mut self) {
        let s = self.Marker.clone();
        if !s.contains(&format!("[minio_cache:{markerTagVersion}")) {
            return;
        }
        // A marker comes from the client: an unterminated or reversed tag (`x[minio_cache:v2`, `a]b[minio_cache:v2`) is
        // a plain object name, not a cache marker (Go slices out of range there and panics).
        let (start, end) = match (s.rfind('['), s.rfind(']')) {
            (Some(start), Some(end)) if start < end => (start, end),
            _ => return,
        };
        self.Marker = s[..start].to_string();
        let tag = s[start..end].trim_matches(|c| c == '[' || c == ']');
        for tag in tag.split(',') {
            self.applyMarkerTag(tag);
        }
    }

    // applyMarkerTag applies one `key:value` tag of a marker.
    fn applyMarkerTag(&mut self, tag: &str) {
        let kv: Vec<&str> = tag.split(':').collect();
        if kv.len() < 2 {
            return;
        }
        match kv[0] {
            // The version tag was checked by the caller, nothing to apply.
            "minio_cache" => {}
            "id" => self.ID = kv[1].to_string(),
            "return" => self.restartListing(),
            // pool
            "p" => match kv[1].parse::<i64>() {
                Ok(v) => self.pool = v as i32,
                Err(_) => self.restartListing(),
            },
            // set
            "s" => match kv[1].parse::<i64>() {
                Ok(v) => self.set = v as i32,
                Err(_) => self.restartListing(),
            },
            // Ignore unknown
            _ => {}
        }
    }

    // restartListing makes the listing a new one that creates its cache.
    fn restartListing(&mut self) {
        self.ID = mustGetUUID();
        self.Create = true;
    }

    // encodeMarker will encode a uuid and return it as a marker.
    // uuid cannot contain '[', ':' or ','.
    pub fn encodeMarker(&self, marker: &str) -> String {
        if self.ID == "" {
            // Mark as returning listing...
            return format!("{marker}[minio_cache:{markerTagVersion},return:]");
        }
        if self.ID.contains(['[', ':', ',']) {
            internalLogIf(&Ctx::background(), Some(&anyhow!("encodeMarker: uuid {} contained invalid characters", self.ID)), &[]);
        }
        format!("{}[minio_cache:{},id:{},p:{},s:{}]", marker, markerTagVersion, self.ID, self.pool, self.set)
    }
}
