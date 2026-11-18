//! PORT OF go-src/cmd/metacache-set_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MsgpField is the value of one field of a msgp map.
enum MsgpField<'a> {
    Str(&'a str),
    Int(i32),
    Bool(bool),
}

impl MsgpField<'_> {
    fn append(&self, o: Vec<u8>) -> Vec<u8> {
        match *self {
            MsgpField::Str(v) => msgp::append_string(o, v),
            MsgpField::Int(v) => msgp::append_int(o, v as i64),
            MsgpField::Bool(v) => msgp::append_bool(o, v),
        }
    }
}

fn read_string_field<'a>(bts: &'a [u8], name: &str, dst: &mut String) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &[name])?;
    *dst = v.into();
    Ok(r)
}

fn read_bool_field<'a>(bts: &'a [u8], name: &str, dst: &mut bool) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &[name])?;
    *dst = v;
    Ok(r)
}

fn read_int_field<'a>(bts: &'a [u8], name: &str, dst: &mut i32) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &[name])?;
    *dst = v as _;
    Ok(r)
}

impl ListPathOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let fields = [
            ("ID", MsgpField::Str(&z.id)),
            ("Bucket", MsgpField::Str(&z.bucket)),
            ("BaseDir", MsgpField::Str(&z.base_dir)),
            ("Prefix", MsgpField::Str(&z.prefix)),
            ("FilterPrefix", MsgpField::Str(&z.filter_prefix)),
            ("Marker", MsgpField::Str(&z.marker)),
            ("Limit", MsgpField::Int(z.limit)),
            ("AskDisks", MsgpField::Str(&z.ask_disks)),
            ("InclDeleted", MsgpField::Bool(z.incl_deleted)),
            ("Recursive", MsgpField::Bool(z.recursive)),
            ("Separator", MsgpField::Str(&z.separator)),
            ("Create", MsgpField::Bool(z.create)),
            ("IncludeDirectories", MsgpField::Bool(z.include_directories)),
            ("Transient", MsgpField::Bool(z.transient)),
            ("Versioned", MsgpField::Bool(z.versioned)),
            ("V1", MsgpField::Bool(z.v1)),
            ("StopDiskAtLimit", MsgpField::Bool(z.stop_disk_at_limit)),
            ("pool", MsgpField::Int(z.pool)),
            ("set", MsgpField::Int(z.set)),
        ];
        let mut o = msgp::append_map_header(b, fields.len() as u32);
        for (name, value) in fields {
            o = msgp::append_string(o, name);
            o = value.append(o);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = self.unmarshal_field(msgp::unsafe_string(field), rest)?;
        }
        Ok(bts)
    }

    // unmarshalField reads the value of the map field `field` from bts and returns the rest.
    fn unmarshal_field<'a>(&mut self, field: &str, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "ID" => read_string_field(bts, "ID", &mut z.id),
            "Bucket" => read_string_field(bts, "Bucket", &mut z.bucket),
            "BaseDir" => read_string_field(bts, "BaseDir", &mut z.base_dir),
            "Prefix" => read_string_field(bts, "Prefix", &mut z.prefix),
            "FilterPrefix" => read_string_field(bts, "FilterPrefix", &mut z.filter_prefix),
            "Marker" => read_string_field(bts, "Marker", &mut z.marker),
            "Limit" => read_int_field(bts, "Limit", &mut z.limit),
            "AskDisks" => read_string_field(bts, "AskDisks", &mut z.ask_disks),
            "InclDeleted" => read_bool_field(bts, "InclDeleted", &mut z.incl_deleted),
            "Recursive" => read_bool_field(bts, "Recursive", &mut z.recursive),
            "Separator" => read_string_field(bts, "Separator", &mut z.separator),
            "Create" => read_bool_field(bts, "Create", &mut z.create),
            "IncludeDirectories" => read_bool_field(bts, "IncludeDirectories", &mut z.include_directories),
            "Transient" => read_bool_field(bts, "Transient", &mut z.transient),
            "Versioned" => read_bool_field(bts, "Versioned", &mut z.versioned),
            "V1" => read_bool_field(bts, "V1", &mut z.v1),
            "StopDiskAtLimit" => read_bool_field(bts, "StopDiskAtLimit", &mut z.stop_disk_at_limit),
            "pool" => read_int_field(bts, "pool", &mut z.pool),
            "set" => read_int_field(bts, "set", &mut z.set),
            _ => Ok(msgp::wrap(msgp::skip(bts), &[])?),
        }
    }
}
