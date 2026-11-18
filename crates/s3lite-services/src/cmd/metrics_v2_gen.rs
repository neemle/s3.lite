//! PORT OF go-src/cmd/metrics-v2_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): MetricDescription: Prometheus metric descriptor (-io=false)
// MANUAL(msgp_gen): MetricName: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricNamespace: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricSubsystem: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricTypeV2: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricV2: Prometheus metric (-io=false)
// MANUAL(msgp_gen): MetricsGroupOpts: not persisted or sent (metrics collector options, -io=false)
// MANUAL(msgp_gen): MetricsGroupV2: not persisted or sent (metrics collector, -io=false)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): MetricName, MetricNamespace, MetricSubsystem, MetricTypeV2: the Prometheus label string types are
// Rust aliases of Cow<'static, str>, which cannot carry methods: the codec of each is a pair of free functions (Go: AppendString(string(z)) / ReadStringBytes).
macro_rules! cow_string_codec {
    ($marshal:ident, $unmarshal:ident, $t:ty) => {
        pub fn $marshal(z: &$t, bytes: Vec<u8>) -> Result<Vec<u8>> {
            Ok(msgp::append_string(bytes, z.as_ref()))
        }
        pub fn $unmarshal<'a>(z: &mut $t, bytes: &'a [u8]) -> Result<&'a [u8]> {
            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &[])?;
            *z = std::borrow::Cow::Owned(v);
            Ok(r)
        }
    };
}
cow_string_codec!(metric_name_marshal_msg, metric_name_unmarshal_msg, MetricName);
cow_string_codec!(metric_namespace_marshal_msg, metric_namespace_unmarshal_msg, MetricNamespace);
cow_string_codec!(metric_subsystem_marshal_msg, metric_subsystem_unmarshal_msg, MetricSubsystem);
cow_string_codec!(metric_type_v2_marshal_msg, metric_type_v2_unmarshal_msg, MetricTypeV2);

