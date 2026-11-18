//! PORT OF go-src/cmd/last-minute_gen.go, go-src/cmd/storage-datatypes_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;

impl BaseOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let _z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 0);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let _z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl CheckPartsHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "v");
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, "fp");
        o = msgp::append_string(o, &z.file_path);
        o = msgp::append_string(o, "fi");
        o = msgp::wrap(z.fi.marshal_msg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
                    z.volume = v.into();
                    bytes = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FilePath"])?;
                    z.file_path = v.into();
                    bytes = r;
                }
                "fi" => {
                    bytes = msgp::wrap(z.fi.unmarshal_msg(bytes), &["FI"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl CheckPartsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "r");
        o = msgp::append_array_header(o, z.results.len() as u32);
        for zv1 in z.results.iter() {
            o = msgp::append_int(o, (*zv1) as i64);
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
                "r" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Results"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.results);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Results", &zv4.to_string()])?;
                            zv2 = v as _;
                            bytes = r;
                            zv3.push(zv2);
                        }
                        z.results = zv3;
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

impl DeleteBulkReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "p");
        o = msgp::append_array_header(o, z.paths.len() as u32);
        for zv1 in z.paths.iter() {
            o = msgp::append_string(o, zv1);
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
                "p" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Paths"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.paths);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Paths", &zv4.to_string()])?;
                            zv2 = v.into();
                            bytes = r;
                            zv3.push(zv2);
                        }
                        z.paths = zv3;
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

impl DeleteFileHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "v");
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, "fp");
        o = msgp::append_string(o, &z.file_path);
        o = msgp::append_string(o, "do");
        o = msgp::wrap(z.opts.marshal_msg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
                    z.volume = v.into();
                    bytes = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FilePath"])?;
                    z.file_path = v.into();
                    bytes = r;
                }
                "do" => {
                    bytes = msgp::wrap(z.opts.unmarshal_msg(bytes), &["Opts"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl DeleteOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        let mut zb0001_len: u32 = 5;
        let omit_old_data_dir = z.old_data_dir.is_empty();
        if omit_old_data_dir {
            zb0001_len -= 1;
        }
        o = msgp::append_map_header(o, zb0001_len);
        o = msgp::append_string(o, "BaseOptions");
        o = msgp::wrap(z.base_options.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "r");
        o = msgp::append_bool(o, *(&z.recursive));
        o = msgp::append_string(o, "i");
        o = msgp::append_bool(o, *(&z.immediate));
        o = msgp::append_string(o, "u");
        o = msgp::append_bool(o, *(&z.undo_write));
        if !omit_old_data_dir {
            o = msgp::append_string(o, "o");
            o = msgp::append_string(o, &z.old_data_dir);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        let mut zb0001_mask: u32 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "BaseOptions" => {
                    bytes = msgp::wrap(z.base_options.unmarshal_msg(bytes), &["BaseOptions"])?;
                }
                "r" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Recursive"])?;
                    z.recursive = v;
                    bytes = r;
                }
                "i" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Immediate"])?;
                    z.immediate = v;
                    bytes = r;
                }
                "u" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["UndoWrite"])?;
                    z.undo_write = v;
                    bytes = r;
                }
                "o" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["OldDataDir"])?;
                    z.old_data_dir = v.into();
                    bytes = r;
                    zb0001_mask |= 0x1;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001_mask & 0x1) == 0 {
            z.old_data_dir = Default::default();
        }
        Ok(bytes)
    }
}

