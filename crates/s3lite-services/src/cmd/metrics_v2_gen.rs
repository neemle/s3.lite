//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/metrics-v2_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl MetricDescription {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Namespace");
        output = msgp::append_string(output, &self.namespace);
        output = msgp::append_string(output, "Subsystem");
        output = msgp::append_string(output, &self.subsystem);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Help");
        output = msgp::append_string(output, &self.help);
        output = msgp::append_string(output, "Type");
        output = msgp::append_string(output, &self.type_);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METRIC_DESCRIPTION_FIELDS)
    }

    fn decode_field_namespace<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.namespace, msgp::read_string_bytes), &["Namespace"])
    }

    fn decode_field_subsystem<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.subsystem, msgp::read_string_bytes), &["Subsystem"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_help<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.help, msgp::read_string_bytes), &["Help"])
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.type_, msgp::read_string_bytes), &["Type"])
    }
}

const METRIC_DESCRIPTION_FIELDS: &[msgp::FieldDecoder<MetricDescription>] = &[
    msgp::FieldDecoder { name: "Namespace", bit: 0, decode: MetricDescription::decode_field_namespace },
    msgp::FieldDecoder { name: "Subsystem", bit: 0, decode: MetricDescription::decode_field_subsystem },
    msgp::FieldDecoder { name: "Name", bit: 0, decode: MetricDescription::decode_field_name },
    msgp::FieldDecoder { name: "Help", bit: 0, decode: MetricDescription::decode_field_help },
    msgp::FieldDecoder { name: "Type", bit: 0, decode: MetricDescription::decode_field_type_ },
];

pub fn metric_name_marshal_msg(value: &MetricName, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_string(output, value))
}

pub fn metric_name_unmarshal_msg<'a>(value: &mut MetricName, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_string_bytes), &["MetricName"])
}

pub fn metric_namespace_marshal_msg(value: &MetricNamespace, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_string(output, value))
}

pub fn metric_namespace_unmarshal_msg<'a>(value: &mut MetricNamespace, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_string_bytes), &["MetricNamespace"])
}

pub fn metric_subsystem_marshal_msg(value: &MetricSubsystem, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_string(output, value))
}

pub fn metric_subsystem_unmarshal_msg<'a>(value: &mut MetricSubsystem, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_string_bytes), &["MetricSubsystem"])
}

pub fn metric_type_v2_marshal_msg(value: &MetricTypeV2, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_string(output, value))
}

pub fn metric_type_v2_unmarshal_msg<'a>(value: &mut MetricTypeV2, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_string_bytes), &["MetricTypeV2"])
}

impl MetricV2 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "Description");
        output = self.description.marshal_msg(output)?;
        output = msgp::append_string(output, "StaticLabels");
        output = msgp::append_map_of(output, self.static_labels.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| Ok(msgp::append_string(output, value)))?;
        output = msgp::append_string(output, "Value");
        output = msgp::append_float64(output, self.value as f64);
        output = msgp::append_string(output, "VariableLabels");
        output = msgp::append_map_of(output, self.variable_labels.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| Ok(msgp::append_string(output, value)))?;
        output = msgp::append_string(output, "HistogramBucketLabel");
        output = msgp::append_string(output, &self.histogram_bucket_label);
        output = msgp::append_string(output, "Histogram");
        output = msgp::append_map_of(output, self.histogram.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| Ok(msgp::append_uint64(output, *value as u64)))?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METRIC_V2_FIELDS)
    }

    fn decode_field_description<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.description.unmarshal_msg(bytes), &["Description"])
    }

    fn decode_field_static_labels<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.static_labels, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["StaticLabels"])
    }

    fn decode_field_value<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.value, msgp::read_float64_bytes), &["Value"])
    }

    fn decode_field_variable_labels<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.variable_labels, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["VariableLabels"])
    }

    fn decode_field_histogram_bucket_label<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.histogram_bucket_label, msgp::read_string_bytes), &["HistogramBucketLabel"])
    }

    fn decode_field_histogram<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.histogram, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_uint64_bytes)), &["Histogram"])
    }
}

const METRIC_V2_FIELDS: &[msgp::FieldDecoder<MetricV2>] = &[
    msgp::FieldDecoder { name: "Description", bit: 0, decode: MetricV2::decode_field_description },
    msgp::FieldDecoder { name: "StaticLabels", bit: 0, decode: MetricV2::decode_field_static_labels },
    msgp::FieldDecoder { name: "Value", bit: 0, decode: MetricV2::decode_field_value },
    msgp::FieldDecoder { name: "VariableLabels", bit: 0, decode: MetricV2::decode_field_variable_labels },
    msgp::FieldDecoder { name: "HistogramBucketLabel", bit: 0, decode: MetricV2::decode_field_histogram_bucket_label },
    msgp::FieldDecoder { name: "Histogram", bit: 0, decode: MetricV2::decode_field_histogram },
];