// PORTED(msgp): MetricDescription (Go: map of 5)
impl MetricDescription {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Namespace");
        o = msgp::append_string(o, z.namespace.as_ref());
        o = msgp::append_string(o, "Subsystem");
        o = msgp::append_string(o, z.subsystem.as_ref());
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, z.name.as_ref());
        o = msgp::append_string(o, "Help");
        o = msgp::append_string(o, &z.help);
        o = msgp::append_string(o, "Type");
        o = msgp::append_string(o, z.type_.as_ref());
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Namespace" => bytes = msgp::wrap(metric_namespace_unmarshal_msg(&mut z.namespace, bytes), &["Namespace"])?,
                "Subsystem" => bytes = msgp::wrap(metric_subsystem_unmarshal_msg(&mut z.subsystem, bytes), &["Subsystem"])?,
                "Name" => bytes = msgp::wrap(metric_name_unmarshal_msg(&mut z.name, bytes), &["Name"])?,
                "Help" => (z.help, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["Help"])?,
                "Type" => bytes = msgp::wrap(metric_type_v2_unmarshal_msg(&mut z.type_, bytes), &["Type"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): MetricV2 (Go: map of 6)
impl MetricV2 {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "Description");
        o = msgp::wrap(z.description.marshal_msg(o), &["Description"])?;
        o = msgp::append_string(o, "StaticLabels");
        o = msgp::append_map_str_str(o, &z.static_labels);
        o = msgp::append_string(o, "Value");
        o = msgp::append_float64(o, z.value);
        o = msgp::append_string(o, "VariableLabels");
        o = msgp::append_map_str_str(o, &z.variable_labels);
        o = msgp::append_string(o, "HistogramBucketLabel");
        o = msgp::append_string(o, &z.histogram_bucket_label);
        o = msgp::append_string(o, "Histogram");
        o = msgp::append_map_header(o, z.histogram.len() as u32);
        for (k, v) in z.histogram.iter() {
            o = msgp::append_string(o, k);
            o = msgp::append_uint64(o, *v);
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Description" => bytes = msgp::wrap(z.description.unmarshal_msg(bytes), &["Description"])?,
                "StaticLabels" => (z.static_labels, bytes) = msgp::wrap(msgp::read_map_str_str_bytes(bytes), &["StaticLabels"])?,
                "Value" => (z.value, bytes) = msgp::wrap(msgp::read_float64_bytes(bytes), &["Value"])?,
                "VariableLabels" => (z.variable_labels, bytes) = msgp::wrap(msgp::read_map_str_str_bytes(bytes), &["VariableLabels"])?,
                "HistogramBucketLabel" => (z.histogram_bucket_label, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["HistogramBucketLabel"])?,
                "Histogram" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Histogram"])?;
                    z.histogram.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Histogram"])?;
                        let (v, r3) = msgp::wrap(msgp::read_uint64_bytes(r2), &["Histogram", &k])?;
                        z.histogram.insert(k, v);
                        r = r3;
                    }
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): MetricsGroupOpts (Go: map of 12 with the unexported field names as keys; -unexported)
impl MetricsGroupOpts {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 12);
        o = msgp::append_string(o, "dependGlobalObjectAPI");
        o = msgp::append_bool(o, z.depend_global_object_api);
        o = msgp::append_string(o, "dependGlobalAuthNPlugin");
        o = msgp::append_bool(o, z.depend_global_auth_n_plugin);
        o = msgp::append_string(o, "dependGlobalSiteReplicationSys");
        o = msgp::append_bool(o, z.depend_global_site_replication_sys);
        o = msgp::append_string(o, "dependGlobalNotificationSys");
        o = msgp::append_bool(o, z.depend_global_notification_sys);
        o = msgp::append_string(o, "dependGlobalKMS");
        o = msgp::append_bool(o, z.depend_global_kms);
        o = msgp::append_string(o, "bucketOnly");
        o = msgp::append_bool(o, z.bucket_only);
        o = msgp::append_string(o, "dependGlobalLambdaTargetList");
        o = msgp::append_bool(o, z.depend_global_lambda_target_list);
        o = msgp::append_string(o, "dependGlobalIAMSys");
        o = msgp::append_bool(o, z.depend_global_iam_sys);
        o = msgp::append_string(o, "dependGlobalLockServer");
        o = msgp::append_bool(o, z.depend_global_lock_server);
        o = msgp::append_string(o, "dependGlobalIsDistErasure");
        o = msgp::append_bool(o, z.depend_global_is_dist_erasure);
        o = msgp::append_string(o, "dependGlobalBackgroundHealState");
        o = msgp::append_bool(o, z.depend_global_background_heal_state);
        o = msgp::append_string(o, "dependBucketTargetSys");
        o = msgp::append_bool(o, z.depend_bucket_target_sys);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "dependGlobalObjectAPI" => (z.depend_global_object_api, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalObjectAPI"])?,
                "dependGlobalAuthNPlugin" => (z.depend_global_auth_n_plugin, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalAuthNPlugin"])?,
                "dependGlobalSiteReplicationSys" => (z.depend_global_site_replication_sys, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalSiteReplicationSys"])?,
                "dependGlobalNotificationSys" => (z.depend_global_notification_sys, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalNotificationSys"])?,
                "dependGlobalKMS" => (z.depend_global_kms, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalKMS"])?,
                "bucketOnly" => (z.bucket_only, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["bucketOnly"])?,
                "dependGlobalLambdaTargetList" => (z.depend_global_lambda_target_list, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalLambdaTargetList"])?,
                "dependGlobalIAMSys" => (z.depend_global_iam_sys, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalIAMSys"])?,
                "dependGlobalLockServer" => (z.depend_global_lock_server, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalLockServer"])?,
                "dependGlobalIsDistErasure" => (z.depend_global_is_dist_erasure, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalIsDistErasure"])?,
                "dependGlobalBackgroundHealState" => (z.depend_global_background_heal_state, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependGlobalBackgroundHealState"])?,
                "dependBucketTargetSys" => (z.depend_bucket_target_sys, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["dependBucketTargetSys"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): MetricsGroupV2 (Go: map of 2, -unexported; the metricsCache is `msg:"-"`)
impl MetricsGroupV2 {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "cacheInterval");
        o = msgp::append_duration(o, z.cache_interval.as_nanos() as i64);
        o = msgp::append_string(o, "metricsGroupOpts");
        o = msgp::wrap(z.metrics_group_opts.marshal_msg(o), &["metricsGroupOpts"])?;
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "cacheInterval" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["cacheInterval"])?;
                    z.cache_interval = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                "metricsGroupOpts" => bytes = msgp::wrap(z.metrics_group_opts.unmarshal_msg(bytes), &["metricsGroupOpts"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
