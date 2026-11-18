//! PORT OF go-src/cmd/xl-storage-format-v1_gen.go (1821 lines): MarshalMsg / UnmarshalMsg bodies,
//! transliterated 1:1 onto vendor::msgp (streaming Encode/Decode and Msgsize are not ported).
//!
//! Generated-port code: it mirrors the Go generator output (long straight-line bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// BitrotAlgorithm's msgp codec lives with the type (s3lite-types reloc::erasure).

impl ChecksumInfo {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "PartNumber");
        o = msgp::append_int(o, z.part_number as i64);
        o = msgp::append_string(o, "Algorithm");
        o = msgp::append_uint(o, z.algorithm.0 as u64);
        o = msgp::append_string(o, "Hash");
        o = msgp::append_bytes(o, &z.hash);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "PartNumber" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["PartNumber"])?;
                    z.part_number = v as usize;
                    bts = r;
                }
                "Algorithm" => {
                    let (v, r) = msgp::wrap(msgp::read_uint_bytes(bts), &["Algorithm"])?;
                    z.algorithm = BitrotAlgorithm(v as u32);
                    bts = r;
                }
                "Hash" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Hash"])?;
                    z.hash = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ChecksumInfoJSON {

}

impl ErasureInfo {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "Algorithm");
        o = msgp::append_string(o, &z.algorithm);
        o = msgp::append_string(o, "DataBlocks");
        o = msgp::append_int(o, z.data_blocks as i64);
        o = msgp::append_string(o, "ParityBlocks");
        o = msgp::append_int(o, z.parity_blocks as i64);
        o = msgp::append_string(o, "BlockSize");
        o = msgp::append_int64(o, z.block_size);
        o = msgp::append_string(o, "Index");
        o = msgp::append_int(o, z.index as i64);
        o = msgp::append_string(o, "Distribution");
        o = msgp::append_array_header(o, z.distribution.len() as u32);
        for v in z.distribution.iter() {
            o = msgp::append_int(o, *v as i64);
        }
        o = msgp::append_string(o, "Checksums");
        o = msgp::append_array_header(o, z.checksums.len() as u32);
        for (i, v) in z.checksums.iter().enumerate() {
            o = msgp::wrap(v.marshal_msg(o), &["Checksums", &i.to_string()])?;
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Algorithm" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Algorithm"])?;
                    z.algorithm = v;
                    bts = r;
                }
                "DataBlocks" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["DataBlocks"])?;
                    z.data_blocks = v as usize;
                    bts = r;
                }
                "ParityBlocks" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ParityBlocks"])?;
                    z.parity_blocks = v as usize;
                    bts = r;
                }
                "BlockSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["BlockSize"])?;
                    z.block_size = v;
                    bts = r;
                }
                "Index" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Index"])?;
                    z.index = v as usize;
                    bts = r;
                }
                "Distribution" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Distribution"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Distribution", &i.to_string()])?;
                        v.push(e as usize);
                        bts = r;
                    }
                    z.distribution = v;
                }
                "Checksums" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Checksums"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let mut e = ChecksumInfo::default();
                        bts = msgp::wrap(e.unmarshal_msg(bts), &["Checksums", &i.to_string()])?;
                        v.push(e);
                    }
                    z.checksums = v;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ObjectPartInfo {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001_len: u32 = 8;
        let omit_index = z.index.is_empty();
        let omit_checksums = z.checksums.is_none();
        let omit_error = z.error.is_empty();
        if omit_index {
            zb0001_len -= 1;
        }
        if omit_checksums {
            zb0001_len -= 1;
        }
        if omit_error {
            zb0001_len -= 1;
        }
        o = msgp::append_map_header(o, zb0001_len);
        // skip if no fields are to be emitted
        if zb0001_len != 0 {
            o = msgp::append_string(o, "e");
            o = msgp::append_string(o, &z.e_tag);
            o = msgp::append_string(o, "n");
            o = msgp::append_int(o, z.number as i64);
            o = msgp::append_string(o, "s");
            o = msgp::append_int64(o, z.size);
            o = msgp::append_string(o, "as");
            o = msgp::append_int64(o, z.actual_size);
            o = msgp::append_string(o, "mt");
            o = msgp::append_go_time(o, z.mod_time);
            if !omit_index {
                o = msgp::append_string(o, "i");
                o = msgp::append_bytes(o, &z.index);
            }
            if let Some(m) = z.checksums.as_ref() {
                o = msgp::append_string(o, "crc");
                o = msgp::append_map_header(o, m.len() as u32);
                for (k, v) in m.iter() {
                    o = msgp::append_string(o, k);
                    o = msgp::append_string(o, v);
                }
            }
            if !omit_error {
                o = msgp::append_string(o, "err");
                o = msgp::append_string(o, &z.error);
            }
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        let mut zb0001_mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "e" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ETag"])?;
                    z.e_tag = v;
                    bts = r;
                }
                "n" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Number"])?;
                    z.number = v as usize;
                    bts = r;
                }
                "s" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v;
                    bts = r;
                }
                "as" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ActualSize"])?;
                    z.actual_size = v;
                    bts = r;
                }
                "mt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "i" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Index"])?;
                    z.index = v;
                    bts = r;
                    zb0001_mask |= 0x1;
                }
                "crc" => {
                    let (sz, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Checksums"])?;
                    bts = r;
                    let mut m = HashMap::with_capacity((sz as usize).min(1 << 16));
                    for _ in 0..sz {
                        let (k, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Checksums"])?;
                        let (v, r) = msgp::wrap(msgp::read_string_bytes(r), &["Checksums", &k])?;
                        m.insert(k, v);
                        bts = r;
                    }
                    z.checksums = Some(m);
                    zb0001_mask |= 0x2;
                }
                "err" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Error"])?;
                    z.error = v;
                    bts = r;
                    zb0001_mask |= 0x4;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if zb0001_mask != 0x7 {
            if (zb0001_mask & 0x1) == 0 {
                z.index = Vec::new();
            }
            if (zb0001_mask & 0x2) == 0 {
                z.checksums = None;
            }
            if (zb0001_mask & 0x4) == 0 {
                z.error = String::new();
            }
        }
        Ok(bts)
    }
}

