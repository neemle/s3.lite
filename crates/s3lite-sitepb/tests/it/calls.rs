//! The Site service and its client over an in-memory pipe, with a fake backend: calls, token checks and permissions.
use crate::common::{client, peer, signed_request, unsigned, bytes_of, Fake, KEY, SECRET};
use s3lite_sitepb::pb;
use s3lite_sitepb::{now_nanos, SERVICE_PREFIX, TIME_HEADER, TOKEN_HEADER};
use tonic::Code;

#[tokio::test]
async fn join_edit_and_remove_reach_the_backend() {
    let fake = Fake::default();
    let mut rpc = client(&fake, KEY, SECRET);
    assert_eq!(rpc.info(pb::Empty {}).await.unwrap().into_inner().deployment_id, "dep-1");
    let peers = [("dep-1".to_string(), peer("http://a:9000")), ("dep-2".to_string(), peer("http://b:9000"))].into();
    rpc.join(pb::JoinRequest { svc_acct_access_key: "sr-key".into(), peers, ..Default::default() }).await.unwrap();
    rpc.edit_peer(peer("http://c:9000")).await.unwrap();
    rpc.remove_peer(pb::RemoveRequest { site_names: vec!["site2".into()], ..Default::default() }).await.unwrap();
    let log = fake.log.lock().unwrap().clone();
    assert_eq!(log, ["join sr-key dep-1,dep-2", "edit dep-2 http://c:9000", "remove site2 false"]);
}

#[tokio::test]
async fn a_backend_error_is_the_status_of_the_reply() {
    let fake = Fake::default();
    let error = client(&fake, KEY, SECRET).remove_peer(pb::RemoveRequest::default()).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::InvalidArgument, "nothing to remove"));
}

#[tokio::test]
async fn documents_and_streams_pass_through() {
    let fake = Fake::default();
    let mut rpc = client(&fake, KEY, SECRET);
    let doc = rpc.meta_info(pb::MetaInfoRequest::default()).await.unwrap().into_inner();
    assert_eq!(&doc.json[..], b"{\"enabled\":true}");
    let reply = rpc.iam_revisions(pb::IamRevisionsRequest { batch_json: bytes_of(b"{}") }).await.unwrap().into_inner();
    assert_eq!((reply.version, reply.errors), (1, vec!["item 0: refused".to_string()]));
    let chunks = futures::stream::iter(vec![pb::Chunk { data: bytes_of(&[7; 1000]) }, pb::Chunk { data: bytes_of(&[7; 24]) }]);
    rpc.dev_null(chunks).await.unwrap();
    assert_eq!(fake.log.lock().unwrap().last().unwrap(), "devnull 1024");
}

#[tokio::test]
async fn a_wrong_secret_is_rejected() {
    let fake = Fake::default();
    let error = client(&fake, KEY, "not-the-secret").info(pb::Empty {}).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "bad token"));
}

#[tokio::test]
async fn an_unknown_account_and_a_missing_permission_are_rejected() {
    let fake = Fake::default();
    let error = client(&fake, "nobody", SECRET).info(pb::Empty {}).await.unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
    let mut reader = client(&fake, "reader", "reader-secret");
    reader.info(pb::Empty {}).await.unwrap();
    let error = reader.remove_peer(pb::RemoveRequest { remove_all: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
    assert!(fake.log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_token_of_another_call_does_not_open_this_one() {
    let fake = Fake::default();
    let request = signed_request(pb::Empty {}, KEY, SECRET, &format!("{SERVICE_PREFIX}Info"), now_nanos());
    let error = unsigned(&fake).idp_settings(request).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "bad token"));
}

#[tokio::test]
async fn a_skewed_time_is_rejected_and_the_edge_is_accepted() {
    let minute = 60_000_000_000_i64;
    let fake = Fake::default();
    let path = format!("{SERVICE_PREFIX}Info");
    for late in [now_nanos() - 16 * minute, now_nanos() + 16 * minute] {
        let error = unsigned(&fake).info(signed_request(pb::Empty {}, KEY, SECRET, &path, late)).await.unwrap_err();
        assert_eq!(error.code(), Code::Unauthenticated, "{late}");
        assert!(error.message().contains("too far"), "{}", error.message());
    }
    let ok = unsigned(&fake).info(signed_request(pb::Empty {}, KEY, SECRET, &path, now_nanos() - 14 * minute)).await;
    assert!(ok.is_ok(), "{ok:?}");
}

#[tokio::test]
async fn a_call_without_a_token_is_rejected() {
    let fake = Fake::default();
    let error = unsigned(&fake).info(pb::Empty {}).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "missing x-site-key"));
}

#[tokio::test]
async fn a_time_that_is_no_number_is_rejected() {
    let fake = Fake::default();
    let mut request = signed_request(pb::Empty {}, KEY, SECRET, &format!("{SERVICE_PREFIX}Info"), now_nanos());
    request.metadata_mut().insert(TIME_HEADER, "yesterday".parse().unwrap());
    let error = unsigned(&fake).info(request).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "bad request time"));
}

#[tokio::test]
async fn a_call_without_a_time_or_a_token_is_rejected_by_name() {
    let fake = Fake::default();
    let path = format!("{SERVICE_PREFIX}Info");
    let mut no_time = signed_request(pb::Empty {}, KEY, SECRET, &path, now_nanos());
    no_time.metadata_mut().remove(TIME_HEADER);
    let error = unsigned(&fake).info(no_time).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "missing x-site-time"));
    let mut no_token = signed_request(pb::Empty {}, KEY, SECRET, &path, now_nanos());
    no_token.metadata_mut().remove(TOKEN_HEADER);
    let error = unsigned(&fake).info(no_token).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "missing x-site-token"));
}
