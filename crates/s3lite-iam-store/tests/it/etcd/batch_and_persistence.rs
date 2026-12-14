use s3lite_iam_store::AppState;
use s3lite_iam_store::{
    BatchPolicySnapshot, BatchPolicySnapshotHandle, batch_policies_named, get_iam_format_file_path,
    new_iam_format_version1, save_iam_format,
};
use s3lite_types::reloc::iam::{
    REG_USER, get_mapped_policy_path, get_policy_doc_path, new_mapped_policy, new_policy_doc,
};
use crate::etcd::{etcd_in_app, local_etcd};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use super::credential_workflows::add_reader;
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;
use s3lite_iam_store::internal::kms;

#[tokio::test]
async fn a_batch_snapshot_resolves_lazy_mappings_and_policies_without_caching_documents() {
    let (backend, _) = local_etcd();
    let ctx = Ctx::background();
    let document = new_policy_doc(reports_policy());
    backend.save_iam_config(&ctx, &document, &get_policy_doc_path("reports"), Vec::new()).await.unwrap();
    let mapping = new_mapped_policy("reports");
    let path = get_mapped_policy_path("reader", REG_USER, false);
    backend.save_iam_config(&ctx, &mapping, &path, Vec::new()).await.unwrap();
    let store = Arc::new(initialized_store(backend));
    add_reader(&store, &ctx, "reader").await;

    let snapshot = store.batch_snapshot(&ctx).await;
    let erased: &dyn BatchPolicySnapshotHandle = &snapshot;
    assert!(std::ptr::eq(erased.as_any().downcast_ref::<BatchPolicySnapshot>().unwrap(), &snapshot));
    let names = snapshot.mapped_policies("reader", &[]).await.unwrap();
    assert_eq!(names, ["reports"]);
    let loaded = batch_policies_named(&snapshot, &["reports".into(), "absent".into()]).await.unwrap();
    assert_eq!(loaded, [reports_policy()]);
    assert!(!snapshot.cache().iam_policy_docs_map.contains_key("reports"));
}

#[tokio::test]
async fn a_batch_snapshot_reports_a_corrupt_policy_read() {
    let (backend, _) = local_etcd();
    backend.client.put(&get_policy_doc_path("damaged"), b"{", None).await.unwrap();
    let store = Arc::new(initialized_store(backend));
    let ctx = Ctx::background();
    let snapshot = store.batch_snapshot(&ctx).await;

    let error = batch_policies_named(&snapshot, &["damaged".into()]).await.unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some(), "{error:#}");
    assert!(!snapshot.cache().iam_policy_docs_map.contains_key("damaged"));
}

#[tokio::test]
async fn a_live_batch_snapshot_keeps_its_committed_policy_while_a_new_write_waits() {
    let (backend, _) = local_etcd();
    let store = Arc::new(initialized_store(backend));
    let ctx = Ctx::background();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let snapshot = store.batch_snapshot(&ctx).await;
    let started = Arc::new(tokio::sync::Notify::new());
    let writer_signal = started.clone();
    let writer = store.clone();
    let queued = tokio::spawn(async move {
        writer_signal.notify_one();
        writer.delete_policy(&Ctx::background(), "reports", false).await
    });
    started.notified().await;
    let names = ["reports".into()];
    let policies = batch_policies_named(&snapshot, &names).await.unwrap();
    assert_eq!(policies, [reports_policy()]);
    assert!(!queued.is_finished());
    drop(snapshot);
    queued.await.unwrap().unwrap();
    let updated = store.batch_snapshot(&ctx).await;
    assert!(batch_policies_named(&updated, &names).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_etcd_config_record_is_encrypted_for_its_path_and_can_be_reloaded() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("iam-test-key", &[31; 32]).unwrap()));
    let (store, _) = etcd_in_app(app);
    let ctx = Ctx::background();
    let path = get_policy_doc_path("reports");
    let document = new_policy_doc(reports_policy());
    store.save_iam_config(&ctx, &document, &path, Vec::new()).await.unwrap();
    let encrypted = store.client.get(&path).await.unwrap().unwrap();
    let plaintext = serde_json::to_vec(&document).unwrap();
    assert_ne!(encrypted, plaintext);
    assert_eq!(store.load_iam_config_bytes(&ctx, &path).await.unwrap(), plaintext);

    let wrong_path = get_policy_doc_path("other-reports");
    store.client.put(&wrong_path, &encrypted, None).await.unwrap();
    let mut loaded = HashMap::new();
    assert!(store.load_policy_doc(&ctx, "other-reports", &mut loaded).await.is_err());
    assert!(loaded.is_empty());
}

#[tokio::test]
async fn initializing_iam_format_preserves_an_existing_document_and_reports_a_broken_one() {
    let (store, backend) = local_etcd();
    let ctx = Ctx::background();
    let path = get_iam_format_file_path();
    save_iam_format(&store.auth, &ctx, &store).await.unwrap();
    let before = backend.writes.load(Ordering::Relaxed);
    save_iam_format(&store.auth, &ctx, &store).await.unwrap();
    assert_eq!(backend.writes.load(Ordering::Relaxed), before);
    let mut stored = new_iam_format_version1();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert_eq!(stored.version, 1);

    store.client.put(&path, b"{", None).await.unwrap();
    let error = save_iam_format(&store.auth, &ctx, &store).await.unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some());
    assert_eq!(store.client.get(&path).await.unwrap().unwrap(), b"{");
}
