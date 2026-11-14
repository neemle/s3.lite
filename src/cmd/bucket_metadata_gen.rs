//! PORT OF go-src/cmd/bucket-metadata_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BucketMetadata {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 27);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "Created");
        o = msgp::AppendGoTime(o, (*(&z.Created)).clone());
        o = msgp::AppendString(o, "LockEnabled");
        o = msgp::AppendBool(o, *(&z.LockEnabled));
        o = msgp::AppendString(o, "PolicyConfigJSON");
        o = msgp::AppendBytes(o, &(&z.PolicyConfigJSON)[..]);
        o = msgp::AppendString(o, "NotificationConfigXML");
        o = msgp::AppendBytes(o, &(&z.NotificationConfigXML)[..]);
        o = msgp::AppendString(o, "LifecycleConfigXML");
        o = msgp::AppendBytes(o, &(&z.LifecycleConfigXML)[..]);
        o = msgp::AppendString(o, "ObjectLockConfigXML");
        o = msgp::AppendBytes(o, &(&z.ObjectLockConfigXML)[..]);
        o = msgp::AppendString(o, "VersioningConfigXML");
        o = msgp::AppendBytes(o, &(&z.VersioningConfigXML)[..]);
        o = msgp::AppendString(o, "EncryptionConfigXML");
        o = msgp::AppendBytes(o, &(&z.EncryptionConfigXML)[..]);
        o = msgp::AppendString(o, "TaggingConfigXML");
        o = msgp::AppendBytes(o, &(&z.TaggingConfigXML)[..]);
        o = msgp::AppendString(o, "QuotaConfigJSON");
        o = msgp::AppendBytes(o, &(&z.QuotaConfigJSON)[..]);
        o = msgp::AppendString(o, "ReplicationConfigXML");
        o = msgp::AppendBytes(o, &(&z.ReplicationConfigXML)[..]);
        o = msgp::AppendString(o, "BucketTargetsConfigJSON");
        o = msgp::AppendBytes(o, &(&z.BucketTargetsConfigJSON)[..]);
        o = msgp::AppendString(o, "BucketTargetsConfigMetaJSON");
        o = msgp::AppendBytes(o, &(&z.BucketTargetsConfigMetaJSON)[..]);
        o = msgp::AppendString(o, "CorsConfigXML");
        o = msgp::AppendBytes(o, &(&z.CorsConfigXML)[..]);
        o = msgp::AppendString(o, "PolicyConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.PolicyConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "ObjectLockConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.ObjectLockConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "EncryptionConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.EncryptionConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "TaggingConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.TaggingConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "QuotaConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.QuotaConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "ReplicationConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.ReplicationConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "VersioningConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.VersioningConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "LifecycleConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.LifecycleConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "NotificationConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.NotificationConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "BucketTargetsConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.BucketTargetsConfigUpdatedAt)).clone());
        o = msgp::AppendString(o, "BucketTargetsConfigMetaUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.BucketTargetsConfigMetaUpdatedAt)).clone());
        o = msgp::AppendString(o, "CorsConfigUpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.CorsConfigUpdatedAt)).clone());
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v.into();
                    bts = r;
                }
                "Created" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Created"])?;
                    z.Created = v;
                    bts = r;
                }
                "LockEnabled" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["LockEnabled"])?;
                    z.LockEnabled = v;
                    bts = r;
                }
                "PolicyConfigJSON" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["PolicyConfigJSON"])?;
                    z.PolicyConfigJSON = v;
                    bts = r;
                }
                "NotificationConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["NotificationConfigXML"])?;
                    z.NotificationConfigXML = v;
                    bts = r;
                }
                "LifecycleConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["LifecycleConfigXML"])?;
                    z.LifecycleConfigXML = v;
                    bts = r;
                }
                "ObjectLockConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["ObjectLockConfigXML"])?;
                    z.ObjectLockConfigXML = v;
                    bts = r;
                }
                "VersioningConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["VersioningConfigXML"])?;
                    z.VersioningConfigXML = v;
                    bts = r;
                }
                "EncryptionConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["EncryptionConfigXML"])?;
                    z.EncryptionConfigXML = v;
                    bts = r;
                }
                "TaggingConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["TaggingConfigXML"])?;
                    z.TaggingConfigXML = v;
                    bts = r;
                }
                "QuotaConfigJSON" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["QuotaConfigJSON"])?;
                    z.QuotaConfigJSON = v;
                    bts = r;
                }
                "ReplicationConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["ReplicationConfigXML"])?;
                    z.ReplicationConfigXML = v;
                    bts = r;
                }
                "BucketTargetsConfigJSON" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["BucketTargetsConfigJSON"])?;
                    z.BucketTargetsConfigJSON = v;
                    bts = r;
                }
                "BucketTargetsConfigMetaJSON" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["BucketTargetsConfigMetaJSON"])?;
                    z.BucketTargetsConfigMetaJSON = v;
                    bts = r;
                }
                "CorsConfigXML" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["CorsConfigXML"])?;
                    z.CorsConfigXML = v;
                    bts = r;
                }
                "PolicyConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["PolicyConfigUpdatedAt"])?;
                    z.PolicyConfigUpdatedAt = v;
                    bts = r;
                }
                "ObjectLockConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ObjectLockConfigUpdatedAt"])?;
                    z.ObjectLockConfigUpdatedAt = v;
                    bts = r;
                }
                "EncryptionConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["EncryptionConfigUpdatedAt"])?;
                    z.EncryptionConfigUpdatedAt = v;
                    bts = r;
                }
                "TaggingConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["TaggingConfigUpdatedAt"])?;
                    z.TaggingConfigUpdatedAt = v;
                    bts = r;
                }
                "QuotaConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["QuotaConfigUpdatedAt"])?;
                    z.QuotaConfigUpdatedAt = v;
                    bts = r;
                }
                "ReplicationConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ReplicationConfigUpdatedAt"])?;
                    z.ReplicationConfigUpdatedAt = v;
                    bts = r;
                }
                "VersioningConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["VersioningConfigUpdatedAt"])?;
                    z.VersioningConfigUpdatedAt = v;
                    bts = r;
                }
                "LifecycleConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LifecycleConfigUpdatedAt"])?;
                    z.LifecycleConfigUpdatedAt = v;
                    bts = r;
                }
                "NotificationConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["NotificationConfigUpdatedAt"])?;
                    z.NotificationConfigUpdatedAt = v;
                    bts = r;
                }
                "BucketTargetsConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["BucketTargetsConfigUpdatedAt"])?;
                    z.BucketTargetsConfigUpdatedAt = v;
                    bts = r;
                }
                "BucketTargetsConfigMetaUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["BucketTargetsConfigMetaUpdatedAt"])?;
                    z.BucketTargetsConfigMetaUpdatedAt = v;
                    bts = r;
                }
                "CorsConfigUpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["CorsConfigUpdatedAt"])?;
                    z.CorsConfigUpdatedAt = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

