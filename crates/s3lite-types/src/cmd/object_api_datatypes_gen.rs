//! PORT OF go-src/cmd/object-api-datatypes_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;

impl BucketInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "Created");
        o = msgp::append_go_time(o, (*(&z.created)).clone());
        o = msgp::append_string(o, "Deleted");
        o = msgp::append_go_time(o, (*(&z.deleted)).clone());
        o = msgp::append_string(o, "Versioning");
        o = msgp::append_bool(o, *(&z.versioning));
        o = msgp::append_string(o, "ObjectLocking");
        o = msgp::append_bool(o, *(&z.object_locking));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "Created" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Created"])?;
                    z.created = v;
                    bts = r;
                }
                "Deleted" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Deleted"])?;
                    z.deleted = v;
                    bts = r;
                }
                "Versioning" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Versioning"])?;
                    z.versioning = v;
                    bts = r;
                }
                "ObjectLocking" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["ObjectLocking"])?;
                    z.object_locking = v;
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

impl CompleteMultipartUpload {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "Parts");
        o = msgp::append_array_header(o, z.parts.len() as u32);
        for zv1 in z.parts.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Parts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Parts"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.parts);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::wrap(zv2.unmarshal_msg(bts), &["Parts", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.parts = zv3;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl CompletePart {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 8);
        o = msgp::append_string(o, "PartNumber");
        o = msgp::append_int(o, (*(&z.part_number)) as i64);
        o = msgp::append_string(o, "ETag");
        o = msgp::append_string(o, &z.e_tag);
        o = msgp::append_string(o, "Size");
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_string(o, "ChecksumCRC32");
        o = msgp::append_string(o, &z.checksum_crc32);
        o = msgp::append_string(o, "ChecksumCRC32C");
        o = msgp::append_string(o, &z.checksum_crc32_c);
        o = msgp::append_string(o, "ChecksumSHA1");
        o = msgp::append_string(o, &z.checksum_sha1);
        o = msgp::append_string(o, "ChecksumSHA256");
        o = msgp::append_string(o, &z.checksum_sha256);
        o = msgp::append_string(o, "ChecksumCRC64NVME");
        o = msgp::append_string(o, &z.checksum_crc64_nvme);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.part_number = v as _;
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ETag"])?;
                    z.e_tag = v.into();
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v as _;
                    bts = r;
                }
                "ChecksumCRC32" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumCRC32"])?;
                    z.checksum_crc32 = v.into();
                    bts = r;
                }
                "ChecksumCRC32C" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumCRC32C"])?;
                    z.checksum_crc32_c = v.into();
                    bts = r;
                }
                "ChecksumSHA1" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumSHA1"])?;
                    z.checksum_sha1 = v.into();
                    bts = r;
                }
                "ChecksumSHA256" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumSHA256"])?;
                    z.checksum_sha256 = v.into();
                    bts = r;
                }
                "ChecksumCRC64NVME" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumCRC64NVME"])?;
                    z.checksum_crc64_nvme = v.into();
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

impl DeletedObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "ModTime");
        o = msgp::append_go_time(o, (*(&z.mod_time)).clone());
        o = msgp::append_string(o, "VersionID");
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_string(o, "IsLatest");
        o = msgp::append_bool(o, *(&z.is_latest));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionID"])?;
                    z.version_id = v.into();
                    bts = r;
                }
                "IsLatest" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsLatest"])?;
                    z.is_latest = v;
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

