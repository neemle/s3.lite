//! msgp codecs of the tier configuration (moved from cmd::tier_gen: inherent impls must live next to their types).
use crate::prelude::*;
use s3lite_msgp as msgp;

// PORTED(msgp): admin_types.TierConfig and its parts. UNVERIFIED: the madmin-go module (v3.0.110) is not vendored in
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
    o = msgp::append_map_header(o, fields.len() as u32);
    for (k, v) in fields {
        o = msgp::append_string(o, k);
        match v {
            TV::S(s) => o = msgp::append_string(o, s),
            TV::B(b) => o = msgp::append_bool(o, *b),
            TV::I(i) => o = msgp::append_int64(o, *i),
        }
    }
    o
}

/// Reads a map and calls `set(key, bts)` per entry; `set` returns the rest after consuming the value (or None to skip it).
fn tier_read<'a>(bytes: &'a [u8], ctx: &str, set: &mut dyn FnMut(&str, &'a [u8]) -> Result<Option<&'a [u8]>>) -> Result<&'a [u8]> {
    let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[ctx])?;
    while n > 0 {
        n -= 1;
        let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[ctx])?;
        bytes = match set(msgp::unsafe_string(field), rest)? {
            Some(r) => r,
            None => msgp::wrap(msgp::skip(rest), &[ctx])?,
        };
    }
    Ok(bytes)
}

fn tier_str<'a>(destination: &mut String, bytes: &'a [u8], name: &str) -> Result<Option<&'a [u8]>> {
    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &[name])?;
    *destination = v;
    Ok(Some(r))
}

impl crate::ServicePrincipalAuth {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(bytes, &[("TenantID", TV::S(&self.tenant_id)), ("ClientID", TV::S(&self.client_id)), ("ClientSecret", TV::S(&self.client_secret))]))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "ServicePrincipalAuth", &mut |k, r| match k {
            "TenantID" => tier_str(&mut self.tenant_id, r, k),
            "ClientID" => tier_str(&mut self.client_id, r, k),
            "ClientSecret" => tier_str(&mut self.client_secret, r, k),
            _ => Ok(None),
        })
    }
}

impl crate::TierAzure {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = tier_write(Vec::new(), &[("Endpoint", TV::S(&self.endpoint)), ("AccountName", TV::S(&self.account_name)), ("AccountKey", TV::S(&self.account_key)), ("Bucket", TV::S(&self.bucket)), ("Prefix", TV::S(&self.prefix)), ("Region", TV::S(&self.region)), ("StorageClass", TV::S(&self.storage_class))]);
        // 7 fields were written with a map header of 7; Go's header says 8 (SPAuth is the last entry)
        o[0] = 0x88;
        let mut out = bytes;
        out.extend_from_slice(&o);
        out = msgp::append_string(out, "SPAuth");
        out = msgp::wrap(self.sp_auth.marshal_msg(out), &["SPAuth"])?;
        Ok(out)
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierAzure", &mut |k, r| match k {
            "Name" => tier_str(&mut self.name, r, k),
            "Endpoint" => tier_str(&mut self.endpoint, r, k),
            "AccountName" => tier_str(&mut self.account_name, r, k),
            "AccountKey" => tier_str(&mut self.account_key, r, k),
            "Bucket" => tier_str(&mut self.bucket, r, k),
            "Prefix" => tier_str(&mut self.prefix, r, k),
            "Region" => tier_str(&mut self.region, r, k),
            "StorageClass" => tier_str(&mut self.storage_class, r, k),
            "SPAuth" => Ok(Some(msgp::wrap(self.sp_auth.unmarshal_msg(r), &["SPAuth"])?)),
            _ => Ok(None),
        })
    }
}

impl crate::TierGCS {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(bytes, &[("Endpoint", TV::S(&self.endpoint)), ("Creds", TV::S(&self.creds)), ("Bucket", TV::S(&self.bucket)), ("Prefix", TV::S(&self.prefix)), ("Region", TV::S(&self.region)), ("StorageClass", TV::S(&self.storage_class))]))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierGCS", &mut |k, r| match k {
            "Name" => tier_str(&mut self.name, r, k),
            "Endpoint" => tier_str(&mut self.endpoint, r, k),
            "Creds" => tier_str(&mut self.creds, r, k),
            "Bucket" => tier_str(&mut self.bucket, r, k),
            "Prefix" => tier_str(&mut self.prefix, r, k),
            "Region" => tier_str(&mut self.region, r, k),
            "StorageClass" => tier_str(&mut self.storage_class, r, k),
            _ => Ok(None),
        })
    }
}

impl crate::TierSrv {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(bytes, &[("Endpoint", TV::S(&self.endpoint)), ("AccessKey", TV::S(&self.access_key)), ("SecretKey", TV::S(&self.secret_key)), ("Bucket", TV::S(&self.bucket)), ("Prefix", TV::S(&self.prefix)), ("Region", TV::S(&self.region))]))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierSrv", &mut |k, r| match k {
            "Name" => tier_str(&mut self.name, r, k),
            "Endpoint" => tier_str(&mut self.endpoint, r, k),
            "AccessKey" => tier_str(&mut self.access_key, r, k),
            "SecretKey" => tier_str(&mut self.secret_key, r, k),
            "Bucket" => tier_str(&mut self.bucket, r, k),
            "Prefix" => tier_str(&mut self.prefix, r, k),
            "Region" => tier_str(&mut self.region, r, k),
            _ => Ok(None),
        })
    }
}

