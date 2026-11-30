//! RestoreObject, step by step like the old `PostRestoreObjectHandler`: the request is validated, the transitioned object
//! is resolved, a native restore registers its attempt (and the restore lock) on the version, the reply goes out and a
//! background task rehydrates the object (or evaluates the select query of a SELECT restore).
use crate::ctx::{event_params, Cx};
use crate::errors::from_api;
use anyhow::Error;
use s3lite_ports::cmd::object_api_interface::{ObjectOptions, TransitionOptions};
use s3lite_ports::cmd::engine_vocab::RestoreOwner;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_services::cmd::{
    EventArgs, native_restore_available, post_restore_opts, s3_log_if, TransitionedObjectRead,
    send_event_to, block_on_sync, ErrorCodeMapExt, RestoreObjectRequestValidate,
};
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::internal::{event, handlers, s3select};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_services::internal::ioutil::IoCloser;
use s3lite_types::cmd::{RestoreAttempt, ObjectInfo, RestoreError};
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_BUSY, ERR_EMPTY_REQUEST_BODY, ERR_INVALID_OBJECT_STATE, ERR_MALFORMED_XML,
    ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS,
};
use s3lite_types::reloc::ilm::{parse_restore_request, RestoreObjectRequest, SelectParameters, SELECT_RESTORE_REQUEST};
use s3s::dto::{RestoreObjectInput, RestoreObjectOutput, RestoreRequest};
use s3s::xml::{Serialize, Serializer};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::sync::Arc;

mod output;

use output::{Destination, SelectRecords};

/// What a native restore registered on the version: the attempt, the restore lock and the request date.
struct Started {
    info: ObjectInfo,
    attempt: RestoreAttempt,
    owner: Option<Arc<RestoreOwner>>,
    date: String,
}

/// The restore lock is released with the registration, also on a path that does not reach the restore (a dropped request,
/// a refused event); the restore worker releases it as well, twice is a no-op.
impl Drop for Started {
    fn drop(&mut self) {
        if let Some(owner) = &self.owner {
            owner.release();
        }
    }
}

/// Everything the background task needs; it outlives the request.
struct Job {
    cx: Cx,
    bucket: String,
    key: String,
    rreq: Arc<RestoreObjectRequest>,
    info: ObjectInfo,
    opts: ObjectOptions,
    started: Option<Started>,
    select: Option<(SelectParameters, Destination)>,
    expiry: s3lite_time::Timestamp,
    event: EventArgs,
}

pub(crate) async fn restore_object(request: S3Request<RestoreObjectInput>) -> S3Result<S3Response<RestoreObjectOutput>> {
    let i = &request.input;
    let context = Cx::of(&request);
    let Some(typed) = &i.restore_request else {
        return Err(context.deny(ERR_EMPTY_REQUEST_BODY));
    };
    let mut options = post_restore_opts(&context.state.buckets, &context.ctx, &context.head, &i.bucket, &i.key).await.map_err(|error| context.fail(&error))?;
    // Preserve a failed restore read even before the request body is parsed.
    options.transition.restore_request = Some(Arc::new(RestoreObjectRequest::default()));
    let mut info = transitioned(&context, i, &options).await?;
    let rreq = Arc::new(parse_request(&context, typed).await?);
    options.transition.restore_request = Some(rreq.clone());
    let expiry = lifecycle::expected_expiry_time(utc_now(), rreq.days as isize);
    let native = rreq.type_ != SELECT_RESTORE_REQUEST;
    let started = if native { register(&context, i, (&options, &info, &expiry)).await? } else { None };
    if native && started.is_none() {
        // A restored copy was still there: only its expiry was renewed.
        return Ok(S3Response::new(RestoreObjectOutput::default()));
    }
    if let Some(started) = &started {
        info = started.info.clone();
    }
    launch(context, i, (rreq, options, info, expiry), started).await
}

/// The target object, resolved without the object lock (the status step takes the restore lock and then the object lock);
/// only a transitioned object can be restored.
async fn transitioned(context: &Cx, i: &RestoreObjectInput, options: &ObjectOptions) -> S3Result<ObjectInfo> {
    let mut pre = options.clone();
    pre.no_lock = true;
    let info = context.objects.get_object_info(&context.ctx, &i.bucket, &i.key, pre).await.map_err(|error| context.fail(&error))?;
    if info.transitioned_object.status != lifecycle::TRANSITION_COMPLETE {
        return Err(context.deny(ERR_INVALID_OBJECT_STATE));
    }
    Ok(info)
}

