use anyhow::anyhow;
use bytes::Bytes;
use crate::prelude::Result;
use reqwest::Method;
use tokio::sync::mpsc;
use crate::request::{
    ClientInner, ReqMeta, check_bucket, err_invalid_argument,
    err_invalid_object_name, expiry_date_of, parse_http_time, trim_etag,
};
use crate::xml;
use crate::types::{
    CompletePart, ErrorResponse, ListObjectsOptions, ObjectInfo, PutObjectOptions, UploadInfo,
};
use crate::client::meta_part::{complete_part_of, part_from_response, send_all};
use crate::client::part_read::{check_part_number, complete_upload_body, drop_kms_key_for_amazon, list_request, optimal_part_info, read_exact, read_up_to};
use crate::client::object_ref::ObjectRef;
use crate::client::upload_ref::UploadRef;
use crate::client::put_args::PutArgs;
use crate::client::part_slice::PartSlice;
use crate::client::list_cursor::ListCursor;

impl ClientInner {
pub(super) async fn execute_raw(&self, method: &Method, metadata: ReqMeta) -> Result<reqwest::Response> {
        // Like execute() but hands back non-2xx responses (not retried) for the caller to inspect.
        let (url, headers) = self.sign_buffered(method, &metadata).await?;
        self.send(method, &url, &headers, metadata.body.clone()).await
    }

// ---- put ----------------------------------------------------------------------------------

