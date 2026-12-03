use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::replication::{
    OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP, OBJECT_LOCK_RETENTION_TIMESTAMP,
};
use crate::bucket_replication::replication_replicate::get_copy_obj_metadata;

/// The metadata-only update of a replica that holds the data of the version already: the replica is copied
/// over itself with the metadata of the source.
pub struct MetadataCopy<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) info: &'a ReplicateObjectInfo,
    pub(super) target: &'a TargetClient,
    pub(super) source: &'a ObjectInfo,
}

impl<'a> MetadataCopy<'a> {
    pub fn new(ctx: &'a Ctx, info: &'a ReplicateObjectInfo, target: &'a TargetClient, source: &'a ObjectInfo) -> Self {
        Self { ctx, info, target, source }
    }

    pub async fn run(&self) -> Result<()> {
        let options = self.options().inspect_err(|error| {
            repl_log_if(self.ctx, anyhow!("invalid tagging timestamp for object {}/{}({}): {}", self.info.bucket, self.info.name, self.source.version_id, error), &[]);
        })?;
        // use core client to avoid doing multipart on PUT
        let core = s3c::Core { client: self.target.client.clone() };
        let (source, destination) = (s3lite_s3client::ObjectRef::new(&self.target.bucket, &self.info.name), s3lite_s3client::ObjectRef::new(&self.target.bucket, &self.info.name));
        core.copy_object(self.ctx, source, destination, options).await.map(drop).inspect_err(|error| {
            repl_log_if(self.ctx, anyhow!("unable to replicate metadata for object {}/{}({}) to target {}: {}", self.info.bucket, self.source.name, self.source.version_id, self.target.endpoint_url(), error), &[]);
        })
    }

    /// replicate metadata for object tagging/copy with metadata replacement
    pub(super) fn options(&self) -> Result<s3lite_s3client::CopyObjectOptions> {
        let source = self.source;
        let source_options = s3c::CopySrcOptions { version_id: source.version_id.clone() };
        let destination = self.destination_options()?;
        Ok(s3lite_s3client::CopyObjectOptions { metadata: get_copy_obj_metadata(source, &self.target.storage_class), source: source_options, destination })
    }

    fn destination_options(&self) -> Result<s3c::PutObjectOptions> {
        let source = self.source;
        let mut destination = s3c::PutObjectOptions {
            internal: s3c::AdvancedPutOptions {
                source_version_id: source.version_id.clone(),
                replication_request: true, // always set this to distinguish between a mirroring client replication and serverside
                ..Default::default()
            },
            ..Default::default()
        };
        // default timestamps to ModTime unless present in metadata
        let headers = CaseInsensitiveMap(&source.user_defined);
        if headers.lookup(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD).1 {
            destination.internal.legalhold_timestamp = source.mod_time;
        }
        if headers.lookup(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE).1 {
            destination.internal.retention_timestamp = source.mod_time;
        }
        destination.internal.tagging_timestamp = replication_tagging_timestamp(source)?;
        if let (text, true) = headers.lookup(&format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}"))
            && let Ok(ondisk_timestamp) = parse_rfc3339_nano(&text) {
                destination.internal.retention_timestamp = ondisk_timestamp;
            }
        if let (text, true) = headers.lookup(&format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}"))
            && let Ok(ondisk_timestamp) = parse_rfc3339_nano(&text) {
                destination.internal.legalhold_timestamp = ondisk_timestamp;
            }
        Ok(destination)
    }
}
#[cfg(test)]
mod tests;
