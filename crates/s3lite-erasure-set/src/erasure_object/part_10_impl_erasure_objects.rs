use s3lite_service_core::cmd::ErasureObjects;
use s3lite_types::cmd::FileInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::Result;
use s3lite_types::cmd::new_file_info;
use s3lite_erasure::cmd::shuffle_disks_and_parts_metadata;
use s3lite_types::cmd::to_object_err;
use s3lite_erasure::cmd::write_unique_file_info;
use crate::internal::http as xhttp;

impl ErasureObjects {

    // DecomTieredObject - moves tiered object to another pool during decommissioning.
    pub async fn decom_tiered_object(&self, bucket: &str, object: &str, mut file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        // No metadata is set, allocate a new one. (UserDefined is a plain HashMap; nil check is a no-op)
        // overlay Erasure info for this set of disks
        let storage_disks = self.get_disks();
        // Get parity and data drive count based on storage class metadata
        let mut parity_drives = self.deps.cfg.storage_class.read().get_parity_for_sc(&options.user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default());
        if parity_drives < 0 {
            parity_drives = self.default_parity_count as i32;
        }
        let data_drives = storage_disks.len() as i32 - parity_drives;

        // we now know the number of blocks this object needs for data and parity.
        // writeQuorum is dataBlocks + 1
        let mut write_quorum = data_drives;
        if data_drives == parity_drives {
            write_quorum += 1;
        }

        // Initialize parts metadata
        let mut parts_metadata: Vec<FileInfo> = vec![FileInfo::default(); storage_disks.len()];

        let fi2 = new_file_info(&path_join(&[bucket, object]), data_drives as isize, parity_drives as isize);
        file_info.erasure = fi2.erasure.clone();
        // Initialize erasure metadata.
        for index in 0..parts_metadata.len() {
            parts_metadata[index] = file_info.clone();
            parts_metadata[index].erasure.index = index + 1;
        }

        // Order disks according to erasure distribution
        let (online_disks, pm) = shuffle_disks_and_parts_metadata(&storage_disks, &parts_metadata, &file_info);
        parts_metadata = pm;

        let (_, werr) = write_unique_file_info(&GLOBAL_CONTEXT, &online_disks, MetaTarget { origbucket: "", bucket: bucket, prefix: object, quorum: write_quorum as i64 }, &parts_metadata).await;
        if let Some(error) = werr {
            return Err(to_object_err(error, &[bucket, object]));
        }

        Ok(())
    }
}
