//! GetObjectTagging like the old handler: the tags of the version are read (from a replication target when the object is
//! not here but lives there), the caller is authorized with the tags they would see, and the tags are answered sorted by key.
use crate::ctx::Cx;
use crate::tagging::{proxied, Target};
use anyhow::Error;
use s3lite_services::cmd::{
    authorizeVersionedRequestWithExistingTags, authorizeVersionedRequestWithPotentialTags, currentReplicationStats,
    getObjectTaggingAPI, getProxyTargets, proxyGetTaggingToRepTarget,
};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags::Tags;
use s3lite_types::cmd::{isErrObjectNotFound, isErrVersionNotFound};
use s3lite_types::reloc::api_errors::ErrNone;
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3s::dto::{GetObjectTaggingInput, GetObjectTaggingOutput, Tag};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn get_object_tagging(req: S3Request<GetObjectTaggingInput>) -> S3Result<S3Response<GetObjectTaggingOutput>> {
    let i = &req.input;
    let cx = Cx::of("GetObjectTagging", &req, &i.bucket, &i.key)?;
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let (tags, from_peer) = target.read_tags().await?;
    target.authorize_tags(&tags).await?;
    let version = target.opts.VersionID.clone();
    let out = GetObjectTaggingOutput {
        tag_set: sorted(&tags),
        version_id: (!version.is_empty() && version != nullVersionID).then_some(version),
    };
    Ok(if from_peer { proxied(out) } else { S3Response::new(out) })
}

/// Always in sorted order.
fn sorted(tags: &Tags) -> Vec<Tag> {
    let mut list: Vec<Tag> = tags.ToMap().into_iter().map(|(k, v)| Tag { key: Some(k), value: Some(v) }).collect();
    list.sort_by(|a, b| a.key.cmp(&b.key));
    list
}

impl Target {
    /// The tags of the version, and whether a replication target answered.
    async fn read_tags(&self) -> S3Result<(Tags, bool)> {
        let cx = &self.cx;
        match cx.objects.GetObjectTags(&cx.ctx, &self.bucket, &self.key, self.opts.clone()).await {
            Ok(tags) => Ok((tags.unwrap_or_default(), false)),
            Err(err) => self.tags_elsewhere(&err).await.map(|tags| (tags, true)),
        }
    }

    /// An object that is not here may be on a replication target (its tags answer); every other failure is an error,
    /// refused as AccessDenied first when the caller may not know about the object.
    async fn tags_elsewhere(&self, err: &Error) -> S3Result<Tags> {
        let cx = &self.cx;
        if isErrObjectNotFound(err) || isErrVersionNotFound(err) {
            let targets = getProxyTargets(cx.state, &cx.ctx, &self.bucket, &self.key, &self.opts).await;
            if !targets.Empty() {
                return self.proxy_get(&targets).await;
            }
        }
        Err(self.unreadable(policy::GetObjectTaggingAction, err).await)
    }

    async fn proxy_get(&self, targets: &s3lite_services::admin_types::BucketTargets) -> S3Result<Tags> {
        let (cx, action) = (&self.cx, policy::GetObjectTaggingAction);
        let allowed = authorizeVersionedRequestWithPotentialTags(&cx.auth(), &cx.ctx, &cx.head, (action, &self.opts.VersionID)).await;
        if allowed != ErrNone {
            return Err(cx.deny(allowed));
        }
        let stats = currentReplicationStats(&cx.state.repl);
        stats.incProxy(&self.bucket, getObjectTaggingAPI, false);
        let (tags, result, code) =
            proxyGetTaggingToRepTarget(&cx.auth(), &cx.ctx, &self.bucket, &self.key, &self.opts, targets, &cx.head, action).await;
        if code != ErrNone {
            return Err(cx.deny(code));
        }
        match (tags, result.Err) {
            (Some(tags), None) => Ok(tags), // overlay of the tags of the peer site
            (_, failure) => {
                stats.incProxy(&self.bucket, getObjectTaggingAPI, true);
                Err(match failure {
                    Some(e) => cx.fail(e.as_ref()),
                    None => cx.fail(&Error::msg("tags of the peer site unavailable")),
                })
            }
        }
    }

    async fn authorize_tags(&self, tags: &Tags) -> S3Result<()> {
        let (cx, version) = (&self.cx, &self.opts.VersionID);
        match authorizeVersionedRequestWithExistingTags(&cx.auth(), &cx.ctx, &cx.head, (policy::GetObjectTaggingAction, version), &tags.String()).await {
            ErrNone => Ok(()),
            code => Err(cx.deny(code)),
        }
    }
}
