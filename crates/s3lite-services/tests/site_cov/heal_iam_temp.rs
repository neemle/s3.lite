//! The healing of a session credential (a temporary user) to a peer: its parent is a user of this site, a user that only the
//! session token knows, or cannot be looked up because the drives are lost.
use crate::fixture::{add_sites, system};
use crate::status_info::{at, id_of};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, PeerInfo, SRPolicyMapping, SRSTSCredential, UserInfo};
use s3lite_services::cmd::{SrPolicyMapping as SitePolicyMapping, SrStatusInfo, SrUserInfo, SrUserStatsSummary};
use s3lite_testkit::drive_faults::{DriveFaults, Op};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

async fn temporary_user(site: &SiteNode, parent: &str) -> String {
    let (replicator, _) = site.server.app.iam.iam_sys.check_key(&Ctx::background(), "site-replicator-0").await.unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!(Timestamp::now().unix() + 3_600));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    let credentials = s3lite_services::internal::auth::get_new_credentials_with_metadata(&mut claims, &replicator.credentials.secret_key).unwrap();
    let access_key = credentials.access_key.clone();
    let credential = SRSTSCredential { access_key: credentials.access_key, secret_key: credentials.secret_key, session_token: credentials.session_token, parent_user: parent.to_string(), parent_policy_mapping: String::new() };
    system(site).peer_sts_acc_handler(Some(credential), Timestamp::now()).await.expect("the session is stored");
    access_key
}

fn stats(first: &SiteNode, second: &SiteNode, name: &str) -> SrStatusInfo {
    let mut info = SrStatusInfo::default();
    for (peer, site) in [("site-a", first), ("site-b", second)] {
        info.sites.insert(id_of(site), PeerInfo { name: peer.into(), deployment_id: id_of(site), ..Default::default() });
    }
    let mapping = SitePolicyMapping { sr_policy_mapping: SRPolicyMapping { user_or_group: name.into(), policy: "readonly".into(), is_group: false, updated_at: at(30), ..Default::default() }, deployment_id: String::new() };
    let held = SrUserStatsSummary { user_info: SrUserInfo { user_info: UserInfo { updated_at: at(30), ..Default::default() }, deployment_id: id_of(first) }, user_policy: mapping, ..Default::default() };
    let mut lacking = SrUserStatsSummary { user_info: SrUserInfo { user_info: UserInfo { updated_at: at(1), ..Default::default() }, deployment_id: id_of(second) }, ..Default::default() };
    lacking.user_info_mismatch = true;
    info.user_stats.insert(name.to_string(), HashMap::from([(id_of(first), held), (id_of(second), lacking)]));
    info
}

async fn heal(site: &SiteNode, user: &str, second: &SiteNode) -> bool {
    system(site).heal_users(&site.server.objects(), user, &stats(site, second, user)).await.is_ok()
}

async fn pair(tag: &str) -> (SiteNode, SiteNode, Arc<DriveFaults>) {
    let (first, drives) = SiteNode::start_faulty(tag).await;
    let second = SiteNode::start(&format!("{tag}-b")).await;
    add_sites(&first, &[&first, &second], admin_types::SRAddOptions::default()).await;
    (first, second, drives)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_to_the_peers_that_differ_with_the_policy_of_its_parent_or_none() {
    let (first, second, _drives) = pair("cov-iam-temp").await;
    first.server.add_user("alice-key", "alice-secret-key", None).await;
    for parent in ["alice-key", "virtual-parent"] {
        let temporary = temporary_user(&first, parent).await;
        assert!(heal(&first, &temporary, &second).await);
    }
    assert!(heal(&first, "no-such-user", &second).await, "a user that is not there is left alone");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_whose_parent_cannot_be_looked_up_is_logged_when_the_drives_are_lost() {
    let (first, second, drives) = pair("cov-iam-temp-lost").await;
    first.server.add_user("alice-key", "alice-secret-key", None).await;
    let temporary = temporary_user(&first, "alice-key").await;
    for op in [Op::ReadVersion, Op::ReadXl, Op::ReadAll] {
        drives.sweep_outage(op, 1, || async {}, || heal(&first, &temporary, &second)).await;
    }
}