impl DeleteVersionHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "v");
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, "fp");
        o = msgp::append_string(o, &z.file_path);
        o = msgp::append_string(o, "fdm");
        o = msgp::append_bool(o, *(&z.force_del_marker));
        o = msgp::append_string(o, "do");
        o = msgp::wrap(z.opts.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "fi");
        o = msgp::wrap(z.fi.marshal_msg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
                    z.volume = v.into();
                    bytes = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FilePath"])?;
                    z.file_path = v.into();
                    bytes = r;
                }
                "fdm" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["ForceDelMarker"])?;
                    z.force_del_marker = v;
                    bytes = r;
                }
                "do" => {
                    bytes = msgp::wrap(z.opts.unmarshal_msg(bytes), &["Opts"])?;
                }
                "fi" => {
                    bytes = msgp::wrap(z.fi.unmarshal_msg(bytes), &["FI"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl DeleteVersionsErrsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "e");
        o = msgp::append_array_header(o, z.errs.len() as u32);
        for zv1 in z.errs.iter() {
            o = msgp::append_string(o, zv1);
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
                "e" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Errs"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.errs);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Errs", &zv4.to_string()])?;
                            zv2 = v.into();
                            bytes = r;
                            zv3.push(zv2);
                        }
                        z.errs = zv3;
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

impl DiskInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_array_header(o, 18);
        o = msgp::append_uint64(o, (*(&z.total)) as u64);
        o = msgp::append_uint64(o, (*(&z.free)) as u64);
        o = msgp::append_uint64(o, (*(&z.used)) as u64);
        o = msgp::append_uint64(o, (*(&z.used_inodes)) as u64);
        o = msgp::append_uint64(o, (*(&z.free_inodes)) as u64);
        o = msgp::append_uint32(o, (*(&z.major)) as u32);
        o = msgp::append_uint32(o, (*(&z.minor)) as u32);
        o = msgp::append_uint64(o, (*(&z.nr_requests)) as u64);
        o = msgp::append_string(o, &z.fs_type);
        o = msgp::append_bool(o, *(&z.root_disk));
        o = msgp::append_bool(o, *(&z.healing));
        o = msgp::append_bool(o, *(&z.scanning));
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, &z.mount_path);
        o = msgp::append_string(o, &z.id);
        o = msgp::append_bool(o, *(&z.rotational));
        o = msgp::wrap(z.metrics.marshal_msg(o), &[])?;
        o = msgp::append_string(o, &z.error);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
        if zb0001 != 18 {
            return Err(Error::new(msgp::ArrayError { wanted: 18, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Total"])?;
        z.total = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Free"])?;
        z.free = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Used"])?;
        z.used = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["UsedInodes"])?;
        z.used_inodes = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["FreeInodes"])?;
        z.free_inodes = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bytes), &["Major"])?;
        z.major = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bytes), &["Minor"])?;
        z.minor = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["NRRequests"])?;
        z.nr_requests = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FSType"])?;
        z.fs_type = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["RootDisk"])?;
        z.root_disk = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Healing"])?;
        z.healing = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Scanning"])?;
        z.scanning = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
        z.endpoint = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["MountPath"])?;
        z.mount_path = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ID"])?;
        z.id = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Rotational"])?;
        z.rotational = v;
        bytes = r;
        bytes = msgp::wrap(z.metrics.unmarshal_msg(bytes), &["Metrics"])?;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Error"])?;
        z.error = v.into();
        bytes = r;
        Ok(bytes)
    }
}

impl DiskInfoOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "m");
        o = msgp::append_bool(o, *(&z.metrics));
        o = msgp::append_string(o, "np");
        o = msgp::append_bool(o, *(&z.no_op));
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "m" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Metrics"])?;
                    z.metrics = v;
                    bytes = r;
                }
                "np" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["NoOp"])?;
                    z.no_op = v;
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

