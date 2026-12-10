use super::*;

/// The event notifier of the double: the target list a notification configuration is checked against, and the buckets
/// whose rules a handler handed over. No target is configured and nothing is delivered or started.
pub(crate) struct ScriptNotifier {
    pub(crate) calls: Mutex<Vec<String>>,
    /// The list `target_list` answers; a test adds targets to it when a queue must name a known target.
    pub(crate) targets: Arc<event::TargetList>,
    /// The buckets whose rules map a handler set, in order.
    pub(crate) rules: Mutex<Vec<String>>,
}

impl Default for ScriptNotifier {
    fn default() -> Self {
        ScriptNotifier { calls: Mutex::new(Vec::new()), targets: event::new_target_list(&Ctx::background()), rules: Mutex::new(Vec::new()) }
    }
}

impl HubAny for ScriptNotifier {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

impl NotificationTargets for ScriptNotifier {
    fn target_list(&self) -> Arc<event::TargetList> {
        self.calls.lock().push("target_list".to_string());
        self.targets.clone()
    }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        self.calls.lock().push("targets".to_string());
        Vec::new()
    }
    fn get_arn_list(&self) -> Vec<String> {
        self.calls.lock().push("get_arn_list".to_string());
        Vec::new()
    }
    fn init_bucket_targets(&self) -> Result<()> {
        self.calls.lock().push("init_bucket_targets".to_string());
        Ok(())
    }
}

impl NotificationRules for ScriptNotifier {
    fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        self.calls.lock().push(format!("set {bucket}"));
    }
    fn add_rules_map(&self, bucket_name: &str, rules_map: event::RulesMap) {
        self.rules.lock().push(bucket_name.to_string());
    }
    fn remove_notification(&self, bucket_name: &str) {
        self.calls.lock().push(format!("remove_notification {bucket_name}"));
    }
    fn remove_all_bucket_targets(&self) {
        self.calls.lock().push("remove_all_bucket_targets".to_string());
    }
    fn deliver_entry(&self, args: EventArgs) {
        self.calls.lock().push(format!("deliver_entry {}", args.event_name));
    }
}


/// The request of a handler whose access checks are allowed: the common case, the one every handler test of this crate uses.
pub(crate) fn request<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
) -> (S3Request<T>, Arc<ScriptedObjects>) {
    request_with_policy(api, target, method, uri, headers, input, script, ScriptPolicy::default())
}

/// The same request with a chosen verdict for the access checks a handler makes inside its body. The test keeps the
/// `ScriptPolicy` it passes here, so it can read the actions the handler asked about.
pub(crate) fn request_with_policy<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
    access: ScriptPolicy,
) -> (S3Request<T>, Arc<ScriptedObjects>) {
    let (request, objects, _) = request_with_metadata(api, target, method, uri, headers, input, script, access, ScriptMetadata::default());
    (request, objects)
}

/// The same request with a chosen bucket metadata system as well: the bucket configuration operations read and change
/// the stored configuration of a bucket through it. The test keeps the `ScriptMetadata` it passes here.
pub(crate) fn request_with_metadata<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
    access: ScriptPolicy,
    meta: ScriptMetadata,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptMetadata>) {
    let (request, objects, meta, _notifier) = request_with_notifier(api, target, method, uri, headers, input, script, access, meta, ScriptNotifier::default());
    (request, objects, meta)
}

/// The same request with a chosen event notifier as well: a notification configuration is checked against the targets
/// the notifier holds and its rules are handed to it. The test keeps the `ScriptNotifier` it passes here.
pub(crate) fn request_with_notifier<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
    access: ScriptPolicy,
    meta: ScriptMetadata,
    notifier: ScriptNotifier,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptMetadata>, Arc<ScriptNotifier>) {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(script);
    state.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let access = Arc::new(access);
    state.buckets.policy_sys.svc_set(Some(access as Arc<dyn PolicySysHandle>));
    let meta = Arc::new(meta);
    state.buckets.bucket_metadata_sys.svc_set(Some(meta.clone() as Arc<dyn BucketMetadataHandle>));
    state.ilm.set_lifecycle_sys(new_lifecycle_sys_over(&state.buckets.bucket_metadata_sys, &state.tele, state.host_ports()).into());
    let notifier = Arc::new(notifier);
    state.buckets.bucket_versioning_sys.svc_set(Some(meta.clone() as Arc<dyn BucketVersioningHandle>));
    state.buckets.bucket_object_lock_sys.svc_set(Some(meta.clone() as Arc<dyn BucketObjectLockHandle>));
    state.notify.event_notifier.svc_set(Some(notifier.clone() as Arc<dyn EventNotifierHandle>));
    let uri: http::Uri = uri.parse().expect("a test uri");
    let head = Arc::new(crate::ctx::head_of(&method, &uri, &headers, &ConnMeta::detached()));
    let ctx = crate::ctx::new_ctx(state.host_ports(), state.host_ports(), api, target, &head, Some("req-9".to_string()));
    let mut extensions = http::Extensions::new();
    extensions.insert(crate::ctx::Prepared { ctx, head, state, host: state.host_ports() });
    (S3Request { input, method, uri, headers, extensions, credentials: None, region: None, service: None, trailing_headers: None }, objects, meta, notifier)
}

/// The headers of a request as the server hands them to the handler.
pub(crate) fn headers(pairs: &[(&str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"), http::HeaderValue::from_str(value).expect("a valid header value"));
    }
    map
}

pub(crate) fn signed_peer_request(
    state: &'static AppState,
    request: s3lite_services::s3_client::signer::SignRequest,
    body: bytes::Bytes,
) -> http::Request<axum::body::Body> {
    use s3lite_services::cmd::{AuthCtx, new_iam_handle};
    use s3lite_services::internal::auth;

    let credentials = auth::create_credentials("test-peer", "test-peer-secret").unwrap();
    *state.iam.active_cred.write() = credentials.clone();
    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    signed_request(request, body, &credentials)
}

pub(crate) fn signed_request(
    mut request: s3lite_services::s3_client::signer::SignRequest,
    body: bytes::Bytes,
    credentials: &s3lite_services::internal::auth::Credentials,
) -> http::Request<axum::body::Body> {
    use s3lite_services::s3_client::signer::{SignParams, sign_v4};

    let signer = SignParams::new(&credentials.access_key, &credentials.secret_key, "", "us-east-1");
    let payload_hash = request.header("x-amz-content-sha256").unwrap_or("UNSIGNED-PAYLOAD").to_owned();
    request.set_header("x-amz-content-sha256", &payload_hash);
    request.set_header("content-length", &body.len().to_string());
    sign_v4(&mut request, &signer, &payload_hash, Timestamp::now());

    let mut query = s3lite_urlkit::Values::new();
    for (key, value) in request.query {
        query.entry(key).or_default().push(value);
    }
    let uri = if query.is_empty() {
        request.path
    } else {
        format!("{}?{}", request.path, query.encode_value())
    };
    let mut builder = http::Request::builder().method(request.method.as_str()).uri(uri).header("host", request.host);
    for (name, value) in request.headers {
        builder = builder.header(name, value);
    }
    builder.body(axum::body::Body::from(body)).unwrap()
}
