//! PORT OF go-src/cmd/object-api-datatypes_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;

impl BucketInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "Created" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Created"])?;
                    z.created = v;
                    bytes = r;
                }
                "Deleted" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Deleted"])?;
                    z.deleted = v;
                    bytes = r;
                }
                "Versioning" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Versioning"])?;
                    z.versioning = v;
                    bytes = r;
                }
                "ObjectLocking" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["ObjectLocking"])?;
                    z.object_locking = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl CompleteMultipartUpload {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "Parts");
        o = msgp::append_array_header(o, z.parts.len() as u32);
        for zv1 in z.parts.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Parts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Parts"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.parts);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Parts", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.parts = zv3;
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl CompletePart {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "PartNumber" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["PartNumber"])?;
                    z.part_number = v as _;
                    bytes = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ETag"])?;
                    z.e_tag = v.into();
                    bytes = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
                    z.size = v as _;
                    bytes = r;
                }
                "ChecksumCRC32" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumCRC32"])?;
                    z.checksum_crc32 = v.into();
                    bytes = r;
                }
                "ChecksumCRC32C" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumCRC32C"])?;
                    z.checksum_crc32_c = v.into();
                    bytes = r;
                }
                "ChecksumSHA1" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumSHA1"])?;
                    z.checksum_sha1 = v.into();
                    bytes = r;
                }
                "ChecksumSHA256" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumSHA256"])?;
                    z.checksum_sha256 = v.into();
                    bytes = r;
                }
                "ChecksumCRC64NVME" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumCRC64NVME"])?;
                    z.checksum_crc64_nvme = v.into();
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl DeletedObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ModTime"])?;
                    z.mod_time = v;
                    bytes = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionID"])?;
                    z.version_id = v.into();
                    bytes = r;
                }
                "IsLatest" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsLatest"])?;
                    z.is_latest = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ListMultipartsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "KeyMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["KeyMarker"])?;
                    z.key_marker = v.into();
                    bytes = r;
                }
                "UploadIDMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UploadIDMarker"])?;
                    z.upload_id_marker = v.into();
                    bytes = r;
                }
                "NextKeyMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NextKeyMarker"])?;
                    z.next_key_marker = v.into();
                    bytes = r;
                }
                "NextUploadIDMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NextUploadIDMarker"])?;
                    z.next_upload_id_marker = v.into();
                    bytes = r;
                }
                "MaxUploads" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["MaxUploads"])?;
                    z.max_uploads = v as _;
                    bytes = r;
                }
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bytes = r;
                }
                "Uploads" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Uploads"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.uploads);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Uploads", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.uploads = zv4;
                    }
                }
                "Prefix" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Prefix"])?;
                    z.prefix = v.into();
                    bytes = r;
                }
                "Delimiter" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Delimiter"])?;
                    z.delimiter = v.into();
                    bytes = r;
                }
                "CommonPrefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["CommonPrefixes"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.common_prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["CommonPrefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bytes = r;
                            zv7.push(zv6);
                        }
                        z.common_prefixes = zv7;
                    }
                }
                "EncodingType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["EncodingType"])?;
                    z.encoding_type = v.into();
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ListObjectVersionsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bytes = r;
                }
                "NextMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NextMarker"])?;
                    z.next_marker = v.into();
                    bytes = r;
                }
                "NextVersionIDMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NextVersionIDMarker"])?;
                    z.next_version_id_marker = v.into();
                    bytes = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Objects"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Prefixes"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bytes = r;
                            zv7.push(zv6);
                        }
                        z.prefixes = zv7;
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ListObjectsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bytes = r;
                }
                "NextMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NextMarker"])?;
                    z.next_marker = v.into();
                    bytes = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Objects"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Prefixes"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bytes = r;
                            zv7.push(zv6);
                        }
                        z.prefixes = zv7;
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ListObjectsV2Info {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bytes = r;
                }
                "ContinuationToken" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ContinuationToken"])?;
                    z.continuation_token = v.into();
                    bytes = r;
                }
                "NextContinuationToken" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NextContinuationToken"])?;
                    z.next_continuation_token = v.into();
                    bytes = r;
                }
                "Objects" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Objects"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.objects);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Objects", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.objects = zv4;
                    }
                }
                "Prefixes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Prefixes"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.prefixes);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Prefixes", &zv8.to_string()])?;
                            zv6 = v.into();
                            bytes = r;
                            zv7.push(zv6);
                        }
                        z.prefixes = zv7;
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ListPartsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "UploadID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UploadID"])?;
                    z.upload_id = v.into();
                    bytes = r;
                }
                "StorageClass" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["StorageClass"])?;
                    z.storage_class = v.into();
                    bytes = r;
                }
                "PartNumberMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["PartNumberMarker"])?;
                    z.part_number_marker = v as _;
                    bytes = r;
                }
                "NextPartNumberMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["NextPartNumberMarker"])?;
                    z.next_part_number_marker = v as _;
                    bytes = r;
                }
                "MaxParts" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["MaxParts"])?;
                    z.max_parts = v as _;
                    bytes = r;
                }
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsTruncated"])?;
                    z.is_truncated = v;
                    bytes = r;
                }
                "Parts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Parts"])?;
                        bytes = r;
                        let mut zv5 = std::mem::take(&mut z.parts);
                        zv5.clear();
                        for zv6 in 0..n {
                            let mut zv4 = msgp::vec_default(&zv5);
                            bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["Parts", &zv6.to_string()])?;
                            zv5.push(zv4);
                        }
                        z.parts = zv5;
                    }
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["UserDefined"])?;
                        bytes = r;
                        let mut zv9 = std::mem::take(&mut z.user_defined);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserDefined"])?;
                            zv7 = v.into();
                            bytes = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserDefined"])?;
                            zv8 = v.into();
                            bytes = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.user_defined = zv9;
                    }
                }
                "ChecksumAlgorithm" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumAlgorithm"])?;
                    z.checksum_algorithm = v.into();
                    bytes = r;
                }
                "ChecksumType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumType"])?;
                    z.checksum_type = v.into();
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl MultipartInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "UploadID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UploadID"])?;
                    z.upload_id = v.into();
                    bytes = r;
                }
                "Initiated" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Initiated"])?;
                    z.initiated = v;
                    bytes = r;
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["UserDefined"])?;
                        bytes = r;
                        let mut zv5 = std::mem::take(&mut z.user_defined);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserDefined"])?;
                            zv3 = v.into();
                            bytes = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserDefined"])?;
                            zv4 = v.into();
                            bytes = r;
                            zv5.insert(zv3, zv4);
                        }
                        z.user_defined = zv5;
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl NewMultipartUploadResult {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "UploadID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UploadID"])?;
                    z.upload_id = v.into();
                    bytes = r;
                }
                "ChecksumAlgo" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumAlgo"])?;
                    z.checksum_algo = v.into();
                    bytes = r;
                }
                "ChecksumType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumType"])?;
                    z.checksum_type = v.into();
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ModTime"])?;
                    z.mod_time = v;
                    bytes = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
                    z.size = v as _;
                    bytes = r;
                }
                "ActualSize" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.actual_size = None;
                    } else {
                        let mut zv5 = msgp::opt_default(&z.actual_size);
                        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ActualSize"])?;
                        zv5 = v as _;
                        bytes = r;
                        z.actual_size = Some(zv5);
                    }
                }
                "IsDir" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsDir"])?;
                    z.is_dir = v;
                    bytes = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ETag"])?;
                    z.e_tag = v.into();
                    bytes = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionID"])?;
                    z.version_id = v.into();
                    bytes = r;
                }
                "IsLatest" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsLatest"])?;
                    z.is_latest = v;
                    bytes = r;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["DeleteMarker"])?;
                    z.delete_marker = v;
                    bytes = r;
                }
                "TransitionedObject" => {
                    bytes = msgp::wrap(z.transitioned_object.unmarshal_msg(bytes), &["TransitionedObject"])?;
                }
                "RestoreExpires" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["RestoreExpires"])?;
                    z.restore_expires = v;
                    bytes = r;
                }
                "RestoreOngoing" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["RestoreOngoing"])?;
                    z.restore_ongoing = v;
                    bytes = r;
                }
                "ContentType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ContentType"])?;
                    z.content_type = v.into();
                    bytes = r;
                }
                "ContentEncoding" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ContentEncoding"])?;
                    z.content_encoding = v.into();
                    bytes = r;
                }
                "Expires" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Expires"])?;
                    z.expires = v;
                    bytes = r;
                }
                "CacheControl" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["CacheControl"])?;
                    z.cache_control = v.into();
                    bytes = r;
                }
                "StorageClass" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["StorageClass"])?;
                    z.storage_class = v.into();
                    bytes = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ReplicationStatusInternal"])?;
                    z.replication_status_internal = v.into();
                    bytes = r;
                }
                "ReplicationStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ReplicationStatus"])?;
                    z.replication_status.0 = v.into();
                    bytes = r;
                }
                "UserDefined" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["UserDefined"])?;
                        bytes = r;
                        let mut zv8 = std::mem::take(&mut z.user_defined);
                        zv8.clear();
                        for _ in 0..n {
                            let mut zv6 = msgp::KeyDefault::key_default(&zv8);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserDefined"])?;
                            zv6 = v.into();
                            bytes = r;
                            let mut zv7 = msgp::ValDefault::val_default(&zv8);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserDefined"])?;
                            zv7 = v.into();
                            bytes = r;
                            zv8.insert(zv6, zv7);
                        }
                        z.user_defined = zv8;
                    }
                }
                "UserTags" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserTags"])?;
                    z.user_tags = v.into();
                    bytes = r;
                }
                "Parts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Parts"])?;
                        bytes = r;
                        let mut zv10 = std::mem::take(&mut z.parts);
                        zv10.clear();
                        for zv11 in 0..n {
                            let mut zv9 = msgp::vec_default(&zv10);
                            bytes = msgp::wrap(zv9.unmarshal_msg(bytes), &["Parts", &zv11.to_string()])?;
                            zv10.push(zv9);
                        }
                        z.parts = zv10;
                    }
                }
                "metadataOnly" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["metadataOnly"])?;
                    z.metadata_only = v;
                    bytes = r;
                }
                "versionOnly" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["versionOnly"])?;
                    z.version_only = v;
                    bytes = r;
                }
                "keyRotation" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["keyRotation"])?;
                    z.key_rotation = v;
                    bytes = r;
                }
                "AccTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["AccTime"])?;
                    z.acc_time = v;
                    bytes = r;
                }
                "Legacy" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Legacy"])?;
                    z.legacy = v;
                    bytes = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionPurgeStatusInternal"])?;
                    z.version_purge_status_internal = v.into();
                    bytes = r;
                }
                "VersionPurgeStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionPurgeStatus"])?;
                    z.version_purge_status.0 = v.into();
                    bytes = r;
                }
                "replicationDecision" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["replicationDecision"])?;
                    z.replication_decision = v.into();
                    bytes = r;
                }
                "NumVersions" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["NumVersions"])?;
                    z.num_versions = v as _;
                    bytes = r;
                }
                "SuccessorModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["SuccessorModTime"])?;
                    z.successor_mod_time = v;
                    bytes = r;
                }
                "Checksum" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Checksum"])?;
                    z.checksum = v;
                    bytes = r;
                }
                "Inlined" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Inlined"])?;
                    z.inlined = v;
                    bytes = r;
                }
                "DataBlocks" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["DataBlocks"])?;
                    z.data_blocks = v as _;
                    bytes = r;
                }
                "ParityBlocks" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["ParityBlocks"])?;
                    z.parity_blocks = v as _;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl PartInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "PartNumber" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["PartNumber"])?;
                    z.part_number = v as _;
                    bytes = r;
                }
                "LastModified" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastModified"])?;
                    z.last_modified = v;
                    bytes = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ETag"])?;
                    z.e_tag = v.into();
                    bytes = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
                    z.size = v as _;
                    bytes = r;
                }
                "ActualSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ActualSize"])?;
                    z.actual_size = v as _;
                    bytes = r;
                }
                "ChecksumCRC32" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumCRC32"])?;
                    z.checksum_crc32 = v.into();
                    bytes = r;
                }
                "ChecksumCRC32C" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumCRC32C"])?;
                    z.checksum_crc32_c = v.into();
                    bytes = r;
                }
                "ChecksumSHA1" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumSHA1"])?;
                    z.checksum_sha1 = v.into();
                    bytes = r;
                }
                "ChecksumSHA256" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumSHA256"])?;
                    z.checksum_sha256 = v.into();
                    bytes = r;
                }
                "ChecksumCRC64NVME" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ChecksumCRC64NVME"])?;
                    z.checksum_crc64_nvme = v.into();
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ReplicateObjectInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionID"])?;
                    z.version_id = v.into();
                    bytes = r;
                }
                "ETag" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ETag"])?;
                    z.e_tag = v.into();
                    bytes = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
                    z.size = v as _;
                    bytes = r;
                }
                "ActualSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ActualSize"])?;
                    z.actual_size = v as _;
                    bytes = r;
                }
                "ModTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ModTime"])?;
                    z.mod_time = v;
                    bytes = r;
                }
                "UserTags" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UserTags"])?;
                    z.user_tags = v.into();
                    bytes = r;
                }
                "SSEC" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["SSEC"])?;
                    z.ssec = v;
                    bytes = r;
                }
                "ReplicationStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ReplicationStatus"])?;
                    z.replication_status.0 = v.into();
                    bytes = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ReplicationStatusInternal"])?;
                    z.replication_status_internal = v.into();
                    bytes = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionPurgeStatusInternal"])?;
                    z.version_purge_status_internal = v.into();
                    bytes = r;
                }
                "VersionPurgeStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionPurgeStatus"])?;
                    z.version_purge_status.0 = v.into();
                    bytes = r;
                }
                "ReplicationState" => {
                    bytes = msgp::wrap(z.replication_state.unmarshal_msg(bytes), &["ReplicationState"])?;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["DeleteMarker"])?;
                    z.delete_marker = v;
                    bytes = r;
                }
                "OpType" => {
                    let (v, r) = msgp::wrap(msgp::read_int32_bytes(bytes), &["OpType"])?;
                    z.op_type.0 = v as _;
                    bytes = r;
                }
                "EventType" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["EventType"])?;
                    z.event_type = v.into();
                    bytes = r;
                }
                "RetryCount" => {
                    let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bytes), &["RetryCount"])?;
                    z.retry_count = v as _;
                    bytes = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResetID"])?;
                    z.reset_id = v.into();
                    bytes = r;
                }
                "Dsc" => {
                    bytes = msgp::wrap(z.dsc.unmarshal_msg(bytes), &["Dsc"])?;
                }
                "ExistingObjResync" => {
                    bytes = msgp::wrap(z.existing_obj_resync.unmarshal_msg(bytes), &["ExistingObjResync"])?;
                }
                "TargetArn" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetArn"])?;
                    z.target_arn = v.into();
                    bytes = r;
                }
                "TargetStatuses" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["TargetStatuses"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.target_statuses);
                        zv7.clear();
                        for _ in 0..n {
                            let mut zv5 = msgp::KeyDefault::key_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetStatuses"])?;
                            zv5 = v.into();
                            bytes = r;
                            let mut zv6 = msgp::ValDefault::val_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetStatuses"])?;
                            zv6.0 = v.into();
                            bytes = r;
                            zv7.insert(zv5, zv6);
                        }
                        z.target_statuses = zv7;
                    }
                }
                "TargetPurgeStatuses" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["TargetPurgeStatuses"])?;
                        bytes = r;
                        let mut zv10 = std::mem::take(&mut z.target_purge_statuses);
                        zv10.clear();
                        for _ in 0..n {
                            let mut zv8 = msgp::KeyDefault::key_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetPurgeStatuses"])?;
                            zv8 = v.into();
                            bytes = r;
                            let mut zv9 = msgp::ValDefault::val_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetPurgeStatuses"])?;
                            zv9.0 = v.into();
                            bytes = r;
                            zv10.insert(zv8, zv9);
                        }
                        z.target_purge_statuses = zv10;
                    }
                }
                "ReplicationTimestamp" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ReplicationTimestamp"])?;
                    z.replication_timestamp = v;
                    bytes = r;
                }
                "Checksum" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Checksum"])?;
                    z.checksum = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl TransitionedObject {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionID"])?;
                    z.version_id = v.into();
                    bytes = r;
                }
                "Tier" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Tier"])?;
                    z.tier = v.into();
                    bytes = r;
                }
                "FreeVersion" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["FreeVersion"])?;
                    z.free_version = v;
                    bytes = r;
                }
                "Status" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Status"])?;
                    z.status = v.into();
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

// MANUAL(msgp_gen): BackendType: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): BackendType is a Go int type, an alias of i32 here: free functions (Go: AppendInt / ReadIntBytes).
pub fn backend_type_marshal_msg(z: &BackendType, bytes: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_int(bytes, *z as i64))
}

pub fn backend_type_unmarshal_msg<'a>(z: &mut BackendType, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &[])?;
    *z = v as BackendType;
    Ok(r)
}
