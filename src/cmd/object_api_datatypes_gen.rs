//! PORT OF go-src/cmd/object-api-datatypes_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BucketInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "Created");
        o = msgp::AppendGoTime(o, (*(&z.Created)).clone());
        o = msgp::AppendString(o, "Deleted");
        o = msgp::AppendGoTime(o, (*(&z.Deleted)).clone());
        o = msgp::AppendString(o, "Versioning");
        o = msgp::AppendBool(o, *(&z.Versioning));
        o = msgp::AppendString(o, "ObjectLocking");
        o = msgp::AppendBool(o, *(&z.ObjectLocking));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.Name = v.into();
                    bts = r;
                }
                "Created" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Created"])?;
                    z.Created = v;
                    bts = r;
                }
                "Deleted" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Deleted"])?;
                    z.Deleted = v;
                    bts = r;
                }
                "Versioning" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Versioning"])?;
                    z.Versioning = v;
                    bts = r;
                }
                "ObjectLocking" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ObjectLocking"])?;
                    z.ObjectLocking = v;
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

impl CompleteMultipartUpload {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "Parts");
        o = msgp::AppendArrayHeader(o, (&z.Parts).len() as u32);
        for zv1 in (&z.Parts).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Parts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Parts"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Parts);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Parts", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.Parts = zv3;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl CompletePart {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "PartNumber");
        o = msgp::AppendInt(o, (*(&z.PartNumber)) as i64);
        o = msgp::AppendString(o, "ETag");
        o = msgp::AppendString(o, (&z.ETag));
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "ChecksumCRC32");
        o = msgp::AppendString(o, (&z.ChecksumCRC32));
        o = msgp::AppendString(o, "ChecksumCRC32C");
        o = msgp::AppendString(o, (&z.ChecksumCRC32C));
        o = msgp::AppendString(o, "ChecksumSHA1");
        o = msgp::AppendString(o, (&z.ChecksumSHA1));
        o = msgp::AppendString(o, "ChecksumSHA256");
        o = msgp::AppendString(o, (&z.ChecksumSHA256));
        o = msgp::AppendString(o, "ChecksumCRC64NVME");
        o = msgp::AppendString(o, (&z.ChecksumCRC64NVME));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.PartNumber = v as _;
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ETag"])?;
                    z.ETag = v.into();
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "ChecksumCRC32" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumCRC32"])?;
                    z.ChecksumCRC32 = v.into();
                    bts = r;
                }
                "ChecksumCRC32C" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumCRC32C"])?;
                    z.ChecksumCRC32C = v.into();
                    bts = r;
                }
                "ChecksumSHA1" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumSHA1"])?;
                    z.ChecksumSHA1 = v.into();
                    bts = r;
                }
                "ChecksumSHA256" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumSHA256"])?;
                    z.ChecksumSHA256 = v.into();
                    bts = r;
                }
                "ChecksumCRC64NVME" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumCRC64NVME"])?;
                    z.ChecksumCRC64NVME = v.into();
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

impl DeletedObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "ModTime");
        o = msgp::AppendGoTime(o, (*(&z.ModTime)).clone());
        o = msgp::AppendString(o, "VersionID");
        o = msgp::AppendString(o, (&z.VersionID));
        o = msgp::AppendString(o, "IsLatest");
        o = msgp::AppendBool(o, *(&z.IsLatest));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v.into();
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
                    z.VersionID = v.into();
                    bts = r;
                }
                "IsLatest" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsLatest"])?;
                    z.IsLatest = v;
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

