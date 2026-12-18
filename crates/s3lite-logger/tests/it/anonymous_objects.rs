//! Anonymous mode and a request that names several objects (a multi-object delete).
use crate::common::{ctx, env, system, MemSink};
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger, new_req_info, set_req_info, ObjectVersion, RequestOrigin};

#[test]
fn every_object_name_of_a_multi_object_request_is_hashed() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::enable_anonymous();
    let mut request = new_req_info(&RequestOrigin { api: "DeleteMultipleObjects", ..Default::default() }, "bucket", "");
    request.objects = ["first", "second"].map(|name| ObjectVersion { object_name: name.to_string(), version_id: "v1".to_string() }).to_vec();
    logger::log_if(&set_req_info(&ctx(), request), "s", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    let objects = &logs[0].api.as_ref().unwrap().args.as_ref().unwrap().objects;
    let names: Vec<&str> = objects.iter().map(|object| object.object_name.as_str()).collect();
    assert_eq!(names, [logger::hash_string("first"), logger::hash_string("second")]);
    assert!(objects.iter().all(|object| object.version_id == "v1"));
}
