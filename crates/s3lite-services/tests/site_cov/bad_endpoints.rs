//! A peer whose saved endpoint is not an address, and sites that are named by an endpoint no client can be made for: every call
//! that needs a client of them says so instead of calling anything.
use crate::fixture::{Linked, linked, system};
use s3lite_services::admin_types::{PeerSite, SRStatusOptions};
use s3lite_services::cmd::PeerSiteInfo;
use std::time::Duration;

fn site(name: &str, endpoint: &str) -> PeerSite {
    PeerSite { name: name.to_string(), endpoint: endpoint.to_string(), access_key: "key".to_string(), secret_key: "secret-secret".to_string() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_with_a_saved_endpoint_that_is_not_an_address_has_no_report_and_no_net_performance() {
    let Linked { first, .. } = linked("cov3-bad-saved-endpoint").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let mut state = sys.clone_state();
    for peer in state.peers.values_mut().filter(|peer| peer.name == "site-b") {
        peer.endpoint = "not an endpoint".to_string();
    }
    sys.save_to_disk(state).await.expect("the setup with the bad endpoint is saved");

    let options = SRStatusOptions { buckets: true, ..Default::default() };
    let status = sys.compute_site_replication_status(repl, &first.server.objects(), options).await;
    assert!(status.is_err(), "the report of the peer cannot be fetched: {:?}", status.map(|info| info.enabled));
    let performance = sys.netperf(Duration::from_millis(100)).await.expect("the net performance names the sites it could not test");
    assert!(performance.node_results.iter().any(|node| !node.error.is_empty()), "{:?}", performance.node_results);
}

#[tokio::test(flavor = "multi_thread")]
async fn sites_that_no_client_can_be_made_for_fail_the_checks_before_the_link() {
    let Linked { first, .. } = linked("cov3-bad-new-site").await;
    let sys = system(&first);
    for endpoint in ["not an endpoint", "file:///nowhere"] {
        let (statuses, outcome) = sys.get_site_statuses(&[site("site-x", endpoint)]).await;
        assert!(statuses.is_empty() && outcome.is_err(), "{endpoint}: {outcome:?}");
        let peer = PeerSiteInfo { peer_site: site("site-x", endpoint), self_site: false, deployment_id: String::new(), empty: true };
        let refused = sys.validate_idp_settings(&[peer]).await;
        assert!(refused.is_err(), "{endpoint}: {refused:?}");
    }
}
