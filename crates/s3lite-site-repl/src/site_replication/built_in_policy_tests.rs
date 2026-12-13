//! A site replication add sends every policy of the first site to its peers, the built-in ones included, and a peer writes
//! them. The original server cannot load any identity beside a policy document that names S3 Tables resources, so on the
//! volume it shares the stored document leaves those out, while this server keeps reading its whole definition.
use super::SrStatusInfo;
use super::site_cell_tables::SiteCellTables;
use super::site_status_assembler::SiteStatusAssembler;
use super::world_tests::{World, reader_policy, world_with_peer};
use crate::pkg::policy::{DEFAULT_POLICIES, Policy, Statement};
use crate::{AuthCtx, GLOBAL_CONTEXT, IamReplicationItem, admin_types, apply_iam_replication_item, read_config, save_config};
use s3lite_time::Timestamp;

/// The stored `consoleAdmin`, `tablesAdmin` and so on, as the drives hold it.
async fn stored(world: &World, name: &str) -> serde_json::Value {
    let path = format!("config/iam/policies/{name}/policy.json");
    let data = read_config(&GLOBAL_CONTEXT, &world.layer, &path).await.expect("the policy is on the drives");
    serde_json::from_slice(&data).expect("a JSON document")
}

/// The policy of that name once the policies are read from the drives again.
async fn reloaded(world: &World, name: &str) -> Policy {
    let mut docs = world.iam.list_policy_docs(&GLOBAL_CONTEXT, "").await.expect("the policies are read");
    docs.remove(name).expect("the policy is there").policy
}

#[tokio::test]
async fn a_stored_built_in_policy_names_nothing_the_original_rejects_and_is_read_whole() {
    let (world, _peer) = world_with_peer().await;
    for canned in DEFAULT_POLICIES.iter() {
        let sent = Some(canned.definition.clone());
        world.site.peer_add_policy_handler(&canned.name, sent, Timestamp::default()).await.unwrap();
        let written = stored(&world, &canned.name).await["Policy"].to_string();
        assert!(!written.contains("s3tables"), "{}: {written}", canned.name);
        assert_eq!(reloaded(&world, &canned.name).await, canned.definition, "{}", canned.name);
    }
}

#[tokio::test]
async fn a_policy_of_an_administrator_is_stored_as_it_is() {
    let (world, _peer) = world_with_peer().await;
    world.site.peer_add_policy_handler("readers", Some(reader_policy()), Timestamp::now()).await.unwrap();
    let written = stored(&world, "readers").await;
    assert_eq!(written["Policy"], serde_json::to_value(reader_policy()).unwrap());
    assert!(written.get("FullPolicy").is_none(), "{written}");
}

/// The built-in policies the original cannot read whole, each with the form of it that it can.
fn filtered_built_ins() -> Vec<(&'static str, Policy, Policy)> {
    let filtered = DEFAULT_POLICIES.iter().filter(|canned| canned.definition.statements.iter().any(Statement::is_table));
    filtered
        .map(|canned| {
            let mut readable = canned.definition.clone();
            readable.statements.retain(|statement| !statement.is_table());
            (canned.name.as_str(), readable, canned.definition.clone())
        })
        .collect()
}

/// The item a peer sends for the policy `policy` of that name.
fn policy_item(name: &str, policy: &Policy) -> admin_types::SRIAMItem {
    let policy = serde_json::to_vec(policy).unwrap();
    admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: name.into(), policy, ..Default::default() }
}

#[tokio::test]
async fn an_override_equal_to_another_built_in_is_stored_as_it_is() {
    let (world, _peer) = world_with_peer().await;
    let other = DEFAULT_POLICIES.iter().find(|canned| canned.name == "tablesAdmin").unwrap().definition.clone();
    world.site.peer_add_policy_handler("tablesReadOnly", Some(other.clone()), Timestamp::now()).await.unwrap();
    let written = stored(&world, "tablesReadOnly").await;
    assert_eq!(written["Policy"], serde_json::to_value(&other).unwrap());
    assert!(written.get("FullPolicy").is_none(), "{written}");
}

#[tokio::test]
async fn a_filtered_built_in_a_peer_sends_is_that_built_in() {
    let (world, _peer) = world_with_peer().await;
    for (name, readable, whole) in filtered_built_ins() {
        world.site.peer_replicate_iam_item(policy_item(name, &readable)).await.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(reloaded(&world, name).await, whole, "{name}");
    }
}

#[tokio::test]
async fn a_filtered_built_in_in_a_revision_batch_is_that_built_in() {
    let (world, _peer) = world_with_peer().await;
    for (name, readable, whole) in filtered_built_ins() {
        let item = IamReplicationItem { sriam_item: policy_item(name, &readable), ..Default::default() };
        let applied = apply_iam_replication_item(&AuthCtx::of(world.app), &GLOBAL_CONTEXT, item).await;
        applied.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(reloaded(&world, name).await, whole, "{name}");
    }
}

#[tokio::test]
async fn a_filtered_built_in_on_the_drives_is_that_built_in() {
    let (world, _peer) = world_with_peer().await;
    for (name, readable, whole) in filtered_built_ins() {
        let record = serde_json::json!({"Version": 1, "Policy": readable, "CreateDate": "2026-01-02T03:04:05Z", "UpdateDate": "2026-01-02T03:04:05Z"});
        let path = format!("config/iam/policies/{name}/policy.json");
        save_config(&GLOBAL_CONTEXT, &world.layer, &path, &serde_json::to_vec(&record).unwrap()).await.unwrap();
        assert_eq!(reloaded(&world, name).await, whole, "{name}");
    }
}

/// The report of the site `id` that holds these policies.
fn report(id: &str, policies: &[(&str, &Policy)]) -> admin_types::SRInfo {
    let mut report = admin_types::SRInfo { deployment_id: id.to_string(), name: id.to_string(), enabled: true, ..Default::default() };
    for (name, policy) in policies {
        let document = serde_json::to_vec(policy).unwrap();
        report.policies.insert(name.to_string(), admin_types::SRIAMPolicy { policy: document, updated_at: Timestamp::now() });
    }
    report
}

#[test]
fn a_peer_that_holds_the_filtered_built_ins_is_in_sync() {
    let built_ins = filtered_built_ins();
    let whole: Vec<(&str, &Policy)> = built_ins.iter().map(|(name, _, whole)| (*name, whole)).collect();
    let readable: Vec<(&str, &Policy)> = built_ins.iter().map(|(name, readable, _)| (*name, readable)).collect();
    let reports = vec![report("here", &whole), report("there", &readable)];
    let options = admin_types::SRStatusOptions { policies: true, ..Default::default() };
    let tables = SiteCellTables::collect(&reports);
    let deployment_index = [("here".to_string(), 0), ("there".to_string(), 1)].into_iter().collect();
    let mut assembler = SiteStatusAssembler { options: &options, reports, deployment_index, info: SrStatusInfo::default() };
    assembler.assemble(&tables);
    for (name, _) in whole {
        for (site, stats) in &assembler.info.policy_stats[name] {
            assert!(!stats.sr_policy_stats_summary.policy_mismatch, "{name} at {site}");
        }
        assert_eq!(assembler.info.policy_stats[name].len(), 2, "{name}");
    }
}
