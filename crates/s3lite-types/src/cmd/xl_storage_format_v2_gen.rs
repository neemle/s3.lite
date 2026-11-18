//! PORT OF go-src/cmd/xl-storage-format-v2_gen.go (2444 lines): MarshalMsg / UnmarshalMsg bodies,
//! transliterated 1:1 onto vendor::msgp. The streaming EncodeMsg / DecodeMsg variants and Msgsize
//! are not ported (nothing in the port streams these types; Msgsize is only a capacity hint).
//!
//! Generated-port code: it mirrors the Go generator output (long straight-line bodies by design).
#![warn(unused_must_use)]
use super::*;
use indexmap::IndexMap;

// ---- scalar newtypes: AppendUint8 / ReadUint8Bytes ----

macro_rules! msgp_u8_newtype {
    ($t:ident) => {
        impl $t {
            pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
                Ok(msgp::append_uint8(b, self.0))
            }
            pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
                let (v, rest) = msgp::wrap(msgp::read_uint8_bytes(bts), &[])?;
                self.0 = v;
                Ok(rest)
            }
        }
    };
}

msgp_u8_newtype!(ChecksumAlgo);
msgp_u8_newtype!(ErasureAlgo);
msgp_u8_newtype!(VersionType);
msgp_u8_newtype!(XlFlags);

// ---- shared field codecs (the generator inlines these loops; factored here only to keep bodies short) ----

fn append_map_str_bytes(mut o: Vec<u8>, m: &IndexMap<String, Vec<u8>>) -> Vec<u8> {
    o = msgp::append_map_header(o, m.len() as u32);
    for (k, v) in m.iter() {
        o = msgp::append_string(o, k);
        o = msgp::append_bytes(o, v);
    }
    o
}

fn append_map_str_str(mut o: Vec<u8>, m: &IndexMap<String, String>) -> Vec<u8> {
    o = msgp::append_map_header(o, m.len() as u32);
    for (k, v) in m.iter() {
        o = msgp::append_string(o, k);
        o = msgp::append_string(o, v);
    }
    o
}

fn read_map_str_bytes<'a>(bts: &'a [u8], field: &str) -> Result<(IndexMap<String, Vec<u8>>, &'a [u8])> {
    let (sz, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[field])?;
    // an entry takes at least two bytes: the declared size alone never decides an allocation
    let mut m = IndexMap::with_capacity((sz as usize).min(bts.len() / 2));
    for _ in 0..sz {
        let (k, r) = msgp::wrap(msgp::read_string_bytes(bts), &[field])?;
        let (v, r) = msgp::wrap(msgp::read_bytes_bytes(r), &[field, &k])?;
        m.insert(k, v);
        bts = r;
    }
    Ok((m, bts))
}

fn read_map_str_str<'a>(bts: &'a [u8], field: &str) -> Result<(IndexMap<String, String>, &'a [u8])> {
    let (sz, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[field])?;
    let mut m = IndexMap::with_capacity((sz as usize).min(bts.len() / 2));
    for _ in 0..sz {
        let (k, r) = msgp::wrap(msgp::read_string_bytes(bts), &[field])?;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(r), &[field, &k])?;
        m.insert(k, v);
        bts = r;
    }
    Ok((m, bts))
}

// ---- xlMetaV2DeleteMarker ----

impl XlMetaV2DeleteMarker {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001_len: u32 = 3;
        if z.meta_sys.is_nil() {
            zb0001_len -= 1;
        }
        // variable map header, size zb0001Len
        o = msgp::append_map_header(o, zb0001_len);
        // skip if no fields are to be emitted
        if zb0001_len != 0 {
            o = msgp::append_string(o, "ID");
            o = msgp::append_bytes(o, &z.version_id[..]);
            o = msgp::append_string(o, "MTime");
            o = msgp::append_int64(o, z.mod_time);
            if !z.meta_sys.is_nil() {
                o = msgp::append_string(o, "MetaSys");
                o = append_map_str_bytes(o, &z.meta_sys);
            }
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        let mut zb0001_mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ID" => {
                    bts = msgp::wrap(msgp::read_exact_bytes(bts, &mut z.version_id[..]), &["VersionID"])?;
                }
                "MTime" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "MetaSys" => {
                    let (m, r) = read_map_str_bytes(bts, "MetaSys")?;
                    z.meta_sys = msgp::Nilable::new(m);
                    bts = r;
                    zb0001_mask |= 0x1;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001_mask & 0x1) == 0 {
            z.meta_sys = msgp::Nilable::nil();
        }
        Ok(bts)
    }
}

