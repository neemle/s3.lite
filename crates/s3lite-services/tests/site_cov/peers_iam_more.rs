//! What a site does with the IAM items of its peers that carry no time, that name a user the directory cannot find, a
//! session whose token carries a directory user, and a mapping of a user kind the site does not look up.
use crate::fixture::{Linked, add_sites, linked, system};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{AddOrUpdateUserReq, GroupAddRemove, SRAddOptions, SRGroupInfo, SRIAMUser, SRPolicyMapping, SRSTSCredential, SRSvcAccChange, SRSvcAccCreate, SRSvcAccDelete, SRSvcAccUpdate};
use s3lite_services::cmd::{REG_USER, STS_USER};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";
const DEVS: &str = "cn=devs,ou=groups,dc=example,dc=org";

fn zero() -> Timestamp {
    Timestamp::default()
}

fn enabled(secret_key: &str) -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { secret_key: secret_key.to_string(), status: "enabled".to_string().into(), ..Default::default() }
}

fn group_request(group: &str, members: &[&str], status: &str, is_remove: bool) -> SRGroupInfo {
    let update_req = GroupAddRemove { group: group.to_string(), members: members.iter().map(|member| (*member).to_string()).collect(), status: status.to_string().into(), is_remove };
    SRGroupInfo { update_req }
}

#[tokio::test(flavor = "multi_thread")]
async fn items_without_a_time_are_applied_without_asking_whether_the_site_has_a_newer_one() {
    let Linked { second, .. } = linked("cov-peer-untimed").await;
    let sys = system(&second);
    let user = SRIAMUser { access_key: "alice-key".into(), is_delete_req: false, user_req: Some(AddOrUpdateUserReq { secret_key: "alice-secret-key".into(), ..Default::default() }) };
    sys.peer_iam_user_change_handler(Some(user), zero()).await.expect("a user with no status is created");
    let user = SRIAMUser { access_key: "alice-key".into(), is_delete_req: false, user_req: Some(enabled("alice-secret-key")) };
    sys.peer_iam_user_change_handler(Some(user), zero()).await.expect("and made again");
    sys.peer_group_info_change_handler(Some(group_request("devs", &["alice-key"], "enabled", false)), zero()).await.expect("a group");
    sys.peer_group_info_change_handler(Some(group_request("devs", &["alice-key"], "", true)), zero()).await.expect("members leave");
    let ghost = group_request("ghost", &["alice-key"], "", true);
    sys.peer_group_info_change_handler(Some(ghost.clone()), Timestamp::now()).await.expect("a group that is not there is no failure to remove from");
    sys.peer_group_info_change_handler(Some(ghost), zero()).await.expect("neither with no time");
    let create = SRSvcAccCreate { parent: "alice-key".into(), access_key: String::new(), secret_key: "alice-svc-secret".into(), status: "on".into(), session_policy: b"null".to_vec(), ..Default::default() };
    let _ = sys.peer_svc_acc_change_handler(Some(SRSvcAccChange { create: Some(create), ..Default::default() }), zero()).await;
    let create = SRSvcAccCreate { parent: "alice-key".into(), access_key: "alice-svc".into(), secret_key: "alice-svc-secret".into(), status: "on".into(), session_policy: b"null".to_vec(), ..Default::default() };
    sys.peer_svc_acc_change_handler(Some(SRSvcAccChange { create: Some(create), ..Default::default() }), zero()).await.expect("created");
    let update = SRSvcAccUpdate { access_key: "alice-svc".into(), name: "renamed".into(), session_policy: b"null".to_vec(), ..Default::default() };
    sys.peer_svc_acc_change_handler(Some(SRSvcAccChange { update: Some(update), ..Default::default() }), zero()).await.expect("updated");
    let delete = SRSvcAccDelete { access_key: "alice-svc".into() };
    sys.peer_svc_acc_change_handler(Some(SRSvcAccChange { delete: Some(delete), ..Default::default() }), zero()).await.expect("deleted");
    sys.peer_svc_acc_change_handler(Some(SRSvcAccChange::default()), zero()).await.expect("a change of nothing");
    let sts = SRSTSCredential { access_key: "temp".into(), session_token: "not.a.token".into(), ..Default::default() };
    assert!(sys.peer_sts_acc_handler(Some(sts), zero()).await.is_err());
}

