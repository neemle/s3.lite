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
        pub fn $marshal(z: &$t, b: Vec<u8>) -> Result<Vec<u8>> {
            Ok(msgp::append_string(b, z.as_ref()))
        }
        pub fn $unmarshal<'a>(z: &mut $t, bts: &'a [u8]) -> Result<&'a [u8]> {
            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &[])?;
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
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Namespace" => bts = msgp::wrap(metric_namespace_unmarshal_msg(&mut z.namespace, bts), &["Namespace"])?,
                "Subsystem" => bts = msgp::wrap(metric_subsystem_unmarshal_msg(&mut z.subsystem, bts), &["Subsystem"])?,
                "Name" => bts = msgp::wrap(metric_name_unmarshal_msg(&mut z.name, bts), &["Name"])?,
                "Help" => (z.help, bts) = msgp::wrap(msgp::read_string_bytes(bts), &["Help"])?,
                "Type" => bts = msgp::wrap(metric_type_v2_unmarshal_msg(&mut z.type_, bts), &["Type"])?,
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): MetricV2 (Go: map of 6)
impl MetricV2 {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Description" => bts = msgp::wrap(z.description.unmarshal_msg(bts), &["Description"])?,
                "StaticLabels" => (z.static_labels, bts) = msgp::wrap(msgp::read_map_str_str_bytes(bts), &["StaticLabels"])?,
                "Value" => (z.value, bts) = msgp::wrap(msgp::read_float64_bytes(bts), &["Value"])?,
                "VariableLabels" => (z.variable_labels, bts) = msgp::wrap(msgp::read_map_str_str_bytes(bts), &["VariableLabels"])?,
                "HistogramBucketLabel" => (z.histogram_bucket_label, bts) = msgp::wrap(msgp::read_string_bytes(bts), &["HistogramBucketLabel"])?,
                "Histogram" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Histogram"])?;
                    z.histogram.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Histogram"])?;
                        let (v, r3) = msgp::wrap(msgp::read_uint64_bytes(r2), &["Histogram", &k])?;
                        z.histogram.insert(k, v);
                        r = r3;
                    }
                    bts = r;
                }
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): MetricsGroupOpts (Go: map of 12 with the unexported field names as keys; -unexported)
impl MetricsGroupOpts {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "dependGlobalObjectAPI" => (z.depend_global_object_api, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalObjectAPI"])?,
                "dependGlobalAuthNPlugin" => (z.depend_global_auth_n_plugin, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalAuthNPlugin"])?,
                "dependGlobalSiteReplicationSys" => (z.depend_global_site_replication_sys, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalSiteReplicationSys"])?,
                "dependGlobalNotificationSys" => (z.depend_global_notification_sys, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalNotificationSys"])?,
                "dependGlobalKMS" => (z.depend_global_kms, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalKMS"])?,
                "bucketOnly" => (z.bucket_only, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["bucketOnly"])?,
                "dependGlobalLambdaTargetList" => (z.depend_global_lambda_target_list, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalLambdaTargetList"])?,
                "dependGlobalIAMSys" => (z.depend_global_iam_sys, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalIAMSys"])?,
                "dependGlobalLockServer" => (z.depend_global_lock_server, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalLockServer"])?,
                "dependGlobalIsDistErasure" => (z.depend_global_is_dist_erasure, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalIsDistErasure"])?,
                "dependGlobalBackgroundHealState" => (z.depend_global_background_heal_state, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependGlobalBackgroundHealState"])?,
                "dependBucketTargetSys" => (z.depend_bucket_target_sys, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["dependBucketTargetSys"])?,
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): MetricsGroupV2 (Go: map of 2, -unexported; the metricsCache is `msg:"-"`)
impl MetricsGroupV2 {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "cacheInterval");
        o = msgp::append_duration(o, z.cache_interval.as_nanos() as i64);
        o = msgp::append_string(o, "metricsGroupOpts");
        o = msgp::wrap(z.metrics_group_opts.marshal_msg(o), &["metricsGroupOpts"])?;
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "cacheInterval" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bts), &["cacheInterval"])?;
                    z.cache_interval = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "metricsGroupOpts" => bts = msgp::wrap(z.metrics_group_opts.unmarshal_msg(bts), &["metricsGroupOpts"])?,
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
