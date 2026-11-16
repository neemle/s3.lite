//! PORT OF go-src/cmd/metrics-v2_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
            Ok(msgp::AppendString(b, z.as_ref()))
        }
        pub fn $unmarshal<'a>(z: &mut $t, bts: &'a [u8]) -> Result<&'a [u8]> {
            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[])?;
            *z = std::borrow::Cow::Owned(v);
            Ok(r)
        }
    };
}
cow_string_codec!(MetricName_MarshalMsg, MetricName_UnmarshalMsg, MetricName);
cow_string_codec!(MetricNamespace_MarshalMsg, MetricNamespace_UnmarshalMsg, MetricNamespace);
cow_string_codec!(MetricSubsystem_MarshalMsg, MetricSubsystem_UnmarshalMsg, MetricSubsystem);
cow_string_codec!(MetricTypeV2_MarshalMsg, MetricTypeV2_UnmarshalMsg, MetricTypeV2);

// PORTED(msgp): MetricDescription (Go: map of 5)
impl MetricDescription {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Namespace");
        o = msgp::AppendString(o, z.Namespace.as_ref());
        o = msgp::AppendString(o, "Subsystem");
        o = msgp::AppendString(o, z.Subsystem.as_ref());
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, z.Name.as_ref());
        o = msgp::AppendString(o, "Help");
        o = msgp::AppendString(o, &z.Help);
        o = msgp::AppendString(o, "Type");
        o = msgp::AppendString(o, z.Type.as_ref());
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Namespace" => bts = msgp::Wrap(MetricNamespace_UnmarshalMsg(&mut z.Namespace, bts), &["Namespace"])?,
                "Subsystem" => bts = msgp::Wrap(MetricSubsystem_UnmarshalMsg(&mut z.Subsystem, bts), &["Subsystem"])?,
                "Name" => bts = msgp::Wrap(MetricName_UnmarshalMsg(&mut z.Name, bts), &["Name"])?,
                "Help" => (z.Help, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Help"])?,
                "Type" => bts = msgp::Wrap(MetricTypeV2_UnmarshalMsg(&mut z.Type, bts), &["Type"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): MetricV2 (Go: map of 6)
impl MetricV2 {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "Description");
        o = msgp::Wrap(z.Description.MarshalMsg(o), &["Description"])?;
        o = msgp::AppendString(o, "StaticLabels");
        o = msgp::AppendMapStrStr(o, &z.StaticLabels);
        o = msgp::AppendString(o, "Value");
        o = msgp::AppendFloat64(o, z.Value);
        o = msgp::AppendString(o, "VariableLabels");
        o = msgp::AppendMapStrStr(o, &z.VariableLabels);
        o = msgp::AppendString(o, "HistogramBucketLabel");
        o = msgp::AppendString(o, &z.HistogramBucketLabel);
        o = msgp::AppendString(o, "Histogram");
        o = msgp::AppendMapHeader(o, z.Histogram.len() as u32);
        for (k, v) in z.Histogram.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::AppendUint64(o, *v);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Description" => bts = msgp::Wrap(z.Description.UnmarshalMsg(bts), &["Description"])?,
                "StaticLabels" => (z.StaticLabels, bts) = msgp::Wrap(msgp::ReadMapStrStrBytes(bts), &["StaticLabels"])?,
                "Value" => (z.Value, bts) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Value"])?,
                "VariableLabels" => (z.VariableLabels, bts) = msgp::Wrap(msgp::ReadMapStrStrBytes(bts), &["VariableLabels"])?,
                "HistogramBucketLabel" => (z.HistogramBucketLabel, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["HistogramBucketLabel"])?,
                "Histogram" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Histogram"])?;
                    z.Histogram.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Histogram"])?;
                        let (v, r3) = msgp::Wrap(msgp::ReadUint64Bytes(r2), &["Histogram", &k])?;
                        z.Histogram.insert(k, v);
                        r = r3;
                    }
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): MetricsGroupOpts (Go: map of 12 with the unexported field names as keys; -unexported)
impl MetricsGroupOpts {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 12);
        o = msgp::AppendString(o, "dependGlobalObjectAPI");
        o = msgp::AppendBool(o, z.dependGlobalObjectAPI);
        o = msgp::AppendString(o, "dependGlobalAuthNPlugin");
        o = msgp::AppendBool(o, z.dependGlobalAuthNPlugin);
        o = msgp::AppendString(o, "dependGlobalSiteReplicationSys");
        o = msgp::AppendBool(o, z.dependGlobalSiteReplicationSys);
        o = msgp::AppendString(o, "dependGlobalNotificationSys");
        o = msgp::AppendBool(o, z.dependGlobalNotificationSys);
        o = msgp::AppendString(o, "dependGlobalKMS");
        o = msgp::AppendBool(o, z.dependGlobalKMS);
        o = msgp::AppendString(o, "bucketOnly");
        o = msgp::AppendBool(o, z.bucketOnly);
        o = msgp::AppendString(o, "dependGlobalLambdaTargetList");
        o = msgp::AppendBool(o, z.dependGlobalLambdaTargetList);
        o = msgp::AppendString(o, "dependGlobalIAMSys");
        o = msgp::AppendBool(o, z.dependGlobalIAMSys);
        o = msgp::AppendString(o, "dependGlobalLockServer");
        o = msgp::AppendBool(o, z.dependGlobalLockServer);
        o = msgp::AppendString(o, "dependGlobalIsDistErasure");
        o = msgp::AppendBool(o, z.dependGlobalIsDistErasure);
        o = msgp::AppendString(o, "dependGlobalBackgroundHealState");
        o = msgp::AppendBool(o, z.dependGlobalBackgroundHealState);
        o = msgp::AppendString(o, "dependBucketTargetSys");
        o = msgp::AppendBool(o, z.dependBucketTargetSys);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "dependGlobalObjectAPI" => (z.dependGlobalObjectAPI, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalObjectAPI"])?,
                "dependGlobalAuthNPlugin" => (z.dependGlobalAuthNPlugin, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalAuthNPlugin"])?,
                "dependGlobalSiteReplicationSys" => (z.dependGlobalSiteReplicationSys, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalSiteReplicationSys"])?,
                "dependGlobalNotificationSys" => (z.dependGlobalNotificationSys, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalNotificationSys"])?,
                "dependGlobalKMS" => (z.dependGlobalKMS, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalKMS"])?,
                "bucketOnly" => (z.bucketOnly, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["bucketOnly"])?,
                "dependGlobalLambdaTargetList" => (z.dependGlobalLambdaTargetList, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalLambdaTargetList"])?,
                "dependGlobalIAMSys" => (z.dependGlobalIAMSys, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalIAMSys"])?,
                "dependGlobalLockServer" => (z.dependGlobalLockServer, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalLockServer"])?,
                "dependGlobalIsDistErasure" => (z.dependGlobalIsDistErasure, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalIsDistErasure"])?,
                "dependGlobalBackgroundHealState" => (z.dependGlobalBackgroundHealState, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependGlobalBackgroundHealState"])?,
                "dependBucketTargetSys" => (z.dependBucketTargetSys, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["dependBucketTargetSys"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): MetricsGroupV2 (Go: map of 2, -unexported; the metricsCache is `msg:"-"`)
impl MetricsGroupV2 {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "cacheInterval");
        o = msgp::AppendDuration(o, z.cacheInterval.as_nanos() as i64);
        o = msgp::AppendString(o, "metricsGroupOpts");
        o = msgp::Wrap(z.metricsGroupOpts.MarshalMsg(o), &["metricsGroupOpts"])?;
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "cacheInterval" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["cacheInterval"])?;
                    z.cacheInterval = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "metricsGroupOpts" => bts = msgp::Wrap(z.metricsGroupOpts.UnmarshalMsg(bts), &["metricsGroupOpts"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
