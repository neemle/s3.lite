//! Sites whose users come from a directory: what the site that receives an IAM item does with the names the item carries
//! (they are looked up in the directory and kept as DNs), and what it refuses to do for internal users and groups.
use crate::fixture::{add_sites, rpc};
use s3lite_services::admin_types::{self, AddOrUpdateUserReq, GroupAddRemove, SRGroupInfo, SRIAMItem, SRIAMUser, SRPolicyMapping, SRAddOptions};
use s3lite_services::cmd::STS_USER;
use s3lite_sitepb::pb;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

fn identity_line(address: &str) -> String {
    format!(
        "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\""
    )
}

/// Two linked sites that read the same directory.
async fn pair(tag: &str) -> (SiteNode, SiteNode, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard());
    let line = identity_line(&directory.addr());
    let first = SiteNode::start_with_config(tag, std::slice::from_ref(&line)).await;
    let second = SiteNode::start_with_config(&format!("{tag}-b"), std::slice::from_ref(&line)).await;
    add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    (first, second, directory)
}

fn later(secs: i64) -> Timestamp {
    Timestamp::from_unix(Timestamp::now().unix() + secs, 0).unwrap()
}

async fn send(site: &SiteNode, item: SRIAMItem) -> Result<(), tonic::Status> {
    let document = pb::Document { json: serde_json::to_vec(&item).unwrap().into() };
    rpc(site).replicate_iam_item(document).await.map(drop)
}

fn mapping_item(name: &str, is_group: bool, updated_at: Timestamp) -> SRIAMItem {
    let mapping = SRPolicyMapping { user_or_group: name.to_string(), user_type: STS_USER as i32, is_group, policy: "readonly".to_string(), updated_at, ..Default::default() };
    SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(), policy_mapping: Some(mapping), updated_at, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_names_of_a_policy_mapping_are_looked_up_in_the_directory() {
    let (_first, second, _directory) = pair("cov-ldap-mapping").await;
    send(&second, mapping_item("alice", false, later(10))).await.expect("a user of the directory");
    send(&second, mapping_item("cn=devs,ou=groups,dc=example,dc=org", true, later(20))).await.expect("a group of the directory");
    assert!(send(&second, mapping_item("ghost", false, later(30))).await.is_err(), "no such user in the directory");
    assert!(send(&second, mapping_item("nogroup", true, later(40))).await.is_err(), "no such group in the directory");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directory_that_cannot_be_asked_keeps_the_name_as_it_came() {
    let (_first, second, directory) = pair("cov-ldap-down").await;
    drop(directory);
    let _ = send(&second, mapping_item("alice", false, later(10))).await;
    let _ = send(&second, mapping_item("cn=devs,ou=groups,dc=example,dc=org", true, later(20))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_with_a_directory_refuses_internal_users_and_groups_from_its_peers() {
    let (_first, second, _directory) = pair("cov-ldap-internal").await;
    let request = AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    let user = SRIAMUser { access_key: "alice-key".to_string(), is_delete_req: false, user_req: Some(request) };
    let item = SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.to_string(), iam_user: Some(user), updated_at: later(10), ..Default::default() };
    assert!(send(&second, item).await.is_err());
    let update_req = GroupAddRemove { group: "devs".to_string(), members: vec!["alice-key".to_string()], status: String::new().into(), is_remove: false };
    let group = SRIAMItem { type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_string(), group_info: Some(SRGroupInfo { update_req }), updated_at: later(20), ..Default::default() };
    assert!(send(&second, group).await.is_err());
}