impl ListMultipartsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 11);
        o = msgp::AppendString(o, "KeyMarker");
        o = msgp::AppendString(o, (&z.KeyMarker));
        o = msgp::AppendString(o, "UploadIDMarker");
        o = msgp::AppendString(o, (&z.UploadIDMarker));
        o = msgp::AppendString(o, "NextKeyMarker");
        o = msgp::AppendString(o, (&z.NextKeyMarker));
        o = msgp::AppendString(o, "NextUploadIDMarker");
        o = msgp::AppendString(o, (&z.NextUploadIDMarker));
        o = msgp::AppendString(o, "MaxUploads");
        o = msgp::AppendInt(o, (*(&z.MaxUploads)) as i64);
        o = msgp::AppendString(o, "IsTruncated");
        o = msgp::AppendBool(o, *(&z.IsTruncated));
        o = msgp::AppendString(o, "Uploads");
        o = msgp::AppendArrayHeader(o, (&z.Uploads).len() as u32);
        for zv1 in (&z.Uploads).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Prefix");
        o = msgp::AppendString(o, (&z.Prefix));
        o = msgp::AppendString(o, "Delimiter");
        o = msgp::AppendString(o, (&z.Delimiter));
        o = msgp::AppendString(o, "CommonPrefixes");
        o = msgp::AppendArrayHeader(o, (&z.CommonPrefixes).len() as u32);
        for zv2 in (&z.CommonPrefixes).iter() {
            o = msgp::AppendString(o, zv2);
        }
        o = msgp::AppendString(o, "EncodingType");
        o = msgp::AppendString(o, (&z.EncodingType));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "KeyMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["KeyMarker"])?;
                    z.KeyMarker = v.into();
                    bts = r;
                }
                "UploadIDMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UploadIDMarker"])?;
                    z.UploadIDMarker = v.into();
                    bts = r;
                }
                "NextKeyMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NextKeyMarker"])?;
                    z.NextKeyMarker = v.into();
                    bts = r;
                }
                "NextUploadIDMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NextUploadIDMarker"])?;
                    z.NextUploadIDMarker = v.into();
                    bts = r;
                }
                "MaxUploads" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["MaxUploads"])?;
                    z.MaxUploads = v as _;
                    bts = r;
                }
                "IsTruncated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsTruncated"])?;
                    z.IsTruncated = v;
                    bts = r;
                }
                "Uploads" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Uploads"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Uploads);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Uploads", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.Uploads = zv4;
                    }
                }
                "Prefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefix"])?;
                    z.Prefix = v.into();
                    bts = r;
                }
                "Delimiter" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Delimiter"])?;
                    z.Delimiter = v.into();
                    bts = r;
                }
                "CommonPrefixes" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["CommonPrefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.CommonPrefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["CommonPrefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.CommonPrefixes = zv7;
                    }
                }
                "EncodingType" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["EncodingType"])?;
                    z.EncodingType = v.into();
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