impl ListMultipartsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 11);
        o = msgp::append_string(o, "KeyMarker");
        o = msgp::append_string(o, &z.key_marker);
        o = msgp::append_string(o, "UploadIDMarker");
        o = msgp::append_string(o, &z.upload_id_marker);
        o = msgp::append_string(o, "NextKeyMarker");
        o = msgp::append_string(o, &z.next_key_marker);
        o = msgp::append_string(o, "NextUploadIDMarker");
        o = msgp::append_string(o, &z.next_upload_id_marker);
        o = msgp::append_string(o, "MaxUploads");
        o = msgp::append_int(o, (*(&z.max_uploads)) as i64);
        o = msgp::append_string(o, "IsTruncated");
        o = msgp::append_bool(o, *(&z.is_truncated));
        o = msgp::append_string(o, "Uploads");
        o = msgp::append_array_header(o, z.uploads.len() as u32);
        for zv1 in z.uploads.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Prefix");
        o = msgp::append_string(o, &z.prefix);
        o = msgp::append_string(o, "Delimiter");
        o = msgp::append_string(o, &z.delimiter);
        o = msgp::append_string(o, "CommonPrefixes");
        o = msgp::append_array_header(o, z.common_prefixes.len() as u32);
        for zv2 in z.common_prefixes.iter() {
            o = msgp::append_string(o, zv2);
        }
        o = msgp::append_string(o, "EncodingType");
        o = msgp::append_string(o, &z.encoding_type);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "KeyMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["KeyMarker"])?;
                    z.key_marker = v.into();
                    bts = r;
                }
                "UploadIDMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UploadIDMarker"])?;
                    z.upload_id_marker = v.into();
                    bts = r;
                }
                "NextKeyMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["NextKeyMarker"])?;
                    z.next_key_marker = v.into();
                    bts = r;
                }
                "NextUploadIDMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["NextUploadIDMarker"])?;
                    z.next_upload_id_marker = v.into();
                    bts = r;
                }
                "MaxUploads" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["MaxUploads"])?;
                    z.max_uploads = v as _;
                    bts = r;
                }
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bts = r;
                }
                "Uploads" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Uploads"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.uploads);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::wrap(zv3.unmarshal_msg(bts), &["Uploads", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.uploads = zv4;
                    }
                }
                "Prefix" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Prefix"])?;
                    z.prefix = v.into();
                    bts = r;
                }
                "Delimiter" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Delimiter"])?;
                    z.delimiter = v.into();
                    bts = r;
                }
                "CommonPrefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["CommonPrefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.common_prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["CommonPrefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.common_prefixes = zv7;
                    }
                }
                "EncodingType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["EncodingType"])?;
                    z.encoding_type = v.into();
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

