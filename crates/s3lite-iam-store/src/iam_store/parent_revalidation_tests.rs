use super::*;
use crate::iam_etcd_store::new_iam_etcd_store;
use s3lite_etcd::{EtcdClient, KvBackend, RawWatch};
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::LDAP_USERS_SYS_TYPE;
use serde_json::{Map, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const STS_PARENT: &str = "uid=departed,ou=people,dc=example";
const SERVICE_PARENT: &str = "uid=operator,ou=people,dc=example";
const SERVICE_DN: &str = "uid=Operator,ou=People,dc=Example";
const ROOT_SECRET: &str = "unit-iam-parent-signing-key";

#[derive(Default)]
struct DirectoryRecords(Mutex<BTreeMap<Vec<u8>, Vec<u8>>>);

#[async_trait::async_trait]
impl KvBackend for DirectoryRecords {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }

    async fn range(
        &self, key: Vec<u8>, prefix: bool, keys_only: bool,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let values = self.0.lock().unwrap();
        let matches = values.iter().filter(|(stored, _)| {
            if prefix { stored.starts_with(&key) } else { **stored == key }
        });
        Ok(matches.map(|(key, value)| {
            let value = if keys_only { Vec::new() } else { value.clone() };
            (key.clone(), value)
        }).collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, _: i64) -> Result<()> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        assert!(!prefix, "the periodic pass removes at most the identified record");
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        assert!(ttl > 0);
        Ok(1)
    }

    async fn revoke(&self, _: i64) -> Result<()> {
        Ok(())
    }

    async fn keep_alive(&self, _: i64) -> Result<()> {
        Ok(())
    }

    async fn watch(&self, _: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        std::future::pending().await
    }

    async fn lock(&self, _: Vec<u8>, _: i64) -> Result<()> {
        Ok(())
    }
}

fn ldap_iam_store() -> IAMStoreSys {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = AuthCtx::of(app);
    *ctx.active_cred().write() = auth::create_credentials("unit-root", ROOT_SECRET).unwrap();
    let client = Arc::new(EtcdClient::with_backend(Arc::new(DirectoryRecords::default()), "iam/"));
    let store = new_iam_etcd_store(client, LDAP_USERS_SYS_TYPE.to_owned(), ctx);
    IAMStoreSys {
        iam_storage_api: Arc::new(store),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth: ctx,
    }
}

fn service_key() -> auth::Credentials {
    let secret = "unit-directory-service-key";
    let mut claims = Map::from_iter([
        (PARENT_CLAIM.to_owned(), json!(SERVICE_PARENT)),
        (LDAP_ACTUAL_USER.to_owned(), json!(SERVICE_DN)),
        (iam_policy_claim_name_sa(), json!(INHERITED_POLICY_TYPE)),
    ]);
    let mut cred = auth::create_new_credentials_with_metadata("service-key", secret, &mut claims, secret).unwrap();
    cred.parent_user = SERVICE_PARENT.to_owned();
    cred
}

async fn add_temporary_key(store: &IAMStoreSys, ctx: &Ctx, key: &str, parent: &str, subject: &str) {
    let expires_at = Timestamp::now().unix() + 900;
    let mut claims = Map::from_iter([
        (PARENT_CLAIM.to_owned(), json!(parent)),
        (SUB_CLAIM.to_owned(), json!(subject)),
        (ROLE_ARN_CLAIM.to_owned(), json!("arn:s3lite:iam:us-east-1::role/directory-reader")),
        ("exp".to_owned(), json!(expires_at)),
    ]);
    let mut cred = auth::create_new_credentials_with_metadata(key, "unit-directory-sts-key", &mut claims, ROOT_SECRET)
        .unwrap();
    cred.parent_user = parent.to_owned();
    store.set_temp_user(ctx, key, cred, "").await.unwrap();
}

#[tokio::test]
async fn periodic_parent_revalidation_revokes_an_external_user_with_only_an_sts_key() {
    let store = ldap_iam_store();
    let ctx = Ctx::background();
    store.add_service_account(&ctx, service_key()).await.unwrap();
    let service_parent = store.get_all_parent_users().remove(SERVICE_PARENT).unwrap();
    assert_eq!(service_parent.sub_claim_value, SERVICE_DN);
    add_temporary_key(&store, &ctx, "departed-session", STS_PARENT, "departed").await;
    add_temporary_key(&store, &ctx, "operator-session", SERVICE_PARENT, "operator-web").await;
    assert_eq!(store.list_sts_accounts(&ctx, STS_PARENT).await.unwrap().len(), 1);

    let parents = store.get_all_parent_users();
    assert_eq!(parents[SERVICE_PARENT].sub_claim_value, service_parent.sub_claim_value);
    assert!(parents[SERVICE_PARENT].role_arns.equals(service_parent.role_arns));
    let departed = parents.keys().filter(|parent| parent.as_str() == STS_PARENT).cloned().collect();
    store.delete_users(&ctx, departed).await.unwrap();

    assert!(store.list_sts_accounts(&ctx, STS_PARENT).await.unwrap().is_empty());
    let removed = get_user_identity_path("departed-session", STS_USER);
    assert!(store.revision_index().get(&removed).deleted);
    assert_eq!(store.list_sts_accounts(&ctx, SERVICE_PARENT).await.unwrap().len(), 1);
    assert_eq!(store.list_service_accounts(&ctx, SERVICE_PARENT).await.unwrap().len(), 1);
}