impl ListObjectVersionsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "IsTruncated");
        o = msgp::AppendBool(o, *(&z.IsTruncated));
        o = msgp::AppendString(o, "NextMarker");
        o = msgp::AppendString(o, (&z.NextMarker));
        o = msgp::AppendString(o, "NextVersionIDMarker");
        o = msgp::AppendString(o, (&z.NextVersionIDMarker));
        o = msgp::AppendString(o, "Objects");
        o = msgp::AppendArrayHeader(o, (&z.Objects).len() as u32);
        for zv1 in (&z.Objects).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Prefixes");
        o = msgp::AppendArrayHeader(o, (&z.Prefixes).len() as u32);
        for zv2 in (&z.Prefixes).iter() {
            o = msgp::AppendString(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsTruncated"])?;
                    z.IsTruncated = v;
                    bts = r;
                }
                "NextMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NextMarker"])?;
                    z.NextMarker = v.into();
                    bts = r;
                }
                "NextVersionIDMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NextVersionIDMarker"])?;
                    z.NextVersionIDMarker = v.into();
                    bts = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Objects"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.Objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Prefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.Prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.Prefixes = zv7;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ListObjectsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "IsTruncated");
        o = msgp::AppendBool(o, *(&z.IsTruncated));
        o = msgp::AppendString(o, "NextMarker");
        o = msgp::AppendString(o, (&z.NextMarker));
        o = msgp::AppendString(o, "Objects");
        o = msgp::AppendArrayHeader(o, (&z.Objects).len() as u32);
        for zv1 in (&z.Objects).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Prefixes");
        o = msgp::AppendArrayHeader(o, (&z.Prefixes).len() as u32);
        for zv2 in (&z.Prefixes).iter() {
            o = msgp::AppendString(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsTruncated"])?;
                    z.IsTruncated = v;
                    bts = r;
                }
                "NextMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NextMarker"])?;
                    z.NextMarker = v.into();
                    bts = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Objects"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.Objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Prefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.Prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.Prefixes = zv7;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ListObjectsV2Info {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "IsTruncated");
        o = msgp::AppendBool(o, *(&z.IsTruncated));
        o = msgp::AppendString(o, "ContinuationToken");
        o = msgp::AppendString(o, (&z.ContinuationToken));
        o = msgp::AppendString(o, "NextContinuationToken");
        o = msgp::AppendString(o, (&z.NextContinuationToken));
        o = msgp::AppendString(o, "Objects");
        o = msgp::AppendArrayHeader(o, (&z.Objects).len() as u32);
        for zv1 in (&z.Objects).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Prefixes");
        o = msgp::AppendArrayHeader(o, (&z.Prefixes).len() as u32);
        for zv2 in (&z.Prefixes).iter() {
            o = msgp::AppendString(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsTruncated"])?;
                    z.IsTruncated = v;
                    bts = r;
                }
                "ContinuationToken" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ContinuationToken"])?;
                    z.ContinuationToken = v.into();
                    bts = r;
                }
                "NextContinuationToken" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NextContinuationToken"])?;
                    z.NextContinuationToken = v.into();
                    bts = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Objects"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.Objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Prefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.Prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.Prefixes = zv7;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ListPartsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 12);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Object");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "UploadID");
        o = msgp::AppendString(o, (&z.UploadID));
        o = msgp::AppendString(o, "StorageClass");
        o = msgp::AppendString(o, (&z.StorageClass));
        o = msgp::AppendString(o, "PartNumberMarker");
        o = msgp::AppendInt(o, (*(&z.PartNumberMarker)) as i64);
        o = msgp::AppendString(o, "NextPartNumberMarker");
        o = msgp::AppendInt(o, (*(&z.NextPartNumberMarker)) as i64);
        o = msgp::AppendString(o, "MaxParts");
        o = msgp::AppendInt(o, (*(&z.MaxParts)) as i64);
        o = msgp::AppendString(o, "IsTruncated");
        o = msgp::AppendBool(o, *(&z.IsTruncated));
        o = msgp::AppendString(o, "Parts");
        o = msgp::AppendArrayHeader(o, (&z.Parts).len() as u32);
        for zv1 in (&z.Parts).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "UserDefined");
        o = msgp::AppendMapHeader(o, (&z.UserDefined).len() as u32);
        for (zv2, zv3) in (&z.UserDefined).iter() {
            o = msgp::AppendString(o, zv2);
            o = msgp::AppendString(o, zv3);
        }
        o = msgp::AppendString(o, "ChecksumAlgorithm");
        o = msgp::AppendString(o, (&z.ChecksumAlgorithm));
        o = msgp::AppendString(o, "ChecksumType");
        o = msgp::AppendString(o, (&z.ChecksumType));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "UploadID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UploadID"])?;
                    z.UploadID = v.into();
                    bts = r;
                }
                "StorageClass" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["StorageClass"])?;
                    z.StorageClass = v.into();
                    bts = r;
                }
                "PartNumberMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["PartNumberMarker"])?;
                    z.PartNumberMarker = v as _;
                    bts = r;
                }
                "NextPartNumberMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["NextPartNumberMarker"])?;
                    z.NextPartNumberMarker = v as _;
                    bts = r;
                }
                "MaxParts" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["MaxParts"])?;
                    z.MaxParts = v as _;
                    bts = r;
                }
                "IsTruncated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsTruncated"])?;
                    z.IsTruncated = v;
                    bts = r;
                }
                "Parts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Parts"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.Parts);
                        zv5.clear();
                        for zv6 in 0..n {
                            let mut zv4 = msgp::vec_default(&zv5);
                            bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["Parts", &zv6.to_string()])?;
                            zv5.push(zv4);
                        }
                        z.Parts = zv5;
                    }
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["UserDefined"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.UserDefined);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserDefined"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserDefined"])?;
                            zv8 = v.into();
                            bts = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.UserDefined = zv9;
                    }
                }
                "ChecksumAlgorithm" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumAlgorithm"])?;
                    z.ChecksumAlgorithm = v.into();
                    bts = r;
                }
                "ChecksumType" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumType"])?;
                    z.ChecksumType = v.into();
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

