use super::{
    Ctx, ObjectVersion, ReqInfo, ReqInfoPtr, RequestOrigin, get_req_info, new_req_info, request_info, set_req_info,
};
use crate::internal::auth::Credentials;
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn request_context_keeps_the_shared_identity() {
    let origin = RequestOrigin {
        remote_host: "192.0.2.10",
        user_agent: "archive-client",
        deployment_id: "archive-site",
        request_id: "put-42",
        api: "PutObject",
    };
    let background = Ctx::background();
    let no_request = request_info(&background);
    assert!(no_request.api.is_empty() && no_request.object_name.read().is_empty());
    let request = Arc::new(new_req_info(&origin, "archive", "daily"));
    let ctx = set_req_info(&background, request.clone());
    let shared = get_req_info(&ctx).unwrap();
    assert!(Arc::ptr_eq(&request, &shared));
    assert_eq!(shared.remote_host, origin.remote_host);
    assert_eq!(shared.user_agent, origin.user_agent);
    assert_eq!(shared.deployment_id, origin.deployment_id);
    assert_eq!(shared.request_id, origin.request_id);
    assert_eq!(shared.api, origin.api);
}

#[test]
fn request_mutations_are_visible_to_other_owners() {
    let request = Arc::new(new_req_info(&RequestOrigin::default(), "archive", "daily"));
    let ctx = set_req_info(&Ctx::background(), request.clone());
    let shared = get_req_info(&ctx).unwrap();
    request.set_bucket_name("archive-incoming".into());
    request.set_object_name("daily/report.txt".into());
    request.set_version_id("revision-2".into());
    request.set_region("region-east".into());
    request.set_owner(true);
    request.set_cred(Credentials {
        access_key: "archive-user".into(),
        ..Default::default()
    });

    assert_eq!(shared.bucket_name.get(), "archive-incoming");
    assert_eq!(shared.object_name.get(), "daily/report.txt");
    assert_eq!(shared.version_id.get(), "revision-2");
    assert_eq!(shared.region.get(), "region-east");
    assert!(*shared.owner.read());
    assert_eq!(shared.cred.read().access_key, "archive-user");
}

#[test]
fn request_tags_keep_append_order_and_replace_requested_values() {
    let request = Some(Arc::new(ReqInfo::default()));
    request.append_tags("zone", "east");
    request.set_tags("zone", "west");
    request.set_tags("worker", "put");
    request.append_tags("worker", "retry");

    let tags = request.get_tags();
    let pairs: Vec<_> = tags.iter().map(|tag| (tag.key.as_str(), tag.val.as_str())).collect();
    assert_eq!(pairs, [("zone", "west"), ("worker", "put"), ("worker", "retry")]);
    assert_eq!(request.get_tags_map()["worker"], "retry");
    let mut combined = HashMap::from([("cluster".into(), "archive".into()), ("zone".into(), "default".into())]);
    let request = request.unwrap();
    request.populate_tags_map(Some(&mut combined));
    assert_eq!(
        combined,
        HashMap::from([
            ("cluster".into(), "archive".into()),
            ("zone".into(), "west".into()),
            ("worker".into(), "retry".into()),
        ])
    );
    request.populate_tags_map(None);
    assert_eq!(request.get_tags(), tags);
}

#[test]
fn an_optional_request_can_skip_tag_operations() {
    let request = None::<Arc<ReqInfo>>;
    request.set_tags("worker", "put");
    request.append_tags("worker", "retry");

    assert!(request.get_tags().is_empty());
    assert!(request.get_tags_map().is_empty());
}

#[test]
fn a_cloned_request_has_independent_fields_and_tags() {
    let source = new_req_info(&RequestOrigin::default(), "archive", "daily");
    source.append_tags("stage", "received");
    let clone = source.clone();
    source.set_object_name("daily/updated".into());
    source.set_tags("stage", "written");

    assert_eq!(clone.object_name.get(), "daily");
    assert_eq!(format!("{:?}", clone.object_name), "\"daily\"");
    assert_eq!(clone.get_tags_map()["stage"], "received");
    assert_eq!(source.get_tags_map()["stage"], "written");
}

#[test]
fn request_json_keeps_object_versions_and_omits_unset_fields_and_credentials() {
    let mut request = new_req_info(&RequestOrigin::default(), "archive", "");
    request.objects.push(ObjectVersion {
        object_name: "daily/one".into(),
        version_id: "v1".into(),
    });
    request.objects.push(ObjectVersion {
        object_name: "daily/two".into(),
        ..Default::default()
    });
    request.set_cred(Credentials {
        access_key: "archive-user".into(),
        ..Default::default()
    });
    let wire = serde_json::to_value(&request).unwrap();

    assert_eq!(wire["BucketName"], "archive");
    assert!(wire.get("ObjectName").is_none() && wire.get("VersionID").is_none());
    assert!(!wire.to_string().contains("archive-user"));
    let parsed: ReqInfo = serde_json::from_value(wire).unwrap();
    assert_eq!(parsed.bucket_name.get(), "archive");
    assert_eq!(parsed.objects, request.objects);
    assert!(parsed.object_name.read().is_empty());
}