impl DiskMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "LastMinute");
        o = msgp::append_map_header(o, z.last_minute.len() as u32);
        for (zv1, zv2) in z.last_minute.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "APICalls");
        o = msgp::append_map_header(o, z.api_calls.len() as u32);
        for (zv3, zv4) in z.api_calls.iter() {
            o = msgp::append_string(o, zv3);
            o = msgp::append_uint64(o, (*zv4) as u64);
        }
        o = msgp::append_string(o, "TotalWaiting");
        o = msgp::append_uint32(o, (*(&z.total_waiting)) as u32);
        o = msgp::append_string(o, "TotalErrorsAvailability");
        o = msgp::append_uint64(o, (*(&z.total_errors_availability)) as u64);
        o = msgp::append_string(o, "TotalErrorsTimeout");
        o = msgp::append_uint64(o, (*(&z.total_errors_timeout)) as u64);
        o = msgp::append_string(o, "TotalWrites");
        o = msgp::append_uint64(o, (*(&z.total_writes)) as u64);
        o = msgp::append_string(o, "TotalDeletes");
        o = msgp::append_uint64(o, (*(&z.total_deletes)) as u64);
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
                "LastMinute" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["LastMinute"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.last_minute);
                        zv7.clear();
                        for _ in 0..n {
                            let mut zv5 = msgp::KeyDefault::key_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["LastMinute"])?;
                            zv5 = v.into();
                            bytes = r;
                            let mut zv6 = msgp::ValDefault::val_default(&zv7);
                            bytes = msgp::wrap(zv6.unmarshal_msg(bytes), &["LastMinute"])?;
                            zv7.insert(zv5, zv6);
                        }
                        z.last_minute = zv7;
                    }
                }
                "APICalls" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["APICalls"])?;
                        bytes = r;
                        let mut zv10 = std::mem::take(&mut z.api_calls);
                        zv10.clear();
                        for _ in 0..n {
                            let mut zv8 = msgp::KeyDefault::key_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["APICalls"])?;
                            zv8 = v.into();
                            bytes = r;
                            let mut zv9 = msgp::ValDefault::val_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["APICalls"])?;
                            zv9 = v as _;
                            bytes = r;
                            zv10.insert(zv8, zv9);
                        }
                        z.api_calls = zv10;
                    }
                }
                "TotalWaiting" => {
                    let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bytes), &["TotalWaiting"])?;
                    z.total_waiting = v as _;
                    bytes = r;
                }
                "TotalErrorsAvailability" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["TotalErrorsAvailability"])?;
                    z.total_errors_availability = v as _;
                    bytes = r;
                }
                "TotalErrorsTimeout" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["TotalErrorsTimeout"])?;
                    z.total_errors_timeout = v as _;
                    bytes = r;
                }
                "TotalWrites" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["TotalWrites"])?;
                    z.total_writes = v as _;
                    bytes = r;
                }
                "TotalDeletes" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["TotalDeletes"])?;
                    z.total_deletes = v as _;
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

