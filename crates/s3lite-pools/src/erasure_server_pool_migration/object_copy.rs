use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::hash;
use crate::erasure_server_pool_migration::context_migration::migration_object_metadata;

// ObjectCopy copies one version, which a data movement reads from its source pool, into the pools that stay.
pub struct ObjectCopy<'a> {
    pub pools: &'a ErasureServerPools,
    pub ctx: &'a Ctx,
    pub bucket: &'a str,
    pub source_pool: usize,
    pub object_info: &'a ObjectInfo,
    // The data movement that the errors name.
    pub label: &'static str,
    // Whether the checksums of the uploaded parts are kept.
    pub part_checksums: bool,
}

impl ObjectCopy<'_> {
pub async fn run(&self, source: &mut GetObjectReader) -> Result<()> {
        let actual_size = self.object_info.get_actual_size()?;
        if self.object_info.is_multipart() {
            return self.copy_multipart(source).await;
        }
        self.copy_single(source, actual_size).await
    }

fn wrapped(&self, call: &str, error: Error) -> Error {
        let message = format!("{}: {call} {error}", self.label);
        error.context(message)
    }

// The reader of the source that holds the size to the stream. hash::new_reader refuses a digest that is not hex, and an
    // option that contradicts a source that is already a hash reader; the options here carry no digest (the empty one
    // decodes) and the source is a RebalanceSrcReader, which keeps the default take_hash_reader that answers none, so
    // the reader is always made.
    fn hash_reader(&self, source: &mut GetObjectReader, limit: i64, size: i64, actual_size: i64) -> Arc<hash::Reader> {
        let made = hash::new_reader(self.ctx, Box::new(RebalanceSrcReader::new(source, limit)), hash::Options { size, actual_size, ..Default::default() });
        Arc::new(made.expect("a source that is not a hash reader, and no digest to decode, make a hash reader"))
    }

async fn copy_multipart(&self, source: &mut GetObjectReader) -> Result<()> {
        let info = self.object_info;
        // Completion repeats this check under the object write lock.
        self.pools.check_data_movement_copies(self.ctx, self.bucket, &encode_dir_object(&info.name), ObjectOptions {
            version_id: info.version_id.clone(), m_time: info.mod_time, src_pool_idx: self.source_pool as i32,
            ..Default::default()
        }).await?;
        let upload = self.pools.new_multipart_upload(self.ctx, self.bucket, &info.name, ObjectOptions {
            version_id: info.version_id.clone(),
            user_defined: migration_object_metadata(info),
            no_audit_log: true,
            data_movement: true,
            src_pool_idx: self.source_pool as i32,
            ..Default::default()
        }).await.map_err(|error| self.wrapped("NewMultipartUpload()", error))?;
        let uploaded = self.upload_parts(source, &upload.upload_id).await;
        let _ = self.pools.abort_multipart_upload(self.ctx, UploadRef::new(self.bucket, &info.name, &upload.upload_id), ObjectOptions { no_audit_log: true, ..Default::default() }).await;
        uploaded
    }

async fn upload_parts(&self, source: &mut GetObjectReader, upload_id: &str) -> Result<()> {
        let info = self.object_info;
        let mut parts: Vec<CompletePart> = Vec::with_capacity(info.parts.len());
        for part in &info.parts {
            parts.push(self.upload_part(source, upload_id, part).await?);
        }
        let options = ObjectOptions {
            version_id: info.version_id.clone(),
            src_pool_idx: self.source_pool as i32,
            data_movement: true,
            m_time: info.mod_time,
            no_audit_log: true,
            ..Default::default()
        };
        match self.pools.complete_multipart_upload(self.ctx, UploadRef::new(self.bucket, &info.name, upload_id), parts, options).await {
            Err(error) => Err(self.wrapped("CompleteMultipartUpload()", error)),
            Ok(_) => Ok(()),
        }
    }

async fn upload_part(&self, source: &mut GetObjectReader, upload_id: &str, part: &ObjectPartInfo) -> Result<CompletePart> {
        let hash_reader = self.hash_reader(source, part.size, part.size, part.actual_size);
        let part_index = part.index.clone();
        let options = ObjectOptions {
            preserve_e_tag: part.e_tag.clone(), // Preserve original ETag to ensure same metadata.
            index_cb: Some(Arc::new(move || {
                part_index.clone() // Preserve part Index to ensure decompression works.
            })),
            no_audit_log: true,
            ..Default::default()
        };
        let part_ref = PartRef { upload: UploadRef::new(self.bucket, &self.object_info.name, upload_id), part_id: part.number as i32 };
        let uploaded = self.pools.put_object_part(self.ctx, part_ref, &mut new_put_obj_reader(hash_reader), options).await.map_err(|error| self.wrapped("PutObjectPart()", error))?;
        Ok(self.complete_part(uploaded))
    }

fn complete_part(&self, uploaded: PartInfo) -> CompletePart {
        if !self.part_checksums {
            return CompletePart { e_tag: uploaded.e_tag, part_number: uploaded.part_number, ..Default::default() };
        }
        CompletePart {
            e_tag: uploaded.e_tag,
            part_number: uploaded.part_number,
            checksum_crc32: uploaded.checksum_crc32,
            checksum_crc32_c: uploaded.checksum_crc32_c,
            checksum_sha256: uploaded.checksum_sha256,
            checksum_sha1: uploaded.checksum_sha1,
            ..Default::default()
        }
    }

async fn copy_single(&self, source: &mut GetObjectReader, actual_size: i64) -> Result<()> {
        let info = self.object_info;
        let hash_reader = self.hash_reader(source, -1, info.size, actual_size);
        let index = info.parts[0].index.clone();
        let result = self.pools.put_object(self.ctx, ObjectRef::new(self.bucket, &info.name), &mut new_put_obj_reader(hash_reader), ObjectOptions {
            data_movement: true,
            src_pool_idx: self.source_pool as i32,
            version_id: info.version_id.clone(),
            m_time: info.mod_time,
            user_defined: migration_object_metadata(info),
            preserve_e_tag: info.e_tag.clone(), // Preserve original ETag to ensure same metadata.
            index_cb: Some(Arc::new(move || {
                index.clone() // Preserve part Index to ensure decompression works.
            })),
            no_audit_log: true,
            ..Default::default()
        }).await;
        match result {
            Err(error) => Err(self.wrapped("PutObject()", error)),
            Ok(_) => Ok(()),
        }
    }
}
