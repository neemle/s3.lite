use super::cors_replication::get_s3_client;
use crate::admin_types;
use crate::internal::http::ConnSettings;
use crate::GLOBAL_CONTEXT;
use s3lite_testkit::{https_endpoint, ldap_server::tls};

const NO_BUCKETS: &str = "<ListAllMyBucketsResult><Owner><ID>peer</ID></Owner><Buckets></Buckets></ListAllMyBucketsResult>";

#[tokio::test]
async fn the_s3_client_of_a_peer_trusts_what_the_transport_to_remote_targets_trusts() {
    let port = https_endpoint::start(NO_BUCKETS);
    let peer = admin_types::PeerSite {
        name: "private".into(),
        endpoint: format!("https://localhost:{port}"),
        access_key: "peer-access".into(),
        secret_key: "peer-secret-key".into(),
    };
    let settings = ConnSettings { root_c_as: Some(tls::roots()), ..Default::default() };
    let transport = settings.new_remote_target_http_transport(false)();

    let buckets = get_s3_client(&peer, Some(transport)).list_buckets(&GLOBAL_CONTEXT).await;

    assert!(buckets.unwrap().is_empty());
}
