use crate::fixture::{STATUS_PARTIAL, STATUS_SUCCESS, add_sites, linked, system, try_add_sites};
use s3lite_services::admin_types::SRAddOptions;
use s3lite_testkit::site_pair::SiteNode;
use tonic::Status;

fn site_names(info: &s3lite_services::admin_types::SiteReplicationInfo) -> Vec<&str> {
    info.sites.iter().map(|peer| peer.name.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_sites_link_and_both_know_each_other() {
    let sites = linked("link").await;
    assert_eq!(sites.status.status, STATUS_SUCCESS);
    assert!(sites.status.success && sites.status.initial_sync_error_message.is_empty());
    for site in [&sites.first, &sites.second] {
        let info = system(site).get_cluster_info().await.unwrap();
        assert!(info.enabled);
        assert_eq!(site_names(&info), ["site-a", "site-b"]);
        assert_eq!(info.service_account_access_key, "site-replicator-0");
    }
    assert_eq!(system(&sites.first).site_name(), "site-a");
    assert_eq!(system(&sites.second).site_name(), "site-b");
}

#[tokio::test(flavor = "multi_thread")]
async fn linking_again_with_the_same_sites_is_refused() {
    let sites = linked("link-again").await;
    let error = try_add_sites(&sites.first, &[&sites.first, &sites.second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("already configured for site-replication"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_does_not_name_this_site_is_refused() {
    let (first, second) = s3lite_testkit::site_pair::two_sites("link-foreign").await;
    let third = SiteNode::start("link-foreign-c").await;
    let error = try_add_sites(&first, &[&second, &third], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("mismatch, expected one of"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_site_twice_is_refused() {
    let (first, _second) = s3lite_testkit::site_pair::two_sites("link-twice").await;
    let error = try_add_sites(&first, &[&first, &first], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("duplicate sites"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_site_must_come_with_all_the_sites_already_linked() {
    let sites = linked("link-third").await;
    let third = SiteNode::start("link-third-c").await;
    let error = try_add_sites(&sites.first, &[&sites.first, &third], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("all existing replicated sites must be specified - missing site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_site_joins_the_linked_ones() {
    let sites = linked("link-join").await;
    let third = SiteNode::start("link-join-c").await;
    let status = add_sites(&sites.first, &[&sites.first, &sites.second, &third], SRAddOptions::default()).await;
    assert_eq!(status.status, STATUS_SUCCESS);
    for site in [&sites.first, &sites.second, &third] {
        let info = system(site).get_cluster_info().await.unwrap();
        assert_eq!(site_names(&info), ["site-a", "site-b", "site-c"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_is_down_cannot_be_linked() {
    let (first, second) = s3lite_testkit::site_pair::two_sites("link-down").await;
    second.go_down();
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to fetch server info for site-b"), "{error}");
    assert!(!system(&first).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_to_join_leaves_this_site_unlinked() {
    let (first, second) = s3lite_testkit::site_pair::two_sites("link-refused").await;
    second.faults.fail("join", Status::failed_precondition("no way"));
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to link with peer site-b"), "{error}");
    assert!(!system(&first).is_enabled() && !system(&second).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_site_that_refuses_gives_a_partial_status() {
    let (first, second) = s3lite_testkit::site_pair::two_sites("link-partial").await;
    let third = SiteNode::start("link-partial-c").await;
    third.faults.fail("join", Status::failed_precondition("no way"));
    let sites = [&first, &second, &third];
    let status = add_sites(&first, &sites, SRAddOptions::default()).await;
    assert_eq!(status.status, STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to link with peer"), "{}", status.err_detail);
}
