//! A builtin KMS whose calls fail when a test says so: the error branches of everything that seals or opens a key (the tier
//! configuration, the bucket configuration documents, the SSE paths of the object layers) are reached through one fake instead of one per crate.
//! The KMS answers like the static-key KMS until the switch of a call is turned on; the switches are shared with the test.
use s3lite_services::internal::kms::{self, Conn, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest, MACRequest, DEK, KMS};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The calls of the KMS a test can make fail (every one answers `Err("kms fault")` while its switch is on).
#[derive(Clone, Default)]
pub struct KmsFaults {
    pub generate_key: Arc<AtomicBool>,
    pub decrypt: Arc<AtomicBool>,
    pub mac: Arc<AtomicBool>,
    pub status: Arc<AtomicBool>,
}

impl KmsFaults {
    /// Turns the failure of a call on or off.
    pub fn set(switch: &AtomicBool, failing: bool) {
        switch.store(failing, Ordering::SeqCst);
    }
}

struct FaultyConn {
    inner: Box<dyn Conn>,
    faults: KmsFaults,
}

fn refused(switch: &AtomicBool) -> anyhow::Result<()> {
    match switch.load(Ordering::SeqCst) {
        true => Err(anyhow::anyhow!("kms fault")),
        false => Ok(()),
    }
}

#[async_trait::async_trait]
impl Conn for FaultyConn {
    async fn version(&self) -> anyhow::Result<String> {
        self.inner.version().await
    }
    async fn ap_is(&self) -> anyhow::Result<Vec<s3lite_admin_types::KMSAPI>> {
        self.inner.ap_is().await
    }
    async fn status(&self) -> anyhow::Result<HashMap<String, s3lite_admin_types::ItemState>> {
        refused(&self.faults.status).and(self.inner.status().await)
    }
    async fn create_key(&self, request: &CreateKeyRequest) -> anyhow::Result<()> {
        self.inner.create_key(request).await
    }
    async fn list_keys(&self, request: &ListRequest) -> anyhow::Result<(Vec<s3lite_admin_types::KMSKeyInfo>, String)> {
        self.inner.list_keys(request).await
    }
    async fn generate_key(&self, request: &GenerateKeyRequest) -> anyhow::Result<DEK> {
        refused(&self.faults.generate_key).and(self.inner.generate_key(request).await)
    }
    async fn decrypt(&self, request: &DecryptRequest) -> anyhow::Result<Vec<u8>> {
        refused(&self.faults.decrypt).and(self.inner.decrypt(request).await)
    }
    async fn mac(&self, request: &MACRequest) -> anyhow::Result<Vec<u8>> {
        refused(&self.faults.mac).and(self.inner.mac(request).await)
    }
}

/// A static-key KMS (key `key_id`, a fixed 32 byte key) whose calls fail while their switches in the returned `KmsFaults` are on.
pub fn faulty_kms(key_id: &str) -> anyhow::Result<(Arc<KMS>, KmsFaults)> {
    let faults = KmsFaults::default();
    kms::new_builtin(key_id, &[7u8; 32]).map(|builtin| {
        let builtin = *builtin;
        let wrapped = KMS { conn: Box::new(FaultyConn { inner: builtin.conn, faults: faults.clone() }), ..builtin };
        (Arc::new(wrapped), faults)
    })
}
