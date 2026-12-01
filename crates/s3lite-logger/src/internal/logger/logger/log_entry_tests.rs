use super::{build_log_entry, caller_identity, hash_string};
use crate::internal::logger::{ObjectVersion, RequestOrigin, StackTrace, TEST_LOGGER_GLOBALS, new_req_info, set_req_info};
use s3lite_ctx::Ctx;

#[test]
fn anonymous_logging_hashes_all_object_names_in_a_multi_object_request() {
    let mut request = new_req_info(
        &RequestOrigin {
            remote_host: "192.0.2.10",
            api: "DeleteObjects",
            ..Default::default()
        },
        "archive",
        "",
    );
    request.objects = vec![
        ObjectVersion {
            object_name: "daily/first.csv".into(),
            version_id: "version-1".into(),
        },
        ObjectVersion {
            object_name: "daily/second.csv".into(),
            ..Default::default()
        },
    ];

    let (arguments, host) = caller_identity(&request, true);

    assert_eq!(host, hash_string("192.0.2.10"));
    assert_eq!(arguments.bucket, hash_string("archive"));
    assert_eq!(arguments.objects.len(), 2);
    assert_eq!(arguments.objects[0].object_name, hash_string("daily/first.csv"));
    assert_eq!(arguments.objects[0].version_id, "version-1");
    assert_eq!(arguments.objects[1].object_name, hash_string("daily/second.csv"));
}

#[test]
fn known_source_locations_and_request_tags_are_attached_to_the_trace() {
    let _serial = TEST_LOGGER_GLOBALS.lock();
    let request = new_req_info(&RequestOrigin::default(), "archive", "daily.log");
    request.append_tags("part", "header");
    let context = set_req_info(&Ctx::background(), request);
    let stack = StackTrace::parse("0: write_block\n at write.rs:42:3");

    let entry = build_log_entry(&context, "storage", "failed to write", Some(stack.trace(0)), &[]);

    let trace = entry.trace.unwrap();
    assert_eq!(trace.source, ["write.rs:42:write_block()"]);
    assert_eq!(trace.message, "failed to write");
    assert_eq!(trace.variables["part"], "header");
}
