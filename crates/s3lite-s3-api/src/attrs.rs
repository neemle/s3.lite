//! GetObjectAttributes, step by step like the old `getObjectAttributesHandler`: the options and the requested attributes
//! are validated, the caller is authorized for the attribute action and the read action with the stored tags, then the
//! requested attributes (checksum, ETag, size, storage class, parts) are reported.
use crate::convert::{etag, ts};
use crate::ctx::Cx;
use crate::errors::{from_api, from_code};
use crate::precond;
use crate::read::{access_event, trust_replication_of};
use crate::reply::Sink;
use anyhow::Error;
use s3lite_http::internal::http as xhttp;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{
    authorizeBucketRequestWith, authorizeRequestWith, authorizeRequestWithExistingTagsWith,
    authorizeRequestWithUnreadTags, filterStorageClass, getOpts, isReplicaTrusted, sendEventTo, toAPIError,
    AuthCtx, DecryptObjectInfo, ObjectInfoMetaCrypt,
};
use s3lite_services::internal::crypto::Type;
use s3lite_types::reloc::api_shapes::maxPartsList;
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_services::sio;
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use s3lite_types::reloc::api_errors::{
    ErrAccessDenied, ErrInvalidAttributeName, ErrInvalidMaxParts, ErrInvalidPartNumberMarker, ErrNone, TamperError,
};
use s3s::dto::{
    Checksum, ChecksumType, GetObjectAttributesInput, GetObjectAttributesOutput, GetObjectAttributesParts, ObjectAttributes,
    ObjectPart, StorageClass,
};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::collections::{HashMap, HashSet};

const KNOWN: [&str; 5] = [
    ObjectAttributes::CHECKSUM,
    ObjectAttributes::ETAG,
    ObjectAttributes::OBJECT_PARTS,
    ObjectAttributes::OBJECT_SIZE,
    ObjectAttributes::STORAGE_CLASS,
];

pub(crate) async fn get_object_attributes(
    req: S3Request<GetObjectAttributesInput>,
) -> S3Result<S3Response<GetObjectAttributesOutput>> {
    let i = &req.input;
    let mut cx = Cx::of("GetObjectAttributes", &req, &i.bucket, &i.key)?;
    let (mut opts, wanted) = attribute_options(&cx, i).await?;
    let actions = actions_for(&opts.VersionID);
    let auth = AuthCtx::of(cx.state);
    authenticate(&cx, &auth, actions[0].clone()).await?;
    opts.ReplicationRequest = trust_replication_of(&mut cx, &i.bucket, &i.key).await;
    let (mut oi, err) = stat(&cx, i, &opts).await;
    authorize_all(&cx, &auth, &actions, (&oi, err.as_ref())).await?;
    if let Some(e) = err {
        return Err(refuse(&cx, &auth, &e).await);
    }
    check_object(&cx, i, &mut oi, &opts).await?;
    describe(&cx, i, (oi, opts, wanted)).await
}

