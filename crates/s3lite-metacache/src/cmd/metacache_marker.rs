#![warn(unused_must_use)]
use crate::cmd::metacache_set::ListPathOptions;
use crate::cmd::support::bug_log_if;
use s3lite_types::reloc::misc::must_get_uuid;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::objnames::is_single_path_segment;
use s3lite_ctx::Ctx;

// markerTagVersion is the marker version.
// Should not need to be updated unless a fundamental change is made to the marker format.
pub const MARKER_TAG_VERSION: &str = "v2";

/// The name of the marker tag that carries the listing cache of a continuation marker.
pub(crate) const LIST_CACHE_TAG: &str = "s3lite_cache";

impl ListPathOptions {
    // parseMarker will parse a marker possibly encoded with encodeMarker
    pub fn parse_marker(&mut self) {
        let marker = self.marker.clone();
        if !marker.contains(&format!("[{LIST_CACHE_TAG}:{MARKER_TAG_VERSION}")) {
            return;
        }
        // A marker comes from the client: an unterminated or reversed tag (`x[<vendor>_cache:v2`,
        // `a]b[<vendor>_cache:v2`) is a plain object name, not a cache marker (the reference slices out of range there
        // and panics).
        let (start, end) = match (marker.rfind('['), marker.rfind(']')) {
            (Some(start), Some(end)) if start < end => (start, end),
            _ => return,
        };
        self.marker = marker[..start].to_string();
        let tag = marker[start..end].trim_matches(|character| character == '[' || character == ']');
        for tag in tag.split(',') {
            self.apply_marker_tag(tag);
        }
    }

    // applyMarkerTag applies one `key:value` tag of a marker.
    fn apply_marker_tag(&mut self, tag: &str) {
        let kv: Vec<&str> = tag.split(':').collect();
        if kv.len() < 2 {
            return;
        }
        match kv[0] {
            "id" => self.resume_cache(kv[1]),
            "return" => self.restart_listing(),
            // pool
            "p" => match kv[1].parse::<i64>() {
                Ok(number) => self.pool = number as i32,
                Err(_) => self.restart_listing(),
            },
            // set
            "s" => match kv[1].parse::<i64>() {
                Ok(number) => self.set = number as i32,
                Err(_) => self.restart_listing(),
            },
            // Ignore unknown
            _ => {}
        }
    }

    /// Resumes the cache `id`, which names the directory of the cache: anything but one name starts a new listing.
    fn resume_cache(&mut self, id: &str) {
        if is_single_path_segment(id) {
            self.id = id.to_string();
        } else {
            self.restart_listing();
        }
    }

    // restartListing makes the listing a new one that creates its cache.
    fn restart_listing(&mut self) {
        self.id = must_get_uuid();
        self.create = true;
    }

    // encodeMarker will encode a uuid and return it as a marker.
    // uuid cannot contain '[', ':' or ','.
    pub fn encode_marker(&self, marker: &str) -> String {
        if self.id == "" {
            // Mark as returning listing...
            return format!("{marker}[{LIST_CACHE_TAG}:{MARKER_TAG_VERSION},return:]");
        }
        if self.id.contains(['[', ':', ',']) {
            bug_log_if(&Ctx::background(), Some(&anyhow!("encodeMarker: uuid {} contained invalid characters", self.id)), &[]);
        }
        format!("{}[{LIST_CACHE_TAG}:{},id:{},p:{},s:{}]", marker, MARKER_TAG_VERSION, self.id, self.pool, self.set)
    }
}
