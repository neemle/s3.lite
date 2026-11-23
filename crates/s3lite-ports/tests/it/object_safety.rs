//! Compile-time contract: every port that is used as a trait object in the root crate stays object safe and
//! `Send + Sync`, and the facade re-exports name the traits of their owner crates (so an implementer written against the
//! old path and one written against the owner crate are the same trait).
use crate::common::{FakeIamStore, FakeObjectLayer, FakeRWLocker, FakeStorage, FakeWarmBackend};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::cmd::iam_cache::IamMappingLoader;
use s3lite_ports::ports::iam::{IAMStorageAPI, IamConfigWatcher};
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use std::sync::Arc;

fn assert_send_sync<T: ?Sized + Send + Sync>() {}

// `Arc<dyn Trait + Send + Sync>` and `Box<dyn Trait>` are the shapes the root crate uses; naming them is the assertion.
#[allow(dead_code)]
struct TraitObjects {
    object_layer: Option<Arc<dyn ObjectLayer>>,
    object_layer_sync: Option<Arc<dyn ObjectLayer + Send + Sync>>,
    storage: Option<Arc<dyn StorageAPI>>,
    storage_sync: Option<Arc<dyn StorageAPI + Send + Sync>>,
    rw_locker: Option<Arc<dyn RWLocker>>,
    net_locker: Option<Arc<dyn NetLocker>>,
    iam_store: Option<Arc<dyn IAMStorageAPI>>,
    iam_watcher: Option<Arc<dyn IamConfigWatcher>>,
    warm_backend: Option<Box<dyn WarmBackend>>,
    warm_backend_arc: Option<Arc<dyn WarmBackend + Send + Sync>>,
    mapping_loader: Option<Box<dyn IamMappingLoader>>,
}

#[test]
fn ports_are_object_safe_and_thread_safe() {
    assert_send_sync::<dyn ObjectLayer>();
    assert_send_sync::<dyn StorageAPI>();
    assert_send_sync::<dyn RWLocker>();
    assert_send_sync::<dyn NetLocker>();
    assert_send_sync::<dyn IAMStorageAPI>();
    assert_send_sync::<dyn IamConfigWatcher>();
    assert_send_sync::<dyn WarmBackend>();
    assert_send_sync::<dyn IamMappingLoader>();
    let none = TraitObjects {
        object_layer: None,
        object_layer_sync: None,
        storage: None,
        storage_sync: None,
        rw_locker: None,
        net_locker: None,
        iam_store: None,
        iam_watcher: None,
        warm_backend: None,
        warm_backend_arc: None,
        mapping_loader: None,
    };
    assert!(none.object_layer.is_none() && none.warm_backend.is_none());
}

#[test]
fn the_fakes_coerce_to_the_trait_objects_the_root_crate_uses() {
    let ol: Arc<dyn ObjectLayer> = Arc::new(FakeObjectLayer::default());
    let state: Arc<dyn StorageAPI> = Arc::new(FakeStorage::new("d"));
    let lk: Arc<dyn RWLocker> = Arc::new(FakeRWLocker::default());
    let iam: Arc<dyn IAMStorageAPI> = Arc::new(FakeIamStore::new());
    let wb: Box<dyn WarmBackend> = Box::new(FakeWarmBackend::default());
    // an Arc<dyn ObjectLayer> is itself an ObjectLayer (forwarding impl), so generic code accepts both
    fn takes_layer<L: ObjectLayer + ?Sized>(layer: &L) -> bool {
        layer.legacy()
    }
    assert!(takes_layer(&ol));
    assert!(takes_layer(&*ol));
    assert_eq!(state.string(), "d");
    drop((lk, iam, wb));
}

#[test]
fn facade_traits_are_the_traits_of_their_owner_crates() {
    // the ports re-exports must be the very same traits: a type implementing the owner's trait is accepted
    fn needs_owner_net_locker<T: s3lite_dsync::NetLocker + ?Sized>() {}
    fn needs_port_net_locker<T: NetLocker + ?Sized>() {}
    needs_owner_net_locker::<dyn NetLocker>();
    needs_port_net_locker::<dyn s3lite_dsync::NetLocker>();
    fn needs_owner_event_target<T: s3lite_notify::internal::event::EventTarget + ?Sized>() {}
    needs_owner_event_target::<dyn s3lite_ports::ports::events::EventTarget>();
    fn needs_owner_log_sink<T: s3lite_logger::internal::logger::LogSink + ?Sized>() {}
    needs_owner_log_sink::<dyn s3lite_ports::ports::logging::LogSink>();
    fn needs_owner_dns_store<T: s3lite_etcd::internal::config::dns::Store + ?Sized>() {}
    needs_owner_dns_store::<dyn s3lite_ports::ports::dns::DnsStore>();
}
