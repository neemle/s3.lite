//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-interface_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_interface::{ExpirationOptions, MakeBucketOptions, WalkOptions, WalkVersionsSortOrder};
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

impl ExpirationOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Expire");
        output = msgp::append_bool(output, self.expire);
        output = msgp::append_string(output, "CheckedAllPools");
        output = msgp::append_bool(output, self.checked_all_pools);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, EXPIRATION_OPTIONS_FIELDS)
    }

    fn decode_field_expire<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.expire, msgp::read_bool_bytes), &["Expire"])
    }

    fn decode_field_checked_all_pools<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checked_all_pools, msgp::read_bool_bytes), &["CheckedAllPools"])
    }
}

const EXPIRATION_OPTIONS_FIELDS: &[msgp::FieldDecoder<ExpirationOptions>] = &[
    msgp::FieldDecoder { name: "Expire", bit: 0, decode: ExpirationOptions::decode_field_expire },
    msgp::FieldDecoder { name: "CheckedAllPools", bit: 0, decode: ExpirationOptions::decode_field_checked_all_pools },
];

impl MakeBucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "LockEnabled");
        output = msgp::append_bool(output, self.lock_enabled);
        output = msgp::append_string(output, "VersioningEnabled");
        output = msgp::append_bool(output, self.versioning_enabled);
        output = msgp::append_string(output, "ForceCreate");
        output = msgp::append_bool(output, self.force_create);
        output = msgp::append_string(output, "CreatedAt");
        output = msgp::append_go_time(output, self.created_at.clone());
        output = msgp::append_string(output, "NoLock");
        output = msgp::append_bool(output, self.no_lock);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, MAKE_BUCKET_OPTIONS_FIELDS)
    }

    fn decode_field_lock_enabled<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.lock_enabled, msgp::read_bool_bytes), &["LockEnabled"])
    }

    fn decode_field_versioning_enabled<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versioning_enabled, msgp::read_bool_bytes), &["VersioningEnabled"])
    }

    fn decode_field_force_create<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.force_create, msgp::read_bool_bytes), &["ForceCreate"])
    }

    fn decode_field_created_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created_at, msgp::read_go_time_bytes), &["CreatedAt"])
    }

    fn decode_field_no_lock<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.no_lock, msgp::read_bool_bytes), &["NoLock"])
    }
}

const MAKE_BUCKET_OPTIONS_FIELDS: &[msgp::FieldDecoder<MakeBucketOptions>] = &[
    msgp::FieldDecoder { name: "LockEnabled", bit: 0, decode: MakeBucketOptions::decode_field_lock_enabled },
    msgp::FieldDecoder { name: "VersioningEnabled", bit: 0, decode: MakeBucketOptions::decode_field_versioning_enabled },
    msgp::FieldDecoder { name: "ForceCreate", bit: 0, decode: MakeBucketOptions::decode_field_force_create },
    msgp::FieldDecoder { name: "CreatedAt", bit: 0, decode: MakeBucketOptions::decode_field_created_at },
    msgp::FieldDecoder { name: "NoLock", bit: 0, decode: MakeBucketOptions::decode_field_no_lock },
];

impl WalkOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Marker");
        output = msgp::append_string(output, &self.marker);
        output = msgp::append_string(output, "LatestOnly");
        output = msgp::append_bool(output, self.latest_only);
        output = msgp::append_string(output, "AskDisks");
        output = msgp::append_string(output, &self.ask_disks);
        output = msgp::append_string(output, "VersionsSort");
        output = msgp::append_uint8(output, self.versions_sort as u8);
        output = msgp::append_string(output, "Limit");
        output = msgp::append_int(output, self.limit as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, WALK_OPTIONS_FIELDS)
    }

    fn decode_field_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.marker, msgp::read_string_bytes), &["Marker"])
    }

    fn decode_field_latest_only<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.latest_only, msgp::read_bool_bytes), &["LatestOnly"])
    }

    fn decode_field_ask_disks<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ask_disks, msgp::read_string_bytes), &["AskDisks"])
    }

    fn decode_field_versions_sort<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versions_sort, msgp::read_uint8_bytes), &["VersionsSort"])
    }

    fn decode_field_limit<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.limit, msgp::read_int_bytes), &["Limit"])
    }
}

const WALK_OPTIONS_FIELDS: &[msgp::FieldDecoder<WalkOptions>] = &[
    msgp::FieldDecoder { name: "Marker", bit: 0, decode: WalkOptions::decode_field_marker },
    msgp::FieldDecoder { name: "LatestOnly", bit: 0, decode: WalkOptions::decode_field_latest_only },
    msgp::FieldDecoder { name: "AskDisks", bit: 0, decode: WalkOptions::decode_field_ask_disks },
    msgp::FieldDecoder { name: "VersionsSort", bit: 0, decode: WalkOptions::decode_field_versions_sort },
    msgp::FieldDecoder { name: "Limit", bit: 0, decode: WalkOptions::decode_field_limit },
];

pub fn walk_versions_sort_order_marshal_msg(value: &WalkVersionsSortOrder, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_uint8(output, *value as u8))
}

pub fn walk_versions_sort_order_unmarshal_msg<'a>(value: &mut WalkVersionsSortOrder, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_uint8_bytes), &["WalkVersionsSortOrder"])
}
