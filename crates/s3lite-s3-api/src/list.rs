//! ListObjectsV2: the arguments are validated like `ListObjectsV2Handler` does, the keys are url-encoded on request, the
//! continuation tokens travel base64-encoded and the owner is shown on request (`fetch-owner`).
use crate::ctx::Cx;
use crate::errors::from_code;
use crate::list_common::{document_of, named, object_of, owner, reveal_etags, with_every_tag, View};
use base64::Engine as _;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_ports::ports::object::ListObjectsV2Args;
use s3lite_types::cmd::ListObjectsV2Info;
use s3lite_types::reloc::api_errors::ERR_INCORRECT_CONTINUATION_TOKEN;
use s3s::dto::{ListObjectsV2Input, ListObjectsV2Output};
use s3s::{S3Request, S3Response, S3Result};

/// The query of one listing: what the view holds, the decoded continuation token, the start key and the owner switch.
struct Query {
    bucket: String,
    view: View,
    token: String,
    start_after: String,
    fetch_owner: bool,
}

impl Query {
    fn of(i: &ListObjectsV2Input) -> S3Result<Query> {
        let view = View::of(i.prefix.as_ref(), i.delimiter.as_ref(), i.encoding_type.as_ref(), i.max_keys);
        let token = decode_token(i.continuation_token.as_deref())?;
        view.check(&token)?;
        Ok(Query {
            bucket: i.bucket.clone(),
            view,
            token,
            start_after: i.start_after.clone().unwrap_or_default(),
            fetch_owner: i.fetch_owner.unwrap_or(false),
        })
    }

    fn args(&self) -> ListObjectsV2Args<'_> {
        ListObjectsV2Args {
            bucket: &self.bucket,
            prefix: &self.view.prefix,
            continuation_token: &self.token,
            delimiter: &self.view.delimiter,
            max_keys: self.view.max_keys,
            fetch_owner: self.fetch_owner,
            start_after: &self.start_after,
        }
    }
}

/// A continuation token that is present must not be empty and must be base64 (the object layer's token is opaque to clients).
fn decode_token(raw: Option<&str>) -> S3Result<String> {
    let Some(raw) = raw else { return Ok(String::new()) };
    if raw.is_empty() {
        return Err(from_code(ERR_INCORRECT_CONTINUATION_TOKEN));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(raw).map_err(|_| from_code(ERR_INCORRECT_CONTINUATION_TOKEN))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn encode_token(token: &str) -> Option<String> {
    (!token.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(token.as_bytes()))
}

pub(crate) async fn list_objects_v2(request: S3Request<ListObjectsV2Input>) -> S3Result<S3Response<ListObjectsV2Output>> {
    let context = Cx::of(&request);
    let query = Query::of(&request.input)?;
    // The bucket must exist: a listing of a bucket that is not there is NoSuchBucket, not an empty page.
    context.objects.get_bucket_info(&context.ctx, &query.bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let mut info = context.objects.list_objects_v2(&context.ctx, query.args()).await.map_err(|error| context.fail(&error))?;
    reveal_etags(&context, &mut info.objects).await?;
    let mut response = S3Response::new(output(&context, &query, &info));
    if let Some(contents) = with_every_tag(response.output.contents.as_deref()) {
        response.extensions.insert(document_of(&ListObjectsV2Output { contents: Some(contents), ..response.output.clone() }));
    }
    Ok(response)
}

fn output(context: &Cx, query: &Query, info: &ListObjectsV2Info) -> ListObjectsV2Output {
    let who = query.fetch_owner.then(owner);
    let contents: Vec<_> = named(&info.objects).map(|object| object_of(context, &query.view, object, who.clone())).collect();
    let prefixes = query.view.common_prefixes(&info.prefixes);
    ListObjectsV2Output {
        name: Some(query.bucket.clone()),
        prefix: Some(query.view.enc(&query.view.prefix)),
        delimiter: query.view.encoded(&query.view.delimiter),
        start_after: query.view.encoded(&query.start_after),
        encoding_type: query.view.encoding_type(),
        max_keys: Some(query.view.max_keys),
        key_count: Some((contents.len() + prefixes.as_ref().map_or(0, Vec::len)) as i32),
        is_truncated: Some(info.is_truncated),
        continuation_token: encode_token(&query.token),
        next_continuation_token: encode_token(&info.next_continuation_token),
        contents: Some(contents),
        common_prefixes: prefixes,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
