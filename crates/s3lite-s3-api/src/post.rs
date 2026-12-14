//! POST object (the browser form upload). s3s parses the multipart form, verifies the V2/V4 form signature, the policy
//! expiry and conditions, the file size limits and writes the redirect / status reply. What stays here: the form fields
//! become the request headers of an ordinary PutObject (the legacy helpers of the write pipeline read headers) and the
//! write runs through the PutObject pipeline (authorization with the request tags, replication trust, quota, default bucket
//! encryption, SSE, compression, checksums, object lock, events), announced as ObjectCreated:Post.
//!
//! s3s 0.17.0 hands the operation only the form fields it has a typed slot for (no `tagging`, no `x-amz-security-token`, no
//! legacy extension fields; spec node "W11 s3s: POST object"): `post_fields` captures the text fields of the form in front
//! of s3s and they overlay the typed ones.
use crate::access::{check_form_region, identify, require_storage};
use crate::call::Call;
use crate::ctx::{conn_of, head_of, new_ctx, Prepared, RequestId};
use crate::errors::from_code;
use crate::post_fields::FormFields;
use crate::put::{put_object_as, Origin};
use crate::sure::sure;
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_services::cmd::{get_object_location, trim_leading_slash};
use s3lite_services::internal::crypto::{self, Type as _};
use s3lite_services::internal::http as xhttp;
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::reloc::api_errors::{ERR_INSECURE_SSE_CUSTOMER_REQUEST, ERR_MALFORMED_POST_REQUEST, ERR_NOT_IMPLEMENTED};
use s3s::dto::{ETag, PostObjectInput, PostObjectOutput, PutObjectInput, PutObjectOutput};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::collections::BTreeMap;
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
fn header_prefixes() -> [&'static str; 4] {
    ["x-amz-meta-", xhttp::SRV_USER_META_PREFIX, "x-amz-server-side-encryption", "x-amz-checksum-"]
}

/// The legacy fan-out form (several objects from one upload) is dropped.
fn fanout_field() -> &'static str {
    xhttp::SRV_FANOUT_LIST
}

pub(crate) async fn post_object(mut request: S3Request<PostObjectInput>) -> S3Result<S3Response<PostObjectOutput>> {
    let fields = form_fields(&request);
    if fields.contains_key(fanout_field()) {
        return Err(from_code(ERR_NOT_IMPLEMENTED));
    }
    form_headers(&mut request.headers, &fields)?;
    sign_in(&mut request).await?;
    refuse_insecure_ssec(&request)?;
    // the Location header is for the replies that are not a redirect
    let location = request.input.success_action_redirect.is_none().then(|| location_of(&request));
    let put = request.map_input(put_input);
    let response = put_object_as(put, Origin::POST).await?;
    Ok(reply(response, location))
}

/// The write sees the form as headers: the input keeps what the write takes from the typed input (the file, its length
/// and the target); s3s leaves an empty file without a length.
fn put_input(i: PostObjectInput) -> PutObjectInput {
    PutObjectInput {
        bucket: i.bucket,
        key: trim_leading_slash(&i.key),
        body: i.body,
        content_length: i.content_length.or(Some(0)),
        ..Default::default()
    }
}

/// The typed fields of the form with the captured text fields over them.
fn form_fields(request: &S3Request<PostObjectInput>) -> BTreeMap<String, String> {
    let mut fields = typed_fields(&request.input);
    fields.extend(request.extensions.get::<FormFields>().into_iter().flat_map(|captured| captured.0.iter().map(|(k, value)| (k.clone(), value.clone()))));
    fields
}

fn typed_fields(i: &PostObjectInput) -> BTreeMap<String, String> {
    let mut f = BTreeMap::new();
    let mut put = |name: &str, value: Option<&str>| {
        if let Some(value) = value {
            f.insert(name.to_string(), value.to_string());
        }
    };
    put("content-type", i.content_type.as_deref());
    put("cache-control", i.cache_control.as_deref());
    put("content-language", i.content_language.as_deref());
    put("content-encoding", i.content_encoding.as_deref());
    put("content-disposition", i.content_disposition.as_deref());
    put("expires", i.expires.as_deref());
    put("content-md5", i.content_md5.as_deref());
    put("x-amz-storage-class", i.storage_class.as_ref().map(|value| value.as_str()));
    put("x-amz-server-side-encryption", i.server_side_encryption.as_ref().map(|value| value.as_str()));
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
    for (k, value) in i.metadata.iter().flatten() {
        f.insert(format!("x-amz-meta-{k}"), value.clone());
    }
    f
}

