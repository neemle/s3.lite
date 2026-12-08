use crate::*;
use crate::ports::iam::IAMStorageAPI;
use anyhow::Result;
use parking_lot::RwLock;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader, new_iam_cache};
use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct EmptyPolicyRead {
    cache: Arc<RwLock<IamCache>>,
    requested: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl IAMStorageAPI for EmptyPolicyRead {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn cache_lock(&self) -> &Arc<RwLock<IamCache>> {
        &self.cache
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        SRV_USERS_SYS_TYPE.get().to_owned()
    }

    async fn load_policy_doc(&self, _: &Ctx, name: &str, _: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        self.requested.lock().unwrap().push(name.to_owned());
        Ok(())
    }

    async fn load_policy_doc_with_retry(
        &self, _: &Ctx, _: &str, _: &mut HashMap<String, PolicyDoc>, _: i64,
    ) -> Result<()> {
        unreachable!("unexpected policy retry")
    }

    async fn load_policy_docs(&self, _: &Ctx, _: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unreachable!("unexpected policy listing")
    }

    async fn load_user(&self, _: &Ctx, _: &str, _: IAMUserType, _: &mut HashMap<String, UserIdentity>) -> Result<()> {
        unreachable!("unexpected identity read")
    }

    async fn load_secret_key(&self, _: &Ctx, _: &str, _: IAMUserType) -> Result<String> {
        unreachable!("unexpected secret key read")
    }

    async fn load_users(&self, _: &Ctx, _: IAMUserType, _: &mut HashMap<String, UserIdentity>) -> Result<()> {
        unreachable!("unexpected identity listing")
    }

    async fn load_group(&self, _: &Ctx, _: &str, _: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unreachable!("unexpected group read")
    }

    async fn load_groups(&self, _: &Ctx, _: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unreachable!("unexpected group listing")
    }

    async fn load_mapped_policy(&self, _: &Ctx, _: MappedPolicyKey<'_>, _: &MappedPolicyMap) -> Result<()> {
        unreachable!("unexpected mapping read")
    }

    async fn load_mapped_policy_with_retry(
        &self, _: &Ctx, _: MappedPolicyKey<'_>, _: &MappedPolicyMap, _: i64,
    ) -> Result<()> {
        unreachable!("unexpected mapping retry")
    }

    async fn load_mapped_policies(&self, _: &Ctx, _: IAMUserType, _: bool, _: &MappedPolicyMap) -> Result<()> {
        unreachable!("unexpected mapping listing")
    }

    async fn save_iam_config(&self, _: &Ctx, _: &(dyn Any + Send + Sync), _: &str, _: Vec<Options>) -> Result<()> {
        unreachable!("batch policy reads do not save records")
    }

    async fn load_iam_config(&self, _: &Ctx, _: &mut (dyn Any + Send + Sync), _: &str) -> Result<()> {
        unreachable!("unexpected config read")
    }

    async fn delete_iam_config(&self, _: &Ctx, _: &str) -> Result<()> {
        unreachable!("batch policy reads do not delete records")
    }

    fn revision_index(&self) -> Arc<IamRevisionIndex> {
        unreachable!("unexpected revision index read")
    }
}

fn policy_reader() -> (Arc<IAMStoreSys>, Arc<EmptyPolicyRead>) {
    let app = Box::leak(Box::new(AppState::new()));
    let storage = Arc::new(EmptyPolicyRead {
        cache: Arc::new(RwLock::new(new_iam_cache())),
        requested: Mutex::default(),
    });
    let store = Arc::new(IAMStoreSys {
        auth: AuthCtx::of(app),
        iam_storage_api: storage.clone(),
        write_mu: Default::default(),
        group: None,
        policy: None,
    });
    (store, storage)
}

#[tokio::test]
async fn a_successful_read_with_no_policy_document_stops_batch_authorization() {
    let (store, storage) = policy_reader();
    let ctx = Ctx::background();
    let snapshot = store.batch_snapshot(&ctx).await;
    let error = batch_policies_named(&snapshot, &["audit".into()]).await.unwrap_err();
    assert_eq!(error.to_string(), "load IAM policy \"audit\" returned no document");
    assert_eq!(*storage.requested.lock().unwrap(), ["audit"]);
    assert!(!snapshot.rlock().iam_policy_docs_map.contains_key("audit"));
}

#[tokio::test]
async fn a_batch_snapshot_refuses_group_metadata_loads_through_its_mapping_port() {
    let (store, _) = policy_reader();
    let ctx = Ctx::background();
    let snapshot = store.batch_snapshot(&ctx).await;
    let mappings: &dyn IamMappingLoader = &snapshot;
    let mut groups = HashMap::new();
    let error = mappings.load_group(&ctx, "auditors", &mut groups).await.unwrap_err();
    assert_eq!(error.to_string(), "batch authorization does not load groups");
    assert!(groups.is_empty());
}
