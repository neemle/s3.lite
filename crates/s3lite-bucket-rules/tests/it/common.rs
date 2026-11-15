//! Shared fixtures: fixed instants and a fake target list.
use chrono::{TimeZone, Utc};
use s3lite_bucket_rules::internal::event::{TargetID, TargetLookup};
use s3lite_kernel::domain::kernel::gotime::Time;
use std::collections::HashSet;

/// A UTC instant with minute resolution.
pub fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> Time {
    Time(Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap())
}

pub fn tid(id: &str, name: &str) -> TargetID {
    TargetID { ID: id.to_string(), Name: name.to_string() }
}

/// The notify layer's target list, reduced to the one question the rules crate asks.
pub struct Targets(pub HashSet<TargetID>);

impl Targets {
    pub fn of(ids: &[TargetID]) -> Targets {
        Targets(ids.iter().cloned().collect())
    }
}

impl TargetLookup for Targets {
    fn Exists(&self, id: &TargetID) -> bool {
        self.0.contains(id)
    }
}

/// Wraps a body in the AWS S3 namespace root element.
pub fn s3_doc(root: &str, body: &str) -> String {
    format!(r#"<{root} xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{body}</{root}>"#)
}
