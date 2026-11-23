use md5::{Digest, Md5};
use parking_lot::Mutex;
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use crate::repl_bed::remote_s3::remote_version::RemoteVersion;
use crate::repl_bed::remote_s3::upload::Upload;
use crate::repl_bed::remote_s3::remote_state::RemoteState;
use crate::repl_bed::remote_s3::call_object::{decoded_body, error, find_version, next_version_id, stored_headers};

pub(super) fn get_tagging(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let Some(version) = find_version(state, request, key) else {
        return error(404, "NoSuchKey", "the key does not exist");
    };
    let tags: String = version.tags.iter().map(|(name, value)| format!("<Tag><Key>{name}</Key><Value>{value}</Value></Tag>")).collect();
    Resp::xml(200, &format!("<Tagging><TagSet>{tags}</TagSet></Tagging>"))
}

pub(super) fn start_upload(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    state.next_id += 1;
    let upload_id = format!("upload-{}", state.next_id);
    state.uploads.insert(upload_id.clone(), Upload { key: key.to_string(), parts: BTreeMap::new(), headers: stored_headers(request) });
    Resp::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{}</Bucket><Key>{key}</Key><UploadId>{upload_id}</UploadId></InitiateMultipartUploadResult>", state.bucket))
}

pub(super) fn put_part(state: &mut RemoteState, request: &Req) -> Resp {
    let part_number: u32 = request.query_value("partNumber").and_then(|number| number.parse().ok()).unwrap_or(0);
    let data = decoded_body(request);
    let etag = hex::encode(Md5::digest(&data));
    match state.uploads.get_mut(request.query_value("uploadId").unwrap_or_default()) {
        Some(upload) => {
            upload.parts.insert(part_number, data);
            Resp::ok().header("ETag", &format!("\"{etag}\""))
        }
        None => error(404, "NoSuchUpload", "no such upload"),
    }
}

pub(super) fn complete_upload(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let Some(upload) = state.uploads.remove(request.query_value("uploadId").unwrap_or_default()) else {
        return error(404, "NoSuchUpload", "no such upload");
    };
    let body = request.body_str();
    let mut data = Vec::new();
    let mut part_count = 0;
    for number in body.split("<PartNumber>").skip(1).filter_map(|part| part.split("</PartNumber>").next()).filter_map(|number| number.parse::<u32>().ok()) {
        let Some(part) = upload.parts.get(&number) else {
            return error(400, "InvalidPart", "a part is missing");
        };
        data.extend_from_slice(part);
        part_count += 1;
    }
    let version_id = next_version_id(state);
    let version = RemoteVersion { version_id: version_id.clone(), data, headers: upload.headers, ..Default::default() };
    let etag = format!("{}-{part_count}", version.etag());
    state.versions.entry(upload.key).or_default().push(version);
    Resp::xml(200, &format!("<CompleteMultipartUploadResult><Bucket>{}</Bucket><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag></CompleteMultipartUploadResult>", state.bucket)).header("x-amz-version-id", &version_id)
}
