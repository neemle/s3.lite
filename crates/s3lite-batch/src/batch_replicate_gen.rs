//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/batch-replicate_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::batch_replicate::{
    BatchJobReplicateCredentials, BatchJobReplicateFlags, BatchJobReplicateResourceType,
    BatchJobReplicateSource, BatchJobReplicateTarget, BatchJobReplicateV1, BatchReplicateFilter,
};
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

impl BatchJobReplicateCredentials {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "AccessKey");
        output = msgp::append_string(output, &self.access_key);
        output = msgp::append_string(output, "SecretKey");
        output = msgp::append_string(output, &self.secret_key);
        output = msgp::append_string(output, "SessionToken");
        output = msgp::append_string(output, &self.session_token);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_REPLICATE_CREDENTIALS_FIELDS)
    }

    fn decode_field_access_key<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.access_key, msgp::read_string_bytes), &["AccessKey"])
    }

    fn decode_field_secret_key<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.secret_key, msgp::read_string_bytes), &["SecretKey"])
    }

    fn decode_field_session_token<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.session_token, msgp::read_string_bytes), &["SessionToken"])
    }
}

const BATCH_JOB_REPLICATE_CREDENTIALS_FIELDS: &[msgp::FieldDecoder<BatchJobReplicateCredentials>] = &[
    msgp::FieldDecoder { name: "AccessKey", bit: 0, decode: BatchJobReplicateCredentials::decode_field_access_key },
    msgp::FieldDecoder { name: "SecretKey", bit: 0, decode: BatchJobReplicateCredentials::decode_field_secret_key },
    msgp::FieldDecoder { name: "SessionToken", bit: 0, decode: BatchJobReplicateCredentials::decode_field_session_token },
];

impl BatchJobReplicateFlags {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Filter");
        output = self.filter.marshal_msg(output)?;
        output = msgp::append_string(output, "Notify");
        output = self.notify.encode_msg(output);
        output = msgp::append_string(output, "Retry");
        output = self.retry.encode_msg(output);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_REPLICATE_FLAGS_FIELDS)
    }

    fn decode_field_filter<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.filter.unmarshal_msg(bytes), &["Filter"])
    }

    fn decode_field_notify<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.notify.unmarshal_msg(bytes), &["Notify"])
    }

    fn decode_field_retry<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.retry.unmarshal_msg(bytes), &["Retry"])
    }
}

const BATCH_JOB_REPLICATE_FLAGS_FIELDS: &[msgp::FieldDecoder<BatchJobReplicateFlags>] = &[
    msgp::FieldDecoder { name: "Filter", bit: 0, decode: BatchJobReplicateFlags::decode_field_filter },
    msgp::FieldDecoder { name: "Notify", bit: 0, decode: BatchJobReplicateFlags::decode_field_notify },
    msgp::FieldDecoder { name: "Retry", bit: 0, decode: BatchJobReplicateFlags::decode_field_retry },
];

impl BatchJobReplicateResourceType {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let output = bytes;
        Ok(msgp::append_string(output, &self.0))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_string_bytes), &["BatchJobReplicateResourceType"])
    }
}

impl BatchJobReplicateSource {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "Type");
        output = self.type_.marshal_msg(output)?;
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Prefix");
        output = self.prefix.marshal_msg(output)?;
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Path");
        output = msgp::append_string(output, &self.path);
        output = msgp::append_string(output, "Creds");
        output = self.creds.marshal_msg(output)?;
        output = msgp::append_string(output, "Snowball");
        output = self.snowball.encode_msg(output);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_REPLICATE_SOURCE_FIELDS)
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.type_.unmarshal_msg(bytes), &["Type"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.prefix.unmarshal_msg(bytes), &["Prefix"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.path, msgp::read_string_bytes), &["Path"])
    }

    fn decode_field_creds<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.creds.unmarshal_msg(bytes), &["Creds"])
    }

    fn decode_field_snowball<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.snowball.unmarshal_msg(bytes), &["Snowball"])
    }
}

const BATCH_JOB_REPLICATE_SOURCE_FIELDS: &[msgp::FieldDecoder<BatchJobReplicateSource>] = &[
    msgp::FieldDecoder { name: "Type", bit: 0, decode: BatchJobReplicateSource::decode_field_type_ },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: BatchJobReplicateSource::decode_field_bucket },
    msgp::FieldDecoder { name: "Prefix", bit: 0, decode: BatchJobReplicateSource::decode_field_prefix },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: BatchJobReplicateSource::decode_field_endpoint },
    msgp::FieldDecoder { name: "Path", bit: 0, decode: BatchJobReplicateSource::decode_field_path },
    msgp::FieldDecoder { name: "Creds", bit: 0, decode: BatchJobReplicateSource::decode_field_creds },
    msgp::FieldDecoder { name: "Snowball", bit: 0, decode: BatchJobReplicateSource::decode_field_snowball },
];

impl BatchJobReplicateTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "Type");
        output = self.type_.marshal_msg(output)?;
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Prefix");
        output = msgp::append_string(output, &self.prefix);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Path");
        output = msgp::append_string(output, &self.path);
        output = msgp::append_string(output, "Creds");
        output = self.creds.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_REPLICATE_TARGET_FIELDS)
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.type_.unmarshal_msg(bytes), &["Type"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.path, msgp::read_string_bytes), &["Path"])
    }

    fn decode_field_creds<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.creds.unmarshal_msg(bytes), &["Creds"])
    }
}

