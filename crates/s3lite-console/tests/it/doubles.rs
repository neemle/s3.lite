//! In-memory doubles of the two ports the console drives.
#![allow(dead_code)]
use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_console::console::backend::*;
use s3lite_console::console::iam_port::*;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const ROOT_ACCESS: &str = "root";
pub const ROOT_SECRET: &str = "root-secret";
pub const USER_ACCESS: &str = "alice";
pub const USER_SECRET: &str = "alice-secret";

/// One stored object of the double.
#[derive(Clone)]
pub struct Stored {
    pub data: Vec<u8>,
    pub content_type: String,
}

/// MemBackend is an in-memory ConsoleBackend: buckets map to keys map to objects. `panic_on_list` makes `list_buckets`
/// panic (panic-path tests).
#[derive(Default)]
pub struct MemBackend {
    pub buckets: Mutex<BTreeMap<String, BTreeMap<String, Stored>>>,
    pub panic_on_list: Mutex<bool>,
    pub calls: Mutex<Vec<String>>,
}

impl MemBackend {
    pub fn new() -> Arc<MemBackend> {
        Arc::new(MemBackend::default())
    }
    fn note(&self, s: impl Into<String>) {
        self.calls.lock().push(s.into());
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().clone()
    }
}

fn entry(name: &str, s: &Stored) -> ObjectEntry {
    ObjectEntry {
        name: name.to_string(),
        size: s.data.len() as i64,
        last_modified: "2024-01-02T03:04:05Z".to_string(),
        etag: format!("etag-{}", s.data.len()),
        content_type: s.content_type.clone(),
        is_latest: true,
        ..Default::default()
    }
}

#[async_trait]
impl ConsoleBackend for MemBackend {
    fn authenticate(&self, access_key: &str, secret_key: &str) -> BackendResult<()> {
        if access_key == ROOT_ACCESS && secret_key == ROOT_SECRET {
            Ok(())
        } else {
            Err(BackendError::unauthorized("invalid Login"))
        }
    }
    fn endpoint(&self) -> String {
        "http://127.0.0.1:9000".to_string()
    }
    async fn list_buckets(&self) -> BackendResult<Vec<BucketEntry>> {
        if *self.panic_on_list.lock() {
            panic!("backend exploded");
        }
        self.note("list_buckets");
        Ok(self.buckets.lock().keys().map(|n| BucketEntry { name: n.clone(), created: "2024-01-01T00:00:00Z".into(), ..Default::default() }).collect())
    }
    async fn bucket_info(&self, name: &str) -> BackendResult<BucketEntry> {
        match self.buckets.lock().get(name) {
            Some(_) => Ok(BucketEntry { name: name.to_string(), ..Default::default() }),
            None => Err(BackendError::not_found("The specified bucket does not exist")),
        }
    }
    async fn make_bucket(&self, req: &MakeBucketReq) -> BackendResult<()> {
        self.note(format!("make_bucket {} locking={} versioning={}", req.name, req.locking, req.versioning));
        let mut b = self.buckets.lock();
        if b.contains_key(&req.name) {
            return Err(BackendError::new(409, "Your previous request to create the named bucket succeeded and you already own it."));
        }
        b.insert(req.name.clone(), BTreeMap::new());
        Ok(())
    }
    async fn delete_bucket(&self, name: &str) -> BackendResult<()> {
        self.note(format!("delete_bucket {name}"));
        match self.buckets.lock().remove(name) {
            Some(_) => Ok(()),
            None => Err(BackendError::not_found("The specified bucket does not exist")),
        }
    }
    async fn list_objects(&self, req: &ListReq) -> BackendResult<Vec<ObjectEntry>> {
        let b = self.buckets.lock();
        let objs = b.get(&req.bucket).ok_or_else(|| BackendError::not_found("The specified bucket does not exist"))?;
        Ok(objs.iter().filter(|(k, _)| k.starts_with(&req.prefix)).map(|(k, s)| entry(k, s)).take(req.limit).collect())
    }
    async fn object_info(&self, bucket: &str, key: &str, _version_id: &str) -> BackendResult<ObjectMeta> {
        let b = self.buckets.lock();
        match b.get(bucket).and_then(|o| o.get(key)) {
            Some(s) => Ok(ObjectMeta { entry: entry(key, s), user_defined: vec![("X-Amz-Meta-Owner".into(), "tests".into())] }),
            None => Err(BackendError::not_found("The specified key does not exist.")),
        }
    }
    async fn get_object(&self, bucket: &str, key: &str, _version_id: &str) -> BackendResult<ObjectData> {
        let stored = {
            let b = self.buckets.lock();
            b.get(bucket).and_then(|o| o.get(key)).cloned()
        };
        let s = stored.ok_or_else(|| BackendError::not_found("The specified key does not exist."))?;
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let body = Bytes::from(s.data.clone());
        tokio::spawn(async move {
            let _ = tx.send(Ok(body)).await;
        });
        Ok(ObjectData { entry: entry(key, &s), body: rx })
    }
    async fn put_object(&self, req: PutReq) -> BackendResult<()> {
        self.note(format!("put_object {}/{} {} bytes", req.bucket, req.key, req.data.len()));
        let mut b = self.buckets.lock();
        let objs = b.get_mut(&req.bucket).ok_or_else(|| BackendError::not_found("The specified bucket does not exist"))?;
        objs.insert(req.key, Stored { data: req.data, content_type: req.content_type });
        Ok(())
    }
    async fn delete_object(&self, req: &DeleteReq) -> BackendResult<()> {
        self.note(format!("delete_object {}/{} recursive={}", req.bucket, req.key, req.recursive));
        let mut b = self.buckets.lock();
        let objs = b.get_mut(&req.bucket).ok_or_else(|| BackendError::not_found("The specified bucket does not exist"))?;
        if req.recursive {
            objs.retain(|k, _| !k.starts_with(&req.key));
        } else {
            objs.remove(&req.key);
        }
        Ok(())
    }
    async fn admin_info(&self) -> BackendResult<AdminInfo> {
        Ok(AdminInfo { buckets: self.buckets.lock().len() as u64, ..Default::default() })
    }
}