// ---- xlMetaV2Object ----

impl XlMetaV2Object {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001_len: u32 = 18;
        let omit_part_idx = z.part_indices.is_nil();
        if omit_part_idx {
            zb0001_len -= 1;
        }
        // variable map header, size zb0001Len
        o = msgp::append_map_header(o, zb0001_len);
        // skip if no fields are to be emitted
        if zb0001_len != 0 {
            o = msgp::append_string(o, "ID");
            o = msgp::append_bytes(o, &z.version_id[..]);
            o = msgp::append_string(o, "DDir");
            o = msgp::append_bytes(o, &z.data_dir[..]);
            o = msgp::append_string(o, "EcAlgo");
            o = msgp::append_uint8(o, z.erasure_algorithm.0);
            o = msgp::append_string(o, "EcM");
            o = msgp::append_int(o, z.erasure_m as i64);
            o = msgp::append_string(o, "EcN");
            o = msgp::append_int(o, z.erasure_n as i64);
            o = msgp::append_string(o, "EcBSize");
            o = msgp::append_int64(o, z.erasure_block_size);
            o = msgp::append_string(o, "EcIndex");
            o = msgp::append_int(o, z.erasure_index as i64);
            o = msgp::append_string(o, "EcDist");
            o = msgp::append_array_header(o, z.erasure_dist.len() as u32);
            for v in z.erasure_dist.iter() {
                o = msgp::append_uint8(o, *v);
            }
            o = msgp::append_string(o, "CSumAlgo");
            o = msgp::append_uint8(o, z.bitrot_checksum_algo.0);
            o = msgp::append_string(o, "PartNums");
            o = msgp::append_array_header(o, z.part_numbers.len() as u32);
            for v in z.part_numbers.iter() {
                o = msgp::append_int(o, *v as i64);
            }
            o = msgp::append_string(o, "PartETags");
            if z.part_e_tags.is_nil() {
                // allownil: if nil
                o = msgp::append_nil(o);
            } else {
                o = msgp::append_array_header(o, z.part_e_tags.len() as u32);
                for v in z.part_e_tags.iter() {
                    o = msgp::append_string(o, v);
                }
            }
            o = msgp::append_string(o, "PartSizes");
            o = msgp::append_array_header(o, z.part_sizes.len() as u32);
            for v in z.part_sizes.iter() {
                o = msgp::append_int64(o, *v);
            }
            o = msgp::append_string(o, "PartASizes");
            if z.part_actual_sizes.is_nil() {
                o = msgp::append_nil(o);
            } else {
                o = msgp::append_array_header(o, z.part_actual_sizes.len() as u32);
                for v in z.part_actual_sizes.iter() {
                    o = msgp::append_int64(o, *v);
                }
            }
            if !omit_part_idx {
                o = msgp::append_string(o, "PartIdx");
                o = msgp::append_array_header(o, z.part_indices.len() as u32);
                for v in z.part_indices.iter() {
                    o = msgp::append_bytes(o, v);
                }
            }
            o = msgp::append_string(o, "Size");
            o = msgp::append_int64(o, z.size);
            o = msgp::append_string(o, "MTime");
            o = msgp::append_int64(o, z.mod_time);
            o = msgp::append_string(o, "MetaSys");
            if z.meta_sys.is_nil() {
                o = msgp::append_nil(o);
            } else {
                o = append_map_str_bytes(o, &z.meta_sys);
            }
            o = msgp::append_string(o, "MetaUsr");
            if z.meta_user.is_nil() {
                o = msgp::append_nil(o);
            } else {
                o = append_map_str_str(o, &z.meta_user);
            }
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        let mut zb0001_mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ID" => {
                    bts = msgp::wrap(msgp::read_exact_bytes(bts, &mut z.version_id[..]), &["VersionID"])?;
                }
                "DDir" => {
                    bts = msgp::wrap(msgp::read_exact_bytes(bts, &mut z.data_dir[..]), &["DataDir"])?;
                }
                "EcAlgo" => {
                    let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bts), &["ErasureAlgorithm"])?;
                    z.erasure_algorithm = ErasureAlgo(v);
                    bts = r;
                }
                "EcM" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ErasureM"])?;
                    z.erasure_m = v as usize;
                    bts = r;
                }
                "EcN" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ErasureN"])?;
                    z.erasure_n = v as usize;
                    bts = r;
                }
                "EcBSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ErasureBlockSize"])?;
                    z.erasure_block_size = v;
                    bts = r;
                }
                "EcIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ErasureIndex"])?;
                    z.erasure_index = v as usize;
                    bts = r;
                }
                "EcDist" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["ErasureDist"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::wrap(msgp::read_uint8_bytes(bts), &["ErasureDist", &i.to_string()])?;
                        v.push(e);
                        bts = r;
                    }
                    z.erasure_dist = v;
                }
                "CSumAlgo" => {
                    let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bts), &["BitrotChecksumAlgo"])?;
                    z.bitrot_checksum_algo = ChecksumAlgo(v);
                    bts = r;
                }
                "PartNums" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["PartNumbers"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::wrap(msgp::read_int_bytes(bts), &["PartNumbers", &i.to_string()])?;
                        v.push(e as usize);
                        bts = r;
                    }
                    z.part_numbers = v;
                }
                "PartETags" => {
                    if msgp::is_nil(bts) {
                        bts = &bts[1..];
                        z.part_e_tags = msgp::Nilable::nil();
                    } else {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["PartETags"])?;
                        bts = r;
                        let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                        for i in 0..n {
                            let (e, r) = msgp::wrap(msgp::read_string_bytes(bts), &["PartETags", &i.to_string()])?;
                            v.push(e);
                            bts = r;
                        }
                        z.part_e_tags = msgp::Nilable::new(v);
                    }
                }
                "PartSizes" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["PartSizes"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["PartSizes", &i.to_string()])?;
                        v.push(e);
                        bts = r;
                    }
                    z.part_sizes = v;
                }
                "PartASizes" => {
                    if msgp::is_nil(bts) {
                        bts = &bts[1..];
                        z.part_actual_sizes = msgp::Nilable::nil();
                    } else {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["PartActualSizes"])?;
                        bts = r;
                        let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                        for i in 0..n {
                            let (e, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["PartActualSizes", &i.to_string()])?;
                            v.push(e);
                            bts = r;
                        }
                        z.part_actual_sizes = msgp::Nilable::new(v);
                    }
                }
                "PartIdx" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["PartIndices"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["PartIndices", &i.to_string()])?;
                        v.push(e);
                        bts = r;
                    }
                    z.part_indices = msgp::Nilable::new(v);
                    zb0001_mask |= 0x1;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v;
                    bts = r;
                }
                "MTime" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "MetaSys" => {
                    if msgp::is_nil(bts) {
                        bts = &bts[1..];
                        z.meta_sys = msgp::Nilable::nil();
                    } else {
                        let (m, r) = read_map_str_bytes(bts, "MetaSys")?;
                        z.meta_sys = msgp::Nilable::new(m);
                        bts = r;
                    }
                }
                "MetaUsr" => {
                    if msgp::is_nil(bts) {
                        bts = &bts[1..];
                        z.meta_user = msgp::Nilable::nil();
                    } else {
                        let (m, r) = read_map_str_str(bts, "MetaUser")?;
                        z.meta_user = msgp::Nilable::new(m);
                        bts = r;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001_mask & 0x1) == 0 {
            z.part_indices = msgp::Nilable::nil();
        }
        Ok(bts)
    }
}

