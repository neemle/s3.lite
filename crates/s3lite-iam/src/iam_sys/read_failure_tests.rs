// What the identity store answers when it refuses to read or to write: a policy lookup stops at
// that storage call instead of answering from an empty cache.
use super::administration_tests::{get_report, report_policy};
use super::test_support::{iam_over_client, local_iam, outage_client, stored_client, stored_iam, stored_iam_for};
use crate::iam_sys::test_support;
use crate::iam_sys::{LDAP_USERS_SYS_TYPE, SRV_USERS_SYS_TYPE};
use crate::internal::auth;
use crate::internal::config::identity::ldap::Config as LdapConfig;
use crate::pkg::{go_ldap, ldap};
use crate::*;
use serde_json::json;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const READ_UNAVAILABLE: &str = "etcd read unavailable";
const WRITE_UNAVAILABLE: &str = "etcd write unavailable";
const PEOPLE: &str = "ou=people,dc=example";
const READER_DN: &str = "uid=reader,ou=people,dc=example";

fn base_dn(base: &str) -> ldap::BaseDNInfo {
    ldap::BaseDNInfo { original: base.to_owned(), server_dn: base.to_owned(), parsed: go_ldap::parse_dn(base).unwrap() }
}

fn directory_of(iam: &IAMSys) {
    let mut config = iam.ldap_config.write();
    config.ldap.enabled = true;
    config.ldap.user_dn_search_base_dist_names = vec![base_dn(PEOPLE)];
}

// The directory answers the canonical DN of a directory name, so the caller may ask for a policy
// without ever opening a connection.
fn canonical_user(_: &LdapConfig, name: &str) -> anyhow::Result<Option<ldap::DNSearchResult>> {
    let canonical = if name == "reader" { READER_DN } else { name };
    Ok(Some(ldap::DNSearchResult { norm_dn: canonical.to_owned(), ..Default::default() }))
}

fn no_group(_: &LdapConfig, session: Option<&mut ldap::Conn>, _: &str) -> anyhow::Result<(Option<ldap::DNSearchResult>, bool)> {
    assert!(session.is_none(), "the double owns no connection");
    Ok((None, false))
}

const CANONICAL: super::iam_sys_policy_ldap::LdapPolicyLookups = super::iam_sys_policy_ldap::LdapPolicyLookups { user: canonical_user, group: no_group };

async fn iam_refusing_reads(users_sys_type: &str) -> (IAMSys, Arc<test_support::OutageRecords>) {
    let (client, records) = outage_client();
    let iam = iam_over_client(client, users_sys_type).await;
    records.refusing_reads.store(true, Ordering::Relaxed);
    (iam, records)
}

fn refused(error: anyhow::Error, what: &str) {
    assert!(error.to_string().contains(READ_UNAVAILABLE), "{what} hid the store failure: {error:#}");
}

fn refused_write(error: anyhow::Error, what: &str) {
    assert!(error.to_string().contains(WRITE_UNAVAILABLE), "{what} hid the store failure: {error:#}");
}

#[tokio::test]
async fn a_batch_policy_read_the_store_refuses_stops_at_the_principal_it_names() {
    let (iam, _records) = iam_refusing_reads(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;

    // An ordinary submitter: its own mapping is the first read.
    let args = get_report("report-reader", "reports");
    let ordinary = BatchJobPrincipal { access_key: "report-reader".into(), parent_user: "report-reader".into(), ..Default::default() };
    refused(batch.batch_local_policies(&ordinary, &args, true, Some(&*snapshot)).await.unwrap_err(), "the mapping of the submitter");

    // A service account submitter: the mapping of its parent is the first read.
    let service = BatchJobPrincipal { parent_user: "report-reader".into(), service: true, ..Default::default() };
    refused(batch.batch_local_policies(&service, &args, true, Some(&*snapshot)).await.unwrap_err(), "the mapping of the parent");

    // A role ARN that does not parse is refused before any read happens.
    let mut with_role = get_report("report-reader", "reports");
    with_role.claims.insert("roleArn".into(), json!("not-an-arn"));
    let unparseable = BatchJobPrincipal { access_key: "svc".into(), parent_user: "someone".into(), service: true, ..Default::default() };
    let error = batch.batch_local_policies(&unparseable, &with_role, true, Some(&*snapshot)).await.unwrap_err();
    assert!(error.to_string().contains("invalid ARN string format"), "{error:#}");
}

#[tokio::test]
async fn a_batch_job_refuses_to_decide_when_a_claimed_policy_document_cannot_be_read() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    stored_client(&iam).put(&get_policy_doc_path("damaged"), b"{", None).await.unwrap();
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;
    // A derived principal without a mapping of its own is evaluated with the policies its session
    // names, and the document of such a name is read only when the decision is made.
    let derived = BatchJobPrincipal { access_key: "session-key".into(), parent_user: "departed-reader".into(), service: true, ..Default::default() };

    let mut named = get_report("session-key", "reports");
    named.claims.insert(iam.iam_policy_claim_name_open_id(), json!("read-reports"));
    let (mapped, session) = batch.batch_local_policies(&derived, &named, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped.expect("the claimed document is merged").statements.len(), report_policy().statements.len());
    assert!(session.is_none(), "the session carries no session policy claim");

    // The same call for a document the store cannot decode: only a confirmed absent policy may be
    // left out of the decision, because a failed read could hide an explicit Deny.
    let mut damaged = get_report("session-key", "reports");
    damaged.claims.insert(iam.iam_policy_claim_name_open_id(), json!("damaged"));
    assert!(batch.batch_local_policies(&derived, &damaged, true, Some(&*snapshot)).await.is_err(), "the unreadable document was skipped");
}

