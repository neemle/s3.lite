//! PORT OF go-src/cmd/xl-storage-format-v2_gen.go (2444 lines): MarshalMsg / UnmarshalMsg bodies,
//! transliterated 1:1 onto vendor::msgp. The streaming EncodeMsg / DecodeMsg variants and Msgsize
//! are not ported (nothing in the port streams these types; Msgsize is only a capacity hint).
//!
//! Generated-port code: it mirrors the Go generator output (long straight-line bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use indexmap::IndexMap;

// ---- scalar newtypes: AppendUint8 / ReadUint8Bytes ----

macro_rules! msgp_u8_newtype {
    ($t:ident) => {
        impl $t {
            pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
                Ok(msgp::AppendUint8(b, self.0))
            }
            pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
                let (v, rest) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &[])?;
                self.0 = v;
                Ok(rest)
            }
        }
    };
}

msgp_u8_newtype!(ChecksumAlgo);
msgp_u8_newtype!(ErasureAlgo);
msgp_u8_newtype!(VersionType);
msgp_u8_newtype!(xlFlags);

// ---- shared field codecs (the generator inlines these loops; factored here only to keep bodies short) ----

fn append_map_str_bytes(mut o: Vec<u8>, m: &IndexMap<String, Vec<u8>>) -> Vec<u8> {
    o = msgp::AppendMapHeader(o, m.len() as u32);
    for (k, v) in m.iter() {
        o = msgp::AppendString(o, k);
        o = msgp::AppendBytes(o, v);
    }
    o
}

fn append_map_str_str(mut o: Vec<u8>, m: &IndexMap<String, String>) -> Vec<u8> {
    o = msgp::AppendMapHeader(o, m.len() as u32);
    for (k, v) in m.iter() {
        o = msgp::AppendString(o, k);
        o = msgp::AppendString(o, v);
    }
    o
}

fn read_map_str_bytes<'a>(bts: &'a [u8], field: &str) -> Result<(IndexMap<String, Vec<u8>>, &'a [u8])> {
    let (sz, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[field])?;
    // an entry takes at least two bytes: the declared size alone never decides an allocation
    let mut m = IndexMap::with_capacity((sz as usize).min(bts.len() / 2));
    for _ in 0..sz {
        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[field])?;
        let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(r), &[field, &k])?;
        m.insert(k, v);
        bts = r;
    }
    Ok((m, bts))
}

fn read_map_str_str<'a>(bts: &'a [u8], field: &str) -> Result<(IndexMap<String, String>, &'a [u8])> {
    let (sz, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[field])?;
    let mut m = IndexMap::with_capacity((sz as usize).min(bts.len() / 2));
    for _ in 0..sz {
        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[field])?;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(r), &[field, &k])?;
        m.insert(k, v);
        bts = r;
    }
    Ok((m, bts))
}

// ---- xlMetaV2DeleteMarker ----

impl xlMetaV2DeleteMarker {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001Len: u32 = 3;
        if z.MetaSys.is_nil() {
            zb0001Len -= 1;
        }
        // variable map header, size zb0001Len
        o = msgp::AppendMapHeader(o, zb0001Len);
        // skip if no fields are to be emitted
        if zb0001Len != 0 {
            o = msgp::AppendString(o, "ID");
            o = msgp::AppendBytes(o, &z.VersionID[..]);
            o = msgp::AppendString(o, "MTime");
            o = msgp::AppendInt64(o, z.ModTime);
            if !z.MetaSys.is_nil() {
                o = msgp::AppendString(o, "MetaSys");
                o = append_map_str_bytes(o, &z.MetaSys);
            }
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ID" => {
                    bts = msgp::Wrap(msgp::ReadExactBytes(bts, &mut z.VersionID[..]), &["VersionID"])?;
                }
                "MTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "MetaSys" => {
                    let (m, r) = read_map_str_bytes(bts, "MetaSys")?;
                    z.MetaSys = msgp::Nilable::new(m);
                    bts = r;
                    zb0001Mask |= 0x1;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001Mask & 0x1) == 0 {
            z.MetaSys = msgp::Nilable::nil();
        }
        Ok(bts)
    }
}

// ---- xlMetaV2Object ----

