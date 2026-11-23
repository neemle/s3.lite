//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-metadata_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]

use anyhow::anyhow;
use crate::bucket_meta_types::BucketMetadata;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_msgp as msgp;
use anyhow::Result;
impl BucketMetadata {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 27);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output = self.encode_fields_3(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Created");
        output = msgp::append_go_time(output, self.created.clone());
        output = msgp::append_string(output, "LockEnabled");
        output = msgp::append_bool(output, self.lock_enabled);
        output = msgp::append_string(output, "PolicyConfigJSON");
        output = msgp::append_bytes(output, &self.policy_config_json[..]);
        output = msgp::append_string(output, "NotificationConfigXML");
        output = msgp::append_bytes(output, &self.notification_config_xml[..]);
        output = msgp::append_string(output, "LifecycleConfigXML");
        output = msgp::append_bytes(output, &self.lifecycle_config_xml[..]);
        output = msgp::append_string(output, "ObjectLockConfigXML");
        output = msgp::append_bytes(output, &self.object_lock_config_xml[..]);
        output = msgp::append_string(output, "VersioningConfigXML");
        output = msgp::append_bytes(output, &self.versioning_config_xml[..]);
        output = msgp::append_string(output, "EncryptionConfigXML");
        output = msgp::append_bytes(output, &self.encryption_config_xml[..]);
        output = msgp::append_string(output, "TaggingConfigXML");
        output = msgp::append_bytes(output, &self.tagging_config_xml[..]);
        output = msgp::append_string(output, "QuotaConfigJSON");
        output = msgp::append_bytes(output, &self.quota_config_json[..]);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "ReplicationConfigXML");
        output = msgp::append_bytes(output, &self.replication_config_xml[..]);
        output = msgp::append_string(output, "BucketTargetsConfigJSON");
        output = msgp::append_bytes(output, &self.bucket_targets_config_json[..]);
        output = msgp::append_string(output, "BucketTargetsConfigMetaJSON");
        output = msgp::append_bytes(output, &self.bucket_targets_config_meta_json[..]);
        output = msgp::append_string(output, "CorsConfigXML");
        output = msgp::append_bytes(output, &self.cors_config_xml[..]);
        output = msgp::append_string(output, "PolicyConfigUpdatedAt");
        output = msgp::append_go_time(output, self.policy_config_updated_at.clone());
        output = msgp::append_string(output, "ObjectLockConfigUpdatedAt");
        output = msgp::append_go_time(output, self.object_lock_config_updated_at.clone());
        output = msgp::append_string(output, "EncryptionConfigUpdatedAt");
        output = msgp::append_go_time(output, self.encryption_config_updated_at.clone());
        output = msgp::append_string(output, "TaggingConfigUpdatedAt");
        output = msgp::append_go_time(output, self.tagging_config_updated_at.clone());
        output = msgp::append_string(output, "QuotaConfigUpdatedAt");
        output = msgp::append_go_time(output, self.quota_config_updated_at.clone());
        output = msgp::append_string(output, "ReplicationConfigUpdatedAt");
        output = msgp::append_go_time(output, self.replication_config_updated_at.clone());
        output = msgp::append_string(output, "VersioningConfigUpdatedAt");
        output = msgp::append_go_time(output, self.versioning_config_updated_at.clone());
        output
    }

    fn encode_fields_3(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "LifecycleConfigUpdatedAt");
        output = msgp::append_go_time(output, self.lifecycle_config_updated_at.clone());
        output = msgp::append_string(output, "NotificationConfigUpdatedAt");
        output = msgp::append_go_time(output, self.notification_config_updated_at.clone());
        output = msgp::append_string(output, "BucketTargetsConfigUpdatedAt");
        output = msgp::append_go_time(output, self.bucket_targets_config_updated_at.clone());
        output = msgp::append_string(output, "BucketTargetsConfigMetaUpdatedAt");
        output = msgp::append_go_time(output, self.bucket_targets_config_meta_updated_at.clone());
        output = msgp::append_string(output, "CorsConfigUpdatedAt");
        output = msgp::append_go_time(output, self.cors_config_updated_at.clone());
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_METADATA_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_created<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created, msgp::read_go_time_bytes), &["Created"])
    }

    fn decode_field_lock_enabled<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.lock_enabled, msgp::read_bool_bytes), &["LockEnabled"])
    }

    fn decode_field_policy_config_json<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.policy_config_json, msgp::read_bytes_bytes), &["PolicyConfigJSON"])
    }

    fn decode_field_notification_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.notification_config_xml, msgp::read_bytes_bytes), &["NotificationConfigXML"])
    }

    fn decode_field_lifecycle_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.lifecycle_config_xml, msgp::read_bytes_bytes), &["LifecycleConfigXML"])
    }

    fn decode_field_object_lock_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object_lock_config_xml, msgp::read_bytes_bytes), &["ObjectLockConfigXML"])
    }

    fn decode_field_versioning_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versioning_config_xml, msgp::read_bytes_bytes), &["VersioningConfigXML"])
    }

    fn decode_field_encryption_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.encryption_config_xml, msgp::read_bytes_bytes), &["EncryptionConfigXML"])
    }

    fn decode_field_tagging_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tagging_config_xml, msgp::read_bytes_bytes), &["TaggingConfigXML"])
    }

    fn decode_field_quota_config_json<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.quota_config_json, msgp::read_bytes_bytes), &["QuotaConfigJSON"])
    }

    fn decode_field_replication_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_config_xml, msgp::read_bytes_bytes), &["ReplicationConfigXML"])
    }

    fn decode_field_bucket_targets_config_json<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket_targets_config_json, msgp::read_bytes_bytes), &["BucketTargetsConfigJSON"])
    }

    fn decode_field_bucket_targets_config_meta_json<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket_targets_config_meta_json, msgp::read_bytes_bytes), &["BucketTargetsConfigMetaJSON"])
    }

    fn decode_field_cors_config_xml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cors_config_xml, msgp::read_bytes_bytes), &["CorsConfigXML"])
    }

    fn decode_field_policy_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.policy_config_updated_at, msgp::read_go_time_bytes), &["PolicyConfigUpdatedAt"])
    }

    fn decode_field_object_lock_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object_lock_config_updated_at, msgp::read_go_time_bytes), &["ObjectLockConfigUpdatedAt"])
    }

    fn decode_field_encryption_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.encryption_config_updated_at, msgp::read_go_time_bytes), &["EncryptionConfigUpdatedAt"])
    }

    fn decode_field_tagging_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tagging_config_updated_at, msgp::read_go_time_bytes), &["TaggingConfigUpdatedAt"])
    }

    fn decode_field_quota_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.quota_config_updated_at, msgp::read_go_time_bytes), &["QuotaConfigUpdatedAt"])
    }

    fn decode_field_replication_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_config_updated_at, msgp::read_go_time_bytes), &["ReplicationConfigUpdatedAt"])
    }

    fn decode_field_versioning_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versioning_config_updated_at, msgp::read_go_time_bytes), &["VersioningConfigUpdatedAt"])
    }

    fn decode_field_lifecycle_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.lifecycle_config_updated_at, msgp::read_go_time_bytes), &["LifecycleConfigUpdatedAt"])
    }

    fn decode_field_notification_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.notification_config_updated_at, msgp::read_go_time_bytes), &["NotificationConfigUpdatedAt"])
    }

    fn decode_field_bucket_targets_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket_targets_config_updated_at, msgp::read_go_time_bytes), &["BucketTargetsConfigUpdatedAt"])
    }

    fn decode_field_bucket_targets_config_meta_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket_targets_config_meta_updated_at, msgp::read_go_time_bytes), &["BucketTargetsConfigMetaUpdatedAt"])
    }

    fn decode_field_cors_config_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cors_config_updated_at, msgp::read_go_time_bytes), &["CorsConfigUpdatedAt"])
    }
}

