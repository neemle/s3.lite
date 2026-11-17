//! POST object (the browser form upload). s3s parses the multipart form, verifies the V2/V4 form signature, the policy
//! expiry and conditions, the file size limits and writes the redirect / status reply. What stays here: the form fields
//! become the request headers of an ordinary PutObject (the legacy helpers of the write pipeline read headers) and the
//! write runs through the PutObject pipeline (authorization with the request tags, replication trust, quota, default bucket
//! encryption, SSE, compression, checksums, object lock, events), announced as ObjectCreated:Post.
//!
//! s3s 0.17.0 hands the operation only the form fields it has a typed slot for (no `tagging`, no `x-amz-security-token`, no
//! legacy extension fields; spec node "W11 s3s: POST object"): `post_fields` captures the text fields of the form in front
//! of s3s and they overlay the typed ones.
use crate::access::{check_form_region, identify};
use crate::call::SharedCall;
use crate::ctx::{conn_of, new_ctx, shim_request, Prepared, RequestId};
use crate::errors::from_code;
use crate::post_fields::FormFields;
use crate::put::{put_object_as, Origin};
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_services::cmd::{getObjectLocation, trimLeadingSlash, ReqHead};
use s3lite_services::internal::http as xhttp;
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::reloc::api_errors::{ErrMalformedPOSTRequest, ErrNotImplemented, ErrServerNotInitialized};
use s3s::dto::{ETag, PostObjectInput, PostObjectOutput, PutObjectInput, PutObjectOutput};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The form fields (lower-case names) that are request headers of the write; `x-amz-meta-*`, the SSE parameters and the
/// checksums are matched by prefix. Anything else of the form (object lock, ACL, website redirect, legacy internals) is not
/// a header of the write.
const HEADER_FIELDS: [&str; 11] = [
    "content-type",
    "cache-control",
    "content-language",
    "content-encoding",
    "content-disposition",
    "expires",
    "content-md5",
    "x-amz-storage-class",
    "x-amz-security-token",
    "x-amz-sdk-checksum-algorithm",
    "x-amz-checksum-algorithm",
];
const HEADER_PREFIXES: [&str; 4] = ["x-amz-meta-", "x-minio-meta-", "x-amz-server-side-encryption", "x-amz-checksum-"];

/// The legacy fan-out form (several objects from one upload) is dropped.
const FANOUT_FIELD: &str = "x-minio-fanout-list";

pub(crate) async fn post_object(mut req: S3Request<PostObjectInput>) -> S3Result<S3Response<PostObjectOutput>> {
    let fields = form_fields(&req);
    if fields.contains_key(FANOUT_FIELD) {
        return Err(from_code(ErrNotImplemented));
    }
    form_headers(&mut req.headers, &fields)?;
    sign_in(&mut req).await?;
    // the Location header is for the replies that are not a redirect
    let location = req.input.success_action_redirect.is_none().then(|| location_of(&req));
    let put = req.map_input(put_input);
    let resp = put_object_as(put, Origin::POST).await?;
    Ok(reply(resp, location))
}

/// The write sees the form as headers: the input keeps what the write takes from the typed input (the file, its length
/// and the target); s3s leaves an empty file without a length.
fn put_input(i: PostObjectInput) -> PutObjectInput {
    PutObjectInput {
        bucket: i.bucket,
        key: trimLeadingSlash(&i.key),
        body: i.body,
        content_length: i.content_length.or(Some(0)),
        ..Default::default()
    }
}