impl MetricsGroupOpts {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 12);
        output = self.encode_fields_1(output)?;
        output = self.encode_fields_2(output)?;
        Ok(output)
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "dependGlobalObjectAPI");
        output = msgp::append_bool(output, self.depend_global_object_api);
        output = msgp::append_string(output, "dependGlobalAuthNPlugin");
        output = msgp::append_bool(output, self.depend_global_auth_n_plugin);
        output = msgp::append_string(output, "dependGlobalSiteReplicationSys");
        output = msgp::append_bool(output, self.depend_global_site_replication_sys);
        output = msgp::append_string(output, "dependGlobalNotificationSys");
        output = msgp::append_bool(output, self.depend_global_notification_sys);
        output = msgp::append_string(output, "dependGlobalKMS");
        output = msgp::append_bool(output, self.depend_global_kms);
        output = msgp::append_string(output, "bucketOnly");
        output = msgp::append_bool(output, self.bucket_only);
        output = msgp::append_string(output, "dependGlobalLambdaTargetList");
        output = msgp::append_bool(output, self.depend_global_lambda_target_list);
        output = msgp::append_string(output, "dependGlobalIAMSys");
        output = msgp::append_bool(output, self.depend_global_iam_sys);
        output = msgp::append_string(output, "dependGlobalLockServer");
        output = msgp::append_bool(output, self.depend_global_lock_server);
        output = msgp::append_string(output, "dependGlobalIsDistErasure");
        output = msgp::append_bool(output, self.depend_global_is_dist_erasure);
        output = msgp::append_string(output, "dependGlobalBackgroundHealState");
        output = msgp::append_bool(output, self.depend_global_background_heal_state);
        Ok(output)
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "dependBucketTargetSys");
        output = msgp::append_bool(output, self.depend_bucket_target_sys);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METRICS_GROUP_OPTS_FIELDS)
    }

    fn decode_field_depend_global_object_api<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_object_api, msgp::read_bool_bytes), &["dependGlobalObjectAPI"])
    }

    fn decode_field_depend_global_auth_n_plugin<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_auth_n_plugin, msgp::read_bool_bytes), &["dependGlobalAuthNPlugin"])
    }

    fn decode_field_depend_global_site_replication_sys<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_site_replication_sys, msgp::read_bool_bytes), &["dependGlobalSiteReplicationSys"])
    }

    fn decode_field_depend_global_notification_sys<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_notification_sys, msgp::read_bool_bytes), &["dependGlobalNotificationSys"])
    }

    fn decode_field_depend_global_kms<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_kms, msgp::read_bool_bytes), &["dependGlobalKMS"])
    }

    fn decode_field_bucket_only<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket_only, msgp::read_bool_bytes), &["bucketOnly"])
    }

    fn decode_field_depend_global_lambda_target_list<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_lambda_target_list, msgp::read_bool_bytes), &["dependGlobalLambdaTargetList"])
    }

    fn decode_field_depend_global_iam_sys<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_iam_sys, msgp::read_bool_bytes), &["dependGlobalIAMSys"])
    }

    fn decode_field_depend_global_lock_server<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_lock_server, msgp::read_bool_bytes), &["dependGlobalLockServer"])
    }

    fn decode_field_depend_global_is_dist_erasure<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_is_dist_erasure, msgp::read_bool_bytes), &["dependGlobalIsDistErasure"])
    }

    fn decode_field_depend_global_background_heal_state<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_global_background_heal_state, msgp::read_bool_bytes), &["dependGlobalBackgroundHealState"])
    }

    fn decode_field_depend_bucket_target_sys<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depend_bucket_target_sys, msgp::read_bool_bytes), &["dependBucketTargetSys"])
    }
}

const METRICS_GROUP_OPTS_FIELDS: &[msgp::FieldDecoder<MetricsGroupOpts>] = &[
    msgp::FieldDecoder { name: "dependGlobalObjectAPI", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_object_api },
    msgp::FieldDecoder { name: "dependGlobalAuthNPlugin", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_auth_n_plugin },
    msgp::FieldDecoder { name: "dependGlobalSiteReplicationSys", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_site_replication_sys },
    msgp::FieldDecoder { name: "dependGlobalNotificationSys", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_notification_sys },
    msgp::FieldDecoder { name: "dependGlobalKMS", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_kms },
    msgp::FieldDecoder { name: "bucketOnly", bit: 0, decode: MetricsGroupOpts::decode_field_bucket_only },
    msgp::FieldDecoder { name: "dependGlobalLambdaTargetList", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_lambda_target_list },
    msgp::FieldDecoder { name: "dependGlobalIAMSys", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_iam_sys },
    msgp::FieldDecoder { name: "dependGlobalLockServer", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_lock_server },
    msgp::FieldDecoder { name: "dependGlobalIsDistErasure", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_is_dist_erasure },
    msgp::FieldDecoder { name: "dependGlobalBackgroundHealState", bit: 0, decode: MetricsGroupOpts::decode_field_depend_global_background_heal_state },
    msgp::FieldDecoder { name: "dependBucketTargetSys", bit: 0, decode: MetricsGroupOpts::decode_field_depend_bucket_target_sys },
];

impl MetricsGroupV2 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "cacheInterval");
        output = msgp::append_duration(output, self.cache_interval.as_nanos() as i64);
        output = msgp::append_string(output, "metricsGroupOpts");
        output = self.metrics_group_opts.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METRICS_GROUP_V2_FIELDS)
    }

    fn decode_field_cache_interval<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cache_interval, msgp::read_duration_bytes), &["cacheInterval"])
    }

    fn decode_field_metrics_group_opts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.metrics_group_opts.unmarshal_msg(bytes), &["metricsGroupOpts"])
    }
}

const METRICS_GROUP_V2_FIELDS: &[msgp::FieldDecoder<MetricsGroupV2>] = &[
    msgp::FieldDecoder { name: "cacheInterval", bit: 0, decode: MetricsGroupV2::decode_field_cache_interval },
    msgp::FieldDecoder { name: "metricsGroupOpts", bit: 0, decode: MetricsGroupV2::decode_field_metrics_group_opts },
];
