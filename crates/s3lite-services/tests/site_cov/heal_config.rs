//! The healing of one configuration file of a bucket on a status that is built by hand: the site that holds the latest
//! state, the peers that did not report, that cannot be ordered, that were created later, and that refuse the push.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::{Report, ahead, at, id_of, status};
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{PeerInfo, SRBucketInfo};
use s3lite_services::cmd::SrStatusInfo;
use s3lite_testkit::site_pair::SiteNode;
use tonic::Status;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const FILE: &str = "tagging.xml";

fn tags(updated: i64) -> impl Fn(&mut SRBucketInfo) {
    move |info| {
        info.tags = Some(base64::engine::general_purpose::STANDARD.encode(TAGS));
        info.tag_config_updated_at = ahead(updated);
    }
}

fn no_tags(info: &mut SRBucketInfo) {
    info.tags = None;
}

async fn heal(site: &SiteNode, info: &SrStatusInfo) {
    system_of(site).heal_bucket_config(&Ctx::background(), "photos", FILE, info).await.expect("a heal never fails");
}

fn system_of(site: &SiteNode) -> &s3lite_services::cmd::SiteReplicationSys {
    system(site)
}

async fn tags_of(site: &SiteNode) -> bool {
    site.server.app.buckets.bucket_metadata_sys.get_tagging_config("photos").await.is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_setup_or_a_latest_state_there_is_nothing_to_push() {
    let Linked { first, second, .. } = linked("cov-config-none").await;
    let nothing = status("photos", &[(&first, Report::live(10).with(no_tags)), (&second, Report::live(10).with(no_tags))]);
    heal(&first, &nothing).await;
    let unlinked = SiteNode::start("cov-config-unlinked").await;
    heal(&unlinked, &status("photos", &[(&unlinked, Report::live(10).with(tags(20)))])).await;
    assert!(system(&first).heal_bucket_config(&Ctx::background(), "photos", "unknown.json", &nothing).await.is_ok());
    let policy = status("photos", &[(&first, Report::live(10)), (&second, Report::live(10))]);
    assert!(system(&first).heal_bucket_config(&Ctx::background(), "photos", "policy.json", &policy).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_latest_state_is_pushed_to_a_peer_that_has_an_older_one_or_none() {
    let Linked { first, second, .. } = linked("cov-config-push").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, Report::live(10).with(tags(20)))]);
    heal(&first, &info).await;
    assert!(second.faults.count("replicate_bucket_meta") > 0, "the peer has an older state: it gets the latest");
    assert!(tags_of(&second).await);
    let before = second.faults.count("replicate_bucket_meta");
    let info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, Report::live(10).with(no_tags))]);
    heal(&first, &info).await;
    assert!(second.faults.count("replicate_bucket_meta") > before, "the peer has none: it gets the latest");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_the_push_does_not_stop_the_others() {
    let Linked { first, second, .. } = linked("cov-config-refused").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    second.faults.fail("replicate_bucket_meta", Status::unavailable("busy"));
    let info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, Report::live(10).with(no_tags))]);
    heal(&first, &info).await;
    assert!(second.faults.count("replicate_bucket_meta") > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn this_site_takes_the_latest_state_of_a_peer_and_a_missing_bucket_is_logged() {
    let Linked { first, second, .. } = linked("cov-config-self").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let info = status("photos", &[(&first, Report::live(10).with(no_tags)), (&second, Report::live(10).with(tags(30)))]);
    heal(&first, &info).await;
    assert!(tags_of(&first).await);
    let ghost = status("ghost", &[(&first, Report::live(10).with(no_tags)), (&second, Report::live(10).with(tags(30)))]);
    system(&first).heal_bucket_config(&Ctx::background(), "ghost", FILE, &ghost).await.expect("the failure is logged");
}

#[tokio::test(flavor = "multi_thread")]
async fn peers_that_cannot_be_ordered_were_created_later_or_did_not_report_are_logged_and_skipped() {
    let Linked { first, second, .. } = linked("cov-config-odd").await;
    let broken = |info: &mut SRBucketInfo| {
        info.tags = Some("***".to_string());
        info.tag_config_updated_at = at(40);
    };
    let unborn = |info: &mut SRBucketInfo| info.created_at = Default::default();
    let later = |info: &mut SRBucketInfo| info.created_at = at(100);
    for odd in [Report::live(10).with(broken), Report::live(10).with(unborn), Report::live(10).with(later)] {
        let info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, odd)]);
        heal(&first, &info).await;
    }
    let mut missing = status("photos", &[(&first, Report::live(10).with(tags(30)))]);
    missing.sites.insert(id_of(&second), PeerInfo { name: "site-b".into(), deployment_id: id_of(&second), ..Default::default() });
    heal(&first, &missing).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_is_not_in_the_setup_cannot_be_called() {
    let Linked { first, second, .. } = linked("cov-config-stranger").await;
    let mut info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, Report::live(10).with(tags(30)))]);
    let stranger = info.bucket_stats["photos"][&id_of(&second)].clone();
    info.bucket_stats.get_mut("photos").unwrap().insert("stranger".to_string(), stranger);
    info.sites.insert("stranger".to_string(), PeerInfo { name: "stranger".into(), deployment_id: "stranger".into(), ..Default::default() });
    info.bucket_stats.get_mut("photos").unwrap().get_mut("stranger").unwrap().meta.sr_bucket_info.tags = None;
    heal(&first, &info).await;
    info.sites.insert(String::new(), PeerInfo::default());
    heal(&first, &info).await;
}
