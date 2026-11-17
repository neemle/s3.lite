//! ListParts and ListMultipartUploads: the paging (markers, limits, prefix and delimiter) is the object layer's; this
//! module validates the limits, undoes the encryption overhead of the part sizes and ETags and shapes the answer.
use crate::convert::{etag, non_empty, ts};
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ListUploadsArgs, PartsPage, UploadRef};
use s3lite_services::cmd::{decryptObjectMetaWith, globalSrvDefaultOwnerID, maxUploadsList, s3EncodeName, tryDecryptETag};
use s3lite_services::internal::crypto;
use s3lite_types::reloc::api_shapes::maxPartsList;
use s3lite_types::cmd::{ListMultipartsInfo, ListPartsInfo, MultipartInfo, PartInfo};
use s3lite_types::reloc::api_errors::{ErrInvalidMaxParts, ErrInvalidMaxUploads, ErrInvalidPartNumberMarker};
use s3lite_types::reloc::reserved::ReservedMetadataPrefix;
use s3s::dto::{
    ChecksumAlgorithm, ChecksumType, CommonPrefix, EncodingType, Initiator, ListMultipartUploadsInput,
    ListMultipartUploadsOutput, ListPartsInput, ListPartsOutput, MultipartUpload, Owner, Part,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn list_parts(req: S3Request<ListPartsInput>) -> S3Result<S3Response<ListPartsOutput>> {
    let i = &req.input;
    let cx = Cx::of("ListObjectParts", &req, &i.bucket, &i.key)?;
    let page = parts_page(i)?;
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    let mut info = cx.objects.ListObjectParts(&cx.ctx, upload, page, ObjectOptions::default()).await.map_err(|e| cx.fail(&e))?;
    reveal_parts(&cx, &mut info).await?;
    Ok(S3Response::new(parts_output(&info)))
}

fn parts_page(i: &ListPartsInput) -> S3Result<PartsPage> {
    let marker = i.part_number_marker.unwrap_or(0);
    let max = i.max_parts.unwrap_or(maxPartsList as i32);
    if marker < 0 {
        return Err(from_code(ErrInvalidPartNumberMarker));
    }
    if max < 0 {
        return Err(from_code(ErrInvalidMaxParts));
    }
    Ok(PartsPage { partNumberMarker: marker, maxParts: max })
}

/// Encrypted parts are a little larger than the data and carry the sealed ETag; compressed parts are smaller. The client
/// sees the sizes and (for SSE-S3) the content MD5 of the data it sent.
async fn reveal_parts(cx: &Cx, info: &mut ListPartsInfo) -> S3Result<()> {
    let (kind, encrypted) = crypto::IsEncrypted(&info.UserDefined);
    if encrypted {
        let sse_s3 = kind == crypto::S3;
        let key = if sse_s3 { object_key(cx, info).await? } else { Vec::new() };
        for p in info.Parts.iter_mut() {
            p.ETag = tryDecryptETag(&key, &p.ETag, sse_s3);
            p.Size = p.ActualSize;
        }
    } else if info.UserDefined.contains_key(&format!("{ReservedMetadataPrefix}compression")) {
        info.Parts.iter_mut().for_each(|p| p.Size = p.ActualSize);
    }
    Ok(())
}

async fn object_key(cx: &Cx, info: &ListPartsInfo) -> S3Result<Vec<u8>> {
    decryptObjectMetaWith(&cx.state.cfg, &[], &info.Bucket, &info.Object, &info.UserDefined).await.map_err(|e| cx.fail(&e))
}

fn owner() -> Owner {
    Owner { id: Some(globalSrvDefaultOwnerID.to_string()), display_name: Some(globalSrvDefaultOwnerID.to_string()) }
}

fn initiator() -> Initiator {
    Initiator { id: Some(globalSrvDefaultOwnerID.to_string()), display_name: Some(globalSrvDefaultOwnerID.to_string()) }
}

fn parts_output(info: &ListPartsInfo) -> ListPartsOutput {
    ListPartsOutput {
        bucket: Some(info.Bucket.clone()),
        key: Some(info.Object.clone()),
        upload_id: Some(info.UploadID.clone()),
        storage_class: Some(s3lite_services::cmd::globalSrvDefaultStorageClass.to_string().into()),
        initiator: Some(initiator()),
        owner: Some(owner()),
        max_parts: Some(info.MaxParts),
        part_number_marker: Some(info.PartNumberMarker),
        next_part_number_marker: Some(info.NextPartNumberMarker),
        is_truncated: Some(info.IsTruncated),
        checksum_algorithm: non_empty(&info.ChecksumAlgorithm).map(ChecksumAlgorithm::from),
        checksum_type: non_empty(&info.ChecksumType).map(ChecksumType::from),
        parts: Some(info.Parts.iter().map(part_of).collect()),
        ..Default::default()
    }
}

fn part_of(p: &PartInfo) -> Part {
    let some = |s: &String| non_empty(s);
    Part {
        part_number: Some(p.PartNumber),
        e_tag: etag(&p.ETag),
        size: Some(p.Size),
        last_modified: Some(ts(&p.LastModified)),
        checksum_crc32: some(&p.ChecksumCRC32),
        checksum_crc32c: some(&p.ChecksumCRC32C),
        checksum_sha1: some(&p.ChecksumSHA1),
        checksum_sha256: some(&p.ChecksumSHA256),
        checksum_crc64nvme: some(&p.ChecksumCRC64NVME),
        ..Default::default()
    }
}

pub(crate) async fn list_multipart_uploads(
    req: S3Request<ListMultipartUploadsInput>,
) -> S3Result<S3Response<ListMultipartUploadsOutput>> {
    let i = &req.input;
    let cx = Cx::of("ListMultipartUploads", &req, &i.bucket, "")?;
    let max = i.max_uploads.unwrap_or(maxUploadsList as i32);
    if max < 0 {
        return Err(from_code(ErrInvalidMaxUploads));
    }
    let text = |o: &Option<String>| o.clone().unwrap_or_default();
    let (prefix, key_marker, upload_marker, delimiter) =
        (text(&i.prefix), text(&i.key_marker), text(&i.upload_id_marker), text(&i.delimiter));
    let args = ListUploadsArgs {
        bucket: &i.bucket,
        prefix: &prefix,
        keyMarker: &key_marker,
        uploadIDMarker: &upload_marker,
        delimiter: &delimiter,
        maxUploads: max,
    };
    let info = cx.objects.ListMultipartUploads(&cx.ctx, args).await.map_err(|e| cx.fail(&e))?;
    let encoding = i.encoding_type.as_ref().map(|e| e.as_str().to_string()).unwrap_or_default();
    Ok(S3Response::new(uploads_output(&i.bucket, &info, &encoding)))
}

fn uploads_output(bucket: &str, info: &ListMultipartsInfo, encoding: &str) -> ListMultipartUploadsOutput {
    let enc = |s: &str| s3EncodeName(s, encoding);
    ListMultipartUploadsOutput {
        bucket: Some(bucket.to_string()),
        delimiter: non_empty(&enc(&info.Delimiter)),
        encoding_type: non_empty(encoding).map(EncodingType::from),
        is_truncated: Some(info.IsTruncated),
        prefix: Some(enc(&info.Prefix)),
        key_marker: Some(enc(&info.KeyMarker)),
        next_key_marker: non_empty(&enc(&info.NextKeyMarker)),
        upload_id_marker: Some(info.UploadIDMarker.clone()),
        next_upload_id_marker: non_empty(&info.NextUploadIDMarker),
        max_uploads: Some(info.MaxUploads),
        common_prefixes: common_prefixes(info, &enc),
        uploads: Some(info.Uploads.iter().map(|u| upload_of(u, &enc)).collect()),
        ..Default::default()
    }
}

fn common_prefixes(info: &ListMultipartsInfo, enc: &dyn Fn(&str) -> String) -> Option<Vec<CommonPrefix>> {
    let list: Vec<CommonPrefix> = info.CommonPrefixes.iter().map(|p| CommonPrefix { prefix: Some(enc(p)) }).collect();
    (!list.is_empty()).then_some(list)
}

fn upload_of(u: &MultipartInfo, enc: &dyn Fn(&str) -> String) -> MultipartUpload {
    MultipartUpload {
        upload_id: Some(u.UploadID.clone()),
        key: Some(enc(&u.Object)),
        initiated: Some(ts(&u.Initiated)),
        initiator: Some(initiator()),
        owner: Some(owner()),
        ..Default::default()
    }
}