impl ListObjectVersionsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "IsTruncated");
        o = msgp::append_bool(o, *(&z.is_truncated));
        o = msgp::append_string(o, "NextMarker");
        o = msgp::append_string(o, &z.next_marker);
        o = msgp::append_string(o, "NextVersionIDMarker");
        o = msgp::append_string(o, &z.next_version_id_marker);
        o = msgp::append_string(o, "Objects");
        o = msgp::append_array_header(o, z.objects.len() as u32);
        for zv1 in z.objects.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Prefixes");
        o = msgp::append_array_header(o, z.prefixes.len() as u32);
        for zv2 in z.prefixes.iter() {
            o = msgp::append_string(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bts = r;
                }
                "NextMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["NextMarker"])?;
                    z.next_marker = v.into();
                    bts = r;
                }
                "NextVersionIDMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["NextVersionIDMarker"])?;
                    z.next_version_id_marker = v.into();
                    bts = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Objects"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::wrap(zv3.unmarshal_msg(bts), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Prefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.prefixes = zv7;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ListObjectsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "IsTruncated");
        o = msgp::append_bool(o, *(&z.is_truncated));
        o = msgp::append_string(o, "NextMarker");
        o = msgp::append_string(o, &z.next_marker);
        o = msgp::append_string(o, "Objects");
        o = msgp::append_array_header(o, z.objects.len() as u32);
        for zv1 in z.objects.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Prefixes");
        o = msgp::append_array_header(o, z.prefixes.len() as u32);
        for zv2 in z.prefixes.iter() {
            o = msgp::append_string(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bts = r;
                }
                "NextMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["NextMarker"])?;
                    z.next_marker = v.into();
                    bts = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Objects"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::wrap(zv3.unmarshal_msg(bts), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Prefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.prefixes = zv7;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ListObjectsV2Info {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "IsTruncated");
        o = msgp::append_bool(o, *(&z.is_truncated));
        o = msgp::append_string(o, "ContinuationToken");
        o = msgp::append_string(o, &z.continuation_token);
        o = msgp::append_string(o, "NextContinuationToken");
        o = msgp::append_string(o, &z.next_continuation_token);
        o = msgp::append_string(o, "Objects");
        o = msgp::append_array_header(o, z.objects.len() as u32);
        for zv1 in z.objects.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Prefixes");
        o = msgp::append_array_header(o, z.prefixes.len() as u32);
        for zv2 in z.prefixes.iter() {
            o = msgp::append_string(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bts = r;
                }
                "ContinuationToken" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ContinuationToken"])?;
                    z.continuation_token = v.into();
                    bts = r;
                }
                "NextContinuationToken" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["NextContinuationToken"])?;
                    z.next_continuation_token = v.into();
                    bts = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Objects"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::wrap(zv3.unmarshal_msg(bts), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Prefixes"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.prefixes = zv7;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ListPartsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 12);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Object");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "UploadID");
        o = msgp::append_string(o, &z.upload_id);
        o = msgp::append_string(o, "StorageClass");
        o = msgp::append_string(o, &z.storage_class);
        o = msgp::append_string(o, "PartNumberMarker");
        o = msgp::append_int(o, (*(&z.part_number_marker)) as i64);
        o = msgp::append_string(o, "NextPartNumberMarker");
        o = msgp::append_int(o, (*(&z.next_part_number_marker)) as i64);
        o = msgp::append_string(o, "MaxParts");
        o = msgp::append_int(o, (*(&z.max_parts)) as i64);
        o = msgp::append_string(o, "IsTruncated");
        o = msgp::append_bool(o, *(&z.is_truncated));
        o = msgp::append_string(o, "Parts");
        o = msgp::append_array_header(o, z.parts.len() as u32);
        for zv1 in z.parts.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "UserDefined");
        o = msgp::append_map_header(o, z.user_defined.len() as u32);
        for (zv2, zv3) in z.user_defined.iter() {
            o = msgp::append_string(o, zv2);
            o = msgp::append_string(o, zv3);
        }
        o = msgp::append_string(o, "ChecksumAlgorithm");
        o = msgp::append_string(o, &z.checksum_algorithm);
        o = msgp::append_string(o, "ChecksumType");
        o = msgp::append_string(o, &z.checksum_type);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "UploadID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UploadID"])?;
                    z.upload_id = v.into();
                    bts = r;
                }
                "StorageClass" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["StorageClass"])?;
                    z.storage_class = v.into();
                    bts = r;
                }
                "PartNumberMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["PartNumberMarker"])?;
                    z.part_number_marker = v as _;
                    bts = r;
                }
                "NextPartNumberMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["NextPartNumberMarker"])?;
                    z.next_part_number_marker = v as _;
                    bts = r;
                }
                "MaxParts" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["MaxParts"])?;
                    z.max_parts = v as _;
                    bts = r;
                }
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bts = r;
                }
                "Parts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Parts"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.parts);
                        zv5.clear();
                        for zv6 in 0..n {
                            let mut zv4 = msgp::vec_default(&zv5);
                            bts = msgp::wrap(zv4.unmarshal_msg(bts), &["Parts", &zv6.to_string()])?;
                            zv5.push(zv4);
                        }
                        z.parts = zv5;
                    }
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["UserDefined"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.user_defined);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserDefined"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserDefined"])?;
                            zv8 = v.into();
                            bts = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.user_defined = zv9;
                    }
                }
                "ChecksumAlgorithm" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumAlgorithm"])?;
                    z.checksum_algorithm = v.into();
                    bts = r;
                }
                "ChecksumType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumType"])?;
                    z.checksum_type = v.into();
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