/// The typed fields of the form with the captured text fields over them.
fn form_fields(req: &S3Request<PostObjectInput>) -> BTreeMap<String, String> {
    let mut fields = typed_fields(&req.input);
    if let Some(captured) = req.extensions.get::<FormFields>() {
        fields.extend(captured.0.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    fields
}

fn typed_fields(i: &PostObjectInput) -> BTreeMap<String, String> {
    let mut f = BTreeMap::new();
    let mut put = |name: &str, v: Option<&str>| {
        if let Some(v) = v {
            f.insert(name.to_string(), v.to_string());
        }
    };
    put("content-type", i.content_type.as_deref());
    put("cache-control", i.cache_control.as_deref());
    put("content-language", i.content_language.as_deref());
    put("content-encoding", i.content_encoding.as_deref());
    put("content-disposition", i.content_disposition.as_deref());
    put("expires", i.expires.as_deref());
    put("content-md5", i.content_md5.as_deref());
    put("x-amz-storage-class", i.storage_class.as_ref().map(|s| s.as_str()));
    put("x-amz-server-side-encryption", i.server_side_encryption.as_ref().map(|s| s.as_str()));
    put("x-amz-server-side-encryption-aws-kms-key-id", i.ssekms_key_id.as_deref());
    put("x-amz-server-side-encryption-context", i.ssekms_encryption_context.as_deref());
    put("x-amz-server-side-encryption-customer-algorithm", i.sse_customer_algorithm.as_deref());
    put("x-amz-server-side-encryption-customer-key", i.sse_customer_key.as_deref());
    put("x-amz-server-side-encryption-customer-key-md5", i.sse_customer_key_md5.as_deref());
    put("x-amz-checksum-crc32", i.checksum_crc32.as_deref());
    put("x-amz-checksum-crc32c", i.checksum_crc32c.as_deref());
    put("x-amz-checksum-crc64nvme", i.checksum_crc64nvme.as_deref());
    put("x-amz-checksum-sha1", i.checksum_sha1.as_deref());
    put("x-amz-checksum-sha256", i.checksum_sha256.as_deref());
    for (k, v) in i.metadata.iter().flatten() {
        f.insert(format!("x-amz-meta-{k}"), v.clone());
    }
    f
}

fn is_header_field(name: &str) -> bool {
    HEADER_FIELDS.contains(&name) || HEADER_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// The request headers of the write: the multipart content type of the request itself is replaced by the one of the form,
/// the form fields join the headers, and the `tagging` XML of the form becomes the object tagging header.
fn form_headers(headers: &mut HeaderMap, fields: &BTreeMap<String, String>) -> S3Result<()> {
    headers.remove(http::header::CONTENT_TYPE);
    for (name, value) in fields.iter().filter(|(n, _)| is_header_field(n)) {
        set_header(headers, name, value)?;
    }
    if let Some(xml) = fields.get("tagging").filter(|x| !x.is_empty()) {
        let parsed = tags::ParseObjectXML(std::io::Cursor::new(xml.as_bytes())).map_err(|_| malformed())?;
        set_header(headers, "x-amz-tagging", &parsed.String())?;
    }
    Ok(())
}

fn set_header(headers: &mut HeaderMap, name: &str, value: &str) -> S3Result<()> {
    let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| malformed())?;
    headers.insert(name, HeaderValue::from_str(value).map_err(|_| malformed())?);
    Ok(())
}

fn malformed() -> S3Error {
    from_code(ErrMalformedPOSTRequest)
}

/// Resolves the signed caller (the session token of the form is a header of the request by now) for the write.
async fn sign_in(req: &mut S3Request<PostObjectInput>) -> S3Result<()> {
    let id = req.extensions.get::<RequestId>().map(|r| r.0.clone());
    let mut shim = shim_request(&req.method, &req.uri, &req.headers, &conn_of(&req.extensions));
    xhttp::alias_request_headers(&mut shim.Header);
    let state = req.extensions.get::<SharedCall>().map(|call| call.state).ok_or_else(|| from_code(ErrServerNotInitialized))?;
    if let Some(credential) = req.extensions.get::<FormFields>().and_then(|f| f.0.get("x-amz-credential")) {
        check_form_region(state, credential)?; // the form is signed for the region of the site
    }
    let ctx = new_ctx(state, Origin::POST.api, (&req.input.bucket, &req.input.key), &shim, id);
    let access_key = req.credentials.as_ref().map(|c| c.access_key.clone());
    let head = Arc::new(ReqHead::from_shim(&shim));
    let prepared = Prepared { ctx, shim, head, state };
    if let Some(call) = req.extensions.get::<SharedCall>() {
        call.identify(&prepared, Origin::POST.api, &req.input.bucket);
    }
    let caller = identify(state, &prepared.ctx, &prepared.head, access_key.as_deref()).await?;
    req.extensions.insert(caller);
    req.extensions.insert(prepared);
    Ok(())
}

/// The URL of the new object for the Location header.
fn location_of(req: &S3Request<PostObjectInput>) -> String {
    let Some(prepared) = req.extensions.get::<Prepared>() else { return String::new() };
    let key = trimLeadingSlash(&req.input.key);
    let (state, secure) = (prepared.state, prepared.state.rt.is_tls.load(Ordering::SeqCst));
    getObjectLocation(&prepared.shim, secure, &state.rt.domain_names.read(), &req.input.bucket, &key)
}

/// The reply of the write as the reply of the form: s3s builds the redirect / status body from the output, which carries
/// the quoted ETag like the old handler's did.
fn reply(resp: S3Response<PutObjectOutput>, location: Option<String>) -> S3Response<PostObjectOutput> {
    let mut resp = resp.map_output(|out| PostObjectOutput {
        e_tag: out.e_tag.map(|e| ETag::Strong(format!("\"{}\"", e.value()))),
        ..Default::default()
    });
    if let Some(location) = location.filter(|l| !l.is_empty())
        && let Ok(value) = HeaderValue::from_str(&location)
    {
        resp.headers.insert(http::header::LOCATION, value);
    }
    resp
}