/// MemIam knows the root credentials (owner) and one built-in user that may only list and read.
#[derive(Default)]
pub struct MemIam;

fn nope<T>() -> BackendResult<T> {
    Err(BackendError::new(501, "not implemented by the test double"))
}

#[async_trait]
impl IamBackend for MemIam {
    fn root_access_key(&self) -> String {
        ROOT_ACCESS.to_string()
    }
    async fn login(&self, access_key: &str, secret_key: &str) -> BackendResult<Identity> {
        if access_key == USER_ACCESS && secret_key == USER_SECRET {
            return Ok(Identity { access_key: access_key.to_string(), owner: false, secret_key: String::new() });
        }
        Err(BackendError::unauthorized("invalid Login"))
    }
    async fn allowed(&self, who: &Identity, access: &Access<'_>) -> bool {
        who.owner || matches!(access.action, "s3:ListBucket" | "s3:GetObject")
    }
    async fn permissions(&self, _who: &Identity) -> BackendResult<Permissions> {
        let mut p = Permissions::new();
        p.insert("console-ui".to_string(), vec!["admin:*".to_string()]);
        Ok(p)
    }
    async fn effective_policy(&self, _who: &Identity) -> BackendResult<String> {
        Ok("{}".to_string())
    }
    async fn list_users(&self) -> BackendResult<Vec<UserEntry>> {
        Ok(vec![UserEntry { access_key: USER_ACCESS.to_string(), status: "enabled".to_string(), ..Default::default() }])
    }
    async fn get_user(&self, _name: &str) -> BackendResult<UserEntry> { nope() }
    async fn add_user(&self, _req: &NewUser) -> BackendResult<UserEntry> { nope() }
    async fn set_user_status(&self, _name: &str, _enabled: bool) -> BackendResult<()> { nope() }
    async fn set_user_groups(&self, _name: &str, _groups: &[String]) -> BackendResult<()> { nope() }
    async fn remove_user(&self, _name: &str) -> BackendResult<()> { nope() }
    async fn set_user_secret(&self, _name: &str, _secret_key: &str) -> BackendResult<()> { nope() }
    async fn user_policy(&self, _name: &str) -> BackendResult<String> { nope() }
    async fn list_groups(&self) -> BackendResult<Vec<String>> { Ok(vec![]) }
    async fn get_group(&self, _name: &str) -> BackendResult<GroupEntry> { nope() }
    async fn add_group(&self, _name: &str, _members: &[String]) -> BackendResult<()> { nope() }
    async fn set_group_members(&self, _name: &str, _members: &[String]) -> BackendResult<()> { nope() }
    async fn set_group_status(&self, _name: &str, _enabled: bool) -> BackendResult<()> { nope() }
    async fn remove_group(&self, _name: &str) -> BackendResult<()> { nope() }
    async fn list_policies(&self) -> BackendResult<Vec<PolicyEntry>> { Ok(vec![]) }
    async fn get_policy(&self, _name: &str) -> BackendResult<PolicyEntry> { nope() }
    async fn add_policy(&self, _name: &str, _document: &str) -> BackendResult<PolicyEntry> { nope() }
    async fn remove_policy(&self, _name: &str) -> BackendResult<()> { nope() }
    async fn policy_users(&self, _name: &str) -> BackendResult<Vec<String>> { nope() }
    async fn policy_groups(&self, _name: &str) -> BackendResult<Vec<String>> { nope() }
    async fn set_policies(&self, _entity: &str, _is_group: bool, _policies: &[String]) -> BackendResult<()> { nope() }
    async fn list_service_accounts(&self, _parent: &str) -> BackendResult<Vec<SvcAccountEntry>> { Ok(vec![]) }
    async fn get_service_account(&self, _access_key: &str) -> BackendResult<SvcAccountEntry> { nope() }
    async fn create_service_account(&self, _req: &NewSvcAccount) -> BackendResult<Creds> { nope() }
    async fn update_service_account(&self, _access_key: &str, _req: &SvcAccountUpdate) -> BackendResult<()> { nope() }
    async fn delete_service_account(&self, _access_key: &str) -> BackendResult<()> { nope() }
    async fn service_account_parent(&self, _access_key: &str) -> BackendResult<String> { nope() }
}