impl MultipartInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Object");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "UploadID");
        o = msgp::append_string(o, &z.upload_id);
        o = msgp::append_string(o, "Initiated");
        o = msgp::append_go_time(o, (*(&z.initiated)).clone());
        o = msgp::append_string(o, "UserDefined");
        o = msgp::append_map_header(o, z.user_defined.len() as u32);
        for (zv1, zv2) in z.user_defined.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::append_string(o, zv2);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "UploadID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UploadID"])?;
                    z.upload_id = v.into();
                    bts = r;
                }
                "Initiated" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Initiated"])?;
                    z.initiated = v;
                    bts = r;
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["UserDefined"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.user_defined);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserDefined"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserDefined"])?;
                            zv4 = v.into();
                            bts = r;
                            zv5.insert(zv3, zv4);
                        }
                        z.user_defined = zv5;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl NewMultipartUploadResult {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "UploadID");
        o = msgp::append_string(o, &z.upload_id);
        o = msgp::append_string(o, "ChecksumAlgo");
        o = msgp::append_string(o, &z.checksum_algo);
        o = msgp::append_string(o, "ChecksumType");
        o = msgp::append_string(o, &z.checksum_type);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "UploadID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UploadID"])?;
                    z.upload_id = v.into();
                    bts = r;
                }
                "ChecksumAlgo" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumAlgo"])?;
                    z.checksum_algo = v.into();
                    bts = r;
                }
                "ChecksumType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumType"])?;
                    z.checksum_type = v.into();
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

