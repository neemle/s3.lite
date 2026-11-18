//! GetObjectTagging like the old handler: the tags of the version are read (from a replication target when the object is
//! not here but lives there), the caller is authorized with the tags they would see, and the tags are answered sorted by key.
use crate::ctx::Cx;
use crate::tagging::{proxied, Target};
use anyhow::Error;
use s3lite_services::cmd::{
    authorize_versioned_request_with_existing_tags, authorize_versioned_request_with_potential_tags, current_replication_stats,
    GET_OBJECT_TAGGING_API, get_proxy_targets, proxy_get_tagging_to_rep_target, ProxyRequest,
};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags::Tags;
use s3lite_types::cmd::{is_err_object_not_found, is_err_version_not_found};
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3s::dto::{GetObjectTaggingInput, GetObjectTaggingOutput, Tag};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn get_object_tagging(request: S3Request<GetObjectTaggingInput>) -> S3Result<S3Response<GetObjectTaggingOutput>> {
    let i = &request.input;
    let context = Cx::of("GetObjectTagging", &request, &i.bucket, &i.key)?;
    let target = Target::open(context, &i.bucket, &i.key).await?;
    let (tags, from_peer) = target.read_tags().await?;
    target.authorize_tags(&tags).await?;
    let version = target.opts.version_id.clone();
    let out = GetObjectTaggingOutput {
        tag_set: sorted(&tags),
        version_id: (!version.is_empty() && version != NULL_VERSION_ID).then_some(version),
    };
    Ok(if from_peer { proxied(out) } else { S3Response::new(out) })
}

/// Always in sorted order.
fn sorted(tags: &Tags) -> Vec<Tag> {
    let mut list: Vec<Tag> = tags.to_map().into_iter().map(|(k, tag_value)| Tag { key: Some(k), value: Some(tag_value) }).collect();
    list.sort_by(|left, right| left.key.cmp(&right.key));
    list
}

impl Target {
    /// The tags of the version, and whether a replication target answered.
    async fn read_tags(&self) -> S3Result<(Tags, bool)> {
        let context = &self.cx;
        match context.objects.get_object_tags(&context.ctx, &self.bucket, &self.key, self.opts.clone()).await {
            Ok(tags) => Ok((tags.unwrap_or_default(), false)),
            Err(error) => self.tags_elsewhere(&error).await.map(|tags| (tags, true)),
        }
    }

    /// An object that is not here may be on a replication target (its tags answer); every other failure is an error,
    /// refused as AccessDenied first when the caller may not know about the object.
    async fn tags_elsewhere(&self, err: &Error) -> S3Result<Tags> {
        let context = &self.cx;
        if is_err_object_not_found(err) || is_err_version_not_found(err) {
            let targets = get_proxy_targets(context.state, &context.ctx, &self.bucket, &self.key, &self.opts).await;
            if !targets.empty() {
                return self.proxy_get(&targets).await;
            }
        }
        Err(self.unreadable(policy::GET_OBJECT_TAGGING_ACTION, err).await)
    }

    async fn proxy_get(&self, targets: &s3lite_services::admin_types::BucketTargets) -> S3Result<Tags> {
        let (context, action) = (&self.cx, policy::GET_OBJECT_TAGGING_ACTION);
        let allowed = authorize_versioned_request_with_potential_tags(&context.auth(), &context.ctx, &context.head, (action, &self.opts.version_id)).await;
        if allowed != ERR_NONE {
            return Err(context.deny(allowed));
        }
        let stats = current_replication_stats(&context.state.repl);
        stats.inc_proxy(&self.bucket, GET_OBJECT_TAGGING_API, false);
        let (tags, result, code) =
            proxy_get_tagging_to_rep_target(&context.auth(), &ProxyRequest { ctx: &context.ctx, bucket: &self.bucket, object: &self.key, options: &self.opts, targets }, &context.head, action).await;
        if code != ERR_NONE {
            return Err(context.deny(code));
        }
        match (tags, result.err) {
            (Some(tags), None) => Ok(tags), // overlay of the tags of the peer site
            (_, failure) => {
                stats.inc_proxy(&self.bucket, GET_OBJECT_TAGGING_API, true);
                Err(match failure {
                    Some(error) => context.fail(error.as_ref()),
                    None => context.fail(&Error::msg("tags of the peer site unavailable")),
                })
            }
        }
    }

    async fn authorize_tags(&self, tags: &Tags) -> S3Result<()> {
        let (context, version) = (&self.cx, &self.opts.version_id);
        match authorize_versioned_request_with_existing_tags(&context.auth(), &context.ctx, &context.head, (policy::GET_OBJECT_TAGGING_ACTION, version), &tags.string()).await {
            ERR_NONE => Ok(()),
            code => Err(context.deny(code)),
        }
    }
}
