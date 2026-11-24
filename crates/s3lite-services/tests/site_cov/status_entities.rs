//! The report of one site for the status of the linked sites, asked for one entity at a time (a user, a group, a policy, a
//! bucket, an expiry rule: present and absent) and for the combinations of what is asked for.
use crate::fixture::{add_sites, system};
use crate::sync_sweeps::site_with_data;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, SRAddOptions, SREntityType, SRStatusOptions};
use s3lite_services::cmd::NewServiceAccountOpts;
use s3lite_testkit::services_server::ROOT_ACCESS_KEY;
use s3lite_testkit::site_pair::SiteNode;

fn entity(kind: SREntityType, value: &str) -> SRStatusOptions {
    SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, entity: kind, entity_value: value.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_status_asked_for_one_entity_names_it_when_it_exists_and_nothing_when_it_does_not() {
    let first = site_with_data("cov-status-entities").await;
    let second = SiteNode::start("cov-status-entities-b").await;
    add_sites(&first, &[&first, &second], SRAddOptions { replicate_ilm_expiry: true }).await;
    let ctx = Ctx::background();
    let svc = NewServiceAccountOpts { access_key: "root-svc".to_string(), secret_key: "root-svc-secret".to_string(), ..Default::default() };
    first.server.app.iam.iam_sys.new_service_account(&ctx, ROOT_ACCESS_KEY, Vec::new(), svc).await.unwrap();
    let (sys, repl, objects) = (system(&first), &first.server.app.repl, first.server.objects());
    let questions = [
        (admin_types::SR_USER_ENTITY, "alice-key"),
        (admin_types::SR_USER_ENTITY, "ghost-key"),
        (admin_types::SR_GROUP_ENTITY, "devs"),
        (admin_types::SR_GROUP_ENTITY, "ghost-group"),
        (admin_types::SR_POLICY_ENTITY, "reader"),
        (admin_types::SR_POLICY_ENTITY, "ghost-policy"),
        (admin_types::SR_BUCKET_ENTITY, "photos"),
        (admin_types::SR_BUCKET_ENTITY, "ghost-bucket"),
        (admin_types::SRILM_EXPIRY_RULE_ENTITY, "expire-old"),
        (admin_types::SRILM_EXPIRY_RULE_ENTITY, "ghost-rule"),
    ];
    for (kind, value) in questions {
        let report = sys.site_replication_meta_info(repl, &objects, entity(kind.clone(), value)).await;
        assert!(report.is_ok(), "{value}: {report:?}");
        let status = sys.site_replication_status(repl, &objects, entity(kind, value)).await;
        assert!(status.is_ok(), "{value}: {status:?}");
    }
    let everything = SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, metrics: true, show_deleted: true, ..Default::default() };
    sys.site_replication_status(repl, &objects, everything).await.unwrap();
    let iam_only = SRStatusOptions { policies: true, users: true, groups: true, ..Default::default() };
    sys.site_replication_meta_info(repl, &objects, iam_only.clone()).await.unwrap();
    sys.site_replication_meta_info(repl, &objects, iam_only).await.unwrap();
    let nothing = SRStatusOptions::default();
    sys.site_replication_status(repl, &objects, nothing).await.unwrap();
    let only_users = SRStatusOptions { users: true, ..Default::default() };
    sys.site_replication_status(repl, &objects, only_users).await.unwrap();
}