impl MultipartInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Object");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "UploadID");
        o = msgp::AppendString(o, (&z.UploadID));
        o = msgp::AppendString(o, "Initiated");
        o = msgp::AppendGoTime(o, (*(&z.Initiated)).clone());
        o = msgp::AppendString(o, "UserDefined");
        o = msgp::AppendMapHeader(o, (&z.UserDefined).len() as u32);
        for (zv1, zv2) in (&z.UserDefined).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::AppendString(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "UploadID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UploadID"])?;
                    z.UploadID = v.into();
                    bts = r;
                }
                "Initiated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Initiated"])?;
                    z.Initiated = v;
                    bts = r;
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["UserDefined"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.UserDefined);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserDefined"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserDefined"])?;
                            zv4 = v.into();
                            bts = r;
                            zv5.insert(zv3, zv4);
                        }
                        z.UserDefined = zv5;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl NewMultipartUploadResult {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "UploadID");
        o = msgp::AppendString(o, (&z.UploadID));
        o = msgp::AppendString(o, "ChecksumAlgo");
        o = msgp::AppendString(o, (&z.ChecksumAlgo));
        o = msgp::AppendString(o, "ChecksumType");
        o = msgp::AppendString(o, (&z.ChecksumType));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "UploadID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UploadID"])?;
                    z.UploadID = v.into();
                    bts = r;
                }
                "ChecksumAlgo" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumAlgo"])?;
                    z.ChecksumAlgo = v.into();
                    bts = r;
                }
                "ChecksumType" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumType"])?;
                    z.ChecksumType = v.into();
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