impl ObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 37);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "ModTime");
        o = msgp::append_go_time(o, (*(&z.mod_time)).clone());
        o = msgp::append_string(o, "Size");
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_string(o, "ActualSize");
        match z.actual_size.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::append_int64(o, (*zv1) as i64);
            }
        }
        o = msgp::append_string(o, "IsDir");
        o = msgp::append_bool(o, *(&z.is_dir));
        o = msgp::append_string(o, "ETag");
        o = msgp::append_string(o, &z.e_tag);
        o = msgp::append_string(o, "VersionID");
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_string(o, "IsLatest");
        o = msgp::append_bool(o, *(&z.is_latest));
        o = msgp::append_string(o, "DeleteMarker");
        o = msgp::append_bool(o, *(&z.delete_marker));
        o = msgp::append_string(o, "TransitionedObject");
        o = msgp::wrap(z.transitioned_object.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "RestoreExpires");
        o = msgp::append_go_time(o, (*(&z.restore_expires)).clone());
        o = msgp::append_string(o, "RestoreOngoing");
        o = msgp::append_bool(o, *(&z.restore_ongoing));
        o = msgp::append_string(o, "ContentType");
        o = msgp::append_string(o, &z.content_type);
        o = msgp::append_string(o, "ContentEncoding");
        o = msgp::append_string(o, &z.content_encoding);
        o = msgp::append_string(o, "Expires");
        o = msgp::append_go_time(o, (*(&z.expires)).clone());
        o = msgp::append_string(o, "CacheControl");
        o = msgp::append_string(o, &z.cache_control);
        o = msgp::append_string(o, "StorageClass");
        o = msgp::append_string(o, &z.storage_class);
        o = msgp::append_string(o, "ReplicationStatusInternal");
        o = msgp::append_string(o, &z.replication_status_internal);
        o = msgp::append_string(o, "ReplicationStatus");
        o = msgp::append_string(o, &z.replication_status.0);
        o = msgp::append_string(o, "UserDefined");
        o = msgp::append_map_header(o, z.user_defined.len() as u32);
        for (zv2, zv3) in z.user_defined.iter() {
            o = msgp::append_string(o, zv2);
            o = msgp::append_string(o, zv3);
        }
        o = msgp::append_string(o, "UserTags");
        o = msgp::append_string(o, &z.user_tags);
        o = msgp::append_string(o, "Parts");
        o = msgp::append_array_header(o, z.parts.len() as u32);
        for zv4 in z.parts.iter() {
            o = msgp::wrap(zv4.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "metadataOnly");
        o = msgp::append_bool(o, *(&z.metadata_only));
        o = msgp::append_string(o, "versionOnly");
        o = msgp::append_bool(o, *(&z.version_only));
        o = msgp::append_string(o, "keyRotation");
        o = msgp::append_bool(o, *(&z.key_rotation));
        o = msgp::append_string(o, "AccTime");
        o = msgp::append_go_time(o, (*(&z.acc_time)).clone());
        o = msgp::append_string(o, "Legacy");
        o = msgp::append_bool(o, *(&z.legacy));
        o = msgp::append_string(o, "VersionPurgeStatusInternal");
        o = msgp::append_string(o, &z.version_purge_status_internal);
        o = msgp::append_string(o, "VersionPurgeStatus");
        o = msgp::append_string(o, &z.version_purge_status.0);
        o = msgp::append_string(o, "replicationDecision");
        o = msgp::append_string(o, &z.replication_decision);
        o = msgp::append_string(o, "NumVersions");
        o = msgp::append_int(o, (*(&z.num_versions)) as i64);
        o = msgp::append_string(o, "SuccessorModTime");
        o = msgp::append_go_time(o, (*(&z.successor_mod_time)).clone());
        o = msgp::append_string(o, "Checksum");
        o = msgp::append_bytes(o, &(&z.checksum)[..]);
        o = msgp::append_string(o, "Inlined");
        o = msgp::append_bool(o, *(&z.inlined));
        o = msgp::append_string(o, "DataBlocks");
        o = msgp::append_int(o, (*(&z.data_blocks)) as i64);
        o = msgp::append_string(o, "ParityBlocks");
        o = msgp::append_int(o, (*(&z.parity_blocks)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v as _;
                    bts = r;
                }
                "ActualSize" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.actual_size = None;
                    } else {
                        let mut zv5 = msgp::opt_default(&z.actual_size);
                        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ActualSize"])?;
                        zv5 = v as _;
                        bts = r;
                        z.actual_size = Some(zv5);
                    }
                }
                "IsDir" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsDir"])?;
                    z.is_dir = v;
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ETag"])?;
                    z.e_tag = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionID"])?;
                    z.version_id = v.into();
                    bts = r;
                }
                "IsLatest" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsLatest"])?;
                    z.is_latest = v;
                    bts = r;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["DeleteMarker"])?;
                    z.delete_marker = v;
                    bts = r;
                }
                "TransitionedObject" => {
                    bts = msgp::wrap(z.transitioned_object.unmarshal_msg(bts), &["TransitionedObject"])?;
                }
                "RestoreExpires" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["RestoreExpires"])?;
                    z.restore_expires = v;
                    bts = r;
                }
                "RestoreOngoing" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["RestoreOngoing"])?;
                    z.restore_ongoing = v;
                    bts = r;
                }
                "ContentType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ContentType"])?;
                    z.content_type = v.into();
                    bts = r;
                }
                "ContentEncoding" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ContentEncoding"])?;
                    z.content_encoding = v.into();
                    bts = r;
                }
                "Expires" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Expires"])?;
                    z.expires = v;
                    bts = r;
                }
                "CacheControl" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["CacheControl"])?;
                    z.cache_control = v.into();
                    bts = r;
                }
                "StorageClass" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["StorageClass"])?;
                    z.storage_class = v.into();
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicationStatusInternal"])?;
                    z.replication_status_internal = v.into();
                    bts = r;
                }
                "ReplicationStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicationStatus"])?;
                    z.replication_status.0 = v.into();
                    bts = r;
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["UserDefined"])?;
                        bts = r;
                        let mut zv8 = std::mem::take(&mut z.user_defined);
                        zv8.clear();
                        for _ in 0..n {
                            let mut zv6 = msgp::KeyDefault::key_default(&zv8);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserDefined"])?;
                            zv6 = v.into();
                            bts = r;
                            let mut zv7 = msgp::ValDefault::val_default(&zv8);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserDefined"])?;
                            zv7 = v.into();
                            bts = r;
                            zv8.insert(zv6, zv7);
                        }
                        z.user_defined = zv8;
                    }
                }
                "UserTags" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserTags"])?;
                    z.user_tags = v.into();
                    bts = r;
                }
                "Parts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Parts"])?;
                        bts = r;
                        let mut zv10 = std::mem::take(&mut z.parts);
                        zv10.clear();
                        for zv11 in 0..n {
                            let mut zv9 = msgp::vec_default(&zv10);
                            bts = msgp::wrap(zv9.unmarshal_msg(bts), &["Parts", &zv11.to_string()])?;
                            zv10.push(zv9);
                        }
                        z.parts = zv10;
                    }
                }
                "metadataOnly" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["metadataOnly"])?;
                    z.metadata_only = v;
                    bts = r;
                }
                "versionOnly" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["versionOnly"])?;
                    z.version_only = v;
                    bts = r;
                }
                "keyRotation" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["keyRotation"])?;
                    z.key_rotation = v;
                    bts = r;
                }
                "AccTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["AccTime"])?;
                    z.acc_time = v;
                    bts = r;
                }
                "Legacy" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Legacy"])?;
                    z.legacy = v;
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.version_purge_status_internal = v.into();
                    bts = r;
                }
                "VersionPurgeStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionPurgeStatus"])?;
                    z.version_purge_status.0 = v.into();
                    bts = r;
                }
                "replicationDecision" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["replicationDecision"])?;
                    z.replication_decision = v.into();
                    bts = r;
                }
                "NumVersions" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["NumVersions"])?;
                    z.num_versions = v as _;
                    bts = r;
                }
                "SuccessorModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["SuccessorModTime"])?;
                    z.successor_mod_time = v;
                    bts = r;
                }
                "Checksum" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Checksum"])?;
                    z.checksum = v;
                    bts = r;
                }
                "Inlined" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Inlined"])?;
                    z.inlined = v;
                    bts = r;
                }
                "DataBlocks" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["DataBlocks"])?;
                    z.data_blocks = v as _;
                    bts = r;
                }
                "ParityBlocks" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ParityBlocks"])?;
                    z.parity_blocks = v as _;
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

