use anyhow::anyhow;
use bytes::Bytes;
use crate::prelude::Result;
use reqwest::Method;
use crate::object::Object;
use crate::request::{
    ReqMeta, check_bucket, check_object, go_time0,
    header_str, parse_iso_time, trim_etag,
};
use crate::xml;
use crate::header::Header;
use crate::types::{
    CompletePart, GetObjectOptions, ListBucketV2Result, ObjectInfo, ObjectPart, PutObjectOptions,
    PutObjectPartOptions, UploadInfo,
};
use crate::client::client::Client;
use crate::client::meta_part::{check_part_args, copy_object_meta, copy_source_headers, error_document, parse_list_result, part_from_response, part_request_meta};
use crate::client::part_read::read_to_end;
use crate::client::object_ref::ObjectRef;
use crate::client::upload_ref::UploadRef;
use crate::client::object_upload::ObjectUpload;
use crate::client::payload_checksums::PayloadChecksums;
use crate::client::part_upload::PartUpload;
use crate::client::copy_object_options::CopyObjectOptions;
use crate::client::put_args::PutArgs;
use crate::client::list_v2_args::ListV2Args;

// ---------------------------------------------------------------------------------------------
// Core -- low level API: no automatic multipart, raw responses.

/// Core - Inherits Client and adds new methods to expose the low level S3 APIs.
#[derive(Clone, Debug)]
pub struct Core {
    pub client: Client,
}

impl std::ops::Deref for Core {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.client
    }
}

impl Core {
/// ListObjectsV2 - Lists all the objects at a prefix, similar to ListObjects() but uses
    /// continuationToken instead of marker to support iteration over the results.
    pub async fn list_objects_v2(&self, bucket_name: &str, args: ListV2Args<'_>) -> Result<ListBucketV2Result> {
        check_bucket(bucket_name)?;
        let metadata = ReqMeta::new(bucket_name, "")
            .query("list-type", "2")
            .query("prefix", args.prefix)
            .query("delimiter", args.delimiter)
            .query("encoding-type", "url")
            .query_if(args.continuation_token != "", "continuation-token", args.continuation_token)
            .query_if(args.start_after != "", "start-after", args.start_after)
            .query_if(args.max_keys > 0, "max-keys", &args.max_keys.to_string());
        let reply = self.inner.execute_buffered(&Method::GET, metadata).await?;
        parse_list_result(&reply.body, bucket_name)
    }

/// CopyObject - copies an object from source object to destination object on server side.
    pub async fn copy_object<C: ?Sized>(&self, _ctx: &C, source: ObjectRef<'_>, dest: ObjectRef<'_>, options: CopyObjectOptions) -> Result<ObjectInfo> {
        let (source_bucket, source_object, dest_bucket, dest_object) = (source.bucket_name, source.object_name, dest.bucket_name, dest.object_name);
        check_bucket(source_bucket)?;
        check_object(source_object)?;
        check_bucket(dest_bucket)?;
        check_object(dest_object)?;
        let meta = copy_object_meta(dest, &options.metadata, &options.destination);
        let meta = copy_source_headers(meta, source_bucket, source_object, &options.source);
        let reply = self.inner.execute_buffered(&Method::PUT, meta).await?;
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        if root.name == "Error" {
            return Err(error_document(&root, dest_bucket, dest_object));
        }
        Ok(ObjectInfo {
            key: dest_object.to_string(),
            e_tag: trim_etag(&root.text_of("ETag")),
            last_modified: parse_iso_time(&root.text_of("LastModified")).unwrap_or_else(go_time0),
            version_id: header_str(&reply.headers, "x-amz-version-id"),
            ..Default::default()
        })
    }

/// PutObject - Upload object. Uploads using single PUT call.
    pub async fn put_object<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, _ctx: &C, upload: ObjectUpload<'_, R>, checksums: PayloadChecksums<'_>, options: PutObjectOptions) -> Result<UploadInfo> {
        let ObjectUpload { dest, mut reader, size } = upload;
        check_bucket(dest.bucket_name)?;
        check_object(dest.object_name)?;
        let args = PutArgs { dest, size, opts: &options, md5_base64: checksums.md5_base64, sha256_hex: checksums.sha256_hex };
        self.inner.put_object_single(&args, &mut reader).await
    }

/// NewMultipartUpload - Initiates new multipart upload and returns the new uploadID.
    pub async fn new_multipart_upload<C: ?Sized>(&self, _ctx: &C, bucket: &str, object: &str, options: PutObjectOptions) -> Result<String> {
        check_bucket(bucket)?;
        check_object(object)?;
        self.inner.perform_new_multipart_upload(bucket, object, &options).await
    }

/// PutObjectPart - Upload an object part.
    pub async fn put_object_part<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, _ctx: &C, part: PartUpload<'_, R>, options: PutObjectPartOptions) -> Result<ObjectPart> {
        let PartUpload { upload, part_id, reader: mut data, size } = part;
        check_bucket(upload.dest.bucket_name)?;
        check_object(upload.dest.object_name)?;
        check_part_args(upload.upload_id, part_id)?;
        let metadata = part_request_meta(upload, part_id, &options);
        if size < 0 {
            // unknown size: buffer
            let mut buffer = Vec::new();
            read_to_end(&mut data, &mut buffer).await?;
            let sz = buffer.len() as i64;
            let response = self.inner.execute(&Method::PUT, ReqMeta { body: Bytes::from(buffer), ..metadata }).await?;
            return Ok(part_from_response(part_id, sz, response.headers()));
        }
        let response = self.inner.execute_stream(metadata, &mut data, size).await?;
        Ok(part_from_response(part_id, size, response.headers()))
    }

/// CompleteMultipartUpload - Concatenate uploaded parts and commit to an object.
    pub async fn complete_multipart_upload<C: ?Sized>(&self, _ctx: &C, upload: UploadRef<'_>, parts: Vec<CompletePart>, options: PutObjectOptions) -> Result<UploadInfo> {
        check_bucket(upload.dest.bucket_name)?;
        check_object(upload.dest.object_name)?;
        self.inner.complete_multipart_upload(upload, &parts, &options).await
    }

/// AbortMultipartUpload - Abort an incomplete upload.
    pub async fn abort_multipart_upload<C: ?Sized>(&self, _ctx: &C, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
        check_bucket(bucket)?;
        check_object(object)?;
        self.inner.perform_abort_multipart_upload(bucket, object, upload_id).await
    }

/// GetObject is a lower level API implemented to support reading
    /// partial objects and also downloading objects with special conditions
    /// matching etag, modtime etc.
    /// Returns (body, object info, response headers).
    pub async fn get_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: GetObjectOptions) -> Result<(Object, ObjectInfo, Header)> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        self.inner.get_object(bucket_name, object_name, &options).await
    }
}