impl xlMetaV2Object {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001Len: u32 = 18;
        let omitPartIdx = z.PartIndices.is_nil();
        if omitPartIdx {
            zb0001Len -= 1;
        }
        // variable map header, size zb0001Len
        o = msgp::AppendMapHeader(o, zb0001Len);
        // skip if no fields are to be emitted
        if zb0001Len != 0 {
            o = msgp::AppendString(o, "ID");
            o = msgp::AppendBytes(o, &z.VersionID[..]);
            o = msgp::AppendString(o, "DDir");
            o = msgp::AppendBytes(o, &z.DataDir[..]);
            o = msgp::AppendString(o, "EcAlgo");
            o = msgp::AppendUint8(o, z.ErasureAlgorithm.0);
            o = msgp::AppendString(o, "EcM");
            o = msgp::AppendInt(o, z.ErasureM as i64);
            o = msgp::AppendString(o, "EcN");
            o = msgp::AppendInt(o, z.ErasureN as i64);
            o = msgp::AppendString(o, "EcBSize");
            o = msgp::AppendInt64(o, z.ErasureBlockSize);
            o = msgp::AppendString(o, "EcIndex");
            o = msgp::AppendInt(o, z.ErasureIndex as i64);
            o = msgp::AppendString(o, "EcDist");
            o = msgp::AppendArrayHeader(o, z.ErasureDist.len() as u32);
            for v in z.ErasureDist.iter() {
                o = msgp::AppendUint8(o, *v);
            }
            o = msgp::AppendString(o, "CSumAlgo");
            o = msgp::AppendUint8(o, z.BitrotChecksumAlgo.0);
            o = msgp::AppendString(o, "PartNums");
            o = msgp::AppendArrayHeader(o, z.PartNumbers.len() as u32);
            for v in z.PartNumbers.iter() {
                o = msgp::AppendInt(o, *v as i64);
            }
            o = msgp::AppendString(o, "PartETags");
            if z.PartETags.is_nil() {
                // allownil: if nil
                o = msgp::AppendNil(o);
            } else {
                o = msgp::AppendArrayHeader(o, z.PartETags.len() as u32);
                for v in z.PartETags.iter() {
                    o = msgp::AppendString(o, v);
                }
            }
            o = msgp::AppendString(o, "PartSizes");
            o = msgp::AppendArrayHeader(o, z.PartSizes.len() as u32);
            for v in z.PartSizes.iter() {
                o = msgp::AppendInt64(o, *v);
            }
            o = msgp::AppendString(o, "PartASizes");
            if z.PartActualSizes.is_nil() {
                o = msgp::AppendNil(o);
            } else {
                o = msgp::AppendArrayHeader(o, z.PartActualSizes.len() as u32);
                for v in z.PartActualSizes.iter() {
                    o = msgp::AppendInt64(o, *v);
                }
            }
            if !omitPartIdx {
                o = msgp::AppendString(o, "PartIdx");
                o = msgp::AppendArrayHeader(o, z.PartIndices.len() as u32);
                for v in z.PartIndices.iter() {
                    o = msgp::AppendBytes(o, v);
                }
            }
            o = msgp::AppendString(o, "Size");
            o = msgp::AppendInt64(o, z.Size);
            o = msgp::AppendString(o, "MTime");
            o = msgp::AppendInt64(o, z.ModTime);
            o = msgp::AppendString(o, "MetaSys");
            if z.MetaSys.is_nil() {
                o = msgp::AppendNil(o);
            } else {
                o = append_map_str_bytes(o, &z.MetaSys);
            }
            o = msgp::AppendString(o, "MetaUsr");
            if z.MetaUser.is_nil() {
                o = msgp::AppendNil(o);
            } else {
                o = append_map_str_str(o, &z.MetaUser);
            }
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ID" => {
                    bts = msgp::Wrap(msgp::ReadExactBytes(bts, &mut z.VersionID[..]), &["VersionID"])?;
                }
                "DDir" => {
                    bts = msgp::Wrap(msgp::ReadExactBytes(bts, &mut z.DataDir[..]), &["DataDir"])?;
                }
                "EcAlgo" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["ErasureAlgorithm"])?;
                    z.ErasureAlgorithm = ErasureAlgo(v);
                    bts = r;
                }
                "EcM" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ErasureM"])?;
                    z.ErasureM = v as usize;
                    bts = r;
                }
                "EcN" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ErasureN"])?;
                    z.ErasureN = v as usize;
                    bts = r;
                }
                "EcBSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ErasureBlockSize"])?;
                    z.ErasureBlockSize = v;
                    bts = r;
                }
                "EcIndex" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ErasureIndex"])?;
                    z.ErasureIndex = v as usize;
                    bts = r;
                }
                "EcDist" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["ErasureDist"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["ErasureDist", &i.to_string()])?;
                        v.push(e);
                        bts = r;
                    }
                    z.ErasureDist = v;
                }
                "CSumAlgo" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["BitrotChecksumAlgo"])?;
                    z.BitrotChecksumAlgo = ChecksumAlgo(v);
                    bts = r;
                }
                "PartNums" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["PartNumbers"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["PartNumbers", &i.to_string()])?;
                        v.push(e as usize);
                        bts = r;
                    }
                    z.PartNumbers = v;
                }
                "PartETags" => {
                    if msgp::IsNil(bts) {
                        bts = &bts[1..];
                        z.PartETags = msgp::Nilable::nil();
                    } else {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["PartETags"])?;
                        bts = r;
                        let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                        for i in 0..n {
                            let (e, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["PartETags", &i.to_string()])?;
                            v.push(e);
                            bts = r;
                        }
                        z.PartETags = msgp::Nilable::new(v);
                    }
                }
                "PartSizes" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["PartSizes"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["PartSizes", &i.to_string()])?;
                        v.push(e);
                        bts = r;
                    }
                    z.PartSizes = v;
                }
                "PartASizes" => {
                    if msgp::IsNil(bts) {
                        bts = &bts[1..];
                        z.PartActualSizes = msgp::Nilable::nil();
                    } else {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["PartActualSizes"])?;
                        bts = r;
                        let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                        for i in 0..n {
                            let (e, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["PartActualSizes", &i.to_string()])?;
                            v.push(e);
                            bts = r;
                        }
                        z.PartActualSizes = msgp::Nilable::new(v);
                    }
                }
                "PartIdx" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["PartIndices"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["PartIndices", &i.to_string()])?;
                        v.push(e);
                        bts = r;
                    }
                    z.PartIndices = msgp::Nilable::new(v);
                    zb0001Mask |= 0x1;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v;
                    bts = r;
                }
                "MTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "MetaSys" => {
                    if msgp::IsNil(bts) {
                        bts = &bts[1..];
                        z.MetaSys = msgp::Nilable::nil();
                    } else {
                        let (m, r) = read_map_str_bytes(bts, "MetaSys")?;
                        z.MetaSys = msgp::Nilable::new(m);
                        bts = r;
                    }
                }
                "MetaUsr" => {
                    if msgp::IsNil(bts) {
                        bts = &bts[1..];
                        z.MetaUser = msgp::Nilable::nil();
                    } else {
                        let (m, r) = read_map_str_str(bts, "MetaUser")?;
                        z.MetaUser = msgp::Nilable::new(m);
                        bts = r;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001Mask & 0x1) == 0 {
            z.PartIndices = msgp::Nilable::nil();
        }
        Ok(bts)
    }
}