#[tokio::test]
async fn a_session_policy_the_batch_principal_carries_is_reported_when_it_cannot_be_read() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let args = get_report("session-key", "reports");
    let principal = BatchJobPrincipal {
        access_key: "session-key".into(),
        parent_user: "report-reader".into(),
        claims: args.claims.clone(),
        temp: true,
        ..Default::default()
    };
    let mut unusable = principal.clone();
    unusable.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), json!(41));

    let (mapped, session) = iam.batch_local_policies(&principal, &args, false, None).await.unwrap();
    assert!(mapped.is_none() && session.is_none(), "a session without a policy claim asks for nothing");

    let error = iam.batch_local_policies(&unusable, &args, false, None).await.unwrap_err();
    assert_eq!(error.to_string(), "Authentication failed, check your access credentials", "{error:#}");
}

#[tokio::test]
async fn the_policy_names_of_a_credential_stop_at_the_mapping_the_store_refuses() {
    let (iam, _records) = iam_refusing_reads(SRV_USERS_SYS_TYPE.get()).await;
    let cred = auth::create_credentials("report-reader", "unit-report-reader-key").unwrap();

    assert!(iam.explicit_deny_policy_names(&cred, false).await.is_none(), "the mapping cannot be read");
}

#[tokio::test]
async fn the_group_policies_of_a_credential_stop_at_the_group_the_store_refuses() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    super::administration_tests::add_reader(&iam, &ctx).await;
    // The store has to know the group: in the internal IDP mode a group it does not know grants no
    // policy at all, so its mapping would never be read.
    let groups: &dyn GroupAdministration = &iam;
    groups.add_users_to_group(&ctx, "report-team", vec!["report-reader".to_owned()]).await.unwrap();
    stored_client(&iam).put(&get_mapped_policy_path("report-team", REG_USER, true), b"{", None).await.unwrap();

    let mut cred = auth::create_credentials("report-reader", "unit-report-reader-key").unwrap();
    cred.groups = vec!["report-team".to_owned()];

    assert!(iam.explicit_deny_policy_names(&cred, false).await.is_none(), "the unreadable group mapping was skipped");
}

#[tokio::test]
async fn an_sts_decision_refuses_to_merge_a_policy_document_that_cannot_be_read() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    stored_client(&iam).put(&get_policy_doc_path("damaged"), b"{", None).await.unwrap();

    let mut damaged = get_report("session-key", "reports");
    damaged.claims.insert(iam.iam_policy_claim_name_open_id(), json!("damaged"));
    assert!(iam.combined_sts_policy(&damaged, "departed-reader", false).await.is_none(), "the unreadable document was skipped");

    let mut named = get_report("session-key", "reports");
    named.claims.insert(iam.iam_policy_claim_name_open_id(), json!("read-reports"));
    assert!(iam.combined_sts_policy(&named, "departed-reader", false).await.is_some(), "a readable document is merged");
}

