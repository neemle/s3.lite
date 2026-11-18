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
    EventArgs, get_transitioned_object_reader, native_restore_available, post_restore_opts, s3_log_if,
    send_event_to, block_on_sync, ErrorCodeMapExt, RestoreObjectRequestValidate,
};
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::internal::{event, handlers, s3select};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_services::internal::ioutil::IoCloser;
use s3lite_types::cmd::{RestoreAttempt, ObjectInfo, RestoreError};
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_BUSY, ERR_EMPTY_REQUEST_BODY, ERR_INTERNAL_ERROR, ERR_INVALID_OBJECT_STATE, ERR_MALFORMED_XML,
    ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS,
};
use s3lite_types::reloc::ilm::{parse_restore_request, RestoreObjectRequest, SelectParameters, SELECT_RESTORE_REQUEST};
use s3lite_types::reloc::misc::must_get_uuid;
use s3s::dto::{RestoreObjectInput, RestoreObjectOutput, RestoreRequest};
use s3s::xml::{Serialize, Serializer};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::sync::Arc;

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
    expiry: s3lite_time::Timestamp,
    event: EventArgs,
}

pub(crate) async fn restore_object(req: S3Request<RestoreObjectInput>) -> S3Result<S3Response<RestoreObjectOutput>> {
    let i = &req.input;
    let cx = Cx::of("PostRestoreObject", &req, &i.bucket, &i.key)?;
    let Some(typed) = &i.restore_request else {
        return Err(cx.deny(ERR_EMPTY_REQUEST_BODY));
    };
    let mut opts = post_restore_opts(&cx.state.buckets, &cx.ctx, &cx.head, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    // Preserve a failed restore read even before the request body is parsed.
    opts.transition.restore_request = Some(Arc::new(RestoreObjectRequest::default()));
    let mut info = transitioned(&cx, i, &opts).await?;
    let rreq = Arc::new(parse_request(&cx, typed).await?);
    opts.transition.restore_request = Some(rreq.clone());
    let expiry = lifecycle::expected_expiry_time(utc_now(), rreq.days as isize);
    let native = rreq.type_ != SELECT_RESTORE_REQUEST;
    let started = if native { register(&cx, i, (&opts, &info, &expiry)).await? } else { None };
    if native && started.is_none() {
        // A restored copy was still there: only its expiry was renewed.
        return Ok(S3Response::new(RestoreObjectOutput::default()));
    }
    if let Some(started) = &started {
        info = started.info.clone();
    }
    launch(cx, i, (rreq, opts, info, expiry), started).await
}

/// The target object, resolved without the object lock (the status step takes the restore lock and then the object lock);
/// only a transitioned object can be restored.
async fn transitioned(cx: &Cx, i: &RestoreObjectInput, opts: &ObjectOptions) -> S3Result<ObjectInfo> {
    let mut pre = opts.clone();
    pre.no_lock = true;
    let info = cx.objects.get_object_info(&cx.ctx, &i.bucket, &i.key, pre).await.map_err(|e| cx.fail(&e))?;
    if info.transitioned_object.status != lifecycle::TRANSITION_COMPLETE {
        return Err(cx.deny(ERR_INVALID_OBJECT_STATE));
    }
    Ok(info)
}

/// The typed request of s3s as our restore request: it is written back as XML and read by `parseRestoreRequest`, so the
/// select parameters are parsed exactly as the old handler parsed the body; then validated.
async fn parse_request(cx: &Cx, typed: &RestoreRequest) -> S3Result<RestoreObjectRequest> {
    let malformed = |err: Error| {
        let mut api = ERROR_CODES.to_api_err(ERR_MALFORMED_XML);
        api.description = err.to_string();
        from_api(api)
    };
    let mut xml = Vec::new();
    typed.serialize(&mut Serializer::new(&mut xml)).map_err(|e| malformed(e.into()))?;
    let rreq = parse_restore_request(xml.as_slice()).map_err(malformed)?;
    rreq.validate(&cx.ctx, cx.objects.clone()).await.map_err(malformed)?;
    Ok(rreq)
}

/// A native restore marks the version ongoing (or renews a restored copy that is still there: nothing more to do, `None`).
async fn register(cx: &Cx, i: &RestoreObjectInput, plan: (&ObjectOptions, &ObjectInfo, &s3lite_time::Timestamp)) -> S3Result<Option<Started>> {
    let (opts, info, expiry) = plan;
    // Native restore needs every server to follow the restore lock and the staged commit; refuse it, writing nothing,
    // while that is not established.
    if let Err(err) = native_restore_available(&cx.state.ilm, &cx.state.notify, &cx.ctx).await {
        let mut api = ERROR_CODES.to_api_err(ERR_BUSY);
        api.code = "ServiceUnavailable".to_string();
        api.description = err.to_string();
        return Err(from_api(api));
    }
    let mut status_opts = opts.clone();
    status_opts.transition.restore_expiry = *expiry;
    let target = ObjectRef::new(&i.bucket, &i.key);
    let mut status = cx.objects.restore_request(&GLOBAL_CONTEXT, target, status_opts, info.clone()).await.map_err(|e| status_error(cx, &e))?;
    // Events keep the version ID as this request resolved it.
    status.obj_info.version_id = info.version_id.clone();
    let Some(attempt) = status.attempt.clone() else { return Ok(None) };
    Ok(Some(Started { info: status.obj_info.clone(), attempt, owner: status.owner.clone(), date: status.date.clone() }))
}

fn status_error(cx: &Cx, err: &Error) -> S3Error {
    if s3lite_errkit::has(err, &RestoreError::RestoreInProgress) {
        return cx.deny(ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS);
    }
    let state = s3lite_errkit::find::<_, s3lite_types::cmd::InvalidObjectState>(err).is_some();
    if state || s3lite_errkit::find::<_, s3lite_types::cmd::MethodNotAllowed>(err).is_some() {
        return cx.deny(ERR_INVALID_OBJECT_STATE);
    }
    // Such as a read quorum error while telling whether it restores.
    cx.fail(err)
}

/// Replies and starts the background task; the restore output path is only reported for a restore into a bucket.
async fn launch(
    cx: Cx,
    i: &RestoreObjectInput,
    plan: (Arc<RestoreObjectRequest>, ObjectOptions, ObjectInfo, s3lite_time::Timestamp),
    started: Option<Started>,
) -> S3Result<S3Response<RestoreObjectOutput>> {
    let (rreq, opts, info, expiry) = plan;
    let location = &rreq.output_location.s3;
    let path = (!location.bucket_name.is_empty()).then(|| path_join(&[&location.bucket_name, &location.prefix, &must_get_uuid()]));
    let args = access_event(&cx, &i.bucket, &info).await;
    send_event_to(cx.state, EventArgs { event_name: event::OBJECT_RESTORE_POST, ..args.clone() });
    let job = Job { cx, bucket: i.bucket.clone(), key: i.key.clone(), rreq, info, opts, started, expiry, event: args };
    tokio::spawn(run(job));
    let out = RestoreObjectOutput { restore_output_path: path, ..Default::default() };
    Ok(S3Response::new(out))
}

async fn access_event(cx: &Cx, bucket: &str, info: &ObjectInfo) -> EventArgs {
    EventArgs {
        bucket_name: bucket.to_string(),
        object: info.clone(),
        req_params: event_params(cx.state, &cx.ctx, &cx.head),
        user_agent: cx.head.value("User-Agent"),
        host: handlers::get_source_ip(&cx.head.source()),
        ..Default::default()
    }
}

/// The background half: a SELECT restore evaluates the query over the tiered object, a native one rehydrates it.
async fn run(job: Job) {
    let outcome = if SelectParameters::is_blank(&job.rreq.select_parameters) { rehydrate(&job).await } else { select(&job).await };
    if let Err(err) = outcome {
        let what = format!("Unable to restore transitioned bucket/object {}/{}: {}", job.bucket, job.key, err);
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
    let opts = ObjectOptions {
        transition: transition,
        version_id: started.attempt.version_id.clone(),
        versioned: job.opts.versioned,
        version_suspended: job.opts.version_suspended,
        ..Default::default()
    };
    job.cx.objects.restore_transitioned_object(&GLOBAL_CONTEXT, &job.bucket, &job.key, opts).await?;
    send_event_to(job.cx.state, EventArgs { event_name: event::OBJECT_RESTORE_COMPLETED, ..job.event.clone() });
    Ok(())
}

/// A SELECT restore reads the transitioned object from its tier and evaluates the query over it.
async fn select(job: &Job) -> anyhow::Result<()> {
    let params = job.rreq.select_parameters.as_ref().ok_or_else(|| anyhow::anyhow!(ERR_INTERNAL_ERROR.0))?;
    let mut sel: s3select::S3Select = params.s3_select.new_run()?;
    sel.open(Box::new(segment_reader(job)?))?;
    let sink = discard_sink();
    let evaluated = sel.evaluate(sink).await;
    let _ = sel.close();
    evaluated
}

/// The tier object as the seekable reader the select engine reads (every seek reopens the tier reader at the offset).
fn segment_reader(job: &Job) -> anyhow::Result<s3select::ObjectReadSeekCloser> {
    let size = job.info.get_actual_size()?;
    let state = job.cx.state;
    let (bucket, key, info, header) = (job.bucket.clone(), job.key.clone(), job.info.clone(), job.cx.head.headers.clone());
    let opener = move |offset: i64| -> anyhow::Result<Box<dyn s3lite_services::internal::ioutil::IoReadCloser + Send>> {
        let rs = s3lite_types::cmd::HTTPRangeSpec { is_suffix_length: false, start: offset, end: -1 };
        let opts = ObjectOptions { version_id: info.version_id.clone(), ..Default::default() };
        let read = get_transitioned_object_reader(&state.cfg, &state.tiers, &GLOBAL_CONTEXT, &bucket, &key, Some(&rs), &header, &info, opts);
        Ok(Box::new(SegmentReader { gr: block_on_sync(read)? }))
    };
    Ok(s3select::new_object_read_seek_closer(Box::new(opener), size))
}

/// The select result of a restore goes nowhere (the old handler evaluated into a recorder as well).
fn discard_sink() -> Arc<parking_lot::Mutex<s3select::ResponseSink>> {
    Arc::new(parking_lot::Mutex::new(Box::new(std::io::sink())))
}

/// Adapts a tier reader to the blocking reader the select engine reads from.
struct SegmentReader {
    gr: GetObjectReader,
}

impl std::io::Read for SegmentReader {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        block_on_sync(tokio::io::AsyncReadExt::read(&mut self.gr.reader, p))
    }
}

impl IoCloser for SegmentReader {
    fn close(&mut self) -> anyhow::Result<()> {
        self.gr.close()
    }
}
