//! PORT OF go-src/cmd/bucket-metadata_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BucketMetadata {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "Created" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Created"])?;
                    z.created = v;
                    bts = r;
                }
                "LockEnabled" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["LockEnabled"])?;
                    z.lock_enabled = v;
                    bts = r;
                }
                "PolicyConfigJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["PolicyConfigJSON"])?;
                    z.policy_config_json = v;
                    bts = r;
                }
                "NotificationConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["NotificationConfigXML"])?;
                    z.notification_config_xml = v;
                    bts = r;
                }
                "LifecycleConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["LifecycleConfigXML"])?;
                    z.lifecycle_config_xml = v;
                    bts = r;
                }
                "ObjectLockConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["ObjectLockConfigXML"])?;
                    z.object_lock_config_xml = v;
                    bts = r;
                }
                "VersioningConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["VersioningConfigXML"])?;
                    z.versioning_config_xml = v;
                    bts = r;
                }
                "EncryptionConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["EncryptionConfigXML"])?;
                    z.encryption_config_xml = v;
                    bts = r;
                }
                "TaggingConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["TaggingConfigXML"])?;
                    z.tagging_config_xml = v;
                    bts = r;
                }
                "QuotaConfigJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["QuotaConfigJSON"])?;
                    z.quota_config_json = v;
                    bts = r;
                }
                "ReplicationConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["ReplicationConfigXML"])?;
                    z.replication_config_xml = v;
                    bts = r;
                }
                "BucketTargetsConfigJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["BucketTargetsConfigJSON"])?;
                    z.bucket_targets_config_json = v;
                    bts = r;
                }
                "BucketTargetsConfigMetaJSON" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["BucketTargetsConfigMetaJSON"])?;
                    z.bucket_targets_config_meta_json = v;
                    bts = r;
                }
                "CorsConfigXML" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["CorsConfigXML"])?;
                    z.cors_config_xml = v;
                    bts = r;
                }
                "PolicyConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["PolicyConfigUpdatedAt"])?;
                    z.policy_config_updated_at = v;
                    bts = r;
                }
                "ObjectLockConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ObjectLockConfigUpdatedAt"])?;
                    z.object_lock_config_updated_at = v;
                    bts = r;
                }
                "EncryptionConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["EncryptionConfigUpdatedAt"])?;
                    z.encryption_config_updated_at = v;
                    bts = r;
                }
                "TaggingConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["TaggingConfigUpdatedAt"])?;
                    z.tagging_config_updated_at = v;
                    bts = r;
                }
                "QuotaConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["QuotaConfigUpdatedAt"])?;
                    z.quota_config_updated_at = v;
                    bts = r;
                }
                "ReplicationConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ReplicationConfigUpdatedAt"])?;
                    z.replication_config_updated_at = v;
                    bts = r;
                }
                "VersioningConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["VersioningConfigUpdatedAt"])?;
                    z.versioning_config_updated_at = v;
                    bts = r;
                }
                "LifecycleConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LifecycleConfigUpdatedAt"])?;
                    z.lifecycle_config_updated_at = v;
                    bts = r;
                }
                "NotificationConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["NotificationConfigUpdatedAt"])?;
                    z.notification_config_updated_at = v;
                    bts = r;
                }
                "BucketTargetsConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["BucketTargetsConfigUpdatedAt"])?;
                    z.bucket_targets_config_updated_at = v;
                    bts = r;
                }
                "BucketTargetsConfigMetaUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["BucketTargetsConfigMetaUpdatedAt"])?;
                    z.bucket_targets_config_meta_updated_at = v;
                    bts = r;
                }
                "CorsConfigUpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["CorsConfigUpdatedAt"])?;
                    z.cors_config_updated_at = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

