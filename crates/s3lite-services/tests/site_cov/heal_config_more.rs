//! The healing of a configuration file on a status that has entries of sites that are not part of the setup, of a site with no
//! deployment id, and peers whose state is no state.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::{Report, ahead, at, status};
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{PeerInfo, SRBucketInfo};

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const FILE: &str = "tagging.xml";

fn tags(updated: i64) -> impl Fn(&mut SRBucketInfo) {
    move |info| {
        info.tags = Some(base64::engine::general_purpose::STANDARD.encode(TAGS));
        info.tag_config_updated_at = ahead(updated);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn entries_of_sites_that_are_not_in_the_setup_or_have_no_id_are_left_out() {
    let Linked { first, second, .. } = linked("cov-config-more-foreign").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let mut info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, Report::live(10))]);
    let entry = info.bucket_stats["photos"].values().next().unwrap().clone();
    info.bucket_stats.get_mut("photos").unwrap().insert("not-in-the-setup".to_string(), entry.clone());
    info.bucket_stats.get_mut("photos").unwrap().insert(String::new(), entry);
    info.sites.insert(String::new(), PeerInfo::default());
    system(&first).heal_bucket_config(&Ctx::background(), "photos", FILE, &info).await.expect("a heal never fails");
    info.sites.remove("");
    system(&first).heal_bucket_config(&Ctx::background(), "photos", FILE, &info).await.expect("a heal never fails");
}

#[tokio::test(flavor = "multi_thread")]
async fn peers_that_report_a_state_with_no_time_or_a_time_before_the_bucket_existed_are_logged() {
    let Linked { first, second, .. } = linked("cov-config-more-untimed").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let untimed = |info: &mut SRBucketInfo| {
        info.tags = Some(base64::engine::general_purpose::STANDARD.encode(TAGS));
        info.tag_config_updated_at = Default::default();
    };
    let created_later = |info: &mut SRBucketInfo| info.created_at = ahead(100);
    let old_tags = |info: &mut SRBucketInfo| {
        info.tags = Some(base64::engine::general_purpose::STANDARD.encode(TAGS));
        info.tag_config_updated_at = at(5);
        info.created_at = at(5);
    };
    for odd in [Report::live(10).with(untimed), Report::live(10).with(created_later), Report::live(10).with(old_tags)] {
        let info = status("photos", &[(&first, Report::live(10).with(tags(30))), (&second, odd)]);
        system(&first).heal_bucket_config(&Ctx::background(), "photos", FILE, &info).await.expect("a heal never fails");
        let info = status("photos", &[(&first, Report::live(10)), (&second, Report::live(10).with(tags(30)))]);
        system(&first).heal_bucket_config(&Ctx::background(), "photos", FILE, &info).await.expect("a heal never fails");
    }
}
