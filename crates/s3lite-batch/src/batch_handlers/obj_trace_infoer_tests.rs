//! What the trace of a batch job names an object by: the versioned name of the item it acted on.
#![warn(unused_must_use)]
use super::*;
use crate::ObjectV;

#[test]
fn a_version_the_job_deletes_is_traced_by_its_name_and_version() {
    let doomed = ObjectToDelete { object_v: ObjectV { object_name: "contracts/2024.pdf".to_string(), version_id: "v-7".to_string(), ..Default::default() }, ..Default::default() };
    assert_eq!(doomed.trace_obj_name(), "contracts/2024.pdf");
    assert_eq!(doomed.trace_version_id(), "v-7");
}

#[test]
fn a_version_the_job_copies_is_traced_by_its_name_and_version() {
    let object = ObjectInfo { name: "contracts/2024.pdf".to_string(), version_id: "v-7".to_string(), ..Default::default() };
    assert_eq!(object.trace_obj_name(), "contracts/2024.pdf");
    assert_eq!(object.trace_version_id(), "v-7");

    let unversioned = ObjectInfo { name: "plain.txt".to_string(), ..Default::default() };
    assert_eq!(unversioned.trace_version_id(), "", "a bucket without versioning traces an empty version id");
}