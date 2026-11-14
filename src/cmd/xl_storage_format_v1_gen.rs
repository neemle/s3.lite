//! PORT OF go-src/cmd/xl-storage-format-v1_gen.go (1821 lines): MarshalMsg / UnmarshalMsg bodies,
//! transliterated 1:1 onto vendor::msgp (streaming Encode/Decode and Msgsize are not ported).
//!
//! Generated-port code: it mirrors the Go generator output (long straight-line bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BitrotAlgorithm {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        Ok(msgp::AppendUint(b, self.0 as u64))
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (v, rest) = msgp::Wrap(msgp::ReadUintBytes(bts), &[])?;
        self.0 = v as u32;
        Ok(rest)
    }
}

impl ChecksumInfo {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "PartNumber");
        o = msgp::AppendInt(o, z.PartNumber as i64);
        o = msgp::AppendString(o, "Algorithm");
        o = msgp::AppendUint(o, z.Algorithm.0 as u64);
        o = msgp::AppendString(o, "Hash");
        o = msgp::AppendBytes(o, &z.Hash);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "PartNumber" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["PartNumber"])?;
                    z.PartNumber = v as usize;
                    bts = r;
                }
                "Algorithm" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUintBytes(bts), &["Algorithm"])?;
                    z.Algorithm = BitrotAlgorithm(v as u32);
                    bts = r;
                }
                "Hash" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Hash"])?;
                    z.Hash = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl checksumInfoJSON {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, &z.Name);
        o = msgp::AppendString(o, "Algorithm");
        o = msgp::AppendString(o, &z.Algorithm);
        o = msgp::AppendString(o, "Hash");
        o = msgp::AppendString(o, &z.Hash);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v;
                    bts = r;
                }
                "Algorithm" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Algorithm"])?;
                    z.Algorithm = v;
                    bts = r;
                }
                "Hash" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Hash"])?;
                    z.Hash = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ErasureInfo {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "Algorithm");
        o = msgp::AppendString(o, &z.Algorithm);
        o = msgp::AppendString(o, "DataBlocks");
        o = msgp::AppendInt(o, z.DataBlocks as i64);
        o = msgp::AppendString(o, "ParityBlocks");
        o = msgp::AppendInt(o, z.ParityBlocks as i64);
        o = msgp::AppendString(o, "BlockSize");
        o = msgp::AppendInt64(o, z.BlockSize);
        o = msgp::AppendString(o, "Index");
        o = msgp::AppendInt(o, z.Index as i64);
        o = msgp::AppendString(o, "Distribution");
        o = msgp::AppendArrayHeader(o, z.Distribution.len() as u32);
        for v in z.Distribution.iter() {
            o = msgp::AppendInt(o, *v as i64);
        }
        o = msgp::AppendString(o, "Checksums");
        o = msgp::AppendArrayHeader(o, z.Checksums.len() as u32);
        for (i, v) in z.Checksums.iter().enumerate() {
            o = msgp::Wrap(v.MarshalMsg(o), &["Checksums", &i.to_string()])?;
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Algorithm" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Algorithm"])?;
                    z.Algorithm = v;
                    bts = r;
                }
                "DataBlocks" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["DataBlocks"])?;
                    z.DataBlocks = v as usize;
                    bts = r;
                }
                "ParityBlocks" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ParityBlocks"])?;
                    z.ParityBlocks = v as usize;
                    bts = r;
                }
                "BlockSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BlockSize"])?;
                    z.BlockSize = v;
                    bts = r;
                }
                "Index" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Index"])?;
                    z.Index = v as usize;
                    bts = r;
                }
                "Distribution" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Distribution"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let (e, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Distribution", &i.to_string()])?;
                        v.push(e as usize);
                        bts = r;
                    }
                    z.Distribution = v;
                }
                "Checksums" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Checksums"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let mut e = ChecksumInfo::default();
                        bts = msgp::Wrap(e.UnmarshalMsg(bts), &["Checksums", &i.to_string()])?;
                        v.push(e);
                    }
                    z.Checksums = v;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ObjectPartInfo {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        // check for omitted fields
        let mut zb0001Len: u32 = 8;
        let omitIndex = z.Index.is_empty();
        let omitChecksums = z.Checksums.is_none();
        let omitError = z.Error.is_empty();
        if omitIndex {
            zb0001Len -= 1;
        }
        if omitChecksums {
            zb0001Len -= 1;
        }
        if omitError {
            zb0001Len -= 1;
        }
        o = msgp::AppendMapHeader(o, zb0001Len);
        // skip if no fields are to be emitted
        if zb0001Len != 0 {
            o = msgp::AppendString(o, "e");
            o = msgp::AppendString(o, &z.ETag);
            o = msgp::AppendString(o, "n");
            o = msgp::AppendInt(o, z.Number as i64);
            o = msgp::AppendString(o, "s");
            o = msgp::AppendInt64(o, z.Size);
            o = msgp::AppendString(o, "as");
            o = msgp::AppendInt64(o, z.ActualSize);
            o = msgp::AppendString(o, "mt");
            o = msgp::AppendGoTime(o, z.ModTime);
            if !omitIndex {
                o = msgp::AppendString(o, "i");
                o = msgp::AppendBytes(o, &z.Index);
            }
            if let Some(m) = z.Checksums.as_ref() {
                o = msgp::AppendString(o, "crc");
                o = msgp::AppendMapHeader(o, m.len() as u32);
                for (k, v) in m.iter() {
                    o = msgp::AppendString(o, k);
                    o = msgp::AppendString(o, v);
                }
            }
            if !omitError {
                o = msgp::AppendString(o, "err");
                o = msgp::AppendString(o, &z.Error);
            }
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u8 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "e" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ETag"])?;
                    z.ETag = v;
                    bts = r;
                }
                "n" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Number"])?;
                    z.Number = v as usize;
                    bts = r;
                }
                "s" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v;
                    bts = r;
                }
                "as" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ActualSize"])?;
                    z.ActualSize = v;
                    bts = r;
                }
                "mt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "i" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Index"])?;
                    z.Index = v;
                    bts = r;
                    zb0001Mask |= 0x1;
                }
                "crc" => {
                    let (sz, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Checksums"])?;
                    bts = r;
                    let mut m = HashMap::with_capacity((sz as usize).min(1 << 16));
                    for _ in 0..sz {
                        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Checksums"])?;
                        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(r), &["Checksums", &k])?;
                        m.insert(k, v);
                        bts = r;
                    }
                    z.Checksums = Some(m);
                    zb0001Mask |= 0x2;
                }
                "err" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Error"])?;
                    z.Error = v;
                    bts = r;
                    zb0001Mask |= 0x4;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if zb0001Mask != 0x7 {
            if (zb0001Mask & 0x1) == 0 {
                z.Index = Vec::new();
            }
            if (zb0001Mask & 0x2) == 0 {
                z.Checksums = None;
            }
            if (zb0001Mask & 0x4) == 0 {
                z.Error = String::new();
            }
        }
        Ok(bts)
    }
}