// ---- xlMetaV2Version ----

impl XlMetaV2Version {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001_len: u32 = 5;
        if z.object_v1.is_none() {
            zb0001_len -= 1;
        }
        if z.object_v2.is_none() {
            zb0001_len -= 1;
        }
        if z.delete_marker.is_none() {
            zb0001_len -= 1;
        }
        // variable map header, size zb0001Len
        o = msgp::append_map_header(o, zb0001_len);
        // skip if no fields are to be emitted
        if zb0001_len != 0 {
            o = msgp::append_string(o, "Type");
            o = msgp::append_uint8(o, z.type_.0);
            if let Some(v) = z.object_v1.as_ref() {
                o = msgp::append_string(o, "V1Obj");
                o = msgp::wrap(v.marshal_msg(o), &["ObjectV1"])?;
            }
            if let Some(v) = z.object_v2.as_ref() {
                o = msgp::append_string(o, "V2Obj");
                o = msgp::wrap(v.marshal_msg(o), &["ObjectV2"])?;
            }
            if let Some(v) = z.delete_marker.as_ref() {
                o = msgp::append_string(o, "DelObj");
                o = msgp::wrap(v.marshal_msg(o), &["DeleteMarker"])?;
            }
            o = msgp::append_string(o, "v");
            o = msgp::append_uint64(o, z.written_by_version);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        let mut zb0001_mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Type" => {
                    let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bts), &["Type"])?;
                    z.type_ = VersionType(v);
                    bts = r;
                }
                "V1Obj" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.object_v1 = None;
                    } else {
                        let v = z.object_v1.get_or_insert_with(|| Box::new(XlMetaV1Object::default()));
                        bts = msgp::wrap(v.unmarshal_msg(bts), &["ObjectV1"])?;
                    }
                    zb0001_mask |= 0x1;
                }
                "V2Obj" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.object_v2 = None;
                    } else {
                        let v = z.object_v2.get_or_insert_with(|| Box::new(XlMetaV2Object::default()));
                        bts = msgp::wrap(v.unmarshal_msg(bts), &["ObjectV2"])?;
                    }
                    zb0001_mask |= 0x2;
                }
                "DelObj" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.delete_marker = None;
                    } else {
                        let v = z.delete_marker.get_or_insert_with(|| Box::new(XlMetaV2DeleteMarker::default()));
                        bts = msgp::wrap(v.unmarshal_msg(bts), &["DeleteMarker"])?;
                    }
                    zb0001_mask |= 0x4;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["WrittenByVersion"])?;
                    z.written_by_version = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if zb0001_mask != 0x7 {
            if (zb0001_mask & 0x1) == 0 {
                z.object_v1 = None;
            }
            if (zb0001_mask & 0x2) == 0 {
                z.object_v2 = None;
            }
            if (zb0001_mask & 0x4) == 0 {
                z.delete_marker = None;
            }
        }
        Ok(bts)
    }
}

