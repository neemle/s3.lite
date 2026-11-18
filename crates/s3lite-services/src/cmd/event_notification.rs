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
        let evnot = self;
        let mut arns: Vec<String> = vec![];
        // TODO(port): Go `evnot == nil` check; receiver is never nil in Rust
        let region = evnot.app.cfg.site.read().region();
        for (tid, _) in evnot.target_list.target_map() {
            arns.push(tid.to_arn(&region).string());
        }

        arns
    }

    // Loads notification policies for all buckets into EventNotifier.
    pub fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        let evnot = self;
        let config = &metadata.notification_config;
        let Some(config) = config else { return };
        let region = evnot.app.cfg.site.read().region();
        let mut config = (**config).clone();
        config.set_region(&region);
        if let Err(error) = config.ensure_valid(&region, &evnot.target_list) {
            // TODO(port): err.(*event.ErrARNNotFound) type assertion
            if s3lite_errkit::find::<_, event::ErrARNNotFound>(&error).is_none() {
                internal_log_if(&GLOBAL_CONTEXT, &error, &[]);
            }
        }
        evnot.add_rules_map(bucket, config.to_rules_map());
    }

    // Targets returns all the registered targets
    pub fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        let evnot = self;
        evnot.target_list.targets()
    }

    // InitBucketTargets - initializes event notification system from notification.xml of all buckets.
    pub async fn init_bucket_targets(&self, _ctx: &Ctx, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        let evnot = self;
        if obj_api.is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        evnot.target_list.add_entry(evnot.app.notify.notify_target_list.targets())?;
        let _ = evnot.target_list.initialize(std::thread::available_parallelism().map_or(1, std::num::NonZero::get)); // TODO: make this configurable (y4m4)
        Ok(())
    }

    // AddRulesMap - adds rules map for bucket name.
    pub fn add_rules_map(&self, bucket_name: &str, rules_map: event::RulesMap) {
        let evnot = self;
        // evnot.Lock(); defer evnot.Unlock()  -- TODO(port): &mut self already exclusive

        let rules_map = rules_map.duplicate();

        // Do not add for an empty rulesMap.
        if rules_map.is_empty() {
            evnot.bucket_rules_map.write().remove(bucket_name);
        } else {
            evnot.bucket_rules_map.write().insert(bucket_name.to_string(), rules_map);
        }
    }

    // RemoveNotification - removes all notification configuration for bucket name.
    pub fn remove_notification(&self, bucket_name: &str) {
        let evnot = self;
        // evnot.Lock(); defer evnot.Unlock()

        evnot.bucket_rules_map.write().remove(bucket_name);
    }

    // RemoveAllBucketTargets - closes and removes all notification targets.
    pub fn remove_all_bucket_targets(&self) {
        let evnot = self;
        // evnot.Lock(); defer evnot.Unlock()

        let mut target_id_set = event::new_target_id_set(&[]);
        for (k, _) in evnot.target_list.target_map() {
            target_id_set.insert(k);
        }
        evnot.target_list.remove_entries(&target_id_set);
    }

    // Send - sends the event to all registered notification targets
    pub fn deliver_entry(&self, args: EventArgs) {
        let evnot = self;
        let _g = evnot.rw_mutex.read();
        let target_id_set = evnot.bucket_rules_map.read().get(&args.bucket_name).cloned().unwrap_or_default().match_(args.event_name, &args.object.name);
        drop(_g);

        if target_id_set.is_empty() {
            return;
        }

        // If S3LITE_API_SYNC_EVENTS is set, send events synchronously.
        evnot.target_list.deliver_entry(args.to_event(evnot.app, true), target_id_set, evnot.app.cfg.api_config.is_sync_events_enabled());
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
        let args = self;
        let event_time = utc_now();
        let mut unique_id = format!("{:X}", event_time.timestamp_nanos_opt().unwrap_or(0));
        if !args.object.mod_time.is_zero() {
            unique_id = format!("{:X}", args.object.mod_time.unix_nanos());
        }

        let get = |m: &HashMap<String, String>, k: &str| m.get(k).cloned().unwrap_or_default();

        let mut resp_elements: HashMap<String, String> = HashMap::from([
            ("x-amz-request-id".to_string(), get(&args.resp_elements, "requestId")),
            ("x-amz-id-2".to_string(), get(&args.resp_elements, "nodeId")),
            ("x-minio-origin-endpoint".to_string(), (|| -> String {
                if !(*app.rt.srv_endpoint.read()).is_empty() {
                    return app.rt.srv_endpoint.read().clone();
                }
                get_api_endpoints(app)[0].clone()
            })()), // s3.lite specific custom elements.
        ]);

        // Add deployment as part of response elements.
        resp_elements.insert("x-minio-deployment-id".to_string(), app.rt.deployment_id());
        if !get(&args.resp_elements, "content-length").is_empty() {
            resp_elements.insert("content-length".to_string(), get(&args.resp_elements, "content-length"));
        }

        let mut key_name = args.object.name.clone();
        if escape {
            key_name = s3lite_urlkit::s3_escape(&args.object.name); // url.QueryEscape: the S3 escaping (byte_serialize leaves `*` and escapes `~`)
        }

        let mut new_event = event::Event {
            event_version: "2.0".to_string(),
            event_source: "minio:s3".to_string(),
            aws_region: get(&args.req_params, "region"),
            event_time: event_time.format(event::AMZ_TIME_FORMAT_CHRONO).to_string(),
            event_name: args.event_name,
            user_identity: event::Identity { principal_id: get(&args.req_params, "principalId") },
            request_parameters: args.req_params.clone(),
            response_elements: resp_elements,
            s3: event::Metadata {
                schema_version: "1.0".to_string(),
                configuration_id: "Config".to_string(),
                bucket: event::Bucket {
                    name: args.bucket_name.clone(),
                    owner_identity: event::Identity { principal_id: get(&args.req_params, "principalId") },
                    arn: policy::RESOURCE_ARN_PREFIX.to_string() + &args.bucket_name,
                },
                object: event::Object {
                    key: key_name,
                    version_id: args.object.version_id.clone(),
                    sequencer: unique_id,
                    ..Default::default()
                },
            },
            source: event::Source {
                host: args.host.clone(),
                user_agent: args.user_agent.clone(), ..Default::default()
            },
            ..Default::default()
        };

        let is_removed_event = args.event_name == event::OBJECT_REMOVED_DELETE
            || args.event_name == event::OBJECT_REMOVED_DELETE_MARKER_CREATED
            || args.event_name == event::OBJECT_REMOVED_NO_OP;

        if !is_removed_event {
            new_event.s3.object.e_tag = args.object.e_tag.clone();
            new_event.s3.object.size = args.object.size;
            new_event.s3.object.content_type = args.object.content_type.clone();
            new_event.s3.object.user_metadata = HashMap::with_capacity(args.object.user_defined.len());
            for (k, v) in &args.object.user_defined {
                if has_internal_prefix(&k.to_lowercase()) {
                    continue;
                }
                new_event.s3.object.user_metadata.insert(k.clone(), v.clone());
            }
        }

        new_event
    }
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