/// The typed request of s3s as our restore request: it is written back as XML and read by `parseRestoreRequest`, so the
/// select parameters are parsed exactly as the old handler parsed the body; then validated.
async fn parse_request(context: &Cx, typed: &RestoreRequest) -> S3Result<RestoreObjectRequest> {
    let malformed = |err: Error| {
        let mut api = ERROR_CODES.to_api_err(ERR_MALFORMED_XML);
        api.description = err.to_string();
        from_api(api)
    };
    let mut xml = Vec::new();
    typed.serialize(&mut Serializer::new(&mut xml)).map_err(|error| malformed(error.into()))?;
    let mut rreq = parse_restore_request(xml.as_slice()).map_err(malformed)?;
    // S3 wraps its MetadataEntry list in UserMetadata. The legacy XML parser expects unwrapped entries.
    if let Some(entries) = typed
        .output_location
        .as_ref()
        .and_then(|location| location.s3.as_ref())
        .and_then(|location| location.user_metadata.as_ref())
    {
        rreq.output_location.s3.user_metadata = entries
            .iter()
            .map(|entry| s3lite_types::reloc::ilm::MetadataEntry {
                name: entry.name.clone().unwrap_or_default(),
                value: entry.value.clone().unwrap_or_default(),
            })
            .collect();
    }
    if rreq.days < 0 && rreq.type_ != SELECT_RESTORE_REQUEST {
        return Err(malformed(anyhow::anyhow!("restoration days should be at least 1")));
    }
    rreq.validate(&context.ctx, context.objects.clone()).await.map_err(malformed)?;
    Ok(rreq)
}

/// A native restore marks the version ongoing (or renews a restored copy that is still there: nothing more to do, `None`).
async fn register(context: &Cx, i: &RestoreObjectInput, plan: (&ObjectOptions, &ObjectInfo, &s3lite_time::Timestamp)) -> S3Result<Option<Started>> {
    let (options, info, expiry) = plan;
    // Native restore needs every server to follow the restore lock and the staged commit; refuse it, writing nothing,
    // while that is not established.
    if let Err(error) = native_restore_available(&context.state.ilm, &context.state.notify, &context.ctx).await {
        let mut api = ERROR_CODES.to_api_err(ERR_BUSY);
        api.code = "ServiceUnavailable".to_string();
        api.description = error.to_string();
        return Err(from_api(api));
    }
    let mut status_opts = options.clone();
    status_opts.transition.restore_expiry = *expiry;
    let target = ObjectRef::new(&i.bucket, &i.key);
    let mut status = context.objects.restore_request(&GLOBAL_CONTEXT, target, status_opts, info.clone()).await.map_err(|error| status_error(context, &error))?;
    // Events keep the version ID as this request resolved it.
    status.obj_info.version_id = info.version_id.clone();
    let Some(attempt) = status.attempt.clone() else { return Ok(None) };
    Ok(Some(Started { info: status.obj_info.clone(), attempt, owner: status.owner.clone(), date: status.date.clone() }))
}

fn status_error(context: &Cx, err: &Error) -> S3Error {
    if s3lite_errkit::has(err, &RestoreError::RestoreInProgress) {
        return context.deny(ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS);
    }
    let state = s3lite_errkit::find::<_, s3lite_types::cmd::InvalidObjectState>(err).is_some();
    if state || s3lite_errkit::find::<_, s3lite_types::cmd::MethodNotAllowed>(err).is_some() {
        return context.deny(ERR_INVALID_OBJECT_STATE);
    }
    // Such as a read quorum error while telling whether it restores.
    context.fail(err)
}

/// Replies and starts the background task; the restore output path is only reported for a restore into a bucket.
async fn launch(
    context: Cx,
    i: &RestoreObjectInput,
    plan: (Arc<RestoreObjectRequest>, ObjectOptions, ObjectInfo, s3lite_time::Timestamp),
    started: Option<Started>,
) -> S3Result<S3Response<RestoreObjectOutput>> {
    let (rreq, options, info, expiry) = plan;
    let select = match rreq.select_parameters.clone() {
        Some(parameters) => Some((parameters, Destination::prepare(&context, &rreq.output_location.s3).await?)),
        None => None,
    };
    let path = select.as_ref().map(|(_, destination)| destination.path());
    let args = access_event(&context, &i.bucket, &info).await;
    send_event_to(context.state, EventArgs { event_name: event::OBJECT_RESTORE_POST, ..args.clone() });
    let status = started.is_some().then_some(http::StatusCode::ACCEPTED);
    let job = Job { cx: context, bucket: i.bucket.clone(), key: i.key.clone(), rreq, info, opts: options, started, select, expiry, event: args };
    tokio::spawn(run(job));
    let out = RestoreObjectOutput { restore_output_path: path, ..Default::default() };
    let mut response = S3Response::new(out);
    response.status = status;
    Ok(response)
}