impl StatInfo {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, z.Size);
        o = msgp::AppendString(o, "ModTime");
        o = msgp::AppendGoTime(o, z.ModTime);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, &z.Name);
        o = msgp::AppendString(o, "Dir");
        o = msgp::AppendBool(o, z.Dir);
        o = msgp::AppendString(o, "Mode");
        o = msgp::AppendUint32(o, z.Mode);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v;
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v;
                    bts = r;
                }
                "Dir" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Dir"])?;
                    z.Dir = v;
                    bts = r;
                }
                "Mode" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["Mode"])?;
                    z.Mode = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl xlMetaV1Object {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 9);
        o = msgp::AppendString(o, "Version");
        o = msgp::AppendString(o, &z.Version);
        o = msgp::AppendString(o, "Format");
        o = msgp::AppendString(o, &z.Format);
        o = msgp::AppendString(o, "Stat");
        o = msgp::Wrap(z.Stat.MarshalMsg(o), &["Stat"])?;
        o = msgp::AppendString(o, "Erasure");
        o = msgp::Wrap(z.Erasure.MarshalMsg(o), &["Erasure"])?;
        o = msgp::AppendString(o, "Minio");
        // map header, size 1
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "Release");
        o = msgp::AppendString(o, &z.Minio.Release);
        o = msgp::AppendString(o, "Meta");
        match z.Meta.as_ref() {
            Some(m) => {
                o = msgp::AppendMapHeader(o, m.len() as u32);
                for (k, v) in m.iter() {
                    o = msgp::AppendString(o, k);
                    o = msgp::AppendString(o, v);
                }
            }
            None => {
                o = msgp::AppendMapHeader(o, 0);
            }
        }
        o = msgp::AppendString(o, "Parts");
        o = msgp::AppendArrayHeader(o, z.Parts.len() as u32);
        for (i, v) in z.Parts.iter().enumerate() {
            o = msgp::Wrap(v.MarshalMsg(o), &["Parts", &i.to_string()])?;
        }
        o = msgp::AppendString(o, "VersionID");
        o = msgp::AppendString(o, &z.VersionID);
        o = msgp::AppendString(o, "DataDir");
        o = msgp::AppendString(o, &z.DataDir);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Version" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Version"])?;
                    z.Version = v;
                    bts = r;
                }
                "Format" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Format"])?;
                    z.Format = v;
                    bts = r;
                }
                "Stat" => {
                    bts = msgp::Wrap(z.Stat.UnmarshalMsg(bts), &["Stat"])?;
                }
                "Erasure" => {
                    bts = msgp::Wrap(z.Erasure.UnmarshalMsg(bts), &["Erasure"])?;
                }
                "Minio" => {
                    let (mut zb0002, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Minio"])?;
                    bts = r;
                    while zb0002 > 0 {
                        zb0002 -= 1;
                        let (field, r) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &["Minio"])?;
                        bts = r;
                        match msgp::UnsafeString(field) {
                            "Release" => {
                                let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Minio", "Release"])?;
                                z.Minio.Release = v;
                                bts = r;
                            }
                            _ => {
                                bts = msgp::Wrap(msgp::Skip(bts), &["Minio"])?;
                            }
                        }
                    }
                }
                "Meta" => {
                    let (sz, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Meta"])?;
                    bts = r;
                    let mut m = HashMap::with_capacity((sz as usize).min(1 << 16));
                    for _ in 0..sz {
                        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Meta"])?;
                        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(r), &["Meta", &k])?;
                        m.insert(k, v);
                        bts = r;
                    }
                    z.Meta = Some(m);
                }
                "Parts" => {
                    let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Parts"])?;
                    bts = r;
                    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
                    for i in 0..n {
                        let mut e = ObjectPartInfo::default();
                        bts = msgp::Wrap(e.UnmarshalMsg(bts), &["Parts", &i.to_string()])?;
                        v.push(e);
                    }
                    z.Parts = v;
                }
                "VersionID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
                    z.VersionID = v;
                    bts = r;
                }
                "DataDir" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DataDir"])?;
                    z.DataDir = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}