impl FileInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_array_header(o, 28);
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_bool(o, *(&z.is_latest));
        o = msgp::append_bool(o, *(&z.deleted));
        o = msgp::append_string(o, &z.transition_status);
        o = msgp::append_string(o, &z.transitioned_obj_name);
        o = msgp::append_string(o, &z.transition_tier);
        o = msgp::append_string(o, &z.transition_version_id);
        o = msgp::append_bool(o, *(&z.expire_restored));
        o = msgp::append_string(o, &z.data_dir);
        o = msgp::append_bool(o, *(&z.xlv1));
        o = msgp::append_go_time(o, (*(&z.mod_time)).clone());
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_uint32(o, (*(&z.mode)) as u32);
        o = msgp::append_uint64(o, (*(&z.written_by_version)) as u64);
        o = msgp::append_map_header(o, z.metadata.len() as u32);
        for (zv1, zv2) in z.metadata.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::append_string(o, zv2);
        }
        o = msgp::append_array_header(o, z.parts.len() as u32);
        for zv3 in z.parts.iter() {
            o = msgp::wrap(zv3.marshal_msg(o), &[])?;
        }
        o = msgp::wrap(z.erasure.marshal_msg(o), &[])?;
        o = msgp::append_bool(o, *(&z.mark_deleted));
        o = msgp::wrap(z.replication_state.marshal_msg(o), &[])?;
        match z.data.as_ref() {
            None => {
            o = msgp::append_nil(o);
            }
            Some(zv4) => {
            o = msgp::append_bytes(o, &zv4[..]);
            }
        }
        o = msgp::append_int(o, (*(&z.num_versions)) as i64);
        o = msgp::append_go_time(o, (*(&z.successor_mod_time)).clone());
        o = msgp::append_bool(o, *(&z.fresh));
        o = msgp::append_int(o, (*(&z.idx)) as i64);
        match z.checksum.as_ref() {
            None => {
            o = msgp::append_nil(o);
            }
            Some(zv5) => {
            o = msgp::append_bytes(o, &zv5[..]);
            }
        }
        o = msgp::append_bool(o, *(&z.versioned));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
        if zb0001 != 28 {
            return Err(Error::new(msgp::ArrayError { wanted: 28, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
        z.volume = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
        z.name = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionID"])?;
        z.version_id = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsLatest"])?;
        z.is_latest = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Deleted"])?;
        z.deleted = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TransitionStatus"])?;
        z.transition_status = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TransitionedObjName"])?;
        z.transitioned_obj_name = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TransitionTier"])?;
        z.transition_tier = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TransitionVersionID"])?;
        z.transition_version_id = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["ExpireRestored"])?;
        z.expire_restored = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DataDir"])?;
        z.data_dir = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["XLV1"])?;
        z.xlv1 = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ModTime"])?;
        z.mod_time = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        z.size = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bytes), &["Mode"])?;
        z.mode = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["WrittenByVersion"])?;
        z.written_by_version = v as _;
        bytes = r;
        {
            let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Metadata"])?;
            bytes = r;
            let mut zv8 = std::mem::take(&mut z.metadata);
            zv8.clear();
            for _ in 0..n {
                let mut zv6 = msgp::KeyDefault::key_default(&zv8);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Metadata"])?;
                zv6 = v.into();
                bytes = r;
                let mut zv7 = msgp::ValDefault::val_default(&zv8);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Metadata"])?;
                zv7 = v.into();
                bytes = r;
                zv8.insert(zv6, zv7);
            }
            z.metadata = zv8;
        }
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
        bytes = msgp::wrap(z.erasure.unmarshal_msg(bytes), &["Erasure"])?;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["MarkDeleted"])?;
        z.mark_deleted = v;
        bytes = r;
        bytes = msgp::wrap(z.replication_state.unmarshal_msg(bytes), &["ReplicationState"])?;
        if msgp::is_nil(bytes) {
            bytes = &bytes[1..];
            z.data = None;
        } else {
            let mut zv12 = msgp::opt_default(&z.data);
            let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Data"])?;
            zv12 = v;
            bytes = r;
            z.data = Some(zv12);
        }
        let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["NumVersions"])?;
        z.num_versions = v as _;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["SuccessorModTime"])?;
        z.successor_mod_time = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Fresh"])?;
        z.fresh = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Idx"])?;
        z.idx = v as _;
        bytes = r;
        if msgp::is_nil(bytes) {
            bytes = &bytes[1..];
            z.checksum = None;
        } else {
            let mut zv13 = msgp::opt_default(&z.checksum);
            let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Checksum"])?;
            zv13 = v;
            bytes = r;
            z.checksum = Some(zv13);
        }
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Versioned"])?;
        z.versioned = v;
        bytes = r;
        Ok(bytes)
    }
}

impl FileInfoVersions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_array_header(o, 5);
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, &z.name);
        o = msgp::append_go_time(o, (*(&z.latest_mod_time)).clone());
        o = msgp::append_array_header(o, z.versions.len() as u32);
        for zv1 in z.versions.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_array_header(o, z.free_versions.len() as u32);
        for zv2 in z.free_versions.iter() {
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
        if zb0001 != 5 {
            return Err(Error::new(msgp::ArrayError { wanted: 5, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
        z.volume = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
        z.name = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LatestModTime"])?;
        z.latest_mod_time = v;
        bytes = r;
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Versions"])?;
            bytes = r;
            let mut zv4 = std::mem::take(&mut z.versions);
            zv4.clear();
            for zv5 in 0..n {
                let mut zv3 = msgp::vec_default(&zv4);
                bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Versions", &zv5.to_string()])?;
                zv4.push(zv3);
            }
            z.versions = zv4;
        }
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["FreeVersions"])?;
            bytes = r;
            let mut zv7 = std::mem::take(&mut z.free_versions);
            zv7.clear();
            for zv8 in 0..n {
                let mut zv6 = msgp::vec_default(&zv7);
                bytes = msgp::wrap(zv6.unmarshal_msg(bytes), &["FreeVersions", &zv8.to_string()])?;
                zv7.push(zv6);
            }
            z.free_versions = zv7;
        }
        Ok(bytes)
    }
}

