//! The first erasure set of a running test server with each of its drives behind a [`FaultyDrive`] switchboard: an
//! [`ErasureObjects`] over the same drives, locks and services as the server, whose drives can be made to fail one call at a
//! time, go offline or report themselves as healing.
use crate::faulty_drive::FaultyDrive;
use crate::prelude::*;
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
        let handles: Vec<Option<Arc<dyn StorageAPI>>> = drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect();
        let mut set = (*base).clone();
        set.get_disks = Arc::new(move || handles.clone());
        DriveSet { server, set: Arc::new(set), drives, directories }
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
