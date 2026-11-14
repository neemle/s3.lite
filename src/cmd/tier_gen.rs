//! PORT OF go-src/cmd/tier_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): TierConfigMgr: map with Rust type PLRwLock<HashMap<String, crate::madmin::TierConfig>>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): TierConfigMgr (Go: map of 1, `Tiers map[string]madmin.TierConfig`; the lock, driver cache and
// last reload time are `msg:"-"`). The Go methods take no lock themselves; the callers (Bytes, Reload) hold it.
impl TierConfigMgr {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "Tiers");
        let tiers = self.Tiers.read();
        o = msgp::AppendMapHeader(o, tiers.len() as u32);
        for (k, v) in tiers.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::Wrap(v.MarshalMsg(o), &["Tiers", k])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler. The map is replaced (Go: clear + fill).
    pub fn UnmarshalMsg<'a>(&self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Tiers" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Tiers"])?;
                    let mut out: HashMap<String, crate::madmin::TierConfig> = HashMap::new();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Tiers"])?;
                        let mut v = crate::madmin::TierConfig::default();
                        r = msgp::Wrap(v.UnmarshalMsg(r2), &["Tiers", &k])?;
                        out.insert(k, v);
                    }
                    *self.Tiers.write() = out;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): madmin.TierConfig and its parts. UNVERIFIED: the madmin-go module (v3.0.110) is not vendored in
// go-src. Wire names are the Go field names (equal to the json tag names, so the msgp `tag json` and the plain
// spelling coincide); zero values and nil pointers follow the `omitempty` json tags (the decoder of Go reads a
// missing key as the zero value, so a Go reader accepts either spelling; omitting is what clearomitted+omitempty
// would write).
enum TV<'a> {
    S(&'a str),
    B(bool),
    I(i64),
}

/// Writes the fields exactly like the msgp generated encoders of madmin-go (v3.0.110): a fixed-size map
/// holding every field in declaration order, empty strings / false / 0 included (the `omitempty` json tags
/// do not influence msgp output). A Go reader accepts either spelling, but byte-identical output keeps the
/// config object identical to what Go writes.
fn tier_write(mut o: Vec<u8>, fields: &[(&str, TV)]) -> Vec<u8> {
    o = msgp::AppendMapHeader(o, fields.len() as u32);
    for (k, v) in fields {
        o = msgp::AppendString(o, k);
        match v {
            TV::S(s) => o = msgp::AppendString(o, s),
            TV::B(b) => o = msgp::AppendBool(o, *b),
            TV::I(i) => o = msgp::AppendInt64(o, *i),
        }
    }
    o
}

/// Reads a map and calls `set(key, bts)` per entry; `set` returns the rest after consuming the value (or None to skip it).
fn tier_read<'a>(bts: &'a [u8], ctx: &str, mut set: impl FnMut(&str, &'a [u8]) -> Result<Option<&'a [u8]>>) -> Result<&'a [u8]> {
    let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[ctx])?;
    while n > 0 {
        n -= 1;
        let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[ctx])?;
        bts = match set(msgp::UnsafeString(field), rest)? {
            Some(r) => r,
            None => msgp::Wrap(msgp::Skip(rest), &[ctx])?,
        };
    }
    Ok(bts)
}

fn tier_str<'a>(dst: &mut String, bts: &'a [u8], name: &str) -> Result<Option<&'a [u8]>> {
    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[name])?;
    *dst = v;
    Ok(Some(r))
}

impl crate::madmin::ServicePrincipalAuth {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(b, &[("TenantID", TV::S(&self.TenantID)), ("ClientID", TV::S(&self.ClientID)), ("ClientSecret", TV::S(&self.ClientSecret))]))
    }
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bts, "ServicePrincipalAuth", |k, r| match k {
            "TenantID" => tier_str(&mut self.TenantID, r, k),
            "ClientID" => tier_str(&mut self.ClientID, r, k),
            "ClientSecret" => tier_str(&mut self.ClientSecret, r, k),
            _ => Ok(None),
        })
    }
}