const BATCH_JOB_REPLICATE_TARGET_FIELDS: &[msgp::FieldDecoder<BatchJobReplicateTarget>] = &[
    msgp::FieldDecoder { name: "Type", bit: 0, decode: BatchJobReplicateTarget::decode_field_type_ },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: BatchJobReplicateTarget::decode_field_bucket },
    msgp::FieldDecoder { name: "Prefix", bit: 0, decode: BatchJobReplicateTarget::decode_field_prefix },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: BatchJobReplicateTarget::decode_field_endpoint },
    msgp::FieldDecoder { name: "Path", bit: 0, decode: BatchJobReplicateTarget::decode_field_path },
    msgp::FieldDecoder { name: "Creds", bit: 0, decode: BatchJobReplicateTarget::decode_field_creds },
];

impl BatchJobReplicateV1 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "APIVersion");
        output = msgp::append_string(output, &self.api_version);
        output = msgp::append_string(output, "Flags");
        output = self.flags.marshal_msg(output)?;
        output = msgp::append_string(output, "Target");
        output = self.target.marshal_msg(output)?;
        output = msgp::append_string(output, "Source");
        output = self.source.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_REPLICATE_V1_FIELDS)
    }

    fn decode_field_api_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.api_version, msgp::read_string_bytes), &["APIVersion"])
    }

    fn decode_field_flags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.flags.unmarshal_msg(bytes), &["Flags"])
    }

    fn decode_field_target<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.target.unmarshal_msg(bytes), &["Target"])
    }

    fn decode_field_source<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.source.unmarshal_msg(bytes), &["Source"])
    }
}

const BATCH_JOB_REPLICATE_V1_FIELDS: &[msgp::FieldDecoder<BatchJobReplicateV1>] = &[
    msgp::FieldDecoder { name: "APIVersion", bit: 0, decode: BatchJobReplicateV1::decode_field_api_version },
    msgp::FieldDecoder { name: "Flags", bit: 0, decode: BatchJobReplicateV1::decode_field_flags },
    msgp::FieldDecoder { name: "Target", bit: 0, decode: BatchJobReplicateV1::decode_field_target },
    msgp::FieldDecoder { name: "Source", bit: 0, decode: BatchJobReplicateV1::decode_field_source },
];

impl BatchReplicateFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "NewerThan");
        output = msgp::append_duration(output, self.newer_than.0.as_nanos() as i64);
        output = msgp::append_string(output, "OlderThan");
        output = msgp::append_duration(output, self.older_than.0.as_nanos() as i64);
        output = msgp::append_string(output, "CreatedAfter");
        output = msgp::append_go_time(output, self.created_after.clone());
        output = msgp::append_string(output, "CreatedBefore");
        output = msgp::append_go_time(output, self.created_before.clone());
        output = msgp::append_string(output, "Tags");
        output = msgp::append_array_with(output, self.tags.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Metadata");
        output = msgp::append_array_with(output, self.metadata.iter(), |output, item| item.encode_msg(output));
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_REPLICATE_FILTER_FIELDS)
    }

    fn decode_field_newer_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_mapped_into(bytes, &mut self.newer_than, msgp::read_duration_bytes, |target, value| target.0 = std::time::Duration::from_nanos(value.max(0) as u64)), &["NewerThan"])
    }

    fn decode_field_older_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_mapped_into(bytes, &mut self.older_than, msgp::read_duration_bytes, |target, value| target.0 = std::time::Duration::from_nanos(value.max(0) as u64)), &["OlderThan"])
    }

    fn decode_field_created_after<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created_after, msgp::read_go_time_bytes), &["CreatedAfter"])
    }

    fn decode_field_created_before<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created_before, msgp::read_go_time_bytes), &["CreatedBefore"])
    }

    fn decode_field_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.tags, |bytes, slot| slot.unmarshal_msg(bytes)), &["Tags"])
    }

    fn decode_field_metadata<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.metadata, |bytes, slot| slot.unmarshal_msg(bytes)), &["Metadata"])
    }
}

const BATCH_REPLICATE_FILTER_FIELDS: &[msgp::FieldDecoder<BatchReplicateFilter>] = &[
    msgp::FieldDecoder { name: "NewerThan", bit: 0, decode: BatchReplicateFilter::decode_field_newer_than },
    msgp::FieldDecoder { name: "OlderThan", bit: 0, decode: BatchReplicateFilter::decode_field_older_than },
    msgp::FieldDecoder { name: "CreatedAfter", bit: 0, decode: BatchReplicateFilter::decode_field_created_after },
    msgp::FieldDecoder { name: "CreatedBefore", bit: 0, decode: BatchReplicateFilter::decode_field_created_before },
    msgp::FieldDecoder { name: "Tags", bit: 0, decode: BatchReplicateFilter::decode_field_tags },
    msgp::FieldDecoder { name: "Metadata", bit: 0, decode: BatchReplicateFilter::decode_field_metadata },
];
