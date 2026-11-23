use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::equals;
use crate::s3_client::pkg::tags;
use crate::admin_types;
use crate::bucket_replication::head_attempt::HeadAttempt;
use crate::bucket_replication::tagging_proxy_target::TaggingProxyTarget;

/// A read of an object, or of its tags, from the targets of an active-active replication, for an object that this node
/// does not have.
pub struct ProxyRequest<'a> {
    pub ctx: &'a Ctx,
    pub bucket: &'a str,
    pub object: &'a str,
    pub options: &'a ObjectOptions,
    pub targets: &'a admin_types::BucketTargets,
}

impl ProxyRequest<'_> {
    /// Whether the request itself was proxied from another site (a header set by it): it is not proxied again.
    pub(super) fn is_proxied(&self) -> bool {
        self.options.proxy_request || self.options.proxy_header_set
    }

    /// The client of a target that may be read: it is online and proxying is not disabled on it.
    fn client_of(&self, replication: &ReplState, arn: &str) -> Option<Arc<TargetClient>> {
        let client = replication.targets().get_remote_target_client(self.bucket, arn)?;
        if replication.bucket_target_sys.is_offline(&client.endpoint_url()) || client.disable_proxy {
            return None;
        }
        Some(client)
    }

    pub fn get_options(&self, range: Option<&HTTPRangeSpec>) -> Result<s3c::GetObjectOptions> {
        let mut options = s3c::GetObjectOptions {
            version_id: self.options.version_id.clone(),
            server_side_encryption: self.options.server_side_encryption.clone(),
            internal: s3c::AdvancedGetOptions {
                replication_proxy_request: "true".to_string(),
                ..Default::default()
            },
            part_number: self.options.part_number,
            ..Default::default()
        };
        // get correct offsets for encrypted object
        if let Some(range) = range {
            options.set(xhttp::RANGE, &Some(range.clone()).to_header()?);
        }
        Ok(options)
    }

    fn head_options(&self, range: Option<&HTTPRangeSpec>) -> Option<s3c::GetObjectOptions> {
        let mut options = self.get_options(range).inspect_err(|error| {
            repl_log_if(self.ctx, anyhow!("invalid range header for {}/{}({}) - {}", self.bucket, self.object, self.options.version_id, error), &[]);
        }).ok()?;
        options.set(xhttp::AMZ_TAG_DIRECTIVE, ACCESS_DIRECTIVE);
        Some(options)
    }

    pub(super) async fn attempt(&self, replication: &ReplState, target: &admin_types::BucketTarget, range: Option<&HTTPRangeSpec>) -> HeadAttempt {
        let Some(client) = self.client_of(replication, &target.arn) else {
            return HeadAttempt::Skipped;
        };
        let Some(options) = self.head_options(range) else {
            return HeadAttempt::Skipped;
        };
        match client.stat_object(self.ctx, &target.target_bucket, self.object, options).await {
            Ok(stat) => HeadAttempt::Found(client, self.object_info_of(&stat)),
            Err(error) if is_err_invalid_range(&object_err_view(&error, &[self.bucket, self.object])) => HeadAttempt::InvalidRange(Arc::new(error)),
            Err(error) => HeadAttempt::Failed(Arc::new(error)),
        }
    }

    fn object_info_of(&self, stat: &s3c::ObjectInfo) -> ObjectInfo {
        let tags = tags::map_to_object_tags(&stat.user_tags).ok();
        let mut info = ObjectInfo {
            bucket: self.bucket.to_string(),
            name: self.object.to_string(),
            mod_time: stat.last_modified,
            size: stat.size,
            e_tag: stat.e_tag.clone(),
            version_id: stat.version_id.clone(),
            is_latest: stat.is_latest,
            delete_marker: stat.is_delete_marker,
            content_type: stat.content_type.clone(),
            expires: stat.expires,
            storage_class: stat.storage_class.clone(),
            replication_status_internal: stat.replication_status.clone(),
            user_tags: tags.map_or_default(|tags| tags.string()),
            replication_status: replication::StatusType(stat.replication_status.clone()),
            ..Default::default()
        };
        info.user_defined = stat.metadata.iter()
            .filter(|(key, _)| !equals(key, &[xhttp::AMZ_TAG_COUNT, xhttp::AMZ_OBJECT_TAGGING]))
            .map(|(key, value)| (key.clone(), value[0].clone()))
            .collect();
        let content_encoding = info.user_defined.get(xhttp::CONTENT_ENCODING).or_else(|| info.user_defined.get(&xhttp::CONTENT_ENCODING.to_lowercase())).cloned();
        if let Some(content_encoding) = content_encoding {
            info.content_encoding = content_encoding;
        }
        info
    }
}

impl ProxyRequest<'_> {
    pub(super) async fn write_tags(&self, target: &TaggingProxyTarget, tags: Option<&tags::Tags>) -> Option<Error> {
        let client = &target.client;
        let version_id = self.options.version_id.clone();
        let internal = s3c::AdvancedObjectTaggingOptions { replication_proxy_request: "true".to_string(), ..Default::default() };
        match tags {
            Some(tags) => client.put_object_tagging(self.ctx, s3lite_s3client::ObjectRef::new(&client.bucket, self.object), tags, s3c::PutObjectTaggingOptions { version_id, internal, ..Default::default() }).await.err(),
            None => client.remove_object_tagging(self.ctx, &client.bucket, self.object, s3c::RemoveObjectTaggingOptions { version_id, internal, ..Default::default() }).await.err(),
        }
    }
}
