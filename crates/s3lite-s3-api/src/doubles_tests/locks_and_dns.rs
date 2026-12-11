use super::*;

/// The namespace lock of the double: it always grants the lock and records that it was asked.
#[derive(Default)]
pub(crate) struct ScriptLocker {
    pub(crate) calls: Mutex<Vec<String>>,
    /// When set, the lock is refused with this message instead of granted.
    pub(crate) refuse: Option<String>,
}

#[derive(Default)]
pub(crate) struct ScriptDns {
    pub(crate) lookups: Mutex<Vec<String>>,
    pub(crate) lookup_error: Mutex<Option<Error>>,
}

#[async_trait]
impl dns::Store for ScriptDns {
    async fn put(&self, _: &str) -> Result<()> { unreachable!("the request only reads DNS") }

    async fn get_value(&self, bucket: &str) -> Result<Vec<dns::SrvRecord>> {
        self.lookups.lock().push(bucket.into());
        self.lookup_error.lock().take().map_or_else(|| Ok(Vec::new()), Err)
    }

    async fn delete(&self, _: &str) -> Result<()> { unreachable!("the request only reads DNS") }
    async fn list_all(&self) -> Result<std::collections::HashMap<String, Vec<dns::SrvRecord>>> {
        unreachable!("the request only reads one bucket")
    }
    async fn delete_record(&self, _: dns::SrvRecord) -> Result<()> { unreachable!("the request only reads DNS") }
    async fn close(&self) -> Result<()> { Ok(()) }
    fn string(&self) -> String { "test DNS".into() }
}

#[async_trait]
impl RWLocker for ScriptLocker {
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.calls.lock().push("get_lock".to_string());
        self.refuse.clone().map_or(Ok(LockContext::default()), |why| Err(anyhow!(why)))
    }
    fn unlock_exclusive(&self, lk_ctx: LockContext) {
        self.calls.lock().push("unlock_exclusive".to_string());
    }
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.calls.lock().push("get_r_lock".to_string());
        self.refuse.clone().map_or(Ok(LockContext::default()), |why| Err(anyhow!(why)))
    }
    fn r_unlock(&self, lk_ctx: LockContext) {
        self.calls.lock().push("r_unlock".to_string());
    }
}

pub(crate) struct StoredObject {
    pub(crate) info: ObjectInfo,
    pub(crate) data: Vec<u8>,
}

pub(crate) struct StoredUpload {
    pub(crate) bytes: Vec<u8>,
    pub(crate) etag: String,
    pub(crate) options: ObjectOptions,
}

impl StoredUpload {
    pub(super) async fn read(data: &PutObjReader, options: ObjectOptions) -> Result<StoredUpload> {
        let mut bytes = Vec::new();
        let reader = data.reader.as_ref().expect("the write has a body reader").clone();
        tokio::io::AsyncReadExt::read_to_end(&mut s3lite_services::internal::hash::ArcReaderIo(reader), &mut bytes).await?;
        Ok(StoredUpload { bytes, etag: data.md5_current_hex_string(), options })
    }
}

pub(crate) struct StoredCopy {
    pub(crate) bytes: Vec<u8>,
    pub(crate) checksum: Vec<u8>,
    pub(crate) metadata_only: bool,
    pub(crate) metadata: std::collections::HashMap<String, String>,
    pub(crate) options: ObjectOptions,
}
