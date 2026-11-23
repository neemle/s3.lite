//! The backend of the site-to-site RPC: what a peer site gets when it calls this one without site replication set up.
use s3lite_services::cmd::HostPorts;
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::api_v1::SiteRpc;
use s3lite_sitepb::{Perm, SiteBackend, pb};

fn outcome<T>(result: Result<T, tonic::Status>) -> String {
    match result {
        Ok(_) => "ok".to_string(),
        Err(status) => format!("{:?}", status.code()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_is_no_member_of_a_replication_answers_what_it_is_and_refuses_the_rest() {
    let server = TestServer::start("site-rpc").await;
    let rpc = SiteRpc { host: HostPorts::of(server.app), app: server.app };
    let info = rpc.info(pb::Empty {}).await.unwrap();
    assert_eq!(info.deployment_id, server.app.cells.rt.deployment_id());
    let settings = rpc.idp_settings(pb::Empty {}).await.unwrap();
    assert!(serde_json::from_slice::<serde_json::Value>(&settings.json).is_ok());
    assert_eq!(rpc.secret_of(ROOT_ACCESS_KEY, Perm::Info).await.as_deref(), Some(ROOT_SECRET_KEY));
    assert_eq!(rpc.secret_of("nobody", Perm::Add).await, None);

    let mut seen = Vec::new();
    seen.push(("meta info", outcome(rpc.meta_info(pb::MetaInfoRequest::default()).await)));
    seen.push(("iam item not json", outcome(rpc.replicate_iam_item(pb::Document { json: b"not json".to_vec().into() }).await)));
    seen.push(("iam item", outcome(rpc.replicate_iam_item(pb::Document { json: b"{}".to_vec().into() }).await)));
    seen.push(("bucket meta not json", outcome(rpc.replicate_bucket_meta(pb::Document { json: b"not json".to_vec().into() }).await)));
    seen.push(("bucket meta", outcome(rpc.replicate_bucket_meta(pb::Document { json: b"{}".to_vec().into() }).await)));
    seen.push(("bucket op", outcome(rpc.bucket_op(pb::BucketOpRequest { bucket: "docs".to_string(), operation: "nonsense".to_string(), ..Default::default() }).await)));
    seen.push(("join", outcome(rpc.join(pb::JoinRequest::default()).await)));
    seen.push(("edit peer", outcome(rpc.edit_peer(pb::PeerInfo::default()).await)));
    seen.push(("remove peer", outcome(rpc.remove_peer(pb::RemoveRequest::default()).await)));
    seen.push(("edit state", outcome(rpc.edit_state(pb::StateRequest::default()).await)));
    seen.push(("iam revisions", outcome(rpc.iam_revisions(pb::IamRevisionsRequest::default()).await)));
    let expected = [("meta info", "ok"), ("iam item not json", "InvalidArgument"), ("iam item", "InvalidArgument"), ("bucket meta not json", "InvalidArgument"), ("bucket meta", "InvalidArgument"), ("bucket op", "InvalidArgument"), ("join", "InvalidArgument"), ("edit peer", "ok"), ("remove peer", "InvalidArgument"), ("edit state", "ok"), ("iam revisions", "ok")];
    let expected: Vec<(&str, String)> = expected.into_iter().map(|(what, outcome)| (what, outcome.to_string())).collect();
    assert_eq!(seen, expected);
}
