//! The first erasure set of a running test server with each of its drives behind a [`FaultyDrive`] switchboard: an
//! [`ErasureObjects`] over the same drives, locks and services as the server, whose drives can be made to fail one call at a
//! time, go offline or report themselves as healing.
use crate::faulty_drive::FaultyDrive;
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_pools::ErasureObjects;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::slots;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, new_local_locker, new_ns_lock};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_sysio::disk;
use s3lite_types::cmd::ObjectInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_pools::ErasureObjects;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::slots;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, new_local_locker, new_ns_lock};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_sysio::disk;
use s3lite_types::cmd::ObjectInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_pools::ErasureObjects;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::slots;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, new_local_locker, new_ns_lock};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_sysio::disk;
use s3lite_types::cmd::ObjectInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::support::{TestServer, reader_of};
use std::path::PathBuf;
use std::sync::Arc;

pub struct DriveSet {
    /// The server the set belongs to; its object layer works on the real drives.
    pub server: TestServer,
    /// The set whose drives are the switchboards below.
    pub set: Arc<ErasureObjects>,
    pub drives: Vec<Arc<FaultyDrive>>,
    directories: Vec<PathBuf>,
    slots: Arc<parking_lot::Mutex<Vec<Option<Arc<dyn StorageAPI>>>>>,
}

impl DriveSet {
    /// The set with the buckets `bkt` and `other` made.
    pub async fn start(tag: &str) -> DriveSet {
        let server = TestServer::start(tag).await;
        server.make_bucket("bkt").await;
        server.make_bucket("other").await;
        let base = server.first_set();
        let real = (base.get_disks)();
        let directories = real.iter().map(|disk| PathBuf::from(disk.as_ref().expect("an online drive").endpoint().path.clone())).collect();
        let drives: Vec<Arc<FaultyDrive>> = real.into_iter().map(|disk| FaultyDrive::over(disk.expect("an online drive"))).collect();
        let slots: Arc<parking_lot::Mutex<Vec<Option<Arc<dyn StorageAPI>>>>> = Arc::new(parking_lot::Mutex::new(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect()));
        let mut set = (*base).clone();
        let reading = slots.clone();
        set.get_disks = Arc::new(move || reading.lock().clone());
        DriveSet { server, set: Arc::new(set), drives, directories, slots }
    }

    /// The drive is gone from the set altogether: its slot is empty.
    pub fn vanish(&self, drive: usize) {
        self.slots.lock()[drive] = None;
    }

    /// The set again over the same drives, with the namespace locks of a distributed deployment: taken at one locker.
    pub fn with_distributed_locks(&self) -> Arc<ErasureObjects> {
        let locker: Arc<dyn s3lite_services::internal::dsync::NetLocker> = Arc::new(new_local_locker(self.server.app));
        let mut set = (*self.set).clone();
        set.ns_mutex = new_ns_lock(true);
        set.get_lockers = Arc::new(move || (vec![locker.clone()], "owner".to_string()));
        Arc::new(set)
    }

    /// Stores an object in the set.
    pub async fn put(&self, bucket: &str, object: &str, data: &[u8]) -> Result<ObjectInfo> {
        self.set.put_object(bucket, object, &mut reader_of(data), ObjectOptions::default()).await
    }

    /// The whole body of an object of the set.
    pub async fn read(&self, bucket: &str, object: &str) -> Result<Vec<u8>> {
        let mut reader = self.set.get_object_n_info(ObjectRef::new(bucket, object), None, &http::HeaderMap::new(), ObjectOptions::default()).await?;
        let body = s3lite_rt::io::read_all(&mut reader).await?;
        let _ = reader.close();
        Ok(body)
    }

    /// The directory of a drive.
    pub fn directory(&self, drive: usize) -> &std::path::Path {
        &self.directories[drive]
    }

    /// The system directory of a drive (the volumes of the configuration, the multipart uploads, the temporary files).
    pub fn system_directory(&self, drive: usize) -> PathBuf {
        self.directories[drive].join(self.set.sys().meta())
    }
}