fn is_header_field(name: &str) -> bool {
    HEADER_FIELDS.contains(&name) || header_prefixes().iter().any(|prefix| name.starts_with(prefix))
}

/// The request headers of the write: the multipart content type of the request itself is replaced by the one of the form,
/// the form fields join the headers, and the `tagging` XML of the form becomes the object tagging header.
fn form_headers(headers: &mut HeaderMap, fields: &BTreeMap<String, String>) -> S3Result<()> {
    headers.remove(http::header::CONTENT_TYPE);
    for (name, value) in fields.iter().filter(|(n, _)| is_header_field(n)) {
        set_header(headers, name, value)?;
    }
    if let Some(xml) = fields.get("tagging").filter(|x| !x.is_empty()) {
        let parsed = tags::parse_object_xml(std::io::Cursor::new(xml.as_bytes())).map_err(|_| malformed())?;
        // The tag encoder emits a URL query string, which is safe as a header value.
        headers.insert("x-amz-tagging", sure(HeaderValue::from_str(&parsed.string())));
    }
    Ok(())
}

fn set_header(headers: &mut HeaderMap, name: &str, value: &str) -> S3Result<()> {
    let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| malformed())?;
    headers.insert(name, HeaderValue::from_str(value).map_err(|_| malformed())?);
    Ok(())
}

fn malformed() -> S3Error {
    from_code(ERR_MALFORMED_POST_REQUEST)
}

/// Resolves the signed caller (the session token of the form is a header of the request by now) for the write.
async fn sign_in(request: &mut S3Request<PostObjectInput>) -> S3Result<()> {
    let id = request.extensions.get::<RequestId>().map(|request_id| request_id.0.clone());
    let head = head_of(&request.method, &request.uri, &request.headers, &conn_of(&request.extensions));
    let call = Call::of(&request.extensions);
    let state = call.state;
    let ctx = new_ctx(state.host_ports(), state.host_ports(), Origin::POST.api, (&request.input.bucket, &request.input.key), &head, id);
    let access_key = request.credentials.as_ref().map(|credentials| credentials.access_key.clone());
    let prepared = Prepared { ctx, head: Arc::new(head), state, host: state.host_ports() };
    call.identify(&prepared, Origin::POST.api, &request.input.bucket);
    require_storage(&prepared)?;
    if let Some(credential) = request.extensions.get::<FormFields>().and_then(|f| f.0.get("x-amz-credential")) {
        check_form_region(state.host_ports(), credential)?; // the form is signed for the region of the site
    }
    let caller = identify(state, &prepared.ctx, &prepared.head, access_key.as_deref()).await?;
    request.extensions.insert(caller);
    request.extensions.insert(prepared);
    Ok(())
}

/// SSE-C keys are accepted over TLS only. The request guard sees the headers of the request, not the form fields that
/// became headers behind it, so the form is held to the rule here.
fn refuse_insecure_ssec(request: &S3Request<PostObjectInput>) -> S3Result<()> {
    if crypto::SSEC.is_requested(&request.headers) && !Prepared::of(&request.extensions).host.node.is_tls() {
        return Err(from_code(ERR_INSECURE_SSE_CUSTOMER_REQUEST));
    }
    Ok(())
}

/// The URL of the new object for the Location header.
fn location_of(request: &S3Request<PostObjectInput>) -> String {
    let prepared = Prepared::of(&request.extensions);
    let key = trim_leading_slash(&request.input.key);
    let secure = prepared.host.node.is_tls();
    get_object_location(&prepared.head, secure, &prepared.host.node.domain_names(), &request.input.bucket, &key)
}

/// The reply of the write as the reply of the form: s3s builds the redirect / status body from the output, which carries
/// the quoted ETag like the old handler's did.
fn reply(response: S3Response<PutObjectOutput>, location: Option<String>) -> S3Response<PostObjectOutput> {
    let mut response = response.map_output(|out| PostObjectOutput {
        e_tag: out.e_tag.map(|etag| ETag::Strong(format!("\"{}\"", etag.value()))),
        ..Default::default()
    });
    location.filter(|text| !text.is_empty()).and_then(|text| HeaderValue::from_str(&text).ok()).into_iter().for_each(|value| {
        response.headers.insert(http::header::LOCATION, value);
    });
    response
}

#[cfg(test)]
mod region_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod customer_key_tests;
