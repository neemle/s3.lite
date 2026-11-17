//! PORT OF go-src/cmd/event-notification.go (260 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::crypto;
use crate::internal::event;
use crate::internal::http as xhttp;
use crate::internal::pubsub;
use crate::pkg::policy;
use parking_lot::RwLock as RWMutex;

// EventNotifier - notifies external systems about events in s3.lite.
// TODO(port): Go mutates fields under the embedded sync.RWMutex through a shared pointer; callers
// holding Arc<EventNotifier> will need interior mutability (fix in compile pass).
pub struct EventNotifier {
    pub RWMutex: RWMutex<()>,
    pub targetList: Arc<event::TargetList>,
    pub bucketRulesMap: RWMutex<HashMap<String, event::RulesMap>>,
    // The process state: the notification context holding the configured notification targets, the site region,
    // the API config and the server endpoint of the events.
    pub app: &'static AppState,
}

// NewEventNotifier - creates new event notification object.
pub fn NewEventNotifier(ctx: &Ctx, app: &'static AppState) -> EventNotifier {
    // targetList/bucketRulesMap/bucketRemoteTargetRulesMap are populated by NotificationSys.InitBucketTargets()
    EventNotifier {
        RWMutex: RWMutex::new(()),
        targetList: event::NewTargetList(ctx),
        bucketRulesMap: RWMutex::new(HashMap::new()),
        app,
    }
}

impl EventNotifier {
    // GetARNList - returns available ARNs.
    pub fn GetARNList(&self) -> Vec<String> {
        let evnot = self;
        let mut arns: Vec<String> = vec![];
        // TODO(port): Go `evnot == nil` check; receiver is never nil in Rust
        let region = evnot.app.cfg.site.read().Region();
        for (tid, _) in evnot.targetList.TargetMap() {
            // httpclient target is part of ListenNotification
            // which doesn't need to be listed as part of the ARN list
            // This list is only meant for external targets, filter
            // this out pro-actively.
            if !tid.ID.starts_with("httpclient+") {
                arns.push(tid.ToARN(&region).String());
            }
        }

        arns
    }

    // Loads notification policies for all buckets into EventNotifier.
    pub fn set(&self, bucket: &str, meta: &BucketMetadata) {
        let evnot = self;
        let config = &meta.notificationConfig;
        let config = match config {
            None => return,
            Some(c) => c,
        };
        let region = evnot.app.cfg.site.read().Region();
        let mut config = (**config).clone();
        config.SetRegion(&region);
        if let Err(err) = config.Validate(&region, &evnot.targetList) {
            // TODO(port): err.(*event.ErrARNNotFound) type assertion
            if s3lite_errkit::find::<_, event::ErrARNNotFound>(&err).is_none() {
                internalLogIf(&GlobalContext, &err, &[]);
            }
        }
        evnot.AddRulesMap(bucket, config.ToRulesMap());
    }

    // Targets returns all the registered targets
    pub fn Targets(&self) -> Vec<Arc<dyn event::Target>> {
        let evnot = self;
        evnot.targetList.Targets()
    }

    // InitBucketTargets - initializes event notification system from notification.xml of all buckets.
    pub async fn InitBucketTargets(&self, ctx: &Ctx, objAPI: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        let evnot = self;
        if objAPI.is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        evnot.targetList.Add(evnot.app.notify.notify_target_list.Targets())?;
        let _ = evnot.targetList.Init(std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1)); // TODO: make this configurable (y4m4)
        Ok(())
    }

    // AddRulesMap - adds rules map for bucket name.
    pub fn AddRulesMap(&self, bucketName: &str, rulesMap: event::RulesMap) {
        let evnot = self;
        // evnot.Lock(); defer evnot.Unlock()  -- TODO(port): &mut self already exclusive

        let rulesMap = rulesMap.Clone();

        // Do not add for an empty rulesMap.
        if rulesMap.len() == 0 {
            evnot.bucketRulesMap.write().remove(bucketName);
        } else {
            evnot.bucketRulesMap.write().insert(bucketName.to_string(), rulesMap);
        }
    }

    // RemoveNotification - removes all notification configuration for bucket name.
    pub fn RemoveNotification(&self, bucketName: &str) {
        let evnot = self;
        // evnot.Lock(); defer evnot.Unlock()

        evnot.bucketRulesMap.write().remove(bucketName);
    }

    // RemoveAllBucketTargets - closes and removes all notification targets.
    pub fn RemoveAllBucketTargets(&self) {
        let evnot = self;
        // evnot.Lock(); defer evnot.Unlock()

        let mut targetIDSet = event::NewTargetIDSet(&[]);
        for (k, _) in evnot.targetList.TargetMap() {
            targetIDSet.insert(k);
        }
        evnot.targetList.Remove(&targetIDSet);
    }

    // Send - sends the event to all registered notification targets
    pub fn Send(&self, args: eventArgs) {
        let evnot = self;
        let _g = evnot.RWMutex.read();
        let targetIDSet = evnot.bucketRulesMap.read().get(&args.BucketName).cloned().unwrap_or_default().Match(args.EventName, &args.Object.Name);
        drop(_g);

        if targetIDSet.len() == 0 {
            return;
        }

        // If S3LITE_API_SYNC_EVENTS is set, send events synchronously.
        evnot.targetList.Send(args.ToEvent(evnot.app, true), targetIDSet, evnot.app.cfg.api_config.isSyncEventsEnabled());
    }
}