// ---- xlMetaV2VersionHeader (msgp:tuple, 7 fields) ----

impl XlMetaV2VersionHeader {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // array header, size 7
        o.push(0x97);
        o = msgp::append_bytes(o, &z.version_id[..]);
        o = msgp::append_int64(o, z.mod_time);
        o = msgp::append_bytes(o, &z.signature[..]);
        o = msgp::append_uint8(o, z.type_.0);
        o = msgp::append_uint8(o, z.flags.0);
        o = msgp::append_uint8(o, z.ec_n);
        o = msgp::append_uint8(o, z.ec_m);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::wrap(msgp::read_array_header_bytes(bts), &[])?;
        if zb0001 != 7 {
            return Err(Error::new(msgp::ArrayError { wanted: 7, got: zb0001 }));
        }
        bts = msgp::wrap(msgp::read_exact_bytes(bts, &mut z.version_id[..]), &["VersionID"])?;
        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ModTime"])?;
        z.mod_time = v;
        bts = msgp::wrap(msgp::read_exact_bytes(r, &mut z.signature[..]), &["Signature"])?;
        let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bts), &["Type"])?;
        z.type_ = VersionType(v);
        let (v, r) = msgp::wrap(msgp::read_uint8_bytes(r), &["Flags"])?;
        z.flags = XlFlags(v);
        let (v, r) = msgp::wrap(msgp::read_uint8_bytes(r), &["EcN"])?;
        z.ec_n = v;
        let (v, r) = msgp::wrap(msgp::read_uint8_bytes(r), &["EcM"])?;
        z.ec_m = v;
        Ok(r)
    }
}

// ---- xlMetaDataDirDecoder (shallow decoder, map of one anonymous struct) ----

impl XlMetaDataDirDecoder {

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        let mut zb0001_mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "V2Obj" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.object_v2 = None;
                    } else {
                        let v = z.object_v2.get_or_insert_with(XlMetaDataDirDecoderObjectV2::default);
                        let (mut zb0002, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["ObjectV2"])?;
                        bts = r;
                        while zb0002 > 0 {
                            zb0002 -= 1;
                            let (field, r) = msgp::wrap(msgp::read_map_key_zc(bts), &["ObjectV2"])?;
                            bts = r;
                            match msgp::unsafe_string(field) {
                                "DDir" => {
                                    bts = msgp::wrap(msgp::read_exact_bytes(bts, &mut v.data_dir[..]), &["ObjectV2", "DataDir"])?;
                                }
                                _ => {
                                    bts = msgp::wrap(msgp::skip(bts), &["ObjectV2"])?;
                                }
                            }
                        }
                    }
                    zb0001_mask |= 0x1;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001_mask & 0x1) == 0 {
            z.object_v2 = None;
        }
        Ok(bts)
    }
}