impl ObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 37);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "ModTime");
        o = msgp::AppendGoTime(o, (*(&z.ModTime)).clone());
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "ActualSize");
        match (&z.ActualSize).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::AppendInt64(o, (*zv1) as i64);
            }
        }
        o = msgp::AppendString(o, "IsDir");
        o = msgp::AppendBool(o, *(&z.IsDir));
        o = msgp::AppendString(o, "ETag");
        o = msgp::AppendString(o, (&z.ETag));
        o = msgp::AppendString(o, "VersionID");
        o = msgp::AppendString(o, (&z.VersionID));
        o = msgp::AppendString(o, "IsLatest");
        o = msgp::AppendBool(o, *(&z.IsLatest));
        o = msgp::AppendString(o, "DeleteMarker");
        o = msgp::AppendBool(o, *(&z.DeleteMarker));
        o = msgp::AppendString(o, "TransitionedObject");
        o = msgp::Wrap((&z.TransitionedObject).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "RestoreExpires");
        o = msgp::AppendGoTime(o, (*(&z.RestoreExpires)).clone());
        o = msgp::AppendString(o, "RestoreOngoing");
        o = msgp::AppendBool(o, *(&z.RestoreOngoing));
        o = msgp::AppendString(o, "ContentType");
        o = msgp::AppendString(o, (&z.ContentType));
        o = msgp::AppendString(o, "ContentEncoding");
        o = msgp::AppendString(o, (&z.ContentEncoding));
        o = msgp::AppendString(o, "Expires");
        o = msgp::AppendGoTime(o, (*(&z.Expires)).clone());
        o = msgp::AppendString(o, "CacheControl");
        o = msgp::AppendString(o, (&z.CacheControl));
        o = msgp::AppendString(o, "StorageClass");
        o = msgp::AppendString(o, (&z.StorageClass));
        o = msgp::AppendString(o, "ReplicationStatusInternal");
        o = msgp::AppendString(o, (&z.ReplicationStatusInternal));
        o = msgp::AppendString(o, "ReplicationStatus");
        o = msgp::AppendString(o, (&((&z.ReplicationStatus)).0));
        o = msgp::AppendString(o, "UserDefined");
        o = msgp::AppendMapHeader(o, (&z.UserDefined).len() as u32);
        for (zv2, zv3) in (&z.UserDefined).iter() {
            o = msgp::AppendString(o, zv2);
            o = msgp::AppendString(o, zv3);
        }
        o = msgp::AppendString(o, "UserTags");
        o = msgp::AppendString(o, (&z.UserTags));
        o = msgp::AppendString(o, "Parts");
        o = msgp::AppendArrayHeader(o, (&z.Parts).len() as u32);
        for zv4 in (&z.Parts).iter() {
            o = msgp::Wrap(zv4.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "metadataOnly");
        o = msgp::AppendBool(o, *(&z.metadataOnly));
        o = msgp::AppendString(o, "versionOnly");
        o = msgp::AppendBool(o, *(&z.versionOnly));
        o = msgp::AppendString(o, "keyRotation");
        o = msgp::AppendBool(o, *(&z.keyRotation));
        o = msgp::AppendString(o, "AccTime");
        o = msgp::AppendGoTime(o, (*(&z.AccTime)).clone());
        o = msgp::AppendString(o, "Legacy");
        o = msgp::AppendBool(o, *(&z.Legacy));
        o = msgp::AppendString(o, "VersionPurgeStatusInternal");
        o = msgp::AppendString(o, (&z.VersionPurgeStatusInternal));
        o = msgp::AppendString(o, "VersionPurgeStatus");
        o = msgp::AppendString(o, (&((&z.VersionPurgeStatus)).0));
        o = msgp::AppendString(o, "replicationDecision");
        o = msgp::AppendString(o, (&z.replicationDecision));
        o = msgp::AppendString(o, "NumVersions");
        o = msgp::AppendInt(o, (*(&z.NumVersions)) as i64);
        o = msgp::AppendString(o, "SuccessorModTime");
        o = msgp::AppendGoTime(o, (*(&z.SuccessorModTime)).clone());
        o = msgp::AppendString(o, "Checksum");
        o = msgp::AppendBytes(o, &(&z.Checksum)[..]);
        o = msgp::AppendString(o, "Inlined");
        o = msgp::AppendBool(o, *(&z.Inlined));
        o = msgp::AppendString(o, "DataBlocks");
        o = msgp::AppendInt(o, (*(&z.DataBlocks)) as i64);
        o = msgp::AppendString(o, "ParityBlocks");
        o = msgp::AppendInt(o, (*(&z.ParityBlocks)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v.into();
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "ActualSize" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.ActualSize = None;
                    } else {
                        let mut zv5 = msgp::opt_default(&z.ActualSize);
                        let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ActualSize"])?;
                        zv5 = v as _;
                        bts = r;
                        z.ActualSize = Some(zv5);
                    }
                }
                "IsDir" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsDir"])?;
                    z.IsDir = v;
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ETag"])?;
                    z.ETag = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
                    z.VersionID = v.into();
                    bts = r;
                }
                "IsLatest" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsLatest"])?;
                    z.IsLatest = v;
                    bts = r;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["DeleteMarker"])?;
                    z.DeleteMarker = v;
                    bts = r;
                }
                "TransitionedObject" => {
                    bts = msgp::Wrap(z.TransitionedObject.UnmarshalMsg(bts), &["TransitionedObject"])?;
                }
                "RestoreExpires" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["RestoreExpires"])?;
                    z.RestoreExpires = v;
                    bts = r;
                }
                "RestoreOngoing" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["RestoreOngoing"])?;
                    z.RestoreOngoing = v;
                    bts = r;
                }
                "ContentType" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ContentType"])?;
                    z.ContentType = v.into();
                    bts = r;
                }
                "ContentEncoding" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ContentEncoding"])?;
                    z.ContentEncoding = v.into();
                    bts = r;
                }
                "Expires" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Expires"])?;
                    z.Expires = v;
                    bts = r;
                }
                "CacheControl" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["CacheControl"])?;
                    z.CacheControl = v.into();
                    bts = r;
                }
                "StorageClass" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["StorageClass"])?;
                    z.StorageClass = v.into();
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicationStatusInternal"])?;
                    z.ReplicationStatusInternal = v.into();
                    bts = r;
                }
                "ReplicationStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicationStatus"])?;
                    z.ReplicationStatus.0 = v.into();
                    bts = r;
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["UserDefined"])?;
                        bts = r;
                        let mut zv8 = std::mem::take(&mut z.UserDefined);
                        zv8.clear();
                        for _ in 0..n {
                            let mut zv6 = msgp::KeyDefault::key_default(&zv8);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserDefined"])?;
                            zv6 = v.into();
                            bts = r;
                            let mut zv7 = msgp::ValDefault::val_default(&zv8);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserDefined"])?;
                            zv7 = v.into();
                            bts = r;
                            zv8.insert(zv6, zv7);
                        }
                        z.UserDefined = zv8;
                    }
                }
                "UserTags" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserTags"])?;
                    z.UserTags = v.into();
                    bts = r;
                }
                "Parts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Parts"])?;
                        bts = r;
                        let mut zv10 = std::mem::take(&mut z.Parts);
                        zv10.clear();
                        for zv11 in 0..n {
                            let mut zv9 = msgp::vec_default(&zv10);
                            bts = msgp::Wrap(zv9.UnmarshalMsg(bts), &["Parts", &zv11.to_string()])?;
                            zv10.push(zv9);
                        }
                        z.Parts = zv10;
                    }
                }
                "metadataOnly" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["metadataOnly"])?;
                    z.metadataOnly = v;
                    bts = r;
                }
                "versionOnly" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["versionOnly"])?;
                    z.versionOnly = v;
                    bts = r;
                }
                "keyRotation" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["keyRotation"])?;
                    z.keyRotation = v;
                    bts = r;
                }
                "AccTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["AccTime"])?;
                    z.AccTime = v;
                    bts = r;
                }
                "Legacy" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Legacy"])?;
                    z.Legacy = v;
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.VersionPurgeStatusInternal = v.into();
                    bts = r;
                }
                "VersionPurgeStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionPurgeStatus"])?;
                    z.VersionPurgeStatus.0 = v.into();
                    bts = r;
                }
                "replicationDecision" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["replicationDecision"])?;
                    z.replicationDecision = v.into();
                    bts = r;
                }
                "NumVersions" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["NumVersions"])?;
                    z.NumVersions = v as _;
                    bts = r;
                }
                "SuccessorModTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["SuccessorModTime"])?;
                    z.SuccessorModTime = v;
                    bts = r;
                }
                "Checksum" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Checksum"])?;
                    z.Checksum = v;
                    bts = r;
                }
                "Inlined" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Inlined"])?;
                    z.Inlined = v;
                    bts = r;
                }
                "DataBlocks" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["DataBlocks"])?;
                    z.DataBlocks = v as _;
                    bts = r;
                }
                "ParityBlocks" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ParityBlocks"])?;
                    z.ParityBlocks = v as _;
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