impl StatInfo {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Size");
        o = msgp::append_int64(o, z.size);
        o = msgp::append_string(o, "ModTime");
        o = msgp::append_go_time(o, z.mod_time);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "Dir");
        o = msgp::append_bool(o, z.dir);
        o = msgp::append_string(o, "Mode");
        o = msgp::append_uint32(o, z.mode);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v;
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v;
                    bts = r;
                }
                "Dir" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Dir"])?;
                    z.dir = v;
                    bts = r;
                }
                "Mode" => {
                    let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bts), &["Mode"])?;
                    z.mode = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl XlMetaV1Object {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 9);
        o = msgp::append_string(o, "Version");
        o = msgp::append_string(o, &z.version);
        o = msgp::append_string(o, "Format");
        o = msgp::append_string(o, &z.format);
        o = msgp::append_string(o, "Stat");
        o = msgp::wrap(z.stat.marshal_msg(o), &["Stat"])?;
        o = msgp::append_string(o, "Erasure");
        o = msgp::wrap(z.erasure.marshal_msg(o), &["Erasure"])?;
        o = msgp::append_string(o, "Minio");
        // map header, size 1
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "Release");
        o = msgp::append_string(o, &z.srv.release);
        o = msgp::append_string(o, "Meta");
        match z.meta.as_ref() {
            Some(m) => {
                o = msgp::append_map_header(o, m.len() as u32);
                for (k, v) in m.iter() {
                    o = msgp::append_string(o, k);
                    o = msgp::append_string(o, v);
                }
            }
            None => {
                o = msgp::append_map_header(o, 0);
            }
        }
        o = msgp::append_string(o, "Parts");
        o = msgp::append_array_header(o, z.parts.len() as u32);
        for (i, v) in z.parts.iter().enumerate() {
            o = msgp::wrap(v.marshal_msg(o), &["Parts", &i.to_string()])?;
        }
        o = msgp::append_string(o, "VersionID");
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_string(o, "DataDir");
        o = msgp::append_string(o, &z.data_dir);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Version" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Version"])?;
                    z.version = v;
                    bts = r;
                }
                "Format" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Format"])?;
                    z.format = v;
                    bts = r;
                }
                "Stat" => {
                    bts = msgp::wrap(z.stat.unmarshal_msg(bts), &["Stat"])?;
                }
                "Erasure" => {
                    bts = msgp::wrap(z.erasure.unmarshal_msg(bts), &["Erasure"])?;
                }
                "Minio" => {
                    let (mut zb0002, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Minio"])?;
                    bts = r;
                    while zb0002 > 0 {
                        zb0002 -= 1;
                        let (field, r) = msgp::wrap(msgp::read_map_key_zc(bts), &["Minio"])?;
                        bts = r;
                        match msgp::unsafe_string(field) {
                            "Release" => {
                                let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Minio", "Release"])?;
                                z.srv.release = v;
                                bts = r;
                            }
                            _ => {
                                bts = msgp::wrap(msgp::skip(bts), &["Minio"])?;
                            }
                        }
                    }
                }
                "Meta" => {
                    let (sz, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Meta"])?;
                    bts = r;
                    let mut m = HashMap::with_capacity((sz as usize).min(1 << 16));
                    for _ in 0..sz {
                        let (k, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Meta"])?;
                        let (v, r) = msgp::wrap(msgp::read_string_bytes(r), &["Meta", &k])?;
                        m.insert(k, v);
                        bts = r;
                    }
                    z.meta = Some(m);
                }
                "Parts" => {
                    let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Parts"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let mut e = ObjectPartInfo::default();
                        bts = msgp::wrap(e.unmarshal_msg(bts), &["Parts", &i.to_string()])?;
                        v.push(e);
                    }
                    z.parts = v;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionID"])?;
                    z.version_id = v;
                    bts = r;
                }
                "DataDir" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DataDir"])?;
                    z.data_dir = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}
