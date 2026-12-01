use super::{caller_identity, hash_string};
use crate::internal::logger::{ObjectVersion, RequestOrigin, new_req_info};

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