impl PartInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 10);
        o = msgp::AppendString(o, "PartNumber");
        o = msgp::AppendInt(o, (*(&z.PartNumber)) as i64);
        o = msgp::AppendString(o, "LastModified");
        o = msgp::AppendGoTime(o, (*(&z.LastModified)).clone());
        o = msgp::AppendString(o, "ETag");
        o = msgp::AppendString(o, (&z.ETag));
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "ActualSize");
        o = msgp::AppendInt64(o, (*(&z.ActualSize)) as i64);
        o = msgp::AppendString(o, "ChecksumCRC32");
        o = msgp::AppendString(o, (&z.ChecksumCRC32));
        o = msgp::AppendString(o, "ChecksumCRC32C");
        o = msgp::AppendString(o, (&z.ChecksumCRC32C));
        o = msgp::AppendString(o, "ChecksumSHA1");
        o = msgp::AppendString(o, (&z.ChecksumSHA1));
        o = msgp::AppendString(o, "ChecksumSHA256");
        o = msgp::AppendString(o, (&z.ChecksumSHA256));
        o = msgp::AppendString(o, "ChecksumCRC64NVME");
        o = msgp::AppendString(o, (&z.ChecksumCRC64NVME));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.PartNumber = v as _;
                    bts = r;
                }
                "LastModified" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastModified"])?;
                    z.LastModified = v;
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ETag"])?;
                    z.ETag = v.into();
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "ActualSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ActualSize"])?;
                    z.ActualSize = v as _;
                    bts = r;
                }
                "ChecksumCRC32" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumCRC32"])?;
                    z.ChecksumCRC32 = v.into();
                    bts = r;
                }
                "ChecksumCRC32C" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumCRC32C"])?;
                    z.ChecksumCRC32C = v.into();
                    bts = r;
                }
                "ChecksumSHA1" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumSHA1"])?;
                    z.ChecksumSHA1 = v.into();
                    bts = r;
                }
                "ChecksumSHA256" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumSHA256"])?;
                    z.ChecksumSHA256 = v.into();
                    bts = r;
                }
                "ChecksumCRC64NVME" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ChecksumCRC64NVME"])?;
                    z.ChecksumCRC64NVME = v.into();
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