impl crate::madmin::TierAzure {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = tier_write(Vec::new(), &[("Endpoint", TV::S(&self.Endpoint)), ("AccountName", TV::S(&self.AccountName)), ("AccountKey", TV::S(&self.AccountKey)), ("Bucket", TV::S(&self.Bucket)), ("Prefix", TV::S(&self.Prefix)), ("Region", TV::S(&self.Region)), ("StorageClass", TV::S(&self.StorageClass))]);
        // 7 fields were written with a map header of 7; Go's header says 8 (SPAuth is the last entry)
        o[0] = 0x88;
        let mut out = b;
        out.extend_from_slice(&o);
        out = msgp::AppendString(out, "SPAuth");
        out = msgp::Wrap(self.SPAuth.MarshalMsg(out), &["SPAuth"])?;
        Ok(out)
    }
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bts, "TierAzure", |k, r| match k {
            "Name" => tier_str(&mut self.Name, r, k),
            "Endpoint" => tier_str(&mut self.Endpoint, r, k),
            "AccountName" => tier_str(&mut self.AccountName, r, k),
            "AccountKey" => tier_str(&mut self.AccountKey, r, k),
            "Bucket" => tier_str(&mut self.Bucket, r, k),
            "Prefix" => tier_str(&mut self.Prefix, r, k),
            "Region" => tier_str(&mut self.Region, r, k),
            "StorageClass" => tier_str(&mut self.StorageClass, r, k),
            "SPAuth" => Ok(Some(msgp::Wrap(self.SPAuth.UnmarshalMsg(r), &["SPAuth"])?)),
            _ => Ok(None),
        })
    }
}

impl crate::madmin::TierGCS {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(b, &[("Endpoint", TV::S(&self.Endpoint)), ("Creds", TV::S(&self.Creds)), ("Bucket", TV::S(&self.Bucket)), ("Prefix", TV::S(&self.Prefix)), ("Region", TV::S(&self.Region)), ("StorageClass", TV::S(&self.StorageClass))]))
    }
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bts, "TierGCS", |k, r| match k {
            "Name" => tier_str(&mut self.Name, r, k),
            "Endpoint" => tier_str(&mut self.Endpoint, r, k),
            "Creds" => tier_str(&mut self.Creds, r, k),
            "Bucket" => tier_str(&mut self.Bucket, r, k),
            "Prefix" => tier_str(&mut self.Prefix, r, k),
            "Region" => tier_str(&mut self.Region, r, k),
            "StorageClass" => tier_str(&mut self.StorageClass, r, k),
            _ => Ok(None),
        })
    }
}

impl crate::madmin::TierMinIO {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(b, &[("Endpoint", TV::S(&self.Endpoint)), ("AccessKey", TV::S(&self.AccessKey)), ("SecretKey", TV::S(&self.SecretKey)), ("Bucket", TV::S(&self.Bucket)), ("Prefix", TV::S(&self.Prefix)), ("Region", TV::S(&self.Region))]))
    }
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bts, "TierMinIO", |k, r| match k {
            "Name" => tier_str(&mut self.Name, r, k),
            "Endpoint" => tier_str(&mut self.Endpoint, r, k),
            "AccessKey" => tier_str(&mut self.AccessKey, r, k),
            "SecretKey" => tier_str(&mut self.SecretKey, r, k),
            "Bucket" => tier_str(&mut self.Bucket, r, k),
            "Prefix" => tier_str(&mut self.Prefix, r, k),
            "Region" => tier_str(&mut self.Region, r, k),
            _ => Ok(None),
        })
    }
}

