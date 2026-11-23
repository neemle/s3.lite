use parking_lot::RwLock as PLRwLock;
use crate::prelude::Result;
use std::sync::Arc;
use crate::pkg::certs::LoadX509KeyPairFunc;

pub(super) struct CertificateInner<T> {
    pub(super) cert_file: String,
    pub(super) key_file: String,
    pub(super) load_cert: LoadX509KeyPairFunc<T>,
    pub(super) cert: PLRwLock<Arc<T>>,
}

impl<T> CertificateInner<T> {
pub(super) fn reload(&self) -> Result<()> {
        let certificate = (self.load_cert)(&self.cert_file, &self.key_file)?;
        *self.cert.write() = Arc::new(certificate);
        Ok(())
    }
}
