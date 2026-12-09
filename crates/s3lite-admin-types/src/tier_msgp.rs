//! msgp codecs of the tier configuration (moved from cmd::tier_gen: inherent impls must live next to their types).
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use s3lite_kernel::domain::kernel::vendor;
use s3lite_msgp as msgp;

// PORTED(msgp): admin_types.TierConfig and its parts. UNVERIFIED against recorded
// bytes. Wire names are the field names (equal to the json tag names, so the msgp `tag json` and the
// plain spelling coincide); zero values and nil pointers follow the `omitempty` json tags (the decoder of the
// reference reads a missing key as the zero value, so a reference reader accepts either spelling; omitting is what
// clearomitted+omitempty would write).
enum TV<'a> {
    Text(&'a str),
    Bool(bool),
    Int(i64),
}

/// Writes the fields the way the generated msgp encoders write them: a fixed-size map
/// holding every field in declaration order, empty strings / false / 0 included (the `omitempty` json tags
/// do not influence msgp output). A reference reader accepts either spelling, but byte-identical output
/// keeps the config object identical to what the reference writes.
fn tier_write(mut output: Vec<u8>, fields: &[(&str, TV)]) -> Vec<u8> {
    output = msgp::append_map_header(output, fields.len() as u32);
    for (k, value) in fields {
        output = msgp::append_string(output, k);
        match value {
            TV::Text(text) => output = msgp::append_string(output, text),
            TV::Bool(flag) => output = msgp::append_bool(output, *flag),
            TV::Int(i) => output = msgp::append_int64(output, *i),
        }
    }
    output
}

/// Reads a map and calls `set(key, bts)` per entry; `set` returns the rest after consuming the value (or None to skip it).
fn tier_read<'a>(bytes: &'a [u8], ctx: &str, set: &mut dyn FnMut(&str, &'a [u8]) -> Result<Option<&'a [u8]>>) -> Result<&'a [u8]> {
    let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[ctx])?;
    while n > 0 {
        n -= 1;
        let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[ctx])?;
        bytes = match set(msgp::unsafe_string(field), rest)? {
            Some(rest) => rest,
            None => msgp::wrap(msgp::skip(rest), &[ctx])?,
        };
    }
    Ok(bytes)
}

fn tier_str<'a>(destination: &mut String, bytes: &'a [u8], name: &str) -> Result<Option<&'a [u8]>> {
    let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &[name])?;
    *destination = value;
    Ok(Some(rest))
}

impl crate::ServicePrincipalAuth {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        tier_write(bytes, &[("TenantID", TV::Text(&self.tenant_id)), ("ClientID", TV::Text(&self.client_id)), ("ClientSecret", TV::Text(&self.client_secret))])
    }
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "ServicePrincipalAuth", &mut |k, rest| match k {
            "TenantID" => tier_str(&mut self.tenant_id, rest, k),
            "ClientID" => tier_str(&mut self.client_id, rest, k),
            "ClientSecret" => tier_str(&mut self.client_secret, rest, k),
            _ => Ok(None),
        })
    }
}

impl crate::TierAzure {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = tier_write(Vec::new(), &[("Endpoint", TV::Text(&self.endpoint)), ("AccountName", TV::Text(&self.account_name)), ("AccountKey", TV::Text(&self.account_key)), ("Bucket", TV::Text(&self.bucket)), ("Prefix", TV::Text(&self.prefix)), ("Region", TV::Text(&self.region)), ("StorageClass", TV::Text(&self.storage_class))]);
        // 7 fields were written with a map header of 7; the reference's header says 8 (SPAuth is the
        // last entry)
        output[0] = 0x88;
        let mut out = bytes;
        out.extend_from_slice(&output);
        out = msgp::append_string(out, "SPAuth");
        out = self.sp_auth.encode_msg(out);
        out
    }
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierAzure", &mut |k, rest| match k {
            "Name" => tier_str(&mut self.name, rest, k),
            "Endpoint" => tier_str(&mut self.endpoint, rest, k),
            "AccountName" => tier_str(&mut self.account_name, rest, k),
            "AccountKey" => tier_str(&mut self.account_key, rest, k),
            "Bucket" => tier_str(&mut self.bucket, rest, k),
            "Prefix" => tier_str(&mut self.prefix, rest, k),
            "Region" => tier_str(&mut self.region, rest, k),
            "StorageClass" => tier_str(&mut self.storage_class, rest, k),
            "SPAuth" => Ok(Some(msgp::wrap(self.sp_auth.unmarshal_msg(rest), &["SPAuth"])?)),
            _ => Ok(None),
        })
    }
}

