//! ListObjects (version 1): the marker pages the listing, the owner is always shown, `NextMarker` is always returned.
use crate::ctx::Cx;
use crate::list_common::{document_of, named, object_of, owner, reveal_etags, with_every_tag, View};
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_ports::ports::object::ListObjectsArgs;
use s3lite_types::cmd::ListObjectsInfo;
use s3s::dto::{ListObjectsInput, ListObjectsOutput};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn list_objects(request: S3Request<ListObjectsInput>) -> S3Result<S3Response<ListObjectsOutput>> {
    let i = &request.input;
    let context = Cx::of(&request);
    let view = View::of(i.prefix.as_ref(), i.delimiter.as_ref(), i.encoding_type.as_ref(), i.max_keys);
    let marker = i.marker.clone().unwrap_or_default();
    view.check(&marker)?;
    let args = ListObjectsArgs { bucket: &i.bucket, prefix: &view.prefix, marker: &marker, delimiter: &view.delimiter, max_keys: view.max_keys };
    // The bucket must exist: a listing of a bucket that is not there is NoSuchBucket, not an empty page.
    context.objects.get_bucket_info(&context.ctx, &i.bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let mut info = context.objects.list_objects(&context.ctx, args).await.map_err(|error| context.fail(&error))?;
    reveal_etags(&context, &mut info.objects).await?;
    let mut response = S3Response::new(output(&context, (&i.bucket, &marker), &view, &info));
    if let Some(contents) = with_every_tag(response.output.contents.as_deref()) {
        response.extensions.insert(document_of(&ListObjectsOutput { contents: Some(contents), ..response.output.clone() }));
    }
    Ok(response)
}

fn output(context: &Cx, page: (&str, &str), view: &View, info: &ListObjectsInfo) -> ListObjectsOutput {
    let (bucket, marker) = page;
    let contents = named(&info.objects).map(|object| object_of(context, view, object, Some(owner()))).collect();
    ListObjectsOutput {
        name: Some(bucket.to_string()),
        prefix: Some(view.enc(&view.prefix)),
        marker: Some(view.enc(marker)),
        next_marker: view.encoded(&info.next_marker),
        delimiter: view.encoded(&view.delimiter),
        encoding_type: view.encoding_type(),
        max_keys: Some(view.max_keys),
        is_truncated: Some(info.is_truncated),
        contents: Some(contents),
        common_prefixes: view.common_prefixes(&info.prefixes),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