impl PartInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 10);
        o = msgp::append_string(o, "PartNumber");
        o = msgp::append_int(o, (*(&z.part_number)) as i64);
        o = msgp::append_string(o, "LastModified");
        o = msgp::append_go_time(o, (*(&z.last_modified)).clone());
        o = msgp::append_string(o, "ETag");
        o = msgp::append_string(o, &z.e_tag);
        o = msgp::append_string(o, "Size");
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_string(o, "ActualSize");
        o = msgp::append_int64(o, (*(&z.actual_size)) as i64);
        o = msgp::append_string(o, "ChecksumCRC32");
        o = msgp::append_string(o, &z.checksum_crc32);
        o = msgp::append_string(o, "ChecksumCRC32C");
        o = msgp::append_string(o, &z.checksum_crc32_c);
        o = msgp::append_string(o, "ChecksumSHA1");
        o = msgp::append_string(o, &z.checksum_sha1);
        o = msgp::append_string(o, "ChecksumSHA256");
        o = msgp::append_string(o, &z.checksum_sha256);
        o = msgp::append_string(o, "ChecksumCRC64NVME");
        o = msgp::append_string(o, &z.checksum_crc64_nvme);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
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
                    z.part_number = v as _;
                    bts = r;
                }
                "LastModified" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastModified"])?;
                    z.last_modified = v;
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ETag"])?;
                    z.e_tag = v.into();
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v as _;
                    bts = r;
                }
                "ActualSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ActualSize"])?;
                    z.actual_size = v as _;
                    bts = r;
                }
                "ChecksumCRC32" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumCRC32"])?;
                    z.checksum_crc32 = v.into();
                    bts = r;
                }
                "ChecksumCRC32C" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumCRC32C"])?;
                    z.checksum_crc32_c = v.into();
                    bts = r;
                }
                "ChecksumSHA1" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumSHA1"])?;
                    z.checksum_sha1 = v.into();
                    bts = r;
                }
                "ChecksumSHA256" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumSHA256"])?;
                    z.checksum_sha256 = v.into();
                    bts = r;
                }
                "ChecksumCRC64NVME" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ChecksumCRC64NVME"])?;
                    z.checksum_crc64_nvme = v.into();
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