impl crate::TierGCS {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        tier_write(bytes, &[("Endpoint", TV::Text(&self.endpoint)), ("Creds", TV::Text(&self.creds)), ("Bucket", TV::Text(&self.bucket)), ("Prefix", TV::Text(&self.prefix)), ("Region", TV::Text(&self.region)), ("StorageClass", TV::Text(&self.storage_class))])
    }
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierGCS", &mut |k, rest| match k {
            "Name" => tier_str(&mut self.name, rest, k),
            "Endpoint" => tier_str(&mut self.endpoint, rest, k),
            "Creds" => tier_str(&mut self.creds, rest, k),
            "Bucket" => tier_str(&mut self.bucket, rest, k),
            "Prefix" => tier_str(&mut self.prefix, rest, k),
            "Region" => tier_str(&mut self.region, rest, k),
            "StorageClass" => tier_str(&mut self.storage_class, rest, k),
            _ => Ok(None),
        })
    }
}

impl crate::TierSrv {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        tier_write(bytes, &[("Endpoint", TV::Text(&self.endpoint)), ("AccessKey", TV::Text(&self.access_key)), ("SecretKey", TV::Text(&self.secret_key)), ("Bucket", TV::Text(&self.bucket)), ("Prefix", TV::Text(&self.prefix)), ("Region", TV::Text(&self.region))])
    }
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierSrv", &mut |k, rest| match k {
            "Name" => tier_str(&mut self.name, rest, k),
            "Endpoint" => tier_str(&mut self.endpoint, rest, k),
            "AccessKey" => tier_str(&mut self.access_key, rest, k),
            "SecretKey" => tier_str(&mut self.secret_key, rest, k),
            "Bucket" => tier_str(&mut self.bucket, rest, k),
            "Prefix" => tier_str(&mut self.prefix, rest, k),
            "Region" => tier_str(&mut self.region, rest, k),
            _ => Ok(None),
        })
    }
}

impl crate::TierS3 {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        tier_write(bytes, &[
            ("Endpoint", TV::Text(&self.endpoint)), ("AccessKey", TV::Text(&self.access_key)), ("SecretKey", TV::Text(&self.secret_key)),
            ("Bucket", TV::Text(&self.bucket)), ("Prefix", TV::Text(&self.prefix)), ("Region", TV::Text(&self.region)), ("StorageClass", TV::Text(&self.storage_class)),
            ("AWSRole", TV::Bool(self.aws_role)), ("AWSRoleWebIdentityTokenFile", TV::Text(&self.aws_role_web_identity_token_file)), ("AWSRoleARN", TV::Text(&self.aws_role_arn)),
            ("AWSRoleSessionName", TV::Text(&self.aws_role_session_name)), ("AWSRoleDurationSeconds", TV::Int(self.aws_role_duration_seconds)),
        ])
    }
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        tier_read(bytes, "TierS3", &mut |k, rest| match k {
            "Name" => tier_str(&mut self.name, rest, k),
            "Endpoint" => tier_str(&mut self.endpoint, rest, k),
            "AccessKey" => tier_str(&mut self.access_key, rest, k),
            "SecretKey" => tier_str(&mut self.secret_key, rest, k),
            "Bucket" => tier_str(&mut self.bucket, rest, k),
            "Prefix" => tier_str(&mut self.prefix, rest, k),
            "Region" => tier_str(&mut self.region, rest, k),
            "StorageClass" => tier_str(&mut self.storage_class, rest, k),
            "AWSRole" => { let (value, rest) = msgp::wrap(msgp::read_bool_bytes(rest), &[k])?; self.aws_role = value; Ok(Some(rest)) }
            "AWSRoleWebIdentityTokenFile" => tier_str(&mut self.aws_role_web_identity_token_file, rest, k),
            "AWSRoleARN" => tier_str(&mut self.aws_role_arn, rest, k),
            "AWSRoleSessionName" => tier_str(&mut self.aws_role_session_name, rest, k),
            "AWSRoleDurationSeconds" => { let (value, rest) = msgp::wrap(msgp::read_int64_bytes(rest), &[k])?; self.aws_role_duration_seconds = value; Ok(Some(rest)) }
            _ => Ok(None),
        })
    }
}

