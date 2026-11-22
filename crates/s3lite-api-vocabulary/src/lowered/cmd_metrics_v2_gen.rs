//! Items lowered out of `cmd/metrics_v2_gen` so that the crates form a DAG (services split, phase A).



use crate::MetricDescription;
use crate::MetricV2;
use anyhow::Result;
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

    pub fn decode_field_namespace<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.namespace, msgp::read_string_bytes), &["Namespace"])
    }

    pub fn decode_field_subsystem<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.subsystem, msgp::read_string_bytes), &["Subsystem"])
    }

    pub fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    pub fn decode_field_help<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.help, msgp::read_string_bytes), &["Help"])
    }

    pub fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.type_, msgp::read_string_bytes), &["Type"])
    }
}

pub const METRIC_DESCRIPTION_FIELDS: &[msgp::FieldDecoder<MetricDescription>] = &[
    msgp::FieldDecoder { name: "Namespace", bit: 0, decode: MetricDescription::decode_field_namespace },
    msgp::FieldDecoder { name: "Subsystem", bit: 0, decode: MetricDescription::decode_field_subsystem },
    msgp::FieldDecoder { name: "Name", bit: 0, decode: MetricDescription::decode_field_name },
    msgp::FieldDecoder { name: "Help", bit: 0, decode: MetricDescription::decode_field_help },
    msgp::FieldDecoder { name: "Type", bit: 0, decode: MetricDescription::decode_field_type_ },
];

impl MetricV2 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "Description");
        output = self.description.marshal_msg(output)?;
        output = msgp::append_string(output, "StaticLabels");
        output = msgp::append_map_with(output, self.static_labels.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output = msgp::append_string(output, "Value");
        output = msgp::append_float64(output, self.value as f64);
        output = msgp::append_string(output, "VariableLabels");
        output = msgp::append_map_with(output, self.variable_labels.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output = msgp::append_string(output, "HistogramBucketLabel");
        output = msgp::append_string(output, &self.histogram_bucket_label);
        output = msgp::append_string(output, "Histogram");
        output = msgp::append_map_with(output, self.histogram.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_uint64(output, *value as u64));
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METRIC_V2_FIELDS)
    }

    pub fn decode_field_description<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.description.unmarshal_msg(bytes), &["Description"])
    }

    pub fn decode_field_static_labels<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.static_labels, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["StaticLabels"])
    }

    pub fn decode_field_value<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.value, msgp::read_float64_bytes), &["Value"])
    }

    pub fn decode_field_variable_labels<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.variable_labels, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["VariableLabels"])
    }

    pub fn decode_field_histogram_bucket_label<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.histogram_bucket_label, msgp::read_string_bytes), &["HistogramBucketLabel"])
    }

    pub fn decode_field_histogram<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.histogram, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_uint64_bytes)), &["Histogram"])
    }
}

pub const METRIC_V2_FIELDS: &[msgp::FieldDecoder<MetricV2>] = &[
    msgp::FieldDecoder { name: "Description", bit: 0, decode: MetricV2::decode_field_description },
    msgp::FieldDecoder { name: "StaticLabels", bit: 0, decode: MetricV2::decode_field_static_labels },
    msgp::FieldDecoder { name: "Value", bit: 0, decode: MetricV2::decode_field_value },
    msgp::FieldDecoder { name: "VariableLabels", bit: 0, decode: MetricV2::decode_field_variable_labels },
    msgp::FieldDecoder { name: "HistogramBucketLabel", bit: 0, decode: MetricV2::decode_field_histogram_bucket_label },
    msgp::FieldDecoder { name: "Histogram", bit: 0, decode: MetricV2::decode_field_histogram },
];
