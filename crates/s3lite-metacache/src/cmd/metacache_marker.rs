//! PORT OF go-src/cmd/metacache-marker.go (90 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
        if !s.contains(&format!("[minio_cache:{}", markerTagVersion)) {
            return;
        }
        // A marker comes from the client: an unterminated or reversed tag (`x[minio_cache:v2`, `a]b[minio_cache:v2`) is
        // a plain object name, not a cache marker (Go slices out of range there and panics).
        let (start, end) = match (s.rfind("["), s.rfind("]")) {
            (Some(start), Some(end)) if start < end => (start, end),
            _ => return,
        };
        self.Marker = s[..start].to_string();
        let tag = s[start..end].trim_matches(|c| c == '[' || c == ']');
        let tags = tag.split(",");
        for tag in tags {
            let kv: Vec<&str> = tag.split(":").collect();
            if kv.len() < 2 {
                continue;
            }
            match kv[0] {
                "minio_cache" => {
                    if kv[1] != markerTagVersion {
                        continue;
                    }
                }
                "id" => {
                    self.ID = kv[1].to_string();
                }
                "return" => {
                    self.ID = mustGetUUID();
                    self.Create = true;
                }
                "p" => {
                    // pool
                    let v = match kv[1].parse::<i64>() {
                        Ok(v) => v,
                        Err(_) => {
                            self.ID = mustGetUUID();
                            self.Create = true;
                            continue;
                        }
                    };
                    self.pool = v as i32;
                }
                "s" => {
                    // set
                    let v = match kv[1].parse::<i64>() {
                        Ok(v) => v,
                        Err(_) => {
                            self.ID = mustGetUUID();
                            self.Create = true;
                            continue;
                        }
                    };
                    self.set = v as i32;
                }
                _ => {
                    // Ignore unknown
                }
            }
        }
    }

    // encodeMarker will encode a uuid and return it as a marker.
    // uuid cannot contain '[', ':' or ','.
    pub fn encodeMarker(&self, marker: &str) -> String {
        if self.ID == "" {
            // Mark as returning listing...
            return format!("{}[minio_cache:{},return:]", marker, markerTagVersion);
        }
        if self.ID.contains(|c| c == '[' || c == ':' || c == ',') {
            internalLogIf(&Ctx::background(), Some(&anyhow!("encodeMarker: uuid {} contained invalid characters", self.ID)), &[]);
        }
        format!("{}[minio_cache:{},id:{},p:{},s:{}]", marker, markerTagVersion, self.ID, self.pool, self.set)
    }
}
