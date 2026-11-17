//! ListObjectsV2: the arguments are validated like the old handler does, the keys are url-encoded on request, the
//! continuation tokens travel base64-encoded.
use s3lite_types::reloc::api_errors::{ErrIncorrectContinuationToken, ErrInvalidEncodingMethod, ErrInvalidMaxKeys, ErrInvalidObjectName, ErrNotImplemented};
use crate::convert::{etag, ts};
use crate::ctx::Cx;
use crate::errors::from_code;
use base64::Engine as _;
use s3lite_ports::ports::object::ListObjectsV2Args;
use s3lite_services::cmd::{app, s3EncodeName, DecryptETags};
use s3lite_kernel::domain::kernel::objnames::IsValidObjectPrefix;
use s3lite_types::cmd::ListObjectsV2Info;
use s3s::dto::{CommonPrefix, EncodingType, ListObjectsV2Input, ListObjectsV2Output, Object, ObjectStorageClass};
use s3s::{S3Request, S3Response, S3Result};

const DEFAULT_MAX_KEYS: i32 = 1000;

/// The query of one listing, in the shape the object layer takes it.
struct Query {
    bucket: String,
    prefix: String,
    token: String,
    start_after: String,
    delimiter: String,
    encoding: String,
    max_keys: i32,
    fetch_owner: bool,
}

impl Query {
    fn of(i: &ListObjectsV2Input) -> S3Result<Query> {
        let raw = i.continuation_token.clone().unwrap_or_default();
        if i.continuation_token.is_some() && raw.is_empty() {
            return Err(from_code(ErrIncorrectContinuationToken));
        }
        Ok(Query {
            bucket: i.bucket.clone(),
            prefix: i.prefix.clone().unwrap_or_default(),
            token: decode_token(&raw)?,
            start_after: i.start_after.clone().unwrap_or_default(),
            delimiter: i.delimiter.clone().unwrap_or_default(),
            encoding: i.encoding_type.as_ref().map(|e| e.as_str().to_string()).unwrap_or_default(),
            max_keys: i.max_keys.unwrap_or(DEFAULT_MAX_KEYS),
            fetch_owner: i.fetch_owner.unwrap_or(false),
        })
    }

    fn validate(&self) -> S3Result<()> {
        if self.max_keys < 0 {
            return Err(from_code(ErrInvalidMaxKeys));
        }
        if !self.encoding.is_empty() && !self.encoding.eq_ignore_ascii_case("url") {
            return Err(from_code(ErrInvalidEncodingMethod));
        }
        if !IsValidObjectPrefix(&self.prefix) {
            return Err(from_code(ErrInvalidObjectName));
        }
        if !self.token.is_empty() && !self.token.starts_with(&self.prefix) {
            return Err(from_code(ErrNotImplemented));
        }
        Ok(())
    }
}

fn decode_token(raw: &str) -> S3Result<String> {
    if raw.is_empty() {
        return Ok(String::new());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .map_err(|_| from_code(ErrIncorrectContinuationToken))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn encode_token(token: &str) -> Option<String> {
    (!token.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(token.as_bytes()))
}

pub(crate) async fn list_objects_v2(req: S3Request<ListObjectsV2Input>) -> S3Result<S3Response<ListObjectsV2Output>> {
    let q = Query::of(&req.input)?;
    let cx = Cx::of("ListObjectsV2", &req, &q.bucket, "")?;
    q.validate()?;
    let args = ListObjectsV2Args {
        bucket: &q.bucket,
        prefix: &q.prefix,
        continuationToken: &q.token,
        delimiter: &q.delimiter,
        maxKeys: q.max_keys,
        fetchOwner: q.fetch_owner,
        startAfter: &q.start_after,
    };
    let mut info = cx.objects.ListObjectsV2(&cx.ctx, args).await.map_err(|e| cx.fail(&e))?;
    DecryptETags(&cx.ctx.to_token(), app().cfg.kms.as_ref().as_deref(), &mut info.Objects)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(output(&q, info)))
}

fn output(q: &Query, info: ListObjectsV2Info) -> ListObjectsV2Output {
    let enc = |s: &str| s3EncodeName(s, &q.encoding);
    let contents: Vec<Object> = info
        .Objects
        .iter()
        .filter(|o| !o.Name.is_empty())
        .map(|o| Object {
            key: Some(enc(&o.Name)),
            last_modified: Some(ts(&o.ModTime)),
            e_tag: etag(&o.ETag),
            size: Some(o.Size),
            storage_class: Some(ObjectStorageClass::from(storage_class(&o.StorageClass))),
            ..Default::default()
        })
        .collect();
    let prefixes: Vec<CommonPrefix> =
        info.Prefixes.iter().map(|p| CommonPrefix { prefix: Some(enc(p)) }).collect();
    ListObjectsV2Output {
        name: Some(q.bucket.clone()),
        prefix: Some(enc(&q.prefix)),
        delimiter: (!q.delimiter.is_empty()).then(|| enc(&q.delimiter)),
        start_after: (!q.start_after.is_empty()).then(|| enc(&q.start_after)),
        encoding_type: (!q.encoding.is_empty()).then(|| EncodingType::from(q.encoding.clone())),
        max_keys: Some(q.max_keys),
        key_count: Some((contents.len() + prefixes.len()) as i32),
        is_truncated: Some(info.IsTruncated),
        continuation_token: encode_token(&q.token),
        next_continuation_token: encode_token(&info.NextContinuationToken),
        contents: Some(contents),
        common_prefixes: Some(prefixes),
        ..Default::default()
    }
}

fn storage_class(stored: &str) -> String {
    if stored.is_empty() { "STANDARD".to_string() } else { stored.to_string() }
}
