use super::*;
use crate::internal::{bucket::replication, event};
use crate::prelude::{Arc, Result};
use crate::{AppState, BucketMetadata, EventArgs, NotificationRules, NotificationTargets, TargetClient};
use bytes::Bytes;
use http::{Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, body_reader, full_body};
use s3lite_s3client as s3c;
use std::{collections::VecDeque, sync::Mutex};
use tokio::io::AsyncReadExt;

mod comparison;
mod deletion;

pub(super) const ARN: &str = "arn:s3lite:replication::west:replica-bucket";
pub(super) const OBJECT: &str = "year/report.csv";
pub(super) const VERSION: &str = "00000000-0000-4000-8000-000000000001";
pub(super) const TARGET_PATH: &str = "/replica-bucket/year/report.csv";

#[derive(Default)]
pub(super) struct Notices(pub(super) Mutex<Vec<EventArgs>>);

s3lite_service_core::impl_hub_any!(Notices);

impl NotificationTargets for Notices {
    fn target_list(&self) -> Arc<event::TargetList> {
        panic!("no notification targets in this test")
    }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        panic!("no notification target enumeration in this test")
    }
    fn get_arn_list(&self) -> Vec<String> {
        panic!("no notification target enumeration in this test")
    }
    fn init_bucket_targets(&self) -> Result<()> {
        panic!("no notification target initialization in this test")
    }
}

impl NotificationRules for Notices {
    fn set(&self, _: &str, _: &BucketMetadata) {
        panic!("no notification rule changes in this test")
    }
    fn add_rules_map(&self, _: &str, _: event::RulesMap) {
        panic!("no notification rule changes in this test")
    }
    fn remove_notification(&self, _: &str) {
        panic!("no notification removal in this test")
    }
    fn remove_all_bucket_targets(&self) {
        panic!("no notification target removal in this test")
    }
    fn deliver_entry(&self, args: EventArgs) {
        self.0.lock().unwrap().push(args);
    }
}

pub(super) fn app_with_events() -> (&'static AppState, Arc<Notices>) {
    let app = Box::leak(Box::new(AppState::new()));
    let notices = Arc::new(Notices::default());
    app.notify.event_notifier.svc_set(Some(notices.clone()));
    (app, notices)
}

pub(super) struct Wire {
    pub(super) replies: Mutex<VecDeque<Result<Response<ReqBody>>>>,
    pub(super) requests: Mutex<Vec<Request<Vec<u8>>>>,
}

#[async_trait::async_trait]
impl RoundTripper for Wire {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        let (parts, body) = request.into_parts();
        let mut data = Vec::new();
        body_reader(body).read_to_end(&mut data).await?;
        self.requests.lock().unwrap().push(Request::from_parts(parts, data));
        self.replies.lock().unwrap().pop_front().expect("unexpected S3 request")
    }
}

impl Wire {
    pub(super) fn take_requests(&self) -> Vec<Request<Vec<u8>>> {
        assert!(
            self.replies.lock().unwrap().is_empty(),
            "the S3 client skipped a planned request"
        );
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

pub(super) fn reply(status: StatusCode, headers: &[(&str, &str)], body: &'static str) -> Response<ReqBody> {
    let mut response = Response::builder().status(status);
    for (name, value) in headers {
        response = response.header(*name, *value);
    }
    response.body(full_body(Bytes::from_static(body.as_bytes()))).unwrap()
}

pub(super) fn planned(replies: Vec<Result<Response<ReqBody>>>) -> (TargetClient, Arc<Wire>) {
    planned_at("replica.example.test", ARN, replies)
}

/// A replica at another endpoint and under another ARN, answering from its own planned wire.
pub(super) fn planned_at(endpoint: &str, arn: &str, replies: Vec<Result<Response<ReqBody>>>) -> (TargetClient, Arc<Wire>) {
    let wire = Arc::new(Wire {
        replies: Mutex::new(replies.into()),
        requests: Mutex::new(Vec::new()),
    });
    let client = s3c::new(
        endpoint,
        s3c::Options {
            transport: Some(wire.clone() as Arc<dyn RoundTripper>),
            secure: true,
            region: "us-east-1".into(),
            bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
            max_retries: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let target = TargetClient {
        client,
        health_check_duration: std::time::Duration::from_secs(60),
        bucket: "replica-bucket".into(),
        replicate_sync: false,
        storage_class: String::new(),
        disable_proxy: false,
        arn: arn.into(),
        reset_id: String::new(),
        endpoint: endpoint.into(),
        secure: true,
    };
    (target, wire)
}

pub(super) fn remote(replies: Vec<Response<ReqBody>>) -> (TargetClient, Arc<Wire>) {
    planned(replies.into_iter().map(Ok).collect())
}

/// A target whose host is down: the request never reaches it, and the transport says so.
pub(super) fn remote_down() -> (TargetClient, Arc<Wire>) {
    planned(vec![Err(anyhow::anyhow!("dial tcp: replica.example.test:443: connection refused"))])
}

pub(super) fn assert_version_address(request: &Request<Vec<u8>>) {
    assert_eq!(request.uri().path(), TARGET_PATH);
    assert_eq!(request.uri().query().unwrap(), format!("versionId={VERSION}"));
}
