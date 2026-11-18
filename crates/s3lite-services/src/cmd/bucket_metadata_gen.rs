//! PORT OF go-src/cmd/bucket-metadata_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BucketMetadata {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 27);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "Created");
        o = msgp::append_go_time(o, (*(&z.created)).clone());
        o = msgp::append_string(o, "LockEnabled");
        o = msgp::append_bool(o, *(&z.lock_enabled));
        o = msgp::append_string(o, "PolicyConfigJSON");
        o = msgp::append_bytes(o, &(&z.policy_config_json)[..]);
        o = msgp::append_string(o, "NotificationConfigXML");
        o = msgp::append_bytes(o, &(&z.notification_config_xml)[..]);
        o = msgp::append_string(o, "LifecycleConfigXML");
        o = msgp::append_bytes(o, &(&z.lifecycle_config_xml)[..]);
        o = msgp::append_string(o, "ObjectLockConfigXML");
        o = msgp::append_bytes(o, &(&z.object_lock_config_xml)[..]);
        o = msgp::append_string(o, "VersioningConfigXML");
        o = msgp::append_bytes(o, &(&z.versioning_config_xml)[..]);
        o = msgp::append_string(o, "EncryptionConfigXML");
        o = msgp::append_bytes(o, &(&z.encryption_config_xml)[..]);
        o = msgp::append_string(o, "TaggingConfigXML");
        o = msgp::append_bytes(o, &(&z.tagging_config_xml)[..]);
        o = msgp::append_string(o, "QuotaConfigJSON");
        o = msgp::append_bytes(o, &(&z.quota_config_json)[..]);
        o = msgp::append_string(o, "ReplicationConfigXML");
        o = msgp::append_bytes(o, &(&z.replication_config_xml)[..]);
        o = msgp::append_string(o, "BucketTargetsConfigJSON");
        o = msgp::append_bytes(o, &(&z.bucket_targets_config_json)[..]);
        o = msgp::append_string(o, "BucketTargetsConfigMetaJSON");
        o = msgp::append_bytes(o, &(&z.bucket_targets_config_meta_json)[..]);
        o = msgp::append_string(o, "CorsConfigXML");
        o = msgp::append_bytes(o, &(&z.cors_config_xml)[..]);
        o = msgp::append_string(o, "PolicyConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.policy_config_updated_at)).clone());
        o = msgp::append_string(o, "ObjectLockConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.object_lock_config_updated_at)).clone());
        o = msgp::append_string(o, "EncryptionConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.encryption_config_updated_at)).clone());
        o = msgp::append_string(o, "TaggingConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.tagging_config_updated_at)).clone());
        o = msgp::append_string(o, "QuotaConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.quota_config_updated_at)).clone());
        o = msgp::append_string(o, "ReplicationConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.replication_config_updated_at)).clone());
        o = msgp::append_string(o, "VersioningConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.versioning_config_updated_at)).clone());
        o = msgp::append_string(o, "LifecycleConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.lifecycle_config_updated_at)).clone());
        o = msgp::append_string(o, "NotificationConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.notification_config_updated_at)).clone());
        o = msgp::append_string(o, "BucketTargetsConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.bucket_targets_config_updated_at)).clone());
        o = msgp::append_string(o, "BucketTargetsConfigMetaUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.bucket_targets_config_meta_updated_at)).clone());
        o = msgp::append_string(o, "CorsConfigUpdatedAt");
        o = msgp::append_go_time(o, (*(&z.cors_config_updated_at)).clone());
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "Created" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Created"])?;
                    z.created = v;
                    bytes = r;
                }
                "LockEnabled" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["LockEnabled"])?;
                    z.lock_enabled = v;
                    bytes = r;
                }
                "PolicyConfigJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["PolicyConfigJSON"])?;
                    z.policy_config_json = v;
                    bytes = r;
                }
                "NotificationConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["NotificationConfigXML"])?;
                    z.notification_config_xml = v;
                    bytes = r;
                }
                "LifecycleConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["LifecycleConfigXML"])?;
                    z.lifecycle_config_xml = v;
                    bytes = r;
                }
                "ObjectLockConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["ObjectLockConfigXML"])?;
                    z.object_lock_config_xml = v;
                    bytes = r;
                }
                "VersioningConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["VersioningConfigXML"])?;
                    z.versioning_config_xml = v;
                    bytes = r;
                }
                "EncryptionConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["EncryptionConfigXML"])?;
                    z.encryption_config_xml = v;
                    bytes = r;
                }
                "TaggingConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["TaggingConfigXML"])?;
                    z.tagging_config_xml = v;
                    bytes = r;
                }
                "QuotaConfigJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["QuotaConfigJSON"])?;
                    z.quota_config_json = v;
                    bytes = r;
                }
                "ReplicationConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["ReplicationConfigXML"])?;
                    z.replication_config_xml = v;
                    bytes = r;
                }
                "BucketTargetsConfigJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["BucketTargetsConfigJSON"])?;
                    z.bucket_targets_config_json = v;
                    bytes = r;
                }
                "BucketTargetsConfigMetaJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["BucketTargetsConfigMetaJSON"])?;
                    z.bucket_targets_config_meta_json = v;
                    bytes = r;
                }
                "CorsConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["CorsConfigXML"])?;
                    z.cors_config_xml = v;
                    bytes = r;
                }
                "PolicyConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["PolicyConfigUpdatedAt"])?;
                    z.policy_config_updated_at = v;
                    bytes = r;
                }
                "ObjectLockConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ObjectLockConfigUpdatedAt"])?;
                    z.object_lock_config_updated_at = v;
                    bytes = r;
                }
                "EncryptionConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["EncryptionConfigUpdatedAt"])?;
                    z.encryption_config_updated_at = v;
                    bytes = r;
                }
                "TaggingConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["TaggingConfigUpdatedAt"])?;
                    z.tagging_config_updated_at = v;
                    bytes = r;
                }
                "QuotaConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["QuotaConfigUpdatedAt"])?;
                    z.quota_config_updated_at = v;
                    bytes = r;
                }
                "ReplicationConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ReplicationConfigUpdatedAt"])?;
                    z.replication_config_updated_at = v;
                    bytes = r;
                }
                "VersioningConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["VersioningConfigUpdatedAt"])?;
                    z.versioning_config_updated_at = v;
                    bytes = r;
                }
                "LifecycleConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LifecycleConfigUpdatedAt"])?;
                    z.lifecycle_config_updated_at = v;
                    bytes = r;
                }
                "NotificationConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["NotificationConfigUpdatedAt"])?;
                    z.notification_config_updated_at = v;
                    bytes = r;
                }
                "BucketTargetsConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["BucketTargetsConfigUpdatedAt"])?;
                    z.bucket_targets_config_updated_at = v;
                    bytes = r;
                }
                "BucketTargetsConfigMetaUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["BucketTargetsConfigMetaUpdatedAt"])?;
                    z.bucket_targets_config_meta_updated_at = v;
                    bytes = r;
                }
                "CorsConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["CorsConfigUpdatedAt"])?;
                    z.cors_config_updated_at = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