#[tokio::test]
async fn an_sts_decision_names_the_role_arn_it_cannot_parse() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let mut args = get_report("session-key", "reports");
    args.claims.insert("roleArn".into(), json!("not-an-arn"));

    assert!(iam.combined_sts_policy(&args, "report-reader", false).await.is_none(), "an unparseable role ARN is rejected");
}

#[tokio::test]
async fn an_sts_decision_without_a_parent_mapping_falls_back_to_the_policy_claim() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();

    let unclaimed = get_report("session-key", "reports");
    assert!(iam.combined_sts_policy(&unclaimed, "directory-subject", false).await.is_none(), "nothing names a policy for this session");

    let mut claimed = get_report("session-key", "reports");
    claimed.claims.insert(iam.iam_policy_claim_name_open_id(), json!("read-reports"));
    let combined = iam.combined_sts_policy(&claimed, "directory-subject", false).await.expect("the claim names a policy");
    assert_eq!(combined.statements.len(), report_policy().statements.len(), "the claimed document was merged");
}

#[tokio::test]
async fn revoking_tokens_reports_the_store_that_refuses_the_revocation() {
    let (iam, _records) = iam_refusing_reads(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();

    refused(iam.revoke_tokens(&ctx, "report-reader", "").await.unwrap_err(), "revoke_tokens");
}

#[tokio::test]
async fn the_ldap_user_listing_stops_at_the_mapping_the_store_refuses() {
    let (client, records) = outage_client();
    let iam = iam_over_client(client, LDAP_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    directory_of(&iam);
    records.refusing_reads.store(true, Ordering::Relaxed);

    let directory: &dyn LdapDirectory = &iam;
    refused(directory.list_ldap_users(&ctx).await.unwrap_err(), "list_ldap_users");
}

#[tokio::test]
async fn an_uninitialized_store_has_no_ldap_users_to_list() {
    let iam = local_iam();
    let ctx = Ctx::background();
    let directory: &dyn LdapDirectory = &iam;

    assert_eq!(directory.list_ldap_users(&ctx).await.unwrap_err().to_string(), "Server not initialized, please try again");
}

#[tokio::test]
async fn attaching_a_policy_to_a_group_that_is_not_there_reports_the_group() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let request = admin_types::PolicyAssociationReq { group: "report-team".into(), policies: vec!["read-reports".into()], ..Default::default() };

    let error = iam.policy_db_update_builtin(&ctx, true, request).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup), "{error:#}");
}

#[tokio::test]
async fn an_internal_assignment_reports_the_mapping_the_store_refuses_to_write() {
    let (client, records) = outage_client();
    let iam = iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    super::administration_tests::add_reader(&iam, &ctx).await;
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    records.refusing.store(true, Ordering::Relaxed);
    let request = admin_types::PolicyAssociationReq { user: "report-reader".into(), policies: vec!["read-reports".into()], ..Default::default() };

    let error = iam.policy_db_update_builtin(&ctx, true, request).await.unwrap_err();
    refused_write(error, "the mapping write");
}

#[tokio::test]
async fn an_ldap_assignment_reports_the_mapping_the_store_refuses_to_write() {
    let (client, records) = outage_client();
    let iam = iam_over_client(client, LDAP_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    directory_of(&iam);
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    records.refusing.store(true, Ordering::Relaxed);
    let request = admin_types::PolicyAssociationReq { user: READER_DN.into(), policies: vec!["read-reports".into()], ..Default::default() };

    refused_write(iam.policy_db_update_ldap_with(&ctx, true, request, &CANONICAL).await.unwrap_err(), "the mapping write");
}

#[tokio::test]
async fn a_departed_ldap_user_detaches_the_legacy_name_before_the_canonical_one() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    directory_of(&iam);
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    for name in ["reader", READER_DN] {
        let mapping = MappedPolicyKey { name, user_type: STS_USER, is_group: false };
        iam.policy_db_set(&ctx, mapping, "read-reports").await.unwrap();
    }
    let request = admin_types::PolicyAssociationReq { user: "reader".into(), policies: vec!["read-reports".into()], ..Default::default() };

    let (_, removed, remaining) = iam.policy_db_update_ldap_with(&ctx, false, request, &CANONICAL).await.unwrap();

    assert_eq!(removed, ["read-reports"]);
    assert!(remaining.is_empty(), "both the legacy and the canonical name are detached");
    for name in ["reader", READER_DN] {
        assert!(iam.store().get_all_sts_user_mappings(None).await.unwrap().get(name).map(String::is_empty).unwrap_or(true));
    }
}
