//! Shared fixtures: fixed instants and a fake target list.
use chrono::{TimeZone, Utc};
use s3lite_bucket_rules::internal::event::{TargetID, TargetLookup};
use s3lite_time::Timestamp;
use std::collections::HashSet;

/// A UTC instant with minute resolution.
pub fn at(y: i32, mo: u32, day: u32, hour: u32, mi: u32) -> Timestamp {
    Timestamp(Utc.with_ymd_and_hms(y, mo, day, hour, mi, 0).unwrap())
}

pub fn tid(id: &str, name: &str) -> TargetID {
    TargetID { id: id.to_string(), name: name.to_string() }
}

/// The notify layer's target list, reduced to the one question the rules crate asks.
pub struct Targets(pub HashSet<TargetID>);

impl Targets {
    pub fn of(ids: &[TargetID]) -> Targets {
        Targets(ids.iter().cloned().collect())
    }
}

impl TargetLookup for Targets {
    fn exists(&self, id: &TargetID) -> bool {
        self.0.contains(id)
    }
}

/// Wraps a body in the AWS S3 namespace root element.
pub fn s3_doc(root: &str, body: &str) -> String {
    format!(r#"<{root} xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{body}</{root}>"#)
}