impl FilesInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Files");
        o = msgp::append_array_header(o, z.files.len() as u32);
        for zv1 in z.files.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "IsTruncated");
        o = msgp::append_bool(o, *(&z.is_truncated));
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
                "Files" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Files"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.files);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Files", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.files = zv3;
                    }
                }
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["IsTruncated"])?;
                    z.is_truncated = v;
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

impl ListDirResult {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "e");
        o = msgp::append_array_header(o, z.entries.len() as u32);
        for zv1 in z.entries.iter() {
            o = msgp::append_string(o, zv1);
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
                "e" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Entries"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.entries);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Entries", &zv4.to_string()])?;
                            zv2 = v.into();
                            bytes = r;
                            zv3.push(zv2);
                        }
                        z.entries = zv3;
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

impl LocalDiskIDs {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "i");
        o = msgp::append_array_header(o, z.i_ds.len() as u32);
        for zv1 in z.i_ds.iter() {
            o = msgp::append_string(o, zv1);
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
                "i" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["IDs"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.i_ds);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["IDs", &zv4.to_string()])?;
                            zv2 = v.into();
                            bytes = r;
                            zv3.push(zv2);
                        }
                        z.i_ds = zv3;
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

impl MetadataHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "v");
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, "ov");
        o = msgp::append_string(o, &z.orig_volume);
        o = msgp::append_string(o, "fp");
        o = msgp::append_string(o, &z.file_path);
        o = msgp::append_string(o, "uo");
        o = msgp::wrap(z.update_opts.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "fi");
        o = msgp::wrap(z.fi.marshal_msg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
                    z.volume = v.into();
                    bytes = r;
                }
                "ov" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["OrigVolume"])?;
                    z.orig_volume = v.into();
                    bytes = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FilePath"])?;
                    z.file_path = v.into();
                    bytes = r;
                }
                "uo" => {
                    bytes = msgp::wrap(z.update_opts.unmarshal_msg(bytes), &["UpdateOpts"])?;
                }
                "fi" => {
                    bytes = msgp::wrap(z.fi.unmarshal_msg(bytes), &["FI"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RawFileInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "b");
        match z.buf.as_ref() {
            None => {
            o = msgp::append_nil(o);
            }
            Some(zv1) => {
            o = msgp::append_bytes(o, &zv1[..]);
            }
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
                "b" => {
                    if msgp::is_nil(bytes) {
                        bytes = &bytes[1..];
                        z.buf = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.buf);
                        let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Buf"])?;
                        zv2 = v;
                        bytes = r;
                        z.buf = Some(zv2);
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

impl ReadAllHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "v");
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, "fp");
        o = msgp::append_string(o, &z.file_path);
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
                    z.volume = v.into();
                    bytes = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FilePath"])?;
                    z.file_path = v.into();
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

impl ReadPartsReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "p");
        o = msgp::append_array_header(o, z.paths.len() as u32);
        for zv1 in z.paths.iter() {
            o = msgp::append_string(o, zv1);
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
                "p" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Paths"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.paths);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Paths", &zv4.to_string()])?;
                            zv2 = v.into();
                            bytes = r;
                            zv3.push(zv2);
                        }
                        z.paths = zv3;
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