impl crate::TierS3 {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(tier_write(bytes, &[
            ("Endpoint", TV::S(&self.endpoint)), ("AccessKey", TV::S(&self.access_key)), ("SecretKey", TV::S(&self.secret_key)),
            ("Bucket", TV::S(&self.bucket)), ("Prefix", TV::S(&self.prefix)), ("Region", TV::S(&self.region)), ("StorageClass", TV::S(&self.storage_class)),
            ("AWSRole", TV::B(self.aws_role)), ("AWSRoleWebIdentityTokenFile", TV::S(&self.aws_role_web_identity_token_file)), ("AWSRoleARN", TV::S(&self.aws_role_arn)),
            ("AWSRoleSessionName", TV::S(&self.aws_role_session_name)), ("AWSRoleDurationSeconds", TV::I(self.aws_role_duration_seconds)),
        ]))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierS3", &mut |k, r| match k {
            "Name" => tier_str(&mut self.name, r, k),
            "Endpoint" => tier_str(&mut self.endpoint, r, k),
            "AccessKey" => tier_str(&mut self.access_key, r, k),
            "SecretKey" => tier_str(&mut self.secret_key, r, k),
            "Bucket" => tier_str(&mut self.bucket, r, k),
            "Prefix" => tier_str(&mut self.prefix, r, k),
            "Region" => tier_str(&mut self.region, r, k),
            "StorageClass" => tier_str(&mut self.storage_class, r, k),
            "AWSRole" => { let (v, r) = msgp::wrap(msgp::read_bool_bytes(r), &[k])?; self.aws_role = v; Ok(Some(r)) }
            "AWSRoleWebIdentityTokenFile" => tier_str(&mut self.aws_role_web_identity_token_file, r, k),
            "AWSRoleARN" => tier_str(&mut self.aws_role_arn, r, k),
            "AWSRoleSessionName" => tier_str(&mut self.aws_role_session_name, r, k),
            "AWSRoleDurationSeconds" => { let (v, r) = msgp::wrap(msgp::read_int64_bytes(r), &[k])?; self.aws_role_duration_seconds = v; Ok(Some(r)) }
            _ => Ok(None),
        })
    }
}

impl crate::TierConfig {
    /// Go: map of 7, Version, Type (int), Name, then S3, Azure, GCS, s3.lite each a nested map or nil.
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "Version");
        o = msgp::append_string(o, &self.version);
        o = msgp::append_string(o, "Type");
        o = msgp::append_int(o, self.type_.0 as i64);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &self.name);
        o = msgp::append_string(o, "S3");
        o = match &self.s3 {
            None => msgp::append_nil(o),
            Some(t) => msgp::wrap(t.marshal_msg(o), &["S3"])?,
        };
        o = msgp::append_string(o, "Azure");
        o = match &self.azure {
            None => msgp::append_nil(o),
            Some(t) => msgp::wrap(t.marshal_msg(o), &["Azure"])?,
        };
        o = msgp::append_string(o, "GCS");
        o = match &self.gcs {
            None => msgp::append_nil(o),
            Some(t) => msgp::wrap(t.marshal_msg(o), &["GCS"])?,
        };
        o = msgp::append_string(o, "MinIO");
        o = match &self.srv {
            None => msgp::append_nil(o),
            Some(t) => msgp::wrap(t.marshal_msg(o), &["MinIO"])?,
        };
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        // Go: clearomitted, so a decode starts from the zero value
        *self = crate::TierConfig::default();
        tier_read(bytes, "TierConfig", &mut |k, r| match k {
            "Version" => tier_str(&mut self.version, r, k),
            "Type" => { let (v, r) = msgp::wrap(msgp::read_int_bytes(r), &[k])?; self.type_ = crate::TierType(v as i32); Ok(Some(r)) }
            "Name" => tier_str(&mut self.name, r, k),
            "S3" => if msgp::is_nil(r) { Ok(Some(msgp::wrap(msgp::read_nil_bytes(r), &[k])?)) } else { let mut t = crate::TierS3::default(); let n = msgp::wrap(t.unmarshal_msg(r), &[k])?; self.s3 = Some(t); Ok(Some(n)) },
            "Azure" => if msgp::is_nil(r) { Ok(Some(msgp::wrap(msgp::read_nil_bytes(r), &[k])?)) } else { let mut t = crate::TierAzure::default(); let n = msgp::wrap(t.unmarshal_msg(r), &[k])?; self.azure = Some(t); Ok(Some(n)) },
            "GCS" => if msgp::is_nil(r) { Ok(Some(msgp::wrap(msgp::read_nil_bytes(r), &[k])?)) } else { let mut t = crate::TierGCS::default(); let n = msgp::wrap(t.unmarshal_msg(r), &[k])?; self.gcs = Some(t); Ok(Some(n)) },
            "MinIO" => if msgp::is_nil(r) { Ok(Some(msgp::wrap(msgp::read_nil_bytes(r), &[k])?)) } else { let mut t = crate::TierSrv::default(); let n = msgp::wrap(t.unmarshal_msg(r), &[k])?; self.srv = Some(t); Ok(Some(n)) },
            _ => Ok(None),
        })
    }
}
