//! The parts of the admin API that decide before they act: the parameters of the speed tests, the options of a trace, the log
//! type, the options of a site replication status, the encoders and the pump of a streamed reply, and the zip of an export.
use crate::admin_types;
use crate::cmd::rest_kit::{Frame, StreamOut, ZipBuf, chunk_frames, json_line, pump};
use crate::cmd::admin_handlers::{
    ObjectSpeedParams, console_log_kind, drive_speed_frames, drive_speed_test_opts,
    extract_trace_options, net_perf_duration, object_speed_frames, should_trace,
};
use crate::cmd::admin_handlers_site_replication::sr_status_options;
use crate::cmd::rest_kit::trace::named;
use s3lite_services::cmd::{GLOBAL_NET_PERF_MIN_DURATION, ZipIn, internal};
use s3lite_types::cmd::EndpointsListExt;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::domain::kernel::units;
use bytes::Bytes;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn form(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
    let map: HashMap<String, String> = pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    move |key| map.get(key).cloned().unwrap_or_default()
}

#[test]
fn net_perf_duration_is_at_least_the_minimum_in_whole_seconds() {
    assert_eq!(net_perf_duration(""), GLOBAL_NET_PERF_MIN_DURATION, "no value");
    assert_eq!(net_perf_duration("junk"), GLOBAL_NET_PERF_MIN_DURATION, "not a duration");
    assert_eq!(net_perf_duration("1s"), GLOBAL_NET_PERF_MIN_DURATION, "below the minimum");
    assert_eq!(net_perf_duration("30s"), Duration::from_secs(30));
    assert_eq!(net_perf_duration("30.4s"), Duration::from_secs(30), "rounded");
}

#[test]
fn object_speed_params_default_when_missing_or_not_numbers() {
    let params = ObjectSpeedParams::parse(form(&[("size", "x"), ("concurrent", "")]));
    assert_eq!((params.size, params.concurrent, params.duration), (64 * units::MIB, 32, Duration::from_secs(10)));
    assert!(!params.autotune && !params.no_clear && !params.enable_sha256 && !params.enable_multipart);
    assert!(params.bucket.is_empty() && params.storage_class.is_empty());
}

#[test]
fn object_speed_params_read_the_query() {
    let pairs = [("size", "1024"), ("concurrent", "4"), ("duration", "30s"), ("storage-class", " REDUCED_REDUNDANCY "), ("bucket", " b "), ("autotune", "true"), ("noclear", "true"), ("enableSha256", "true"), ("enableMultipart", "true")];
    let params = ObjectSpeedParams::parse(form(&pairs));
    assert_eq!((params.size, params.concurrent, params.duration), (1024, 4, Duration::from_secs(30)));
    assert_eq!((params.storage_class.as_str(), params.bucket.as_str()), ("REDUCED_REDUNDANCY", "b"), "trimmed");
    assert!(params.autotune && params.no_clear && params.enable_sha256 && params.enable_multipart);
}

#[test]
fn drive_speed_opts_default_and_parse() {
    let drive_options = drive_speed_test_opts(form(&[]));
    assert_eq!((drive_options.serial, drive_options.block_size, drive_options.file_size), (false, 4 * units::MIB as u64, units::GIB as u64));
    let options = drive_speed_test_opts(form(&[("serial", "true"), ("blocksize", "512"), ("filesize", "2048")]));
    assert_eq!((options.serial, options.block_size, options.file_size), (true, 512, 2048));
}

#[test]
fn object_speed_frames_repeat_the_last_result() {
    let mut frames = object_speed_frames();
    let empty = frames(Frame::Idle).unwrap();
    assert_eq!(empty, Bytes::from(json_line(&admin_types::SpeedTestResult::default()).unwrap()), "no result yet");
    let result = admin_types::SpeedTestResult { version: "1".to_string(), ..Default::default() };
    let line = frames(Frame::Item(result)).unwrap();
    assert_ne!(line, empty);
    assert_eq!(frames(Frame::Idle).unwrap(), line, "the last result is repeated");
    assert_eq!(frames(Frame::Item(admin_types::SpeedTestResult::default())).unwrap(), empty);
    assert_eq!(frames(Frame::Idle).unwrap(), empty, "a result without a version is not repeated");
}

