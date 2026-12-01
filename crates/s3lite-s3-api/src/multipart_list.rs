//! ListParts and ListMultipartUploads: the paging (markers, limits, prefix and delimiter) is the object layer's; this
//! module validates the limits, undoes the encryption overhead of the part sizes and ETags and shapes the answer.
use crate::convert::{etag, non_empty, ts};
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ListUploadsArgs, PartsPage, UploadRef};
use s3lite_services::cmd::{decrypt_object_meta_with, GLOBAL_SRV_DEFAULT_OWNER_ID, GLOBAL_SRV_DEFAULT_STORAGE_CLASS, MAX_UPLOADS_LIST, s3_encode_name, try_decrypt_e_tag};
use s3lite_services::internal::{crypto, http as xhttp};
use s3lite_types::reloc::api_shapes::MAX_PARTS_LIST;
use s3lite_types::cmd::{ListMultipartsInfo, ListPartsInfo, MultipartInfo, PartInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_MAX_PARTS, ERR_INVALID_MAX_UPLOADS, ERR_INVALID_PART_NUMBER_MARKER};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::dto::{
    ChecksumAlgorithm, ChecksumType, CommonPrefix, EncodingType, Initiator, ListMultipartUploadsInput,
    ListMultipartUploadsOutput, ListPartsInput, ListPartsOutput, MultipartUpload, Owner, Part,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn list_parts(request: S3Request<ListPartsInput>) -> S3Result<S3Response<ListPartsOutput>> {
    let i = &request.input;
    let context = Cx::of(&request);
    let page = parts_page(i)?;
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    let mut info = context.objects.list_object_parts(&context.ctx, upload, page, ObjectOptions::default()).await.map_err(|error| context.fail(&error))?;
    reveal_parts(&context, &mut info).await?;
    Ok(S3Response::new(parts_output(&info)))
}

fn parts_page(i: &ListPartsInput) -> S3Result<PartsPage> {
    let marker = i.part_number_marker.unwrap_or(0);
    let max = i.max_parts.unwrap_or(MAX_PARTS_LIST as i32);
    if marker < 0 {
        return Err(from_code(ERR_INVALID_PART_NUMBER_MARKER));
    }
    if max < 0 {
        return Err(from_code(ERR_INVALID_MAX_PARTS));
    }
    Ok(PartsPage { part_number_marker: marker, max_parts: max })
}

/// Encrypted parts are a little larger than the data and carry the sealed ETag; compressed parts are smaller. The client
/// sees the sizes and (for SSE-S3) the content MD5 of the data it sent.
async fn reveal_parts(context: &Cx, info: &mut ListPartsInfo) -> S3Result<()> {
    let (kind, encrypted) = crypto::is_encrypted(&info.user_defined);
    if encrypted {
        let sse_s3 = kind == crypto::S3;
        let key = if sse_s3 { object_key(context, info).await? } else { Vec::new() };
        for part in info.parts.iter_mut() {
            part.e_tag = try_decrypt_e_tag(&key, &part.e_tag, sse_s3);
            part.size = part.actual_size;
        }
    } else if info.user_defined.contains_key(&format!("{RESERVED_METADATA_PREFIX}compression")) {
        info.parts.iter_mut().for_each(|part| part.size = part.actual_size);
    }
    Ok(())
}

async fn object_key(context: &Cx, info: &ListPartsInfo) -> S3Result<Vec<u8>> {
    decrypt_object_meta_with(context.state.host_ports(), &[], &info.bucket, &info.object, &info.user_defined).await.map_err(|error| context.fail(&error))
}

fn owner() -> Owner {
    Owner { id: Some(GLOBAL_SRV_DEFAULT_OWNER_ID.to_string()), display_name: Some(GLOBAL_SRV_DEFAULT_OWNER_ID.to_string()) }
}

fn initiator() -> Initiator {
    Initiator { id: Some(GLOBAL_SRV_DEFAULT_OWNER_ID.to_string()), display_name: Some(GLOBAL_SRV_DEFAULT_OWNER_ID.to_string()) }
}

fn parts_output(info: &ListPartsInfo) -> ListPartsOutput {
    let storage_class = non_empty(&info.storage_class)
        .or_else(|| info.user_defined.get(xhttp::AMZ_STORAGE_CLASS).and_then(|class| non_empty(class)))
        .unwrap_or_else(|| GLOBAL_SRV_DEFAULT_STORAGE_CLASS.to_owned());
    ListPartsOutput {
        bucket: Some(info.bucket.clone()),
        key: Some(info.object.clone()),
        upload_id: Some(info.upload_id.clone()),
        storage_class: Some(storage_class.into()),
        initiator: Some(initiator()),
        owner: Some(owner()),
        max_parts: Some(info.max_parts),
        part_number_marker: Some(info.part_number_marker),
        next_part_number_marker: Some(info.next_part_number_marker),
        is_truncated: Some(info.is_truncated),
        checksum_algorithm: non_empty(&info.checksum_algorithm).map(ChecksumAlgorithm::from),
        checksum_type: non_empty(&info.checksum_type).map(ChecksumType::from),
        parts: Some(info.parts.iter().map(part_of).collect()),
        ..Default::default()
    }
}

fn part_of(part: &PartInfo) -> Part {
    let some = |text: &String| non_empty(text);
    Part {
        part_number: Some(part.part_number),
        e_tag: etag(&part.e_tag),
        size: Some(part.size),
        last_modified: Some(ts(&part.last_modified)),
        checksum_crc32: some(&part.checksum_crc32),
        checksum_crc32c: some(&part.checksum_crc32_c),
        checksum_sha1: some(&part.checksum_sha1),
        checksum_sha256: some(&part.checksum_sha256),
        checksum_crc64nvme: some(&part.checksum_crc64_nvme),
        ..Default::default()
    }
}

pub(crate) async fn list_multipart_uploads(
    request: S3Request<ListMultipartUploadsInput>,
) -> S3Result<S3Response<ListMultipartUploadsOutput>> {
    let i = &request.input;
    let context = Cx::of(&request);
    let max = i.max_uploads.unwrap_or(MAX_UPLOADS_LIST as i32);
    if max < 0 {
        return Err(from_code(ERR_INVALID_MAX_UPLOADS));
    }
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let (prefix, key_marker, upload_marker, delimiter) =
        (text(&i.prefix), text(&i.key_marker), text(&i.upload_id_marker), text(&i.delimiter));
    let args = ListUploadsArgs {
        bucket: &i.bucket,
        prefix: &prefix,
        key_marker: &key_marker,
        upload_id_marker: &upload_marker,
        delimiter: &delimiter,
        max_uploads: max,
    };
    let info = context.objects.list_multipart_uploads(&context.ctx, args).await.map_err(|error| context.fail(&error))?;
    let encoding = i.encoding_type.as_ref().map(|encoding_type| encoding_type.as_str().to_string()).unwrap_or_default();
    Ok(S3Response::new(uploads_output(&i.bucket, &info, &encoding)))
}

fn uploads_output(bucket: &str, info: &ListMultipartsInfo, encoding: &str) -> ListMultipartUploadsOutput {
    let enc = |name: &str| s3_encode_name(name, encoding);
    ListMultipartUploadsOutput {
        bucket: Some(bucket.to_string()),
        delimiter: non_empty(&enc(&info.delimiter)),
        encoding_type: non_empty(encoding).map(EncodingType::from),
        is_truncated: Some(info.is_truncated),
        prefix: Some(enc(&info.prefix)),
        key_marker: Some(enc(&info.key_marker)),
        next_key_marker: non_empty(&enc(&info.next_key_marker)),
        upload_id_marker: Some(info.upload_id_marker.clone()),
        next_upload_id_marker: non_empty(&info.next_upload_id_marker),
        max_uploads: Some(info.max_uploads),
        common_prefixes: common_prefixes(info, &enc),
        uploads: Some(info.uploads.iter().map(|upload| upload_of(upload, &enc)).collect()),
        ..Default::default()
    }
}

fn common_prefixes(info: &ListMultipartsInfo, enc: &dyn Fn(&str) -> String) -> Option<Vec<CommonPrefix>> {
    let list: Vec<CommonPrefix> = info.common_prefixes.iter().map(|common_prefix| CommonPrefix { prefix: Some(enc(common_prefix)) }).collect();
    (!list.is_empty()).then_some(list)
}

fn upload_of(upload: &MultipartInfo, enc: &dyn Fn(&str) -> String) -> MultipartUpload {
    MultipartUpload {
        upload_id: Some(upload.upload_id.clone()),
        key: Some(enc(&upload.object)),
        initiated: Some(ts(&upload.initiated)),
        initiator: Some(initiator()),
        owner: Some(owner()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