// ---- xlMetaV2Version ----

impl xlMetaV2Version {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001Len: u32 = 5;
        if z.ObjectV1.is_none() {
            zb0001Len -= 1;
        }
        if z.ObjectV2.is_none() {
            zb0001Len -= 1;
        }
        if z.DeleteMarker.is_none() {
            zb0001Len -= 1;
        }
        // variable map header, size zb0001Len
        o = msgp::AppendMapHeader(o, zb0001Len);
        // skip if no fields are to be emitted
        if zb0001Len != 0 {
            o = msgp::AppendString(o, "Type");
            o = msgp::AppendUint8(o, z.Type.0);
            if let Some(v) = z.ObjectV1.as_ref() {
                o = msgp::AppendString(o, "V1Obj");
                o = msgp::Wrap(v.MarshalMsg(o), &["ObjectV1"])?;
            }
            if let Some(v) = z.ObjectV2.as_ref() {
                o = msgp::AppendString(o, "V2Obj");
                o = msgp::Wrap(v.MarshalMsg(o), &["ObjectV2"])?;
            }
            if let Some(v) = z.DeleteMarker.as_ref() {
                o = msgp::AppendString(o, "DelObj");
                o = msgp::Wrap(v.MarshalMsg(o), &["DeleteMarker"])?;
            }
            o = msgp::AppendString(o, "v");
            o = msgp::AppendUint64(o, z.WrittenByVersion);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Type" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["Type"])?;
                    z.Type = VersionType(v);
                    bts = r;
                }
                "V1Obj" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.ObjectV1 = None;
                    } else {
                        let v = z.ObjectV1.get_or_insert_with(|| Box::new(xlMetaV1Object::default()));
                        bts = msgp::Wrap(v.UnmarshalMsg(bts), &["ObjectV1"])?;
                    }
                    zb0001Mask |= 0x1;
                }
                "V2Obj" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.ObjectV2 = None;
                    } else {
                        let v = z.ObjectV2.get_or_insert_with(|| Box::new(xlMetaV2Object::default()));
                        bts = msgp::Wrap(v.UnmarshalMsg(bts), &["ObjectV2"])?;
                    }
                    zb0001Mask |= 0x2;
                }
                "DelObj" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.DeleteMarker = None;
                    } else {
                        let v = z.DeleteMarker.get_or_insert_with(|| Box::new(xlMetaV2DeleteMarker::default()));
                        bts = msgp::Wrap(v.UnmarshalMsg(bts), &["DeleteMarker"])?;
                    }
                    zb0001Mask |= 0x4;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["WrittenByVersion"])?;
                    z.WrittenByVersion = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if zb0001Mask != 0x7 {
            if (zb0001Mask & 0x1) == 0 {
                z.ObjectV1 = None;
            }
            if (zb0001Mask & 0x2) == 0 {
                z.ObjectV2 = None;
            }
            if (zb0001Mask & 0x4) == 0 {
                z.DeleteMarker = None;
            }
        }
        Ok(bts)
    }
}

