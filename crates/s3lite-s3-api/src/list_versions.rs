//! ListObjectVersions: versions and delete markers in key order, `null` for the version of an unversioned write, the
//! key marker and the version-id marker page the listing.
use crate::convert::{etag, non_empty, ts};
use crate::ctx::Cx;
use crate::list_common::{named, owner, reveal_etags, storage_class, View};
use crate::reply::XmlDocument;
use crate::sure::sure;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_ports::ports::object::ListVersionsArgs;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_types::cmd::{ListObjectVersionsInfo, ObjectInfo};
use s3s::dto::{DeleteMarkerEntry, ListObjectVersionsInput, ListObjectVersionsOutput, ObjectVersion};
use s3s::xml::{Serialize, Serializer};
use s3s::{S3Request, S3Response, S3Result};

/// The paging of one listing: what the view holds and the two markers.
struct Page {
    view: View,
    key_marker: String,
    version_marker: String,
}

pub(crate) async fn list_object_versions(
    request: S3Request<ListObjectVersionsInput>,
) -> S3Result<S3Response<ListObjectVersionsOutput>> {
    let i = &request.input;
    let context = Cx::of(&request);
    let view = View::of(i.prefix.as_ref(), i.delimiter.as_ref(), i.encoding_type.as_ref(), i.max_keys);
    let page = Page {
        view,
        key_marker: i.key_marker.clone().unwrap_or_default(),
        version_marker: i.version_id_marker.clone().unwrap_or_default(),
    };
    page.view.check(&page.key_marker)?;
    let args = ListVersionsArgs {
        bucket: &i.bucket,
        prefix: &page.view.prefix,
        marker: &page.key_marker,
        version_marker: &page.version_marker,
        delimiter: &page.view.delimiter,
        max_keys: page.view.max_keys,
    };
    // The bucket must exist: a listing of a bucket that is not there is NoSuchBucket, not an empty page.
    context.objects.get_bucket_info(&context.ctx, &i.bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let mut info = context.objects.list_object_versions(&context.ctx, args).await.map_err(|error| context.fail(&error))?;
    reveal_etags(&context, &mut info.objects).await?;
    let mut response = S3Response::new(output(&context, &i.bucket, &page, &info));
    if response.output.delete_markers.as_ref().is_some_and(|markers| !markers.is_empty()) {
        response.extensions.insert(XmlDocument(document(&response.output)));
    }
    Ok(response)
}

/// The document of a listing with delete markers: as s3s writes it, with the empty `ETag` element the original server
/// puts into every delete marker entry and the entry type of s3s has no field for.
fn document(output: &ListObjectVersionsOutput) -> Vec<u8> {
    let mut written = Vec::new();
    let mut serializer = Serializer::new(&mut written);
    // the document is written to memory: nothing can fail
    sure(serializer.decl().and_then(|()| Serialize::serialize(output, &mut serializer)));
    let written = sure(String::from_utf8(written));
    // values are written escaped, so these texts occur as tags only
    let mut parts = written.split("<DeleteMarker>");
    let mut marked = parts.next().unwrap_or_default().to_string();
    for entry in parts {
        marked.push_str("<DeleteMarker>");
        marked.push_str(&entry.replacen("</LastModified>", "</LastModified><ETag></ETag>", 1));
    }
    marked.into_bytes()
}

fn output(context: &Cx, bucket: &str, page: &Page, info: &ListObjectVersionsInfo) -> ListObjectVersionsOutput {
    let view = &page.view;
    let (markers, versions): (Vec<&ObjectInfo>, Vec<&ObjectInfo>) = named(&info.objects).partition(|object| object.delete_marker);
    ListObjectVersionsOutput {
        name: Some(bucket.to_string()),
        prefix: Some(view.enc(&view.prefix)),
        key_marker: Some(view.enc(&page.key_marker)),
        version_id_marker: Some(page.version_marker.clone()),
        next_key_marker: view.encoded(&info.next_marker),
        next_version_id_marker: non_empty(&info.next_version_id_marker),
        delimiter: view.encoded(&view.delimiter),
        encoding_type: view.encoding_type(),
        max_keys: Some(view.max_keys),
        is_truncated: Some(info.is_truncated),
        versions: Some(versions.into_iter().map(|object| version_of(context, view, object)).collect()),
        delete_markers: Some(markers.into_iter().map(|object| marker_of(view, object)).collect()),
        common_prefixes: view.common_prefixes(&info.prefixes),
        ..Default::default()
    }
}

/// The version id a client sees: `null` for the version a non-versioned write made.
fn version_id(object: &ObjectInfo) -> Option<String> {
    Some(if object.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { object.version_id.clone() })
}

fn version_of(context: &Cx, view: &View, object: &ObjectInfo) -> ObjectVersion {
    ObjectVersion {
        key: Some(view.enc(&object.name)),
        version_id: version_id(object),
        is_latest: Some(object.is_latest),
        last_modified: Some(ts(&object.mod_time)),
        e_tag: etag(&object.e_tag),
        size: Some(object.size),
        storage_class: Some(storage_class(context, object).into()),
        owner: Some(owner()),
        ..Default::default()
    }
}

fn marker_of(view: &View, object: &ObjectInfo) -> DeleteMarkerEntry {
    DeleteMarkerEntry {
        key: Some(view.enc(&object.name)),
        version_id: version_id(object),
        is_latest: Some(object.is_latest),
        last_modified: Some(ts(&object.mod_time)),
        owner: Some(owner()),
    }
}

#[cfg(test)]
mod tests;
