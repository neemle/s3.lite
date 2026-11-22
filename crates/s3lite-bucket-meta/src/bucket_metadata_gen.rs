//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-metadata_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]

use anyhow::Result;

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
