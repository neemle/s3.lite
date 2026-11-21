//! The deletions the IAM revision index of a site remembers are replayed to its peers by the healing loop; a peer that does
//! not answer, or cannot write, keeps them pending.
use crate::fixture::{Linked, linked, lose_write_quorum};
use crate::heal_support::heal_until;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::AddOrUpdateUserReq;
use s3lite_services::cmd::{MappedPolicyKey, NewServiceAccountOpts, REG_USER, parse_policy_strict_bytes};
use s3lite_testkit::site_pair::SiteNode;
use tonic::Status;

const POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

async fn add_user(site: &SiteNode, access_key: &str) {
    let request = AddOrUpdateUserReq { secret_key: format!("{access_key}-secret-key"), status: "enabled".to_string().into(), ..Default::default() };
    site.server.app.iam.iam_sys.create_user(&Ctx::background(), access_key, request).await.unwrap();
}

/// A policy, two users, a group, a service account and a policy mapping on `site`.
async fn seed(site: &SiteNode) {
    let ctx = Ctx::background();
    let iam = &site.server.app.iam.iam_sys;
    iam.set_policy(&ctx, "reader", parse_policy_strict_bytes(POLICY).unwrap()).await.unwrap();
    add_user(site, "alice-key").await;
    add_user(site, "bob-key").await;
    iam.add_users_to_group(&ctx, "devs", vec!["alice-key".to_string()]).await.unwrap();
    let options = NewServiceAccountOpts { access_key: "bob-svc".to_string(), secret_key: "bob-svc-secret".to_string(), ..Default::default() };
    iam.new_service_account(&ctx, "bob-key", Vec::new(), options).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "bob-key", user_type: REG_USER, is_group: false }, "reader").await.unwrap();
}

async fn everything_arrived(site: &SiteNode) -> bool {
    let (ctx, iam) = (Ctx::background(), &site.server.app.iam.iam_sys);
    iam.info_policy("reader").is_ok()
        && iam.get_user_info(&ctx, "alice-key").await.is_ok()
        && iam.get_user_info(&ctx, "bob-key").await.is_ok()
        && iam.get_group_description("devs").await.is_ok()
        && iam.get_service_account(&ctx, "bob-svc").await.is_ok()
        && iam.policy_db_get("bob-key", &[]).await.is_ok_and(|policies| policies == ["reader"])
}

/// What `seed` made and `site` still has.
async fn remaining(site: &SiteNode) -> Vec<&'static str> {
    let (ctx, iam) = (Ctx::background(), &site.server.app.iam.iam_sys);
    let mut left = Vec::new();
    if iam.info_policy("reader").is_ok() {
        left.push("policy");
    }
    if iam.get_user_info(&ctx, "alice-key").await.is_ok() {
        left.push("alice");
    }
    if iam.get_group_description("devs").await.is_ok() {
        left.push("group");
    }
    if iam.get_service_account(&ctx, "bob-svc").await.is_ok() {
        left.push("service account");
    }
    if !iam.policy_db_get("bob-key", &[]).await.unwrap_or_default().is_empty() {
        left.push("mapping");
    }
    left
}

async fn everything_is_gone(site: &SiteNode) -> bool {
    let left = remaining(site).await;
    eprintln!("still on the peer: {left:?}");
    left.is_empty()
}

/// Deletes on `site` what `seed` made, the way the admin handlers do (the peers are told by the healing loop here: no cluster peer is registered).
async fn delete_everything(site: &SiteNode) {
    let (ctx, iam) = (Ctx::background(), &site.server.app.iam.iam_sys);
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "bob-key", user_type: REG_USER, is_group: false }, "").await.unwrap();
    iam.delete_service_account(&ctx, "bob-svc", true).await.unwrap();
    iam.remove_users_from_group(&ctx, "devs", vec!["alice-key".to_string()]).await.1.unwrap();
    iam.remove_users_from_group(&ctx, "devs", Vec::new()).await.1.unwrap();
    iam.delete_user(&ctx, "alice-key", true).await.unwrap();
    iam.delete_user(&ctx, "bob-key", true).await.unwrap();
    iam.delete_policy(&ctx, "reader", true).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_deletions_of_a_site_reach_its_peer() {
    let Linked { first, second, .. } = linked("gaps-iam-delete").await;
    seed(&first).await;
    heal_until(&first, "the entities on the peer", || everything_arrived(&second)).await;
    delete_everything(&first).await;
    heal_until(&first, "the deletions on the peer", || everything_is_gone(&second)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_does_not_answer_keeps_the_deletions_pending() {
    let Linked { first, second, .. } = linked("gaps-iam-silent").await;
    seed(&first).await;
    heal_until(&first, "the entities on the peer", || everything_arrived(&second)).await;
    delete_everything(&first).await;

    second.faults.fail("iam_revisions", Status::unavailable("the peer is down"));
    let asked = second.faults.count("iam_revisions");
    heal_until(&first, "the peer was asked", || async { second.faults.count("iam_revisions") > asked }).await;
    assert!(!everything_is_gone(&second).await, "the deletion did not arrive");

    second.faults.heal();
    heal_until(&first, "the deletions on the peer", || everything_is_gone(&second)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_cannot_write_refuses_the_batch_and_gets_it_again() {
    let Linked { first, second, .. } = linked("gaps-iam-readonly").await;
    seed(&first).await;
    heal_until(&first, "the entities on the peer", || everything_arrived(&second)).await;
    delete_everything(&first).await;

    lose_write_quorum(&second);
    let asked = second.faults.count("iam_revisions");
    heal_until(&first, "the peer was asked with the batch", || async { second.faults.count("iam_revisions") >= asked + 2 }).await;
    assert!(!everything_is_gone(&second).await, "the peer could not apply the deletions");
}