impl crate::TierConfig {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 7);
        remaining = msgp::append_string(remaining, "Version");
        remaining = msgp::append_string(remaining, &self.version);
        remaining = msgp::append_string(remaining, "Type");
        remaining = msgp::append_int(remaining, self.type_.0 as i64);
        remaining = msgp::append_string(remaining, "Name");
        remaining = msgp::append_string(remaining, &self.name);
        remaining = msgp::append_string(remaining, "S3");
        remaining = match &self.s3 {
            None => msgp::append_nil(remaining),
            Some(tier) => tier.encode_msg(remaining),
        };
        remaining = msgp::append_string(remaining, "Azure");
        remaining = match &self.azure {
            None => msgp::append_nil(remaining),
            Some(tier) => tier.encode_msg(remaining),
        };
        remaining = msgp::append_string(remaining, "GCS");
        remaining = match &self.gcs {
            None => msgp::append_nil(remaining),
            Some(tier) => tier.encode_msg(remaining),
        };
        remaining = msgp::append_string(remaining, STORED_SRV_SECTION.text());
        remaining = match &self.srv {
            None => msgp::append_nil(remaining),
            Some(tier) => tier.encode_msg(remaining),
        };
        remaining
    }
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        *self = crate::TierConfig::default();
        tier_read(bytes, "TierConfig", &mut |k, rest| match k {
            "Version" => tier_str(&mut self.version, rest, k),
            "Type" => { let (value, rest) = msgp::wrap(msgp::read_int_bytes(rest), &[k])?; self.type_ = crate::TierType(value as i32); Ok(Some(rest)) }
            "Name" => tier_str(&mut self.name, rest, k),
            "S3" => if msgp::is_nil(rest) { Ok(Some(&rest[1..])) } else { let mut tier = crate::TierS3::default(); let n = msgp::wrap(tier.unmarshal_msg(rest), &[k])?; self.s3 = Some(tier); Ok(Some(n)) },
            "Azure" => if msgp::is_nil(rest) { Ok(Some(&rest[1..])) } else { let mut tier = crate::TierAzure::default(); let n = msgp::wrap(tier.unmarshal_msg(rest), &[k])?; self.azure = Some(tier); Ok(Some(n)) },
            "GCS" => if msgp::is_nil(rest) { Ok(Some(&rest[1..])) } else { let mut tier = crate::TierGCS::default(); let n = msgp::wrap(tier.unmarshal_msg(rest), &[k])?; self.gcs = Some(tier); Ok(Some(n)) },
            _ if is_srv_section(STORED_SRV_SECTION.text(), vendor::active().is_default(), k, rest) => if msgp::is_nil(rest) { Ok(Some(&rest[1..])) } else { let mut tier = crate::TierSrv::default(); let n = msgp::wrap(tier.unmarshal_msg(rest), &[k])?; self.srv = Some(tier); Ok(Some(n)) },
            _ => Ok(None),
        })
    }
}

/// The member of the stored tier configuration that holds the section of a remote tier of the same product: the vendor name in
/// its brand spelling. The admin JSON uses the product's own name whatever the profile.
pub(crate) static STORED_SRV_SECTION: Ident = Ident::brand("");

/// Whether the member `key` holds the section of a remote tier of the same product: written under `own`; the default profile
/// (`any_name`) takes a section under any other name too, which is where an earlier build put it.
pub(crate) fn is_srv_section(own: &str, any_name: bool, key: &str, value: &[u8]) -> bool {
    key == own || (any_name && msgp::read_map_header_bytes(value).is_ok())
}