    fn put_meta(&self, bucket: &str, object: &str, options: &PutObjectOptions) -> ReqMeta {
        let mut metadata = ReqMeta::new(bucket, object).header_map(&options.header());
        metadata.unsigned = options.disable_content_sha256;
        metadata
    }

fn upload_info(&self, bucket: &str, object: &str, size: i64, headers: &reqwest::header::HeaderMap) -> UploadInfo {
        let hv = |k: &str| headers.get(k).and_then(|value| value.to_str().ok()).unwrap_or("").to_string();
        let exp = hv("x-amz-expiration");
        let mut ui = UploadInfo {
            bucket: bucket.to_string(),
            key: object.to_string(),
            e_tag: trim_etag(&hv("etag")),
            size: size,
            version_id: hv("x-amz-version-id"),
            checksum_crc32: hv("x-amz-checksum-crc32"),
            checksum_crc32_c: hv("x-amz-checksum-crc32c"),
            checksum_sha1: hv("x-amz-checksum-sha1"),
            checksum_sha256: hv("x-amz-checksum-sha256"),
            checksum_crc64_nvme: hv("x-amz-checksum-crc64nvme"),
            ..Default::default()
        };
        if let Some(modified) = parse_http_time(&hv("last-modified")) {
            ui.last_modified = modified;
        }
        if exp != "" {
            ui.expiration = expiry_date_of(&exp);
        }
        ui
    }

/// Single PUT of `size` bytes (`size < 0`: read to EOF into memory).
    pub(super) async fn put_object_single<R: tokio::io::AsyncRead + Unpin + Send>(&self, args: &PutArgs<'_>, reader: &mut R) -> Result<UploadInfo> {
        let (ObjectRef { bucket_name: bucket, object_name: object }, size, options) = (args.dest, args.size, args.opts);
        let mut metadata = self.put_meta(bucket, object, options);
        if options.internal.source_version_id != "" {
            metadata = metadata.query("versionId", &options.internal.source_version_id);
        }
        metadata.md5 = args.md5_base64.to_string();
        metadata.sha256 = args.sha256_hex.to_string();
        let need_buffer = size < 0 || options.send_content_md5;
        if !need_buffer {
            let response = self.execute_stream(metadata, reader, size).await?;
            return Ok(self.upload_info(bucket, object, size, response.headers()));
        }
        let data = read_exact(reader, size, bucket, object).await?;
        let sz = data.len() as i64;
        if options.send_content_md5 && metadata.md5 == "" {
            metadata.md5 = super::super::pkg::s3utils::sum_md5_base64(&data);
        }
        metadata.body = Bytes::from(data);
        let response = self.execute(&Method::PUT, metadata).await?;
        Ok(self.upload_info(bucket, object, sz, response.headers()))
    }

// S3 client putObjectMultipartStreamNoLength: an upload of unknown size is always a multipart upload (even for an
    // empty or a one part object), in parts of optimalPartInfo(-1) = ceil(5TiB / 10000 / 16MiB) * 16MiB bytes.
    pub(super) async fn put_object_unknown_size<R: tokio::io::AsyncRead + Unpin + Send>(&self, dest: ObjectRef<'_>, reader: &mut R, options: &PutObjectOptions) -> Result<UploadInfo> {
        const UNKNOWN_SIZE_PART: usize = 33 * 16 * 1024 * 1024;
        let part_size = if options.part_size > 0 { options.part_size as usize } else { UNKNOWN_SIZE_PART };
        // the upload is initiated before the first byte is read (a failure shows at the first write, not at close)
        let upload_id = self.perform_new_multipart_upload(dest.bucket_name, dest.object_name, options).await?;
        let up = UploadRef { dest, upload_id: &upload_id };
        let res = self.upload_unknown_size(up, reader, part_size, options).await;
        self.abort_if_failed(up, res).await
    }

/// Uploads the parts of a reader of unknown size and completes the upload.
    async fn upload_unknown_size<R: tokio::io::AsyncRead + Unpin + Send>(&self, up: UploadRef<'_>, reader: &mut R, part_size: usize, options: &PutObjectOptions) -> Result<UploadInfo> {
        let mut parts: Vec<CompletePart> = Vec::new();
        let mut total: i64 = 0;
        let (mut buffer, _eof) = read_up_to(reader, part_size).await?;
        let mut part_number = 1;
        loop {
            check_part_number(part_number)?;
            total += buffer.len() as i64;
            parts.push(self.put_part_buffered(up, part_number, Bytes::from(buffer), options).await?);
            part_number += 1;
            let (next, eof) = read_up_to(reader, part_size).await?;
            if next.is_empty() {
                break;
            }
            if eof {
                total += next.len() as i64;
                parts.push(self.put_part_buffered(up, part_number, Bytes::from(next), options).await?);
                break;
            }
            buffer = next;
        }
        let mut ui = self.complete_multipart_upload(up, &parts, options).await?;
        ui.size = total;
        Ok(ui)
    }

/// Aborts the multipart upload when `res` is a failure; hands `res` back unchanged.
    async fn abort_if_failed<T>(&self, up: UploadRef<'_>, res: Result<T>) -> Result<T> {
        if res.is_err() {
            let _ = self.perform_abort_multipart_upload(up.dest.bucket_name, up.dest.object_name, up.upload_id).await;
        }
        res
    }

pub(super) async fn put_object_multipart<R: tokio::io::AsyncRead + Unpin + Send>(&self, args: &PutArgs<'_>, reader: &mut R) -> Result<UploadInfo> {
        let (total_parts, part_size, last_part_size) = optimal_part_info(args.size, args.opts.part_size)?;
        let upload_id = self.perform_new_multipart_upload(args.dest.bucket_name, args.dest.object_name, args.opts).await?;
        let up = UploadRef { dest: args.dest, upload_id: &upload_id };
        let res = self.upload_known_size(up, reader, (total_parts, part_size, last_part_size), args).await;
        self.abort_if_failed(up, res).await
    }

/// Uploads a reader of known size in `(total parts, part size, last part size)` parts and completes the upload.
    async fn upload_known_size<R: tokio::io::AsyncRead + Unpin + Send>(&self, up: UploadRef<'_>, reader: &mut R, split: (i32, i64, i64), args: &PutArgs<'_>) -> Result<UploadInfo> {
        let (total_parts, part_size, last_part_size) = split;
        let mut parts: Vec<CompletePart> = Vec::with_capacity(total_parts as usize);
        for n in 1..=total_parts {
            let len = if n == total_parts { last_part_size } else { part_size };
            parts.push(self.put_streamed_part(&PartSlice { up, part_number: n, len }, reader, args.opts).await?);
        }
        let mut ui = self.complete_multipart_upload(up, &parts, args.opts).await?;
        ui.size = args.size;
        Ok(ui)
    }

/// Uploads one part of `part.len` bytes read from the reader (buffered when digests are needed, else streamed).
    async fn put_streamed_part<R: tokio::io::AsyncRead + Unpin + Send>(&self, part: &PartSlice<'_>, reader: &mut R, options: &PutObjectOptions) -> Result<CompletePart> {
        let (up, n) = (part.up, part.part_number);
        if options.send_content_md5 {
            let data = read_exact(reader, part.len, up.dest.bucket_name, up.dest.object_name).await?;
            return self.put_part_buffered(up, n, Bytes::from(data), options).await;
        }
        let mut metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name).query("partNumber", &n.to_string()).query("uploadId", up.upload_id).with_sse(&options.server_side_encryption);
        metadata.unsigned = options.disable_content_sha256;
        let response = self.execute_stream(metadata, reader, part.len).await?;
        Ok(complete_part_of(part_from_response(n, part.len, response.headers())))
    }

async fn put_part_buffered(&self, up: UploadRef<'_>, part_number: i32, data: Bytes, options: &PutObjectOptions) -> Result<CompletePart> {
        let mut metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name).query("partNumber", &part_number.to_string()).query("uploadId", up.upload_id);
        metadata.unsigned = options.disable_content_sha256;
        metadata = metadata.with_sse(&options.server_side_encryption);
        if options.send_content_md5 {
            metadata.md5 = super::super::pkg::s3utils::sum_md5_base64(&data);
        }
        metadata.body = data;
        let response = self.execute(&Method::PUT, metadata).await?;
        Ok(complete_part_of(part_from_response(part_number, 0, response.headers())))
    }