#[test]
fn drive_speed_frames_fill_with_an_empty_result() {
    let mut frames = drive_speed_frames();
    let filler = frames(Frame::Idle).unwrap();
    assert!(filler.ends_with(b"\n"));
    let result = admin_types::DriveSpeedTestResult { version: "2".to_string(), ..Default::default() };
    assert_ne!(frames(Frame::Item(result)).unwrap(), filler);
    assert_eq!(frames(Frame::Idle).unwrap(), filler);
}

#[test]
fn extract_trace_options_reads_the_flags() {
    let (options, res) = extract_trace_options(form(&[("s3", "true"), ("err", "true"), ("threshold", "2s")]));
    assert!(res.is_ok() && options.s3 && options.only_errors && !options.internal);
    assert_eq!(options.threshold, Duration::from_secs(2));
    assert!(extract_trace_options(form(&[("threshold", "junk")])).1.is_err());
}

fn http_trace(trace_type: admin_types::TraceType, path: &str, status_code: i32) -> admin_types::TraceInfo {
    let http = admin_types::TraceHTTPStats { req_info: admin_types::TraceRequestInfo { path: path.to_string(), ..Default::default() }, resp_info: admin_types::TraceResponseInfo { status_code, ..Default::default() }, ..Default::default() };
    admin_types::TraceInfo { trace_type, http: Some(http), ..Default::default() }
}

#[test]
fn should_trace_filters_by_type_threshold_internal_path_and_status() {
    let options = admin_types::ServiceTraceOpts { s3: true, ..Default::default() };
    let mut info = admin_types::TraceInfo { trace_type: admin_types::TRACE_S3, ..Default::default() };
    assert!(should_trace(&info, &options));
    info.trace_type = admin_types::TRACE_OS;
    assert!(!should_trace(&info, &options), "type not asked for");
    let slow = admin_types::ServiceTraceOpts { s3: true, threshold: Duration::from_secs(1), ..Default::default() };
    info.trace_type = admin_types::TRACE_S3;
    assert!(!should_trace(&info, &slow), "faster than the threshold");

    let internal = http_trace(admin_types::TRACE_S3, "/minio/storage/x", 200);
    assert!(!should_trace(&internal, &options), "an internal path is traced on request only");
    assert!(should_trace(&internal, &admin_types::ServiceTraceOpts { s3: true, internal: true, ..Default::default() }));
    let only_errors = admin_types::ServiceTraceOpts { s3: true, only_errors: true, ..Default::default() };
    assert!(!should_trace(&http_trace(admin_types::TRACE_S3, "/bucket/object", 200), &only_errors), "a success is not an error");
    assert!(should_trace(&http_trace(admin_types::TRACE_S3, "/bucket/object", 503), &only_errors));
    assert!(should_trace(&admin_types::TraceInfo { trace_type: admin_types::TRACE_S3, ..Default::default() }, &only_errors), "a trace without an HTTP part has no status to filter");
}

#[test]
fn console_log_kind_is_all_unless_a_known_type_is_named() {
    assert_eq!(console_log_kind(""), admin_types::LOG_MASK_ALL);
    assert_eq!(console_log_kind("nonsense"), admin_types::LOG_MASK_ALL);
    let named = console_log_kind("error");
    assert_ne!(named.0, 0);
    assert_eq!(console_log_kind("ERROR"), named, "case does not matter");
}

fn query(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
    move |key| pairs.iter().find(|(name, _)| *name == key).map(|(_, value)| value.to_string()).unwrap_or_default()
}

#[test]
fn a_status_call_without_options_asks_for_the_whole_replicated_state() {
    let options = sr_status_options(query(&[]));
    assert!(options.buckets && options.users && options.policies && options.groups && options.ilm_expiry_rules);
    assert!(!options.peer_state && !options.metrics && !options.show_deleted);
}