/// The options of the object layer plus the validated paging and attribute list of the request.
async fn attribute_options(cx: &Cx, i: &GetObjectAttributesInput) -> S3Result<(ObjectOptions, HashSet<String>)> {
    let mut opts = getOpts(&cx.state.buckets, &cx.ctx, &cx.head, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    opts.MaxParts = i.max_parts.unwrap_or(0);
    if opts.MaxParts < 0 {
        return Err(cx.deny(ErrInvalidMaxParts));
    }
    if opts.MaxParts == 0 {
        opts.MaxParts = maxPartsList as i32;
    }
    opts.PartNumberMarker = i.part_number_marker.unwrap_or(0);
    if opts.PartNumberMarker < 0 {
        return Err(cx.deny(ErrInvalidPartNumberMarker));
    }
    // SDKs send the list as one comma-joined header; s3s keeps one element per header line.
    let wanted: HashSet<String> =
        i.object_attributes.iter().flat_map(|a| a.as_str().split(',')).map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    if wanted.is_empty() || wanted.iter().any(|a| !KNOWN.contains(&a.as_str())) {
        return Err(cx.deny(ErrInvalidAttributeName));
    }
    opts.ObjectAttributes = wanted.clone();
    Ok((opts, wanted))
}

/// The attribute action and the read action, for the version when the request names one.
fn actions_for(version_id: &str) -> [policy::Action; 2] {
    if version_id.is_empty() {
        [policy::GetObjectAttributesAction, policy::GetObjectAction]
    } else {
        [policy::GetObjectVersionAttributesAction, policy::GetObjectVersionAction]
    }
}

async fn authenticate(cx: &Cx, auth: &AuthCtx<'_>, action: policy::Action) -> S3Result<()> {
    match authorizeRequestWith(auth, &cx.ctx, &cx.head, action).await {
        ErrNone => Ok(()),
        code => Err(cx.deny(code)),
    }
}

async fn stat(cx: &Cx, i: &GetObjectAttributesInput, opts: &ObjectOptions) -> (ObjectInfo, Option<Error>) {
    match cx.objects.GetObjectInfo(&cx.ctx, &i.bucket, &i.key, opts.clone()).await {
        Ok(oi) => (oi, None),
        Err(e) => (s3lite_types::cmd::objectInfoOfErr(&e).unwrap_or_default(), Some(e)),
    }
}

/// Both actions are authorized with the stored tags: authorizing first with empty tags would reject conditional Allows
/// and miss conditional Denies.
async fn authorize_all(cx: &Cx, auth: &AuthCtx<'_>, actions: &[policy::Action; 2], read: (&ObjectInfo, Option<&Error>)) -> S3Result<()> {
    for action in actions {
        let code = match read.1 {
            Some(err) => authorizeRequestWithUnreadTags(auth, &cx.ctx, &cx.head, action.clone(), err).await,
            None => authorizeRequestWithExistingTagsWith(auth, &cx.ctx, &cx.head, action.clone(), &read.0.UserTags).await,
        };
        if code != ErrNone {
            return Err(cx.deny(code));
        }
    }
    Ok(())
}

/// A caller without s3:ListBucket gets AccessDenied in place of NoSuchKey; a server error tells nothing about the object
/// and reaches the caller, who may read the object, as it is.
async fn refuse(cx: &Cx, auth: &AuthCtx<'_>, err: &Error) -> S3Error {
    let api = toAPIError(&cx.ctx, err);
    let listing = authorizeBucketRequestWith(auth, &cx.ctx, &cx.head, policy::ListBucketAction).await;
    if api.HTTPStatusCode < 500 && listing != ErrNone {
        return from_code(ErrAccessDenied);
    }
    from_api(api)
}

/// Decryption of the info, the conditional headers, and the SSE-C key check (only a caller authorized to replicate the
/// object may read SSE-C attributes without presenting the customer key).
async fn check_object(cx: &Cx, i: &GetObjectAttributesInput, oi: &mut ObjectInfo, opts: &ObjectOptions) -> S3Result<()> {
    if let (_, Some(err)) = DecryptObjectInfo((&cx.state.cfg, &cx.ctx), oi, Some(&cx.head)).await {
        return Err(cx.fail(&err));
    }
    if let Some(verdict) = precond::verdict(cx, oi, opts) {
        return Err(verdict);
    }
    if crypto::SSEC.IsEncrypted(&oi.UserDefined) && !isReplicaTrusted(&cx.ctx) {
        crypto::SSEC.UnsealObjectKey(&cx.head.headers, &oi.UserDefined, &i.bucket, &i.key).map_err(|e| cx.fail(&e))?;
    }
    Ok(())
}

/// The requested attributes of the object.
async fn describe(
    cx: &Cx,
    i: &GetObjectAttributesInput,
    read: (ObjectInfo, ObjectOptions, HashSet<String>),
) -> S3Result<S3Response<GetObjectAttributesOutput>> {
    let (mut oi, opts, wanted) = read;
    let has = |a: &str| wanted.contains(a);
    let mut out = GetObjectAttributesOutput { last_modified: Some(ts(&oi.ModTime)), ..Default::default() };
    out.version_id = (opts.Versioned && !oi.VersionID.is_empty()).then(|| oi.VersionID.clone());
    out.checksum = if has(ObjectAttributes::CHECKSUM) { checksum_attr(cx, &oi).await } else { None };
    out.e_tag = if has(ObjectAttributes::ETAG) { etag(&oi.ETag) } else { None };
    out.object_size = has(ObjectAttributes::OBJECT_SIZE).then(|| oi.GetActualSize().unwrap_or_default());
    out.storage_class = has(ObjectAttributes::STORAGE_CLASS).then(|| StorageClass::from(filterStorageClass(&cx.state.life, &cx.ctx, &oi.StorageClass)));
    oi.decryptPartsChecksums(&cx.state.cfg, &cx.head.headers).await;
    if has(ObjectAttributes::OBJECT_PARTS) {
        out.object_parts = Some(parts_attr(cx, &oi, &opts)?);
    }
    notify(cx, &i.bucket, &oi).await;
    Ok(S3Response::new(out))
}

/// AWS reports the checksum without the "-<parts>" suffix of multipart objects.
async fn checksum_attr(cx: &Cx, oi: &ObjectInfo) -> Option<Checksum> {
    let sums = oi.decryptChecksums(&cx.state.cfg, 0, &cx.head.headers).await.0.unwrap_or_default();
    if sums.is_empty() {
        return None;
    }
    let value = |name: &str| sums.get(name).and_then(|v| v.split('-').next()).filter(|v| !v.is_empty()).map(str::to_string);
    Some(Checksum {
        checksum_crc32: value("CRC32"),
        checksum_crc32c: value("CRC32C"),
        checksum_sha1: value("SHA1"),
        checksum_sha256: value("SHA256"),
        checksum_crc64nvme: value("CRC64NVME"),
        checksum_type: sums.get(xhttp::AmzChecksumType).filter(|t| !t.is_empty()).map(|t| ChecksumType::from(t.clone())),
        ..Default::default()
    })
}

/// How the stored size of a part relates to the bytes the client uploaded.
struct PartSizes {
    compressed: bool,
    encrypted_parts: bool,
}

impl PartSizes {
    /// Only a part of an encrypted multipart object is a stream of its own; a legacy encrypted object without that marker
    /// is one continuous stream that the erasure writer split into fragments, so each fragment keeps its stored size.
    fn of(oi: &ObjectInfo) -> PartSizes {
        let (_, encrypted) = crypto::IsEncrypted(&oi.UserDefined);
        let encrypted_parts = encrypted && (crypto::IsMultiPart(&oi.UserDefined) || oi.Parts.len() == 1);
        PartSizes { compressed: oi.IsCompressed(), encrypted_parts }
    }

    /// The uploaded plaintext byte length of a part (parts are stored compressed and/or encrypted).
    fn size_of(&self, cx: &Cx, part: &ObjectPartInfo) -> S3Result<i64> {
        if self.compressed {
            return Ok(if part.ActualSize >= 0 { part.ActualSize } else { part.Size });
        }
        if self.encrypted_parts {
            let tampered = || cx.fail(&anyhow::Error::new(TamperError::ObjectTampered));
            return sio::DecryptedSize(part.Size as u64).map(|d| d as i64).map_err(|_| tampered());
        }
        Ok(part.Size)
    }
}

/// The page of parts after the marker; part numbers may be sparse, so the continuation marker only exists for a
/// truncated listing.
fn parts_attr(cx: &Cx, oi: &ObjectInfo, opts: &ObjectOptions) -> S3Result<GetObjectAttributesParts> {
    let sizes = PartSizes::of(oi);
    let mut listed = Vec::new();
    let mut truncated = false;
    for part in oi.Parts.iter().filter(|p| p.Number as i32 > opts.PartNumberMarker) {
        if listed.len() as i32 == opts.MaxParts {
            truncated = true;
            break;
        }
        listed.push(part_entry(part, sizes.size_of(cx, part)?));
    }
    Ok(GetObjectAttributesParts {
        is_truncated: Some(truncated),
        max_parts: Some(opts.MaxParts),
        next_part_number_marker: truncated.then(|| listed.last().and_then(|p| p.part_number)).flatten(),
        part_number_marker: Some(opts.PartNumberMarker),
        total_parts_count: Some(oi.Parts.len() as i32),
        parts: (!listed.is_empty()).then_some(listed),
    })
}

fn part_entry(part: &ObjectPartInfo, size: i64) -> ObjectPart {
    let sum = |name: &str| part.Checksums.as_ref().and_then(|m: &HashMap<String, String>| m.get(name)).filter(|v| !v.is_empty()).cloned();
    ObjectPart {
        checksum_crc32: sum("CRC32"),
        checksum_crc32c: sum("CRC32C"),
        checksum_crc64nvme: sum("CRC64NVME"),
        checksum_sha1: sum("SHA1"),
        checksum_sha256: sum("SHA256"),
        part_number: Some(part.Number as i32),
        size: Some(size),
        ..Default::default()
    }
}

/// The ObjectAccessed:Attributes event.
async fn notify(cx: &Cx, bucket: &str, oi: &ObjectInfo) {
    let mut sink = Sink::default();
    sendEventTo(cx.state, access_event(cx, bucket, event::ObjectAccessedAttributes, (oi, &mut sink.headers)).await);
}
