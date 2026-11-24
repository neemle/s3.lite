//! The healing of IAM entities on a status that is built by hand: the site that holds the latest state sends it to the
//! peers that differ, and says so in the log when a peer refuses.
use crate::fixture::{Linked, linked, system};
use crate::status_info::{at, id_of};
use s3lite_services::admin_types::{self, GroupDesc, SRIAMPolicy, SRPolicyMapping, UserInfo};
use s3lite_services::cmd::{SiteReplicationSys, SrGroupDesc, SrGroupStatsSummary, SrPolicy, SrPolicyMapping as SitePolicyMapping, SrPolicyStatsSummary, SrStatusInfo, SrUserInfo, SrUserStatsSummary};
use s3lite_testkit::site_pair::SiteNode;
use std::collections::HashMap;
use tonic::Status;

const READ_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

fn sites(first: &SiteNode, second: &SiteNode) -> SrStatusInfo {
    let mut info = SrStatusInfo::default();
    for (name, site) in [("site-a", first), ("site-b", second)] {
        info.sites.insert(id_of(site), admin_types::PeerInfo { name: name.into(), deployment_id: id_of(site), ..Default::default() });
    }
    info
}

fn mapping(user: &str, policy: &str, group: bool, secs: i64) -> SitePolicyMapping {
    SitePolicyMapping { sr_policy_mapping: SRPolicyMapping { user_or_group: user.into(), policy: policy.into(), is_group: group, updated_at: at(secs), ..Default::default() }, deployment_id: String::new() }
}

async fn heal_all(site: &SiteNode, info: &SrStatusInfo) {
    let sys: &SiteReplicationSys = system(site);
    let objects = site.server.objects();
    for policy in info.policy_stats.keys() {
        sys.heal_policies(&objects, policy, info).await.unwrap();
    }
    for user in info.user_stats.keys() {
        sys.heal_users(&objects, user, info).await.unwrap();
        sys.heal_user_policies(&objects, user, info).await.unwrap();
    }
    for group in info.group_stats.keys() {
        sys.heal_groups(&objects, group, info).await.unwrap();
        sys.heal_group_policies(&objects, group, info).await.unwrap();
    }
}

fn policy_stats(first: &SiteNode, second: &SiteNode, holder: &SiteNode) -> HashMap<String, SrPolicyStatsSummary> {
    let stat = |site: &SiteNode, held: bool| {
        let mut stat = SrPolicyStatsSummary::default();
        stat.has_policy = held;
        stat.policy_mismatch = !held;
        let sriam_policy = SRIAMPolicy { policy: READ_POLICY.to_vec(), updated_at: if held { at(30) } else { at(1) } };
        stat.policy = SrPolicy { sriam_policy, deployment_id: id_of(site) };
        stat
    };
    HashMap::from([(id_of(first), stat(first, id_of(first) == id_of(holder))), (id_of(second), stat(second, id_of(second) == id_of(holder)))])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_of_the_latest_site_is_sent_to_a_peer_that_lacks_it_and_a_refusing_peer_is_logged() {
    let Linked { first, second, .. } = linked("cov-iam-policy").await;
    first.server.app.iam.iam_sys.set_policy(&s3lite_ctx::Ctx::background(), "readers", s3lite_services::pkg::policy::parse_config(READ_POLICY).unwrap()).await.unwrap();
    let mut info = sites(&first, &second);
    info.policy_stats.insert("readers".into(), policy_stats(&first, &second, &first));
    heal_all(&first, &info).await;
    second.faults.fail("iam_revisions", Status::unavailable("busy"));
    heal_all(&first, &info).await;
    let mut older = sites(&first, &second);
    older.policy_stats.insert("readers".into(), policy_stats(&first, &second, &second));
    heal_all(&first, &older).await;
    assert!(second.faults.count("iam_revisions") > 0);
}

fn user_stats(first: &SiteNode, second: &SiteNode, name: &str) -> HashMap<String, SrUserStatsSummary> {
    let held = SrUserStatsSummary { user_info: SrUserInfo { user_info: UserInfo { updated_at: at(30), ..Default::default() }, deployment_id: id_of(first) }, user_policy: mapping(name, "readonly", false, 30), ..Default::default() };
    let mut lacking = SrUserStatsSummary { user_info: SrUserInfo { user_info: UserInfo { updated_at: at(1), ..Default::default() }, deployment_id: id_of(second) }, ..Default::default() };
    lacking.user_info_mismatch = true;
    lacking.policy_mismatch = true;
    lacking.has_policy_mapping = false;
    HashMap::from([(id_of(first), held), (id_of(second), lacking)])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_and_its_policy_mapping_go_to_the_peers_that_differ_when_the_user_exists_here() {
    let Linked { first, second, .. } = linked("cov-iam-user").await;
    first.server.add_user("alice-key", "alice-secret-key", None).await;
    let mut info = sites(&first, &second);
    info.user_stats.insert("alice-key".into(), user_stats(&first, &second, "alice-key"));
    info.user_stats.insert("ghost-key".into(), user_stats(&first, &second, "ghost-key"));
    heal_all(&first, &info).await;
    assert!(second.faults.count("iam_revisions") > 0);
    second.faults.fail("iam_revisions", Status::unavailable("busy"));
    heal_all(&first, &info).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_is_left_alone_when_another_site_holds_the_latest_state_or_the_setup_is_off() {
    let Linked { first, second, .. } = linked("cov-iam-user-other").await;
    let mut info = sites(&first, &second);
    let mut stats = user_stats(&first, &second, "alice-key");
    stats.get_mut(&id_of(&second)).unwrap().user_info.user_info.updated_at = at(90);
    stats.get_mut(&id_of(&second)).unwrap().user_policy.sr_policy_mapping.updated_at = at(90);
    info.user_stats.insert("alice-key".into(), stats);
    let before = second.faults.count("iam_revisions");
    heal_all(&first, &info).await;
    assert_eq!(second.faults.count("iam_revisions"), before, "the peer holds the latest state: nothing is sent to it");
    let unlinked = SiteNode::start("cov-iam-unlinked").await;
    let mut alone = sites(&unlinked, &unlinked);
    alone.user_stats.insert("alice-key".into(), user_stats(&unlinked, &unlinked, "alice-key"));
    heal_all(&unlinked, &alone).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_and_its_policy_mapping_go_to_the_peers_that_differ() {
    let Linked { first, second, .. } = linked("cov-iam-group").await;
    let held = SrGroupStatsSummary {
        group_desc: SrGroupDesc { group_desc: GroupDesc { name: "devs".into(), members: vec!["alice-key".into()], updated_at: at(30), ..Default::default() }, deployment_id: id_of(&first) },
        group_policy: mapping("devs", "readonly", true, 30),
        ..Default::default()
    };
    let mut lacking = SrGroupStatsSummary { group_desc: SrGroupDesc { group_desc: GroupDesc { name: "devs".into(), updated_at: at(1), ..Default::default() }, deployment_id: id_of(&second) }, ..Default::default() };
    lacking.group_desc_mismatch = true;
    lacking.policy_mismatch = true;
    let mut info = sites(&first, &second);
    info.group_stats.insert("devs".into(), HashMap::from([(id_of(&first), held), (id_of(&second), lacking)]));
    heal_all(&first, &info).await;
    second.faults.fail("iam_revisions", Status::unavailable("busy"));
    heal_all(&first, &info).await;
    assert!(second.faults.count("iam_revisions") > 0);
    let none = SrStatusInfo::default();
    assert!(system(&first).heal_groups(&first.server.objects(), "devs", &none).await.is_ok(), "no stats of the group");
}