impl ReadPartsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "is");
        o = msgp::append_array_header(o, z.infos.len() as u32);
        for zv1 in z.infos.iter() {
            match zv1.as_ref() {
                None => { o = msgp::append_nil(o); }
                Some(zv2) => {
                o = msgp::wrap(zv2.marshal_msg(o), &[])?;
                }
            }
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
                "is" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Infos"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.infos);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            if msgp::is_nil(bytes) {
                                bytes = msgp::read_nil_bytes(bytes)?;
                                zv3 = None;
                            } else {
                                let mut zv6 = msgp::opt_box_default(&zv3);
                                bytes = msgp::wrap(zv6.unmarshal_msg(bytes), &["Infos", &zv5.to_string()])?;
                                zv3 = Some(Box::new(zv6));
                            }
                            zv4.push(zv3);
                        }
                        z.infos = zv4;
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

impl RenameDataHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "sv");
        o = msgp::append_string(o, &z.src_volume);
        o = msgp::append_string(o, "sp");
        o = msgp::append_string(o, &z.src_path);
        o = msgp::append_string(o, "dv");
        o = msgp::append_string(o, &z.dst_volume);
        o = msgp::append_string(o, "dp");
        o = msgp::append_string(o, &z.dst_path);
        o = msgp::append_string(o, "fi");
        o = msgp::wrap(z.fi.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "ro");
        o = msgp::wrap(z.opts.marshal_msg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "sv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SrcVolume"])?;
                    z.src_volume = v.into();
                    bytes = r;
                }
                "sp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SrcPath"])?;
                    z.src_path = v.into();
                    bytes = r;
                }
                "dv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DstVolume"])?;
                    z.dst_volume = v.into();
                    bytes = r;
                }
                "dp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DstPath"])?;
                    z.dst_path = v.into();
                    bytes = r;
                }
                "fi" => {
                    bytes = msgp::wrap(z.fi.unmarshal_msg(bytes), &["FI"])?;
                }
                "ro" => {
                    bytes = msgp::wrap(z.opts.unmarshal_msg(bytes), &["Opts"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RenameDataInlineHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "p");
        o = msgp::wrap(z.rename_data_handler_params.marshal_msg(o), &[])?;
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
                "p" => {
                    bytes = msgp::wrap(z.rename_data_handler_params.unmarshal_msg(bytes), &["RenameDataHandlerParams"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RenameDataResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "s");
        o = msgp::append_bytes(o, &(&z.sign)[..]);
        o = msgp::append_string(o, "od");
        o = msgp::append_string(o, &z.old_data_dir);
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
                "s" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Sign"])?;
                    z.sign = v;
                    bytes = r;
                }
                "od" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["OldDataDir"])?;
                    z.old_data_dir = v.into();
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

impl RenameFileHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "sv");
        o = msgp::append_string(o, &z.src_volume);
        o = msgp::append_string(o, "sp");
        o = msgp::append_string(o, &z.src_file_path);
        o = msgp::append_string(o, "dv");
        o = msgp::append_string(o, &z.dst_volume);
        o = msgp::append_string(o, "dp");
        o = msgp::append_string(o, &z.dst_file_path);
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "sv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SrcVolume"])?;
                    z.src_volume = v.into();
                    bytes = r;
                }
                "sp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SrcFilePath"])?;
                    z.src_file_path = v.into();
                    bytes = r;
                }
                "dv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DstVolume"])?;
                    z.dst_volume = v.into();
                    bytes = r;
                }
                "dp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DstFilePath"])?;
                    z.dst_file_path = v.into();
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