impl crate::madmin::TierS3 {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(b, &[
            ("Endpoint", TV::S(&self.Endpoint)), ("AccessKey", TV::S(&self.AccessKey)), ("SecretKey", TV::S(&self.SecretKey)),
            ("Bucket", TV::S(&self.Bucket)), ("Prefix", TV::S(&self.Prefix)), ("Region", TV::S(&self.Region)), ("StorageClass", TV::S(&self.StorageClass)),
            ("AWSRole", TV::B(self.AWSRole)), ("AWSRoleWebIdentityTokenFile", TV::S(&self.AWSRoleWebIdentityTokenFile)), ("AWSRoleARN", TV::S(&self.AWSRoleARN)),
            ("AWSRoleSessionName", TV::S(&self.AWSRoleSessionName)), ("AWSRoleDurationSeconds", TV::I(self.AWSRoleDurationSeconds)),
        ]))
    }
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bts, "TierS3", |k, r| match k {
            "Name" => tier_str(&mut self.Name, r, k),
            "Endpoint" => tier_str(&mut self.Endpoint, r, k),
            "AccessKey" => tier_str(&mut self.AccessKey, r, k),
            "SecretKey" => tier_str(&mut self.SecretKey, r, k),
            "Bucket" => tier_str(&mut self.Bucket, r, k),
            "Prefix" => tier_str(&mut self.Prefix, r, k),
            "Region" => tier_str(&mut self.Region, r, k),
            "StorageClass" => tier_str(&mut self.StorageClass, r, k),
            "AWSRole" => { let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(r), &[k])?; self.AWSRole = v; Ok(Some(r)) }
            "AWSRoleWebIdentityTokenFile" => tier_str(&mut self.AWSRoleWebIdentityTokenFile, r, k),
            "AWSRoleARN" => tier_str(&mut self.AWSRoleARN, r, k),
            "AWSRoleSessionName" => tier_str(&mut self.AWSRoleSessionName, r, k),
            "AWSRoleDurationSeconds" => { let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(r), &[k])?; self.AWSRoleDurationSeconds = v; Ok(Some(r)) }
            _ => Ok(None),
        })
    }
}

impl crate::madmin::TierConfig {
    /// Go: map of 7, Version, Type (int), Name, then S3, Azure, GCS, s3.lite each a nested map or nil.
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "Version");
        o = msgp::AppendString(o, &self.Version);
        o = msgp::AppendString(o, "Type");
        o = msgp::AppendInt(o, self.Type.0 as i64);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, &self.Name);
        o = msgp::AppendString(o, "S3");
        o = match &self.S3 {
            None => msgp::AppendNil(o),
            Some(t) => msgp::Wrap(t.MarshalMsg(o), &["S3"])?,
        };
        o = msgp::AppendString(o, "Azure");
        o = match &self.Azure {
            None => msgp::AppendNil(o),
            Some(t) => msgp::Wrap(t.MarshalMsg(o), &["Azure"])?,
        };
        o = msgp::AppendString(o, "GCS");
        o = match &self.GCS {
            None => msgp::AppendNil(o),
            Some(t) => msgp::Wrap(t.MarshalMsg(o), &["GCS"])?,
        };
        o = msgp::AppendString(o, "MinIO");
        o = match &self.MinIO {
            None => msgp::AppendNil(o),
            Some(t) => msgp::Wrap(t.MarshalMsg(o), &["MinIO"])?,
        };
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        // Go: clearomitted, so a decode starts from the zero value
        *self = crate::madmin::TierConfig::default();
        tier_read(bts, "TierConfig", |k, r| match k {
            "Version" => tier_str(&mut self.Version, r, k),
            "Type" => { let (v, r) = msgp::Wrap(msgp::ReadIntBytes(r), &[k])?; self.Type = crate::madmin::TierType(v as i32); Ok(Some(r)) }
            "Name" => tier_str(&mut self.Name, r, k),
            "S3" => if msgp::IsNil(r) { Ok(Some(msgp::Wrap(msgp::ReadNilBytes(r), &[k])?)) } else { let mut t = crate::madmin::TierS3::default(); let n = msgp::Wrap(t.UnmarshalMsg(r), &[k])?; self.S3 = Some(t); Ok(Some(n)) },
            "Azure" => if msgp::IsNil(r) { Ok(Some(msgp::Wrap(msgp::ReadNilBytes(r), &[k])?)) } else { let mut t = crate::madmin::TierAzure::default(); let n = msgp::Wrap(t.UnmarshalMsg(r), &[k])?; self.Azure = Some(t); Ok(Some(n)) },
            "GCS" => if msgp::IsNil(r) { Ok(Some(msgp::Wrap(msgp::ReadNilBytes(r), &[k])?)) } else { let mut t = crate::madmin::TierGCS::default(); let n = msgp::Wrap(t.UnmarshalMsg(r), &[k])?; self.GCS = Some(t); Ok(Some(n)) },
            "MinIO" => if msgp::IsNil(r) { Ok(Some(msgp::Wrap(msgp::ReadNilBytes(r), &[k])?)) } else { let mut t = crate::madmin::TierMinIO::default(); let n = msgp::Wrap(t.UnmarshalMsg(r), &[k])?; self.MinIO = Some(t); Ok(Some(n)) },
            _ => Ok(None),
        })
    }
}