fn identity_line(address: &str) -> String {
    format!(
        "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\""
    )
}

/// Two linked sites that read one directory, and the directory.
async fn pair(tag: &str, directory: LdapServer) -> (SiteNode, SiteNode, LdapServer) {
    let line = identity_line(&directory.addr());
    let first = SiteNode::start_with_config(tag, std::slice::from_ref(&line)).await;
    let second = SiteNode::start_with_config(&format!("{tag}-b"), std::slice::from_ref(&line)).await;
    add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    (first, second, directory)
}

fn mapping(name: &str, user_type: i32, is_group: bool) -> SRPolicyMapping {
    SRPolicyMapping { user_or_group: name.into(), user_type, is_group, policy: "readonly".into(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directory_that_fails_its_searches_leaves_the_names_of_a_mapping_as_they_came() {
    let broken = standard_directory::standard().fail_search(PEOPLE, 2, 53).fail_search(DEVS, 0, 53);
    let (_first, second, _directory) = pair("cov-ldap-search-fails", LdapServer::dir(broken)).await;
    let sys = system(&second);
    let now = Timestamp::now();
    sys.peer_policy_mapping_handler(Some(mapping("alice", STS_USER as i32, false)), now).await.expect("a user the directory cannot be asked about");
    sys.peer_policy_mapping_handler(Some(mapping(DEVS, STS_USER as i32, true)), now).await.expect("a group the directory cannot be asked about");
    let _ = sys.peer_policy_mapping_handler(Some(mapping("alice", REG_USER as i32, false)), now).await;
    let _ = sys.peer_policy_mapping_handler(Some(mapping("devs", REG_USER as i32, true)), now).await;
}

async fn token(site: &SiteNode, claims: &[(&str, serde_json::Value)]) -> SRSTSCredential {
    let ctx = Ctx::background();
    let (replicator, _) = site.server.app.iam.iam_sys.check_key(&ctx, "site-replicator-0").await.unwrap();
    let replicator = replicator.credentials;
    let mut map = serde_json::Map::new();
    map.insert("exp".to_string(), serde_json::json!(Timestamp::now().unix() + 3_600));
    for (key, value) in claims {
        map.insert((*key).to_string(), value.clone());
    }
    let credentials = s3lite_services::internal::auth::get_new_credentials_with_metadata(&mut map, &replicator.secret_key).unwrap();
    SRSTSCredential { access_key: credentials.access_key, secret_key: credentials.secret_key, session_token: credentials.session_token, parent_user: "alice".into(), parent_policy_mapping: String::new() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_of_a_directory_user_takes_its_groups_from_the_directory_or_is_refused() {
    let (_first, second, directory) = pair("cov-ldap-sts", LdapServer::dir(standard_directory::standard())).await;
    let sys = system(&second);
    let now = Timestamp::now();
    let credential = token(&second, &[("parent", serde_json::json!("alice")), ("ldapUsername", serde_json::json!("alice"))]).await;
    sys.peer_sts_acc_handler(Some(credential.clone()), now).await.expect("the groups of alice are looked up");
    let unmapped = SRSTSCredential { parent_policy_mapping: "no-such-policy".into(), ..credential };
    assert!(sys.peer_sts_acc_handler(Some(unmapped), Timestamp::now()).await.is_err(), "the policy of the parent is unknown");
    let ghost = token(&second, &[("parent", serde_json::json!("ghost")), ("ldapUsername", serde_json::json!("ghost"))]).await;
    assert!(sys.peer_sts_acc_handler(Some(ghost), Timestamp::now()).await.is_err(), "the directory has no such user");
    drop(directory);
}