async fn access_event(context: &Cx, bucket: &str, info: &ObjectInfo) -> EventArgs {
    EventArgs {
        bucket_name: bucket.to_string(),
        object: info.clone(),
        req_params: event_params(context.state.host_ports(), &context.ctx, &context.head),
        user_agent: context.head.value("User-Agent"),
        host: handlers::get_source_ip(&context.head.source()),
        ..Default::default()
    }
}

/// The background half: a SELECT restore evaluates the query over the tiered object, a native one rehydrates it.
async fn run(mut job: Job) {
    let outcome = match job.select.take() {
        Some((parameters, destination)) => select(&job, &parameters, destination).await,
        None => rehydrate(&job).await,
    };
    if let Err(error) = outcome {
        let what = format!("Unable to restore transitioned bucket/object {}/{}: {}", job.bucket, job.key, error);
        s3_log_if(&job.cx.ctx, Some(anyhow::anyhow!(what)), &[]);
    }
}

/// The restore of the stored data into the bucket, then the ObjectRestore:Completed event.
async fn rehydrate(job: &Job) -> anyhow::Result<()> {
    let Some(started) = &job.started else { return Ok(()) };
    let transition = TransitionOptions {
        restore_request: Some(job.rreq.clone()),
        restore_expiry: job.expiry,
        attempt: Some(Arc::new(started.attempt.clone())),
        owner: started.owner.clone(),
        restore_date: started.date.clone(),
        ..Default::default()
    };
    let options = ObjectOptions {
        transition: transition,
        version_id: started.attempt.version_id.clone(),
        versioned: job.opts.versioned,
        version_suspended: job.opts.version_suspended,
        ..Default::default()
    };
    job.cx.objects.restore_transitioned_object(&GLOBAL_CONTEXT, &job.bucket, &job.key, options).await?;
    send_event_to(job.cx.state, EventArgs { event_name: event::OBJECT_RESTORE_COMPLETED, ..job.event.clone() });
    Ok(())
}

/// A SELECT restore reads the transitioned object from its tier and evaluates the query over it.
async fn select(job: &Job, parameters: &SelectParameters, destination: Destination) -> anyhow::Result<()> {
    let records = SelectRecords::new()?;
    let mut sel: s3select::S3Select = parameters.s3_select.open(Box::new(segment_reader(job)?))?;
    let evaluated = crate::select::evaluate_with_sink(&mut sel, records.sink()).await;
    let _ = sel.close();
    evaluated?;
    destination.store(records).await
}

/// The tier object as the seekable reader the select engine reads (every seek reopens the tier reader at the offset).
fn segment_reader(job: &Job) -> anyhow::Result<s3select::ObjectReadSeekCloser> {
    let size = job.info.get_actual_size()?;
    let state = job.cx.state;
    let (bucket, key, info, header) = (job.bucket.clone(), job.key.clone(), job.info.clone(), job.cx.head.headers.clone());
    let opener = move |offset: i64| -> anyhow::Result<Box<dyn s3lite_services::internal::ioutil::IoReadCloser + Send>> {
        let rs = s3lite_types::cmd::HTTPRangeSpec { is_suffix_length: false, start: offset, end: -1 };
        let options = ObjectOptions { version_id: info.version_id.clone(), ..Default::default() };
        let read = TransitionedObjectRead {
            config: state.host_ports(),
            tiers: &state.tiers,
            ctx: &GLOBAL_CONTEXT,
            object: ObjectRef::new(&bucket, &key),
            range: Some(&rs),
            headers: &header,
            info: &info,
            options,
        }
        .open();
        Ok(Box::new(SegmentReader { gr: block_on_sync(read)? }))
    };
    Ok(s3select::new_object_read_seek_closer(Box::new(opener), size))
}

/// Adapts a tier reader to the blocking reader the select engine reads from.
struct SegmentReader {
    gr: GetObjectReader,
}

impl std::io::Read for SegmentReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        block_on_sync(tokio::io::AsyncReadExt::read(&mut self.gr.reader, buffer))
    }
}

impl IoCloser for SegmentReader {
    fn close(&mut self) -> anyhow::Result<()> {
        self.gr.close()
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod select_output_tests;