impl RenameOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "BaseOptions");
        o = msgp::wrap(z.base_options.marshal_msg(o), &[])?;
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
                "BaseOptions" => {
                    bytes = msgp::wrap(z.base_options.unmarshal_msg(bytes), &["BaseOptions"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RenamePartHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "sv");
        o = msgp::append_string(o, &z.src_volume);
        o = msgp::append_string(o, "sp");
        o = msgp::append_string(o, &z.src_file_path);
        o = msgp::append_string(o, "dv");
        o = msgp::append_string(o, &z.dst_volume);
        o = msgp::append_string(o, "dp");
        o = msgp::append_string(o, &z.dst_file_path);
        o = msgp::append_string(o, "m");
        o = msgp::append_bytes(o, &(&z.meta)[..]);
        o = msgp::append_string(o, "kp");
        o = msgp::append_string(o, &z.skip_parent);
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "sv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SrcVolume"])?;
                    z.src_volume = v.into();
                    bytes = r;
                }
                "sp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SrcFilePath"])?;
                    z.src_file_path = v.into();
                    bytes = r;
                }
                "dv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DstVolume"])?;
                    z.dst_volume = v.into();
                    bytes = r;
                }
                "dp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DstFilePath"])?;
                    z.dst_file_path = v.into();
                    bytes = r;
                }
                "m" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Meta"])?;
                    z.meta = v;
                    bytes = r;
                }
                "kp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SkipParent"])?;
                    z.skip_parent = v.into();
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

impl UpdateMetadataOpts {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "np");
        o = msgp::append_bool(o, *(&z.no_persistence));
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
                "np" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["NoPersistence"])?;
                    z.no_persistence = v;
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

impl VolInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_array_header(o, 3);
        o = msgp::append_string(o, &z.name);
        o = msgp::append_go_time(o, (*(&z.created)).clone());
        o = msgp::append_go_time(o, (*(&z.deleted)).clone());
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
        if zb0001 != 3 {
            return Err(Error::new(msgp::ArrayError { wanted: 3, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
        z.name = v.into();
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Created"])?;
        z.created = v;
        bytes = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Deleted"])?;
        z.deleted = v;
        bytes = r;
        Ok(bytes)
    }
}

impl WriteAllHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "v");
        o = msgp::append_string(o, &z.volume);
        o = msgp::append_string(o, "fp");
        o = msgp::append_string(o, &z.file_path);
        o = msgp::append_string(o, "b");
        o = msgp::append_bytes(o, &(&z.buf)[..]);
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Volume"])?;
                    z.volume = v.into();
                    bytes = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FilePath"])?;
                    z.file_path = v.into();
                    bytes = r;
                }
                "b" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Buf"])?;
                    z.buf = v;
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

// MANUAL(msgp_gen): VolsInfo: named slice type []VolInfo (needs a manual codec)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): VolsInfo is a Go slice type ([]VolInfo); the Rust alias of Vec<VolInfo> cannot carry methods, so
// the codec is a pair of free functions. Every element is a tuple (array of 3): Name, Created, Deleted.
pub fn vols_info_marshal_msg(vols_info: &VolsInfo, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let mut o = bytes;
    o = msgp::append_array_header(o, vols_info.len() as u32);
    for v in vols_info.iter() {
        // array header, size 3
        o.push(0x93);
        o = msgp::append_string(o, &v.name);
        o = msgp::append_go_time(o, v.created);
        o = msgp::append_go_time(o, v.deleted);
    }
    Ok(o)
}

pub fn vols_info_unmarshal_msg<'a>(vols_info: &mut VolsInfo, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
    // every element takes at least one byte: a length larger than the input is a truncated message
    if n as usize > bytes.len() {
        return Err(msgp::err_short_bytes());
    }
    vols_info.clear();
    for i in 0..n {
        let (size, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[&i.to_string()])?;
        if size != 3 {
            return Err(Error::new(msgp::ArrayError { wanted: 3, got: size }));
        }
        let mut v = VolInfo::default();
        let (name, r) = msgp::wrap(msgp::read_string_bytes(r), &[&i.to_string(), "Name"])?;
        v.name = name;
        let (c, r) = msgp::wrap(msgp::read_go_time_bytes(r), &[&i.to_string(), "Created"])?;
        v.created = c;
        let (d, r) = msgp::wrap(msgp::read_go_time_bytes(r), &[&i.to_string(), "Deleted"])?;
        v.deleted = d;
        bytes = r;
        vols_info.push(v);
    }
    Ok(bytes)
}
