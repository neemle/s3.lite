//! A site that keeps its bucket names in a DNS store: the delete of a bucket for a peer takes the name out first, and gives it
//! back when the bucket cannot be deleted.
use crate::fixture::{Linked, linked, make_bucket, system};
use async_trait::async_trait;
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_services::internal::config::dns::{SrvRecord, Store};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Default)]
struct FakeDns {
    refuse_delete: AtomicBool,
    refuse_put: AtomicBool,
    puts: AtomicUsize,
    deletes: AtomicUsize,
}

#[async_trait]
impl Store for FakeDns {
    async fn put(&self, _bucket: &str) -> anyhow::Result<()> {
        self.puts.fetch_add(1, Ordering::SeqCst);
        if self.refuse_put.load(Ordering::SeqCst) { Err(anyhow::anyhow!("the DNS refuses the name")) } else { Ok(()) }
    }

    async fn get_value(&self, _bucket: &str) -> anyhow::Result<Vec<SrvRecord>> {
        Ok(Vec::new())
    }

    async fn delete(&self, _bucket: &str) -> anyhow::Result<()> {
        self.deletes.fetch_add(1, Ordering::SeqCst);
        if self.refuse_delete.load(Ordering::SeqCst) { Err(anyhow::anyhow!("the DNS keeps the name")) } else { Ok(()) }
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
        "fake dns".to_string()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_name_is_taken_out_of_the_dns_and_given_back_when_the_bucket_stays() {
    let Linked { first, second, .. } = linked("cov-dns").await;
    let dns = Arc::new(FakeDns::default());
    second.server.app.cells.cfg.dns_config.svc_set(Some(dns.clone()));
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    second.server.put_object("photos", "kept", b"data").await;
    let sys = system(&second);
    assert!(sys.peer_bucket_delete_handler("photos", DeleteBucketOptions::default()).await.is_err(), "the bucket is not empty");
    assert_eq!(dns.puts.load(Ordering::SeqCst), 1, "the name was given back");
    dns.refuse_put.store(true, Ordering::SeqCst);
    assert!(sys.peer_bucket_delete_handler("photos", DeleteBucketOptions::default()).await.is_err());
    dns.refuse_delete.store(true, Ordering::SeqCst);
    assert!(sys.peer_bucket_delete_handler("photos", DeleteBucketOptions::default()).await.is_err(), "the DNS keeps the name");
    dns.refuse_delete.store(false, Ordering::SeqCst);
    sys.peer_bucket_delete_handler("photos", DeleteBucketOptions { force: true, ..Default::default() }).await.expect("deleted with its objects");
    assert!(dns.deletes.load(Ordering::SeqCst) >= 3);
}