impl ReplicateObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 26);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "VersionID");
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_string(o, "ETag");
        o = msgp::append_string(o, &z.e_tag);
        o = msgp::append_string(o, "Size");
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_string(o, "ActualSize");
        o = msgp::append_int64(o, (*(&z.actual_size)) as i64);
        o = msgp::append_string(o, "ModTime");
        o = msgp::append_go_time(o, (*(&z.mod_time)).clone());
        o = msgp::append_string(o, "UserTags");
        o = msgp::append_string(o, &z.user_tags);
        o = msgp::append_string(o, "SSEC");
        o = msgp::append_bool(o, *(&z.ssec));
        o = msgp::append_string(o, "ReplicationStatus");
        o = msgp::append_string(o, &z.replication_status.0);
        o = msgp::append_string(o, "ReplicationStatusInternal");
        o = msgp::append_string(o, &z.replication_status_internal);
        o = msgp::append_string(o, "VersionPurgeStatusInternal");
        o = msgp::append_string(o, &z.version_purge_status_internal);
        o = msgp::append_string(o, "VersionPurgeStatus");
        o = msgp::append_string(o, &z.version_purge_status.0);
        o = msgp::append_string(o, "ReplicationState");
        o = msgp::wrap(z.replication_state.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "DeleteMarker");
        o = msgp::append_bool(o, *(&z.delete_marker));
        o = msgp::append_string(o, "OpType");
        o = msgp::append_int32(o, (*(&z.op_type.0)) as i32);
        o = msgp::append_string(o, "EventType");
        o = msgp::append_string(o, &z.event_type);
        o = msgp::append_string(o, "RetryCount");
        o = msgp::append_uint32(o, (*(&z.retry_count)) as u32);
        o = msgp::append_string(o, "ResetID");
        o = msgp::append_string(o, &z.reset_id);
        o = msgp::append_string(o, "Dsc");
        o = msgp::wrap(z.dsc.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "ExistingObjResync");
        o = msgp::wrap(z.existing_obj_resync.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "TargetArn");
        o = msgp::append_string(o, &z.target_arn);
        o = msgp::append_string(o, "TargetStatuses");
        o = msgp::append_map_header(o, z.target_statuses.len() as u32);
        for (zv1, zv2) in z.target_statuses.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::append_string(o, &(zv2).0);
        }
        o = msgp::append_string(o, "TargetPurgeStatuses");
        o = msgp::append_map_header(o, z.target_purge_statuses.len() as u32);
        for (zv3, zv4) in z.target_purge_statuses.iter() {
            o = msgp::append_string(o, zv3);
            o = msgp::append_string(o, &(zv4).0);
        }
        o = msgp::append_string(o, "ReplicationTimestamp");
        o = msgp::append_go_time(o, (*(&z.replication_timestamp)).clone());
        o = msgp::append_string(o, "Checksum");
        o = msgp::append_bytes(o, &(&z.checksum)[..]);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionID"])?;
                    z.version_id = v.into();
                    bts = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ETag"])?;
                    z.e_tag = v.into();
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v as _;
                    bts = r;
                }
                "ActualSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ActualSize"])?;
                    z.actual_size = v as _;
                    bts = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ModTime"])?;
                    z.mod_time = v;
                    bts = r;
                }
                "UserTags" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["UserTags"])?;
                    z.user_tags = v.into();
                    bts = r;
                }
                "SSEC" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["SSEC"])?;
                    z.ssec = v;
                    bts = r;
                }
                "ReplicationStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicationStatus"])?;
                    z.replication_status.0 = v.into();
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicationStatusInternal"])?;
                    z.replication_status_internal = v.into();
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.version_purge_status_internal = v.into();
                    bts = r;
                }
                "VersionPurgeStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionPurgeStatus"])?;
                    z.version_purge_status.0 = v.into();
                    bts = r;
                }
                "ReplicationState" => {
                    bts = msgp::wrap(z.replication_state.unmarshal_msg(bts), &["ReplicationState"])?;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["DeleteMarker"])?;
                    z.delete_marker = v;
                    bts = r;
                }
                "OpType" => {
                    let (v, r) = msgp::wrap(msgp::read_int32_bytes(bts), &["OpType"])?;
                    z.op_type.0 = v as _;
                    bts = r;
                }
                "EventType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["EventType"])?;
                    z.event_type = v.into();
                    bts = r;
                }
                "RetryCount" => {
                    let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bts), &["RetryCount"])?;
                    z.retry_count = v as _;
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResetID"])?;
                    z.reset_id = v.into();
                    bts = r;
                }
                "Dsc" => {
                    bts = msgp::wrap(z.dsc.unmarshal_msg(bts), &["Dsc"])?;
                }
                "ExistingObjResync" => {
                    bts = msgp::wrap(z.existing_obj_resync.unmarshal_msg(bts), &["ExistingObjResync"])?;
                }
                "TargetArn" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TargetArn"])?;
                    z.target_arn = v.into();
                    bts = r;
                }
                "TargetStatuses" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["TargetStatuses"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.target_statuses);
                        zv7.clear();
                        for _ in 0..n {
                            let mut zv5 = msgp::KeyDefault::key_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TargetStatuses"])?;
                            zv5 = v.into();
                            bts = r;
                            let mut zv6 = msgp::ValDefault::val_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TargetStatuses"])?;
                            zv6.0 = v.into();
                            bts = r;
                            zv7.insert(zv5, zv6);
                        }
                        z.target_statuses = zv7;
                    }
                }
                "TargetPurgeStatuses" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["TargetPurgeStatuses"])?;
                        bts = r;
                        let mut zv10 = std::mem::take(&mut z.target_purge_statuses);
                        zv10.clear();
                        for _ in 0..n {
                            let mut zv8 = msgp::KeyDefault::key_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TargetPurgeStatuses"])?;
                            zv8 = v.into();
                            bts = r;
                            let mut zv9 = msgp::ValDefault::val_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TargetPurgeStatuses"])?;
                            zv9.0 = v.into();
                            bts = r;
                            zv10.insert(zv8, zv9);
                        }
                        z.target_purge_statuses = zv10;
                    }
                }
                "ReplicationTimestamp" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ReplicationTimestamp"])?;
                    z.replication_timestamp = v;
                    bts = r;
                }
                "Checksum" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Checksum"])?;
                    z.checksum = v;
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

impl TransitionedObject {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "VersionID");
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_string(o, "Tier");
        o = msgp::append_string(o, &z.tier);
        o = msgp::append_string(o, "FreeVersion");
        o = msgp::append_bool(o, *(&z.free_version));
        o = msgp::append_string(o, "Status");
        o = msgp::append_string(o, &z.status);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionID"])?;
                    z.version_id = v.into();
                    bts = r;
                }
                "Tier" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Tier"])?;
                    z.tier = v.into();
                    bts = r;
                }
                "FreeVersion" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["FreeVersion"])?;
                    z.free_version = v;
                    bts = r;
                }
                "Status" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Status"])?;
                    z.status = v.into();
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

// MANUAL(msgp_gen): BackendType: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): BackendType is a Go int type, an alias of i32 here: free functions (Go: AppendInt / ReadIntBytes).
pub fn backend_type_marshal_msg(z: &BackendType, b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_int(b, *z as i64))
}

pub fn backend_type_unmarshal_msg<'a>(z: &mut BackendType, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &[])?;
    *z = v as BackendType;
    Ok(r)
}
