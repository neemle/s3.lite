//! Items lowered out of `cmd/event_notification` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;
use s3lite_kernel::domain::kernel::metaprefix::has_internal_prefix;
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::cmd::AppState;
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::get_api_endpoints;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_crypto::internal::crypto;
use crate::internal::event;
use crate::internal::http as xhttp;
use s3lite_policy::domain::policy;

/// `eventSource` of every notification event.
pub static EVENT_SOURCE: Ident = Ident::name(":s3");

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
    pub fn to_event(&self, app: &AppState, escape: bool) -> event::Event {
        let event_time = utc_now();
        let principal_id = lookup(&self.req_params, "principalId");

        event::Event {
            event_version: "2.0".to_string(),
            event_source: EVENT_SOURCE.to_string(),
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
    pub fn sequencer(&self, event_nanos: i64) -> String {
        if self.object.mod_time.is_zero() {
            format!("{event_nanos:X}")
        } else {
            format!("{:X}", self.object.mod_time.unix_nanos())
        }
    }

    pub fn response_elements(&self, app: &AppState) -> HashMap<String, String> {
        let host = app.host_ports();
        let mut elements: HashMap<String, String> = HashMap::from([
            ("x-amz-request-id".to_string(), lookup(&self.resp_elements, "requestId")),
            ("x-amz-id-2".to_string(), lookup(&self.resp_elements, "nodeId")),
            (xhttp::SRV_ORIGIN_ENDPOINT.get().to_string(), self.origin_endpoint(app.host_ports())), // s3.lite specific custom elements.
            // Add deployment as part of response elements.
            (xhttp::SRV_DEPLOYMENT_ID.get().to_string(), host.node.deployment_id()),
        ]);
        let content_length = lookup(&self.resp_elements, "content-length");
        if !content_length.is_empty() {
            elements.insert("content-length".to_string(), content_length);
        }
        elements
    }

    pub fn origin_endpoint(&self, host: HostPorts<'static>) -> String {
        let host = host;
        let endpoint = host.node.srv_endpoint();
        if endpoint.is_empty() {
            return get_api_endpoints(host)[0].clone();
        }
        endpoint
    }

    // The S3 description of the object; a removal event carries only its name and version.
    pub fn event_object(&self, sequencer: String, escape: bool) -> event::Object {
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

pub fn lookup(values: &HashMap<String, String>, key: &str) -> String {
    values.get(key).cloned().unwrap_or_default()
}

// sendEventTo publishes an event to the notification targets of the given notification context.
pub fn send_event_to(app: &AppState, mut args: EventArgs) {
    let notify = &app.notify;
    // avoid generating a notification for REPLICA creation event.
    if args.req_params.contains_key(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()) {
        return;
    }

    args.object.size = args.object.get_actual_size().unwrap_or(0);

    // remove sensitive encryption entries in metadata.
    crypto::remove_sensitive_entries(&mut args.object.user_defined);
    crypto::remove_internal_entries(&mut args.object.user_defined);

    notify.event_notifier.deliver_entry(args);
}

#[cfg(test)]
#[path = "cmd_event_notification_tests.rs"]
mod cmd_event_notification_tests;