const BUCKET_METADATA_FIELDS: &[msgp::FieldDecoder<BucketMetadata>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: BucketMetadata::decode_field_name },
    msgp::FieldDecoder { name: "Created", bit: 0, decode: BucketMetadata::decode_field_created },
    msgp::FieldDecoder { name: "LockEnabled", bit: 0, decode: BucketMetadata::decode_field_lock_enabled },
    msgp::FieldDecoder { name: "PolicyConfigJSON", bit: 0, decode: BucketMetadata::decode_field_policy_config_json },
    msgp::FieldDecoder { name: "NotificationConfigXML", bit: 0, decode: BucketMetadata::decode_field_notification_config_xml },
    msgp::FieldDecoder { name: "LifecycleConfigXML", bit: 0, decode: BucketMetadata::decode_field_lifecycle_config_xml },
    msgp::FieldDecoder { name: "ObjectLockConfigXML", bit: 0, decode: BucketMetadata::decode_field_object_lock_config_xml },
    msgp::FieldDecoder { name: "VersioningConfigXML", bit: 0, decode: BucketMetadata::decode_field_versioning_config_xml },
    msgp::FieldDecoder { name: "EncryptionConfigXML", bit: 0, decode: BucketMetadata::decode_field_encryption_config_xml },
    msgp::FieldDecoder { name: "TaggingConfigXML", bit: 0, decode: BucketMetadata::decode_field_tagging_config_xml },
    msgp::FieldDecoder { name: "QuotaConfigJSON", bit: 0, decode: BucketMetadata::decode_field_quota_config_json },
    msgp::FieldDecoder { name: "ReplicationConfigXML", bit: 0, decode: BucketMetadata::decode_field_replication_config_xml },
    msgp::FieldDecoder { name: "BucketTargetsConfigJSON", bit: 0, decode: BucketMetadata::decode_field_bucket_targets_config_json },
    msgp::FieldDecoder { name: "BucketTargetsConfigMetaJSON", bit: 0, decode: BucketMetadata::decode_field_bucket_targets_config_meta_json },
    msgp::FieldDecoder { name: "CorsConfigXML", bit: 0, decode: BucketMetadata::decode_field_cors_config_xml },
    msgp::FieldDecoder { name: "PolicyConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_policy_config_updated_at },
    msgp::FieldDecoder { name: "ObjectLockConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_object_lock_config_updated_at },
    msgp::FieldDecoder { name: "EncryptionConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_encryption_config_updated_at },
    msgp::FieldDecoder { name: "TaggingConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_tagging_config_updated_at },
    msgp::FieldDecoder { name: "QuotaConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_quota_config_updated_at },
    msgp::FieldDecoder { name: "ReplicationConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_replication_config_updated_at },
    msgp::FieldDecoder { name: "VersioningConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_versioning_config_updated_at },
    msgp::FieldDecoder { name: "LifecycleConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_lifecycle_config_updated_at },
    msgp::FieldDecoder { name: "NotificationConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_notification_config_updated_at },
    msgp::FieldDecoder { name: "BucketTargetsConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_bucket_targets_config_updated_at },
    msgp::FieldDecoder { name: "BucketTargetsConfigMetaUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_bucket_targets_config_meta_updated_at },
    msgp::FieldDecoder { name: "CorsConfigUpdatedAt", bit: 0, decode: BucketMetadata::decode_field_cors_config_updated_at },
];
