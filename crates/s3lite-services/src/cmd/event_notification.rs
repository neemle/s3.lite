//! PORT OF go-src/cmd/event-notification.go (260 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::crypto;
use crate::internal::event;
use crate::internal::http as xhttp;
use crate::pkg::policy;
use parking_lot::RwLock as RWMutex;

// EventNotifier - notifies external systems about events in s3.lite.
// TODO(port): Go mutates fields under the embedded sync.RWMutex through a shared pointer; callers
// holding Arc<EventNotifier> will need interior mutability (fix in compile pass).
pub struct EventNotifier {
    pub rw_mutex: RWMutex<()>,
    pub target_list: Arc<event::TargetList>,
    pub bucket_rules_map: RWMutex<HashMap<String, event::RulesMap>>,
    // The process state: the notification context holding the configured notification targets, the site region,
    // the API config and the server endpoint of the events.
    pub app: &'static AppState,
}

// NewEventNotifier - creates new event notification object.
pub fn new_event_notifier(ctx: &Ctx, app: &'static AppState) -> EventNotifier {
    // targetList/bucketRulesMap/bucketRemoteTargetRulesMap are populated by NotificationSys.InitBucketTargets()
    EventNotifier {
        rw_mutex: RWMutex::new(()),
        target_list: event::new_target_list(ctx),
        bucket_rules_map: RWMutex::new(HashMap::new()),
        app,
    }
}

impl EventNotifier {
    // GetARNList - returns available ARNs.
    pub fn get_arn_list(&self) -> Vec<String> {
        let mut arns: Vec<String> = vec![];
        // TODO(port): Go `evnot == nil` check; receiver is never nil in Rust
        let region = self.app.cfg.site.read().region();
        for (tid, _) in self.target_list.target_map() {
            arns.push(tid.to_arn(&region).string());
        }

        arns
    }

    // Loads notification policies for all buckets into EventNotifier.
    pub fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        let config = &metadata.notification_config;
        let Some(config) = config else { return };
        let region = self.app.cfg.site.read().region();
        let mut config = (**config).clone();
        config.set_region(&region);
        if let Err(error) = config.ensure_valid(&region, &self.target_list) {
            // TODO(port): err.(*event.ErrARNNotFound) type assertion
            if s3lite_errkit::find::<_, event::ErrARNNotFound>(&error).is_none() {
                internal_log_if(&GLOBAL_CONTEXT, &error, &[]);
            }
        }
        self.add_rules_map(bucket, config.to_rules_map());
    }

    // Targets returns all the registered targets
    pub fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        self.target_list.targets()
    }

    // InitBucketTargets - initializes event notification system from notification.xml of all buckets.
    pub async fn init_bucket_targets(&self, _ctx: &Ctx, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        if obj_api.is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        self.target_list.add_entry(self.app.notify.notify_target_list.targets())?;
        let _ = self.target_list.initialize(std::thread::available_parallelism().map_or(1, std::num::NonZero::get)); // TODO: make this configurable (y4m4)
        Ok(())
    }

    // AddRulesMap - adds rules map for bucket name.
    pub fn add_rules_map(&self, bucket_name: &str, rules_map: event::RulesMap) {
        // self.Lock(); defer self.Unlock()  -- TODO(port): &mut self already exclusive

        let rules_map = rules_map.duplicate();

        // Do not add for an empty rulesMap.
        if rules_map.is_empty() {
            self.bucket_rules_map.write().remove(bucket_name);
        } else {
            self.bucket_rules_map.write().insert(bucket_name.to_string(), rules_map);
        }
    }

    // RemoveNotification - removes all notification configuration for bucket name.
    pub fn remove_notification(&self, bucket_name: &str) {
        // self.Lock(); defer self.Unlock()

        self.bucket_rules_map.write().remove(bucket_name);
    }

    // RemoveAllBucketTargets - closes and removes all notification targets.
    pub fn remove_all_bucket_targets(&self) {
        // self.Lock(); defer self.Unlock()

        let mut target_id_set = event::new_target_id_set(&[]);
        for (k, _) in self.target_list.target_map() {
            target_id_set.insert(k);
        }
        self.target_list.remove_entries(&target_id_set);
    }

    // Send - sends the event to all registered notification targets
    pub fn deliver_entry(&self, args: EventArgs) {
        let _g = self.rw_mutex.read();
        let target_id_set = self.bucket_rules_map.read().get(&args.bucket_name).cloned().unwrap_or_default().match_(args.event_name, &args.object.name);
        drop(_g);

        if target_id_set.is_empty() {
            return;
        }

        // If S3LITE_API_SYNC_EVENTS is set, send events synchronously.
        self.target_list.deliver_entry(args.to_event(self.app, true), target_id_set, self.app.cfg.api_config.is_sync_events_enabled());
    }
}

