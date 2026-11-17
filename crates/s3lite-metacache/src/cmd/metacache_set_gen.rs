//! PORT OF go-src/cmd/metacache-set_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
            MsgpField::Str(v) => msgp::AppendString(o, v),
            MsgpField::Int(v) => msgp::AppendInt(o, v as i64),
            MsgpField::Bool(v) => msgp::AppendBool(o, v),
        }
    }
}

fn readStringField<'a>(bts: &'a [u8], name: &str, dst: &mut String) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[name])?;
    *dst = v.into();
    Ok(r)
}

fn readBoolField<'a>(bts: &'a [u8], name: &str, dst: &mut bool) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &[name])?;
    *dst = v;
    Ok(r)
}

fn readIntField<'a>(bts: &'a [u8], name: &str, dst: &mut i32) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &[name])?;
    *dst = v as _;
    Ok(r)
}

impl listPathOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let fields = [
            ("ID", MsgpField::Str(&z.ID)),
            ("Bucket", MsgpField::Str(&z.Bucket)),
            ("BaseDir", MsgpField::Str(&z.BaseDir)),
            ("Prefix", MsgpField::Str(&z.Prefix)),
            ("FilterPrefix", MsgpField::Str(&z.FilterPrefix)),
            ("Marker", MsgpField::Str(&z.Marker)),
            ("Limit", MsgpField::Int(z.Limit)),
            ("AskDisks", MsgpField::Str(&z.AskDisks)),
            ("InclDeleted", MsgpField::Bool(z.InclDeleted)),
            ("Recursive", MsgpField::Bool(z.Recursive)),
            ("Separator", MsgpField::Str(&z.Separator)),
            ("Create", MsgpField::Bool(z.Create)),
            ("IncludeDirectories", MsgpField::Bool(z.IncludeDirectories)),
            ("Transient", MsgpField::Bool(z.Transient)),
            ("Versioned", MsgpField::Bool(z.Versioned)),
            ("V1", MsgpField::Bool(z.V1)),
            ("StopDiskAtLimit", MsgpField::Bool(z.StopDiskAtLimit)),
            ("pool", MsgpField::Int(z.pool)),
            ("set", MsgpField::Int(z.set)),
        ];
        let mut o = msgp::AppendMapHeader(b, fields.len() as u32);
        for (name, value) in fields {
            o = msgp::AppendString(o, name);
            o = value.append(o);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = self.unmarshalField(msgp::UnsafeString(field), rest)?;
        }
        Ok(bts)
    }

    // unmarshalField reads the value of the map field `field` from bts and returns the rest.
    fn unmarshalField<'a>(&mut self, field: &str, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "ID" => readStringField(bts, "ID", &mut z.ID),
            "Bucket" => readStringField(bts, "Bucket", &mut z.Bucket),
            "BaseDir" => readStringField(bts, "BaseDir", &mut z.BaseDir),
            "Prefix" => readStringField(bts, "Prefix", &mut z.Prefix),
            "FilterPrefix" => readStringField(bts, "FilterPrefix", &mut z.FilterPrefix),
            "Marker" => readStringField(bts, "Marker", &mut z.Marker),
            "Limit" => readIntField(bts, "Limit", &mut z.Limit),
            "AskDisks" => readStringField(bts, "AskDisks", &mut z.AskDisks),
            "InclDeleted" => readBoolField(bts, "InclDeleted", &mut z.InclDeleted),
            "Recursive" => readBoolField(bts, "Recursive", &mut z.Recursive),
            "Separator" => readStringField(bts, "Separator", &mut z.Separator),
            "Create" => readBoolField(bts, "Create", &mut z.Create),
            "IncludeDirectories" => readBoolField(bts, "IncludeDirectories", &mut z.IncludeDirectories),
            "Transient" => readBoolField(bts, "Transient", &mut z.Transient),
            "Versioned" => readBoolField(bts, "Versioned", &mut z.Versioned),
            "V1" => readBoolField(bts, "V1", &mut z.V1),
            "StopDiskAtLimit" => readBoolField(bts, "StopDiskAtLimit", &mut z.StopDiskAtLimit),
            "pool" => readIntField(bts, "pool", &mut z.pool),
            "set" => readIntField(bts, "set", &mut z.set),
            _ => Ok(msgp::Wrap(msgp::Skip(bts), &[])?),
        }
    }
}