#[derive(Debug, Clone, Default)]
pub struct eventArgs {
    pub EventName: event::Name,
    pub BucketName: String,
    pub Object: ObjectInfo,
    pub ReqParams: HashMap<String, String>,
    pub RespElements: HashMap<String, String>,
    pub Host: String,
    pub UserAgent: String,
}

impl eventArgs {
    // ToEvent - converts to notification event.
    pub fn ToEvent(&self, app: &AppState, escape: bool) -> event::Event {
        let args = self;
        let eventTime = UTCNow();
        let mut uniqueID = format!("{:X}", eventTime.timestamp_nanos_opt().unwrap_or(0));
        if !args.Object.ModTime.is_zero() {
            uniqueID = format!("{:X}", args.Object.ModTime.unix_nanos());
        }

        let get = |m: &HashMap<String, String>, k: &str| m.get(k).cloned().unwrap_or_default();

        let mut respElements: HashMap<String, String> = HashMap::from([
            ("x-amz-request-id".to_string(), get(&args.RespElements, "requestId")),
            ("x-amz-id-2".to_string(), get(&args.RespElements, "nodeId")),
            ("x-minio-origin-endpoint".to_string(), (|| -> String {
                if *app.rt.srv_endpoint.read() != "" {
                    return app.rt.srv_endpoint.read().clone();
                }
                getAPIEndpoints(app)[0].clone()
            })()), // s3.lite specific custom elements.
        ]);

        // Add deployment as part of response elements.
        respElements.insert("x-minio-deployment-id".to_string(), globalDeploymentID());
        if get(&args.RespElements, "content-length") != "" {
            respElements.insert("content-length".to_string(), get(&args.RespElements, "content-length"));
        }

        let mut keyName = args.Object.Name.clone();
        if escape {
            keyName = s3lite_urlkit::s3_escape(&args.Object.Name); // url.QueryEscape: the S3 escaping (byte_serialize leaves `*` and escapes `~`)
        }

        let mut newEvent = event::Event {
            EventVersion: "2.0".to_string(),
            EventSource: "minio:s3".to_string(),
            AwsRegion: get(&args.ReqParams, "region"),
            EventTime: eventTime.format(event::AMZTimeFormatChrono).to_string(),
            EventName: args.EventName,
            UserIdentity: event::Identity { PrincipalID: get(&args.ReqParams, "principalId") },
            RequestParameters: args.ReqParams.clone(),
            ResponseElements: respElements,
            S3: event::Metadata {
                SchemaVersion: "1.0".to_string(),
                ConfigurationID: "Config".to_string(),
                Bucket: event::Bucket {
                    Name: args.BucketName.clone(),
                    OwnerIdentity: event::Identity { PrincipalID: get(&args.ReqParams, "principalId") },
                    ARN: policy::ResourceARNPrefix.to_string() + &args.BucketName,
                },
                Object: event::Object {
                    Key: keyName,
                    VersionID: args.Object.VersionID.clone(),
                    Sequencer: uniqueID,
                    ..Default::default()
                },
            },
            Source: event::Source {
                Host: args.Host.clone(),
                UserAgent: args.UserAgent.clone(), ..Default::default()
            },
            ..Default::default()
        };

        let isRemovedEvent = args.EventName == event::ObjectRemovedDelete
            || args.EventName == event::ObjectRemovedDeleteMarkerCreated
            || args.EventName == event::ObjectRemovedNoOP;

        if !isRemovedEvent {
            newEvent.S3.Object.ETag = args.Object.ETag.clone();
            newEvent.S3.Object.Size = args.Object.Size;
            newEvent.S3.Object.ContentType = args.Object.ContentType.clone();
            newEvent.S3.Object.UserMetadata = HashMap::with_capacity(args.Object.UserDefined.len());
            for (k, v) in &args.Object.UserDefined {
                if has_internal_prefix(&k.to_lowercase()) {
                    continue;
                }
                newEvent.S3.Object.UserMetadata.insert(k.clone(), v.clone());
            }
        }

        newEvent
    }
}

// sendEvent publishes an event to the listeners and the notification targets of the process.
pub fn sendEvent(args: eventArgs) {
    sendEventTo(app(), args)
}

// sendEventTo publishes an event to the listeners and the notification targets of the given notification context.
pub fn sendEventTo(app: &AppState, mut args: eventArgs) {
    let notify = &app.notify;
    // avoid generating a notification for REPLICA creation event.
    if args.ReqParams.contains_key(xhttp::SrvSourceReplicationRequest) {
        return;
    }

    args.Object.Size = args.Object.GetActualSize().unwrap_or(0);

    // remove sensitive encryption entries in metadata.
    crypto::RemoveSensitiveEntries(&mut args.Object.UserDefined);
    crypto::RemoveInternalEntries(&mut args.Object.UserDefined);

    if notify.http_listen.NumSubscribers(pubsub::MaskFromMaskable(&args.EventName)) > 0 {
        notify.http_listen.Publish(args.ToEvent(app, false));
    }

    notify.event_notifier.Send(args);
}
