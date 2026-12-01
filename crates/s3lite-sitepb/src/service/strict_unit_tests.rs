use super::*;
use crate::backend_fixture_tests::{Fake, KEY, SECRET, signed_request};
use crate::pb::site_server::Site;
use tonic::codec::Codec as _;

fn authorized<T>(request: T, method: &str) -> Request<T> {
    signed_request(request, KEY, SECRET, &format!("{SERVICE_PREFIX}{method}"), now_nanos())
}

#[tokio::test]
async fn guard_accepts_a_token_for_the_requested_method() {
    let service = SiteService { backend: Arc::new(Fake::default()) };
    let request = signed_request(Empty {}, KEY, SECRET, &format!("{SERVICE_PREFIX}Info"), now_nanos());
    assert!(service.guard(&request, "Info", Perm::ServerInfo).await.is_ok());
}

#[tokio::test]
async fn guard_reports_missing_headers_bad_time_and_excessive_skew() {
    let service = SiteService { backend: Arc::new(Fake::default()) };
    let request = Request::new(Empty {});
    let error = service.guard(&request, "Info", Perm::ServerInfo).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "missing x-site-key"));

    let mut request = Request::new(Empty {});
    request.metadata_mut().insert(KEY_HEADER, KEY.parse().unwrap());
    let error = service.guard(&request, "Info", Perm::ServerInfo).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "missing x-site-time"));
    request.metadata_mut().insert(TIME_HEADER, now_nanos().to_string().parse().unwrap());
    let error = service.guard(&request, "Info", Perm::ServerInfo).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "missing x-site-token"));

    let mut request = Request::new(Empty {});
    request.metadata_mut().insert(KEY_HEADER, KEY.parse().unwrap());
    request.metadata_mut().insert(TIME_HEADER, "yesterday".parse().unwrap());
    request.metadata_mut().insert(TOKEN_HEADER, "00".parse().unwrap());
    let error = service.guard(&request, "Info", Perm::ServerInfo).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "bad request time"));

    let late = now_nanos() + 16 * 60 * 1_000_000_000;
    let request = signed_request(Empty {}, KEY, SECRET, &format!("{SERVICE_PREFIX}Info"), late);
    let error = service.guard(&request, "Info", Perm::ServerInfo).await.unwrap_err();
    assert_eq!(
        (error.code(), error.message()),
        (tonic::Code::Unauthenticated, "the time of the call is too far from the time of this site")
    );
}

#[tokio::test]
async fn guard_rejects_missing_permission_and_a_token_for_another_method() {
    let service = SiteService { backend: Arc::new(Fake::default()) };
    let request = signed_request(Empty {}, "reader", "reader-secret", &format!("{SERVICE_PREFIX}Info"), now_nanos());
    let error = service.guard(&request, "RemovePeer", Perm::Remove).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "unknown account or no permission"));

    let request = signed_request(Empty {}, KEY, SECRET, &format!("{SERVICE_PREFIX}Join"), now_nanos());
    let error = service.guard(&request, "Info", Perm::ServerInfo).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "bad token"));
}

#[tokio::test]
async fn service_methods_forward_identity_and_peer_changes_to_the_backend() {
    let fake = Fake::default();
    let service = SiteService { backend: Arc::new(fake.clone()) };
    let info = Site::info(&service, authorized(Empty {}, "Info")).await.unwrap().into_inner();
    assert_eq!(info.deployment_id, "dep-1");
    Site::join(
        &service,
        authorized(crate::pb::JoinRequest { svc_acct_access_key: "sr-key".into(), ..Default::default() }, "Join"),
    )
    .await
    .unwrap();
    Site::edit_peer(&service, authorized(crate::pb::PeerInfo { deployment_id: "dep-2".into(), endpoint: "http://c:9000".into(), ..Default::default() }, "EditPeer"))
        .await
        .unwrap();
    assert_eq!(&fake.log.lock().unwrap()[..], ["join sr-key ", "edit dep-2 http://c:9000"]);
}

#[tokio::test]
async fn service_methods_forward_state_and_site_removal() {
    let fake = Fake::default();
    let service = SiteService { backend: Arc::new(fake.clone()) };
    Site::remove_peer(
        &service,
        authorized(crate::pb::RemoveRequest { site_names: vec!["site2".into()], ..Default::default() }, "RemovePeer"),
    )
    .await
    .unwrap();
    Site::edit_state(&service, authorized(crate::pb::StateRequest::default(), "EditState")).await.unwrap();
    let settings = Site::idp_settings(&service, authorized(Empty {}, "IdpSettings")).await.unwrap().into_inner();
    assert_eq!(settings, crate::pb::Document::default());
    assert_eq!(&fake.log.lock().unwrap()[..], ["remove site2 false"]);
}

#[tokio::test]
async fn service_methods_forward_metadata_and_replication_requests() {
    let fake = Fake::default();
    let service = SiteService { backend: Arc::new(fake.clone()) };
    let document = Site::meta_info(&service, authorized(crate::pb::MetaInfoRequest::default(), "MetaInfo")).await.unwrap().into_inner();
    assert_eq!(&document.json[..], b"{\"enabled\":true}");
    Site::replicate_iam_item(&service, authorized(crate::pb::Document::default(), "ReplicateIamItem")).await.unwrap();
    let revisions = Site::iam_revisions(
        &service,
        authorized(crate::pb::IamRevisionsRequest::default(), "IamRevisions"),
    )
    .await
    .unwrap()
    .into_inner();
    assert_eq!((revisions.version, revisions.errors), (1, Vec::<String>::new()));
    Site::bucket_op(&service, authorized(crate::pb::BucketOpRequest::default(), "BucketOp")).await.unwrap();
    Site::replicate_bucket_meta(&service, authorized(crate::pb::Document::default(), "ReplicateBucketMeta")).await.unwrap();
    assert!(fake.log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn service_methods_forward_network_performance_requests() {
    let service = SiteService { backend: Arc::new(Fake::default()) };
    let reply = Site::net_perf(&service, authorized(crate::pb::NetPerfRequest::default(), "NetPerf")).await.unwrap().into_inner();
    assert_eq!(reply, crate::pb::NetPerfReply::default());
}

#[test]
fn routes_own_the_backend_until_they_are_dropped() {
    let fake = Fake::default();
    let routes = routes(fake.clone());
    assert!(Arc::strong_count(&fake.log) > 1);
    drop(routes);
    assert_eq!(Arc::strong_count(&fake.log), 1);
}

#[tokio::test]
async fn dev_null_accepts_an_empty_stream_only_with_authorization() {
    fn empty_stream() -> tonic::Streaming<Chunk> {
        let mut codec = tonic_prost::ProstCodec::<Chunk, Chunk>::default();
        tonic::Streaming::new_request(codec.decoder(), tonic::body::Body::empty(), None, None)
    }

    let fake = Fake::default();
    let service = SiteService { backend: Arc::new(fake.clone()) };
    let error = Site::dev_null(&service, Request::new(empty_stream())).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (tonic::Code::Unauthenticated, "missing x-site-key"));
    assert!(fake.log.lock().unwrap().is_empty());

    let reply = Site::dev_null(&service, authorized(empty_stream(), "DevNull")).await.unwrap();
    assert_eq!(reply.into_inner(), Empty {});
    assert_eq!(&fake.log.lock().unwrap()[..], ["devnull 0"]);
}