#[derive(Debug, Clone, Default)]
pub struct EventArgs {
    pub event_name: event::Name,
    pub bucket_name: String,
    pub object: ObjectInfo,
    pub req_params: HashMap<String, String>,
    pub resp_elements: HashMap<String, String>,
    pub host: String,
    pub user_agent: String,
}

impl EventArgs {
    // ToEvent - converts to notification event.
    pub(crate) fn to_event(&self, app: &AppState, escape: bool) -> event::Event {
        let event_time = utc_now();
        let principal_id = lookup(&self.req_params, "principalId");

        event::Event {
            event_version: "2.0".to_string(),
            event_source: "minio:s3".to_string(),
            aws_region: lookup(&self.req_params, "region"),
            event_time: event_time.format(event::AMZ_TIME_FORMAT_CHRONO).to_string(),
            event_name: self.event_name,
            user_identity: event::Identity { principal_id: principal_id.clone() },
            request_parameters: self.req_params.clone(),
            response_elements: self.response_elements(app),
            s3: event::Metadata {
                schema_version: "1.0".to_string(),
                configuration_id: "Config".to_string(),
                bucket: event::Bucket {
                    name: self.bucket_name.clone(),
                    owner_identity: event::Identity { principal_id },
                    arn: policy::RESOURCE_ARN_PREFIX.to_string() + &self.bucket_name,
                },
                object: self.event_object(self.sequencer(event_time.timestamp_nanos_opt().unwrap_or(0)), escape),
            },
            source: event::Source {
                host: self.host.clone(),
                user_agent: self.user_agent.clone(), ..Default::default()
            },
            ..Default::default()
        }
    }

    // The sequencer orders the events of one object: the modification time of the object, else the time of the event.
    fn sequencer(&self, event_nanos: i64) -> String {
        if self.object.mod_time.is_zero() {
            format!("{event_nanos:X}")
        } else {
            format!("{:X}", self.object.mod_time.unix_nanos())
        }
    }

    fn response_elements(&self, app: &AppState) -> HashMap<String, String> {
        let mut elements: HashMap<String, String> = HashMap::from([
            ("x-amz-request-id".to_string(), lookup(&self.resp_elements, "requestId")),
            ("x-amz-id-2".to_string(), lookup(&self.resp_elements, "nodeId")),
            ("x-minio-origin-endpoint".to_string(), self.origin_endpoint(app)), // s3.lite specific custom elements.
            // Add deployment as part of response elements.
            ("x-minio-deployment-id".to_string(), app.rt.deployment_id()),
        ]);
        let content_length = lookup(&self.resp_elements, "content-length");
        if !content_length.is_empty() {
            elements.insert("content-length".to_string(), content_length);
        }
        elements
    }

    fn origin_endpoint(&self, app: &AppState) -> String {
        let endpoint = app.rt.srv_endpoint.read().clone();
        if endpoint.is_empty() {
            return get_api_endpoints(app)[0].clone();
        }
        endpoint
    }

    // The S3 description of the object; a removal event carries only its name and version.
    fn event_object(&self, sequencer: String, escape: bool) -> event::Object {
        let mut object = event::Object {
            // url.QueryEscape: the S3 escaping (byte_serialize leaves `*` and escapes `~`)
            key: if escape { s3lite_urlkit::s3_escape(&self.object.name) } else { self.object.name.clone() },
            version_id: self.object.version_id.clone(),
            sequencer,
            ..Default::default()
        };

        let is_removed_event = self.event_name == event::OBJECT_REMOVED_DELETE
            || self.event_name == event::OBJECT_REMOVED_DELETE_MARKER_CREATED
            || self.event_name == event::OBJECT_REMOVED_NO_OP;
        if !is_removed_event {
            object.e_tag = self.object.e_tag.clone();
            object.size = self.object.size;
            object.content_type = self.object.content_type.clone();
            object.user_metadata = self.object.user_defined.iter()
                .filter(|(key, _)| !has_internal_prefix(&key.to_lowercase()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
        }
        object
    }
}

fn lookup(values: &HashMap<String, String>, key: &str) -> String {
    values.get(key).cloned().unwrap_or_default()
}

// sendEventTo publishes an event to the notification targets of the given notification context.
pub fn send_event_to(app: &AppState, mut args: EventArgs) {
    let notify = &app.notify;
    // avoid generating a notification for REPLICA creation event.
    if args.req_params.contains_key(xhttp::SRV_SOURCE_REPLICATION_REQUEST) {
        return;
    }

    args.object.size = args.object.get_actual_size().unwrap_or(0);

    // remove sensitive encryption entries in metadata.
    crypto::remove_sensitive_entries(&mut args.object.user_defined);
    crypto::remove_internal_entries(&mut args.object.user_defined);

    notify.event_notifier.deliver_entry(args);
}
