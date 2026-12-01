//! A server that registers its buckets in a DNS store: a delete waits for the store to know the bucket, and a copy into a bucket that
//! is not here is refused (federation of buckets is not served).
use super::{run, Gateway, Req, Setup};
use async_trait::async_trait;
use http::StatusCode;
use s3lite_services::internal::config::dns::{self, SrvRecord};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// What the store does when it is asked for a bucket.
const KNOWS: u8 = 0;
const IS_DOWN: u8 = 1;
const CANNOT_LOOK_UP: u8 = 2;

struct Store {
    mode: AtomicU8,
}

#[async_trait]
impl dns::Store for Store {
    async fn put(&self, _bucket: &str) -> anyhow::Result<()> {
        Ok(())
    }

    async fn get_value(&self, _bucket: &str) -> anyhow::Result<Vec<SrvRecord>> {
        match self.mode.load(Ordering::SeqCst) {
            KNOWS => Ok(Vec::new()),
            IS_DOWN => Err(anyhow::anyhow!("the store is down")),
            _ => Err(anyhow::Error::new(dns::DnsError::NotImplemented)),
        }
    }

    async fn delete(&self, _bucket: &str) -> anyhow::Result<()> {
        Ok(())
    }

    async fn list_all(&self) -> anyhow::Result<HashMap<String, Vec<SrvRecord>>> {
        Ok(HashMap::new())
    }

    async fn delete_record(&self, _record: SrvRecord) -> anyhow::Result<()> {
        Ok(())
    }

    async fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn string(&self) -> String {
        "test store".to_string()
    }
}

#[test]
fn deletes_need_the_dns_store_and_copies_into_other_deployments_are_refused() {
    run(async {
        let gw = Gateway::start(Setup::bare()).await;
        let name = gw.bucket_name("federated");
        assert_eq!(Req::put(&name).send(&gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/obj")).body("data").send(&gw).await.status, StatusCode::OK);
        let store = Arc::new(Store { mode: AtomicU8::new(KNOWS) });
        gw.state.cells.cfg.dns_config.svc_set(Some(store.clone()));
        let deleted = Req::delete(&format!("{name}/obj")).send(&gw).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.shown());
        store.mode.store(IS_DOWN, Ordering::SeqCst);
        let refused = Req::delete(&format!("{name}/obj")).send(&gw).await;
        assert_eq!(refused.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", refused.shown());
        store.mode.store(CANNOT_LOOK_UP, Ordering::SeqCst);
        let unsupported = Req::delete(&format!("{name}/obj")).send(&gw).await;
        assert_eq!(unsupported.status, StatusCode::NO_CONTENT, "a store that cannot look a bucket up is no obstacle: {}", unsupported.shown());
        // with federation on, a copy goes only to a bucket of this server
        gw.state.cells.cfg.bucket_federation.store(true, Ordering::SeqCst);
        assert_eq!(Req::put(&format!("{name}/source")).body("copied").send(&gw).await.status, StatusCode::OK);
        let elsewhere = Req::put("a-bucket-of-another-deployment/copy").header("x-amz-copy-source", &format!("/{name}/source")).send(&gw).await;
        assert_eq!(elsewhere.error_code(), "NotImplemented", "{}", elsewhere.shown());
        let here = Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/source")).send(&gw).await;
        assert_eq!(here.status, StatusCode::OK, "{}", here.shown());
        let other = gw.bucket_name("federated-other");
        assert_eq!(Req::put(&other).send(&gw).await.status, StatusCode::OK);
        let across = Req::put(&format!("{other}/copy")).header("x-amz-copy-source", &format!("/{name}/source")).send(&gw).await;
        assert_eq!(across.status, StatusCode::OK, "{}", across.shown());
    });
}