pub(super) async fn perform_new_multipart_upload(&self, bucket: &str, object: &str, options: &PutObjectOptions) -> Result<String> {
        let mut metadata = self.put_meta(bucket, object, options).query("uploads", "");
        // S3 client initiateMultipartUpload: a replicated multipart upload keeps the version id of the source
        if options.internal.source_version_id != "" {
            if options.internal.source_version_id != "null" && uuid::Uuid::parse_str(&options.internal.source_version_id).is_err() {
                return Err(err_invalid_argument(&format!("invalid versionId {:?}", options.internal.source_version_id)));
            }
            metadata = metadata.query("versionId", &options.internal.source_version_id);
        }
        let reply = self.execute_buffered(&Method::POST, metadata).await?;
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        let id = root.text_of("UploadId");
        if id == "" {
            return Err(anyhow::Error::new(ErrorResponse { status_code: 200, code: "InternalError".into(), message: "empty UploadId in InitiateMultipartUpload response".into(), bucket_name: bucket.to_string(), key: object.to_string(), ..Default::default() }));
        }
        Ok(id)
    }

pub(super) async fn complete_multipart_upload(&self, up: UploadRef<'_>, parts: &[CompletePart], options: &PutObjectOptions) -> Result<UploadInfo> {
        let ObjectRef { bucket_name: bucket, object_name: object } = up.dest;
        let mut hdrs = options.header();
        // Content-Type of the complete request is the XML; object metadata travels in the same headers
        // as S3 client (customHeader: opts.Header()) except the ones that would collide.
        hdrs.remove("Content-Type");
        let body = complete_upload_body(parts).into_bytes();
        let mut metadata = ReqMeta::new(bucket, object).query("uploadId", up.upload_id).header_map(&hdrs).xml_body(body);
        drop_kms_key_for_amazon(&self.endpoint_url.host, &mut metadata.headers);
        let reply = self.execute_buffered(&Method::POST, metadata).await?;
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        if root.name == "Error" {
            return Err(anyhow::Error::new(ErrorResponse { status_code: 200, code: root.text_of("Code"), message: root.text_of("Message"), bucket_name: bucket.to_string(), key: object.to_string(), request_id: root.text_of("RequestId"), host_id: root.text_of("HostId"), ..Default::default() }));
        }
        let mut ui = self.upload_info(bucket, object, 0, &reply.headers);
        ui.location = root.text_of("Location");
        ui.e_tag = trim_etag(&root.text_of("ETag"));
        ui.checksum_crc32 = root.text_of("ChecksumCRC32");
        ui.checksum_crc32_c = root.text_of("ChecksumCRC32C");
        ui.checksum_sha1 = root.text_of("ChecksumSHA1");
        ui.checksum_sha256 = root.text_of("ChecksumSHA256");
        ui.checksum_crc64_nvme = root.text_of("ChecksumCRC64NVME");
        Ok(ui)
    }

pub(super) async fn perform_abort_multipart_upload(&self, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
        if upload_id == "" {
            return Err(err_invalid_argument("UploadID cannot be empty."));
        }
        self.execute(&Method::DELETE, ReqMeta::new(bucket, object).query("uploadId", upload_id)).await?;
        Ok(())
    }

// ---- delete multiple ---------------------------------------------------------------------

    // ---- list --------------------------------------------------------------------------------

    pub(super) async fn list_task(&self, bucket: &str, options: ListObjectsOptions, sender: mpsc::Sender<ObjectInfo>) {
        let send_err = |error: anyhow::Error| ObjectInfo { err: Some(error), ..Default::default() };
        if let Err(error) = check_bucket(bucket).and_then(|_| super::super::pkg::s3utils::check_valid_object_name_prefix(&options.prefix).map_err(|error| err_invalid_object_name(&error.to_string()))) {
            let _ = sender.send(send_err(error)).await;
            return;
        }
        let mut cursor = ListCursor { token: String::new(), key_marker: String::new(), version_marker: String::new(), more: false };
        loop {
            let items = match self.list_page(bucket, &options, &mut cursor).await {
                Ok(items) => items,
                Err(error) => {
                    let _ = sender.send(send_err(error)).await;
                    return;
                }
            };
            if !send_all(&sender, items).await || !cursor.more {
                return;
            }
        }
    }

/// Fetches the next listing page and advances the cursor.
    async fn list_page(&self, bucket: &str, options: &ListObjectsOptions, cursor: &mut ListCursor) -> Result<Vec<ObjectInfo>> {
        let metadata = list_request(bucket, options, cursor);
        let reply = self.execute_buffered(&Method::GET, metadata).await?;
        if options.with_versions {
            cursor.take_versions_page(&reply.body)
        } else {
            cursor.take_result_page(&reply.body, bucket)
        }
    }
}