#[test]
fn a_status_call_gets_what_it_asks_for_and_no_more() {
    let options = sr_status_options(query(&[("users", "true"), ("peer-state", "true"), ("entity", "user"), ("entityvalue", "alice")]));
    assert!(options.users && options.peer_state);
    assert!(!options.buckets && !options.policies && !options.groups && !options.ilm_expiry_rules);
    assert_eq!((options.entity.as_str(), options.entity_value.as_str()), ("user", "alice"));
}

#[test]
fn only_the_word_true_switches_an_option_on() {
    let options = sr_status_options(query(&[("buckets", "1"), ("users", "TRUE"), ("groups", "true")]));
    assert!(options.groups && !options.buckets && !options.users);
}

#[test]
fn json_line_ends_with_a_newline() {
    assert_eq!(json_line(&serde_json::json!({"a": 1})).unwrap(), b"{\"a\":1}\n");
}

#[tokio::test]
async fn pump_forwards_items_and_ends_with_the_channel() {
    let (output, mut body) = StreamOut::channel();
    let (sender, receiver) = tokio::sync::mpsc::channel::<u8>(4);
    sender.send(1).await.unwrap();
    sender.send(2).await.unwrap();
    drop(sender);
    pump(&output, &Ctx::background(), receiver, Duration::from_secs(60), |frame| match frame {
        Frame::Item(item) => Some(Bytes::from(vec![item])),
        Frame::Idle => None,
    })
    .await;
    drop(output);
    assert_eq!(body.recv().await.unwrap().as_ref(), [1]);
    assert_eq!(body.recv().await.unwrap().as_ref(), [2]);
    assert!(body.recv().await.is_none());
}

#[test]
fn chunk_frames_forward_chunks_and_fill_when_idle() {
    let mut frames = chunk_frames(b" ");
    assert_eq!(frames(Frame::Item(b"x\n".to_vec())).unwrap().as_ref(), b"x\n");
    assert_eq!(frames(Frame::Idle).unwrap().as_ref(), b" ");
}

#[tokio::test]
async fn pump_stops_when_the_context_is_cancelled_and_when_the_client_is_gone() {
    let (output, _body) = StreamOut::channel();
    let (_sender, receiver) = tokio::sync::mpsc::channel::<u8>(4);
    let ctx = Ctx::background().child();
    ctx.cancel();
    pump(&output, &ctx, receiver, Duration::from_secs(60), |_| None).await;

    let (output, body) = StreamOut::channel();
    let (_sender, receiver) = tokio::sync::mpsc::channel::<u8>(4);
    drop(body);
    pump(&output, &Ctx::background(), receiver, Duration::from_secs(60), |_| None).await;
}

#[tokio::test(start_paused = true)]
async fn pump_writes_the_filler_of_an_idle_channel_and_stops_when_the_client_leaves() {
    let (output, mut body) = StreamOut::channel();
    let (_sender, receiver) = tokio::sync::mpsc::channel::<u8>(4);
    let writer = tokio::spawn({
        let output = output.clone();
        async move { pump(&output, &Ctx::background(), receiver, Duration::from_secs(5), |frame| matches!(frame, Frame::Idle).then(|| Bytes::from_static(b"."))).await }
    });
    assert_eq!(body.recv().await.unwrap().as_ref(), b".");
    assert_eq!(body.recv().await.unwrap().as_ref(), b".");
    drop(body);
    writer.await.unwrap();
}

#[test]
fn archive_reads_back() {
    let mut zip = ZipBuf::new();
    zip.add("dir/a.json", 0o600, Timestamp::now(), b"{\"a\":1}").unwrap();
    zip.add("b.json", 0o600, Timestamp::now(), b"[]").unwrap();
    let mut zin = ZipIn::new(zip.finish().unwrap()).unwrap();
    let mut got = String::new();
    std::io::Read::read_to_string(&mut zin.open("dir/a.json").unwrap(), &mut got).unwrap();
    assert_eq!(got, "{\"a\":1}");
    assert_eq!(zin.size("b.json"), 2);
}