impl ReplicateObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 26);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "VersionID");
        o = msgp::AppendString(o, (&z.VersionID));
        o = msgp::AppendString(o, "ETag");
        o = msgp::AppendString(o, (&z.ETag));
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "ActualSize");
        o = msgp::AppendInt64(o, (*(&z.ActualSize)) as i64);
        o = msgp::AppendString(o, "ModTime");
        o = msgp::AppendGoTime(o, (*(&z.ModTime)).clone());
        o = msgp::AppendString(o, "UserTags");
        o = msgp::AppendString(o, (&z.UserTags));
        o = msgp::AppendString(o, "SSEC");
        o = msgp::AppendBool(o, *(&z.SSEC));
        o = msgp::AppendString(o, "ReplicationStatus");
        o = msgp::AppendString(o, (&((&z.ReplicationStatus)).0));
        o = msgp::AppendString(o, "ReplicationStatusInternal");
        o = msgp::AppendString(o, (&z.ReplicationStatusInternal));
        o = msgp::AppendString(o, "VersionPurgeStatusInternal");
        o = msgp::AppendString(o, (&z.VersionPurgeStatusInternal));
        o = msgp::AppendString(o, "VersionPurgeStatus");
        o = msgp::AppendString(o, (&((&z.VersionPurgeStatus)).0));
        o = msgp::AppendString(o, "ReplicationState");
        o = msgp::Wrap((&z.ReplicationState).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "DeleteMarker");
        o = msgp::AppendBool(o, *(&z.DeleteMarker));
        o = msgp::AppendString(o, "OpType");
        o = msgp::AppendInt32(o, (*(&((&z.OpType)).0)) as i32);
        o = msgp::AppendString(o, "EventType");
        o = msgp::AppendString(o, (&z.EventType));
        o = msgp::AppendString(o, "RetryCount");
        o = msgp::AppendUint32(o, (*(&z.RetryCount)) as u32);
        o = msgp::AppendString(o, "ResetID");
        o = msgp::AppendString(o, (&z.ResetID));
        o = msgp::AppendString(o, "Dsc");
        o = msgp::Wrap((&z.Dsc).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "ExistingObjResync");
        o = msgp::Wrap((&z.ExistingObjResync).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "TargetArn");
        o = msgp::AppendString(o, (&z.TargetArn));
        o = msgp::AppendString(o, "TargetStatuses");
        o = msgp::AppendMapHeader(o, (&z.TargetStatuses).len() as u32);
        for (zv1, zv2) in (&z.TargetStatuses).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::AppendString(o, (&(zv2).0));
        }
        o = msgp::AppendString(o, "TargetPurgeStatuses");
        o = msgp::AppendMapHeader(o, (&z.TargetPurgeStatuses).len() as u32);
        for (zv3, zv4) in (&z.TargetPurgeStatuses).iter() {
            o = msgp::AppendString(o, zv3);
            o = msgp::AppendString(o, (&(zv4).0));
        }
        o = msgp::AppendString(o, "ReplicationTimestamp");
        o = msgp::AppendGoTime(o, (*(&z.ReplicationTimestamp)).clone());
        o = msgp::AppendString(o, "Checksum");
        o = msgp::AppendBytes(o, &(&z.Checksum)[..]);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.Name = v.into();
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
                    z.VersionID = v.into();
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ETag"])?;
                    z.ETag = v.into();
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "ActualSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ActualSize"])?;
                    z.ActualSize = v as _;
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ModTime"])?;
                    z.ModTime = v;
                    bts = r;
                }
                "UserTags" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UserTags"])?;
                    z.UserTags = v.into();
                    bts = r;
                }
                "SSEC" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["SSEC"])?;
                    z.SSEC = v;
                    bts = r;
                }
                "ReplicationStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicationStatus"])?;
                    z.ReplicationStatus.0 = v.into();
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicationStatusInternal"])?;
                    z.ReplicationStatusInternal = v.into();
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.VersionPurgeStatusInternal = v.into();
                    bts = r;
                }
                "VersionPurgeStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionPurgeStatus"])?;
                    z.VersionPurgeStatus.0 = v.into();
                    bts = r;
                }
                "ReplicationState" => {
                    bts = msgp::Wrap(z.ReplicationState.UnmarshalMsg(bts), &["ReplicationState"])?;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["DeleteMarker"])?;
                    z.DeleteMarker = v;
                    bts = r;
                }
                "OpType" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt32Bytes(bts), &["OpType"])?;
                    z.OpType.0 = v as _;
                    bts = r;
                }
                "EventType" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["EventType"])?;
                    z.EventType = v.into();
                    bts = r;
                }
                "RetryCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["RetryCount"])?;
                    z.RetryCount = v as _;
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetID"])?;
                    z.ResetID = v.into();
                    bts = r;
                }
                "Dsc" => {
                    bts = msgp::Wrap(z.Dsc.UnmarshalMsg(bts), &["Dsc"])?;
                }
                "ExistingObjResync" => {
                    bts = msgp::Wrap(z.ExistingObjResync.UnmarshalMsg(bts), &["ExistingObjResync"])?;
                }
                "TargetArn" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TargetArn"])?;
                    z.TargetArn = v.into();
                    bts = r;
                }
                "TargetStatuses" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["TargetStatuses"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.TargetStatuses);
                        zv7.clear();
                        for _ in 0..n {
                            let mut zv5 = msgp::KeyDefault::key_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TargetStatuses"])?;
                            zv5 = v.into();
                            bts = r;
                            let mut zv6 = msgp::ValDefault::val_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TargetStatuses"])?;
                            zv6.0 = v.into();
                            bts = r;
                            zv7.insert(zv5, zv6);
                        }
                        z.TargetStatuses = zv7;
                    }
                }
                "TargetPurgeStatuses" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["TargetPurgeStatuses"])?;
                        bts = r;
                        let mut zv10 = std::mem::take(&mut z.TargetPurgeStatuses);
                        zv10.clear();
                        for _ in 0..n {
                            let mut zv8 = msgp::KeyDefault::key_default(&zv10);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TargetPurgeStatuses"])?;
                            zv8 = v.into();
                            bts = r;
                            let mut zv9 = msgp::ValDefault::val_default(&zv10);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TargetPurgeStatuses"])?;
                            zv9.0 = v.into();
                            bts = r;
                            zv10.insert(zv8, zv9);
                        }
                        z.TargetPurgeStatuses = zv10;
                    }
                }
                "ReplicationTimestamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ReplicationTimestamp"])?;
                    z.ReplicationTimestamp = v;
                    bts = r;
                }
                "Checksum" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Checksum"])?;
                    z.Checksum = v;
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

impl TransitionedObject {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "VersionID");
        o = msgp::AppendString(o, (&z.VersionID));
        o = msgp::AppendString(o, "Tier");
        o = msgp::AppendString(o, (&z.Tier));
        o = msgp::AppendString(o, "FreeVersion");
        o = msgp::AppendBool(o, *(&z.FreeVersion));
        o = msgp::AppendString(o, "Status");
        o = msgp::AppendString(o, (&z.Status));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.Name = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
                    z.VersionID = v.into();
                    bts = r;
                }
                "Tier" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Tier"])?;
                    z.Tier = v.into();
                    bts = r;
                }
                "FreeVersion" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["FreeVersion"])?;
                    z.FreeVersion = v;
                    bts = r;
                }
                "Status" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Status"])?;
                    z.Status = v.into();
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

// MANUAL(msgp_gen): BackendType: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): BackendType is a Go int type, an alias of i32 here: free functions (Go: AppendInt / ReadIntBytes).
pub fn BackendType_MarshalMsg(z: &BackendType, b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::AppendInt(b, *z as i64))
}

pub fn BackendType_UnmarshalMsg<'a>(z: &mut BackendType, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &[])?;
    *z = v as BackendType;
    Ok(r)
}
