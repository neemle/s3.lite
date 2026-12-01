//! The version an expire run acts on, and what it answers for the trace.
#![warn(unused_must_use)]
use super::*;

#[test]
fn the_expire_record_answers_for_the_version_it_wraps() {
    let info = ExpireObjInfo { object_info: ObjectInfo { name: "a.jpg".to_string(), version_id: "v1".to_string(), ..Default::default() }, expire_all: true, delete_marker_count: 2 };
    assert_eq!(info.trace_obj_name(), "a.jpg");
    assert_eq!(info.trace_version_id(), "v1");
    assert_eq!(info.name, "a.jpg", "the wrapped object info is reached through deref");

    let mut info = info;
    info.size = 10;
    assert_eq!(info.object_info.size, 10, "and written through it");
}