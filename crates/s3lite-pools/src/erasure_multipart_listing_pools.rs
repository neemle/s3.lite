use s3lite_service_core::prelude::Result;
use base64::Engine as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_ctx::Ctx;

use crate::erasure_server_pool::ErasureServerPools;
use s3lite_multipart::erasure_multipart::ErasureObjectsErasureMultipart4;
use s3lite_multipart::erasure_multipart_listing::scan_stored_multipart_uploads;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_ports::ports::object::ListUploadsArgs;
use s3lite_s3client::pkg::set;
use s3lite_types::cmd::MultipartInfo;
use s3lite_types::reloc::misc::MAX_UPLOADS_LIST;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;


impl ErasureServerPools {
    // listStoredMultipartUploads returns the open uploads of the bucket that are on the drives of every set of every
    // pool: the persistent view, which does not depend on what this process has seen since it started.
    pub async fn list_stored_multipart_uploads(&self, ctx: &Ctx, bucket: &str) -> Result<Vec<MultipartInfo>> {
        let mut sets: Vec<(i64, i64, &ErasureObjects)> = Vec::new();
        for (pool_index, pool) in self.server_pools.iter().enumerate() {
            for (set_index, set) in pool.sets.iter().enumerate() {
                sets.push((pool_index as i64, set_index as i64, &**set));
            }
        }
        scan_stored_multipart_uploads(&self.deps.scanner.multipart_scan_slots, ctx, bucket, &sets).await
    }

    // listKeyMultipartUploads asks the hashed set of the key the prefix names (as a whole) for its uploads. The scan
    // lists only uploads that carry an identity record; this lookup also finds the ones written without it.
    pub async fn list_key_multipart_uploads(&self, bucket: &str, key: &str) -> Result<Vec<MultipartInfo>> {
        let mut found: Vec<MultipartInfo> = Vec::new();
        for pool in self.server_pools.iter() {
            let listed = pool.get_hashed_set(key).list_multipart_uploads_exact(ListUploadsArgs { bucket, prefix: key, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: MAX_UPLOADS_LIST as i32 }).await?;
            found.extend(listed.uploads);
        }
        Ok(found)
    }
}