// ---- xlMetaV2VersionHeader (msgp:tuple, 7 fields) ----

impl xlMetaV2VersionHeader {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // array header, size 7
        o.push(0x97);
        o = msgp::AppendBytes(o, &z.VersionID[..]);
        o = msgp::AppendInt64(o, z.ModTime);
        o = msgp::AppendBytes(o, &z.Signature[..]);
        o = msgp::AppendUint8(o, z.Type.0);
        o = msgp::AppendUint8(o, z.Flags.0);
        o = msgp::AppendUint8(o, z.EcN);
        o = msgp::AppendUint8(o, z.EcM);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
        if zb0001 != 7 {
            return Err(Error::new(msgp::ArrayError { Wanted: 7, Got: zb0001 }));
        }
        bts = msgp::Wrap(msgp::ReadExactBytes(bts, &mut z.VersionID[..]), &["VersionID"])?;
        let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ModTime"])?;
        z.ModTime = v;
        bts = msgp::Wrap(msgp::ReadExactBytes(r, &mut z.Signature[..]), &["Signature"])?;
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["Type"])?;
        z.Type = VersionType(v);
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(r), &["Flags"])?;
        z.Flags = xlFlags(v);
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(r), &["EcN"])?;
        z.EcN = v;
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(r), &["EcM"])?;
        z.EcM = v;
        Ok(r)
    }
}

// ---- xlMetaDataDirDecoder (shallow decoder, map of one anonymous struct) ----

impl xlMetaDataDirDecoder {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        let zb0001Len: u32 = if z.ObjectV2.is_none() { 0 } else { 1 };
        o = msgp::AppendMapHeader(o, zb0001Len);
        if let Some(v) = z.ObjectV2.as_ref() {
            o = msgp::AppendString(o, "V2Obj");
            // map header, size 1
            o = msgp::AppendMapHeader(o, 1);
            o = msgp::AppendString(o, "DDir");
            o = msgp::AppendBytes(o, &v.DataDir[..]);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "V2Obj" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.ObjectV2 = None;
                    } else {
                        let v = z.ObjectV2.get_or_insert_with(xlMetaDataDirDecoderObjectV2::default);
                        let (mut zb0002, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["ObjectV2"])?;
                        bts = r;
                        while zb0002 > 0 {
                            zb0002 -= 1;
                            let (field, r) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &["ObjectV2"])?;
                            bts = r;
                            match msgp::UnsafeString(field) {
                                "DDir" => {
                                    bts = msgp::Wrap(msgp::ReadExactBytes(bts, &mut v.DataDir[..]), &["ObjectV2", "DataDir"])?;
                                }
                                _ => {
                                    bts = msgp::Wrap(msgp::Skip(bts), &["ObjectV2"])?;
                                }
                            }
                        }
                    }
                    zb0001Mask |= 0x1;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001Mask & 0x1) == 0 {
            z.ObjectV2 = None;
        }
        Ok(bts)
    }
}
