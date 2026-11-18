//! PORT OF go-src/cmd/last-minute_gen.go, go-src/cmd/storage-datatypes_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;

impl BaseOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let _z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 0);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let _z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl CheckPartsHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
                    z.volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FilePath"])?;
                    z.file_path = v.into();
                    bts = r;
                }
                "fi" => {
                    bts = msgp::wrap(z.fi.unmarshal_msg(bts), &["FI"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl CheckPartsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "r");
        o = msgp::append_array_header(o, z.results.len() as u32);
        for zv1 in z.results.iter() {
            o = msgp::append_int(o, (*zv1) as i64);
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
                "r" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Results"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.results);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Results", &zv4.to_string()])?;
                            zv2 = v as _;
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.results = zv3;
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

impl DeleteBulkReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "p");
        o = msgp::append_array_header(o, z.paths.len() as u32);
        for zv1 in z.paths.iter() {
            o = msgp::append_string(o, zv1);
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
                "p" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Paths"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.paths);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Paths", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.paths = zv3;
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

impl DeleteFileHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
                    z.volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FilePath"])?;
                    z.file_path = v.into();
                    bts = r;
                }
                "do" => {
                    bts = msgp::wrap(z.opts.unmarshal_msg(bts), &["Opts"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl DeleteOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        let mut zb0001_mask: u32 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "BaseOptions" => {
                    bts = msgp::wrap(z.base_options.unmarshal_msg(bts), &["BaseOptions"])?;
                }
                "r" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Recursive"])?;
                    z.recursive = v;
                    bts = r;
                }
                "i" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Immediate"])?;
                    z.immediate = v;
                    bts = r;
                }
                "u" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["UndoWrite"])?;
                    z.undo_write = v;
                    bts = r;
                }
                "o" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["OldDataDir"])?;
                    z.old_data_dir = v.into();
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
            z.old_data_dir = Default::default();
        }
        Ok(bts)
    }
}

impl DeleteVersionHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
                    z.volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FilePath"])?;
                    z.file_path = v.into();
                    bts = r;
                }
                "fdm" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["ForceDelMarker"])?;
                    z.force_del_marker = v;
                    bts = r;
                }
                "do" => {
                    bts = msgp::wrap(z.opts.unmarshal_msg(bts), &["Opts"])?;
                }
                "fi" => {
                    bts = msgp::wrap(z.fi.unmarshal_msg(bts), &["FI"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl DeleteVersionsErrsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "e");
        o = msgp::append_array_header(o, z.errs.len() as u32);
        for zv1 in z.errs.iter() {
            o = msgp::append_string(o, zv1);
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
                "e" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Errs"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.errs);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Errs", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.errs = zv3;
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

impl DiskInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::wrap(msgp::read_array_header_bytes(bts), &[])?;
        if zb0001 != 18 {
            return Err(Error::new(msgp::ArrayError { wanted: 18, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["Total"])?;
        z.total = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["Free"])?;
        z.free = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["Used"])?;
        z.used = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["UsedInodes"])?;
        z.used_inodes = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["FreeInodes"])?;
        z.free_inodes = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bts), &["Major"])?;
        z.major = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bts), &["Minor"])?;
        z.minor = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["NRRequests"])?;
        z.nr_requests = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FSType"])?;
        z.fs_type = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["RootDisk"])?;
        z.root_disk = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Healing"])?;
        z.healing = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Scanning"])?;
        z.scanning = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Endpoint"])?;
        z.endpoint = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["MountPath"])?;
        z.mount_path = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ID"])?;
        z.id = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Rotational"])?;
        z.rotational = v;
        bts = r;
        bts = msgp::wrap(z.metrics.unmarshal_msg(bts), &["Metrics"])?;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Error"])?;
        z.error = v.into();
        bts = r;
        Ok(bts)
    }
}

impl DiskInfoOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "m" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Metrics"])?;
                    z.metrics = v;
                    bts = r;
                }
                "np" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["NoOp"])?;
                    z.no_op = v;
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

impl DiskMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "LastMinute" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["LastMinute"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.last_minute);
                        zv7.clear();
                        for _ in 0..n {
                            let mut zv5 = msgp::KeyDefault::key_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["LastMinute"])?;
                            zv5 = v.into();
                            bts = r;
                            let mut zv6 = msgp::ValDefault::val_default(&zv7);
                            bts = msgp::wrap(zv6.unmarshal_msg(bts), &["LastMinute"])?;
                            zv7.insert(zv5, zv6);
                        }
                        z.last_minute = zv7;
                    }
                }
                "APICalls" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["APICalls"])?;
                        bts = r;
                        let mut zv10 = std::mem::take(&mut z.api_calls);
                        zv10.clear();
                        for _ in 0..n {
                            let mut zv8 = msgp::KeyDefault::key_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["APICalls"])?;
                            zv8 = v.into();
                            bts = r;
                            let mut zv9 = msgp::ValDefault::val_default(&zv10);
                            let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["APICalls"])?;
                            zv9 = v as _;
                            bts = r;
                            zv10.insert(zv8, zv9);
                        }
                        z.api_calls = zv10;
                    }
                }
                "TotalWaiting" => {
                    let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bts), &["TotalWaiting"])?;
                    z.total_waiting = v as _;
                    bts = r;
                }
                "TotalErrorsAvailability" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["TotalErrorsAvailability"])?;
                    z.total_errors_availability = v as _;
                    bts = r;
                }
                "TotalErrorsTimeout" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["TotalErrorsTimeout"])?;
                    z.total_errors_timeout = v as _;
                    bts = r;
                }
                "TotalWrites" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["TotalWrites"])?;
                    z.total_writes = v as _;
                    bts = r;
                }
                "TotalDeletes" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["TotalDeletes"])?;
                    z.total_deletes = v as _;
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

impl FileInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::wrap(msgp::read_array_header_bytes(bts), &[])?;
        if zb0001 != 28 {
            return Err(Error::new(msgp::ArrayError { wanted: 28, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
        z.volume = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
        z.name = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionID"])?;
        z.version_id = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsLatest"])?;
        z.is_latest = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Deleted"])?;
        z.deleted = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TransitionStatus"])?;
        z.transition_status = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TransitionedObjName"])?;
        z.transitioned_obj_name = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TransitionTier"])?;
        z.transition_tier = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TransitionVersionID"])?;
        z.transition_version_id = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["ExpireRestored"])?;
        z.expire_restored = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DataDir"])?;
        z.data_dir = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["XLV1"])?;
        z.xlv1 = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ModTime"])?;
        z.mod_time = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
        z.size = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint32_bytes(bts), &["Mode"])?;
        z.mode = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["WrittenByVersion"])?;
        z.written_by_version = v as _;
        bts = r;
        {
            let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Metadata"])?;
            bts = r;
            let mut zv8 = std::mem::take(&mut z.metadata);
            zv8.clear();
            for _ in 0..n {
                let mut zv6 = msgp::KeyDefault::key_default(&zv8);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Metadata"])?;
                zv6 = v.into();
                bts = r;
                let mut zv7 = msgp::ValDefault::val_default(&zv8);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Metadata"])?;
                zv7 = v.into();
                bts = r;
                zv8.insert(zv6, zv7);
            }
            z.metadata = zv8;
        }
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
        bts = msgp::wrap(z.erasure.unmarshal_msg(bts), &["Erasure"])?;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["MarkDeleted"])?;
        z.mark_deleted = v;
        bts = r;
        bts = msgp::wrap(z.replication_state.unmarshal_msg(bts), &["ReplicationState"])?;
        if msgp::is_nil(bts) {
            bts = &bts[1..];
            z.data = None;
        } else {
            let mut zv12 = msgp::opt_default(&z.data);
            let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Data"])?;
            zv12 = v;
            bts = r;
            z.data = Some(zv12);
        }
        let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["NumVersions"])?;
        z.num_versions = v as _;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["SuccessorModTime"])?;
        z.successor_mod_time = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Fresh"])?;
        z.fresh = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Idx"])?;
        z.idx = v as _;
        bts = r;
        if msgp::is_nil(bts) {
            bts = &bts[1..];
            z.checksum = None;
        } else {
            let mut zv13 = msgp::opt_default(&z.checksum);
            let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Checksum"])?;
            zv13 = v;
            bts = r;
            z.checksum = Some(zv13);
        }
        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Versioned"])?;
        z.versioned = v;
        bts = r;
        Ok(bts)
    }
}

impl FileInfoVersions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::wrap(msgp::read_array_header_bytes(bts), &[])?;
        if zb0001 != 5 {
            return Err(Error::new(msgp::ArrayError { wanted: 5, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
        z.volume = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
        z.name = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LatestModTime"])?;
        z.latest_mod_time = v;
        bts = r;
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Versions"])?;
            bts = r;
            let mut zv4 = std::mem::take(&mut z.versions);
            zv4.clear();
            for zv5 in 0..n {
                let mut zv3 = msgp::vec_default(&zv4);
                bts = msgp::wrap(zv3.unmarshal_msg(bts), &["Versions", &zv5.to_string()])?;
                zv4.push(zv3);
            }
            z.versions = zv4;
        }
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["FreeVersions"])?;
            bts = r;
            let mut zv7 = std::mem::take(&mut z.free_versions);
            zv7.clear();
            for zv8 in 0..n {
                let mut zv6 = msgp::vec_default(&zv7);
                bts = msgp::wrap(zv6.unmarshal_msg(bts), &["FreeVersions", &zv8.to_string()])?;
                zv7.push(zv6);
            }
            z.free_versions = zv7;
        }
        Ok(bts)
    }
}

impl FilesInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Files" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Files"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.files);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::wrap(zv2.unmarshal_msg(bts), &["Files", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.files = zv3;
                    }
                }
                "IsTruncated" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["IsTruncated"])?;
                    z.is_truncated = v;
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

impl ListDirResult {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "e");
        o = msgp::append_array_header(o, z.entries.len() as u32);
        for zv1 in z.entries.iter() {
            o = msgp::append_string(o, zv1);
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
                "e" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Entries"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.entries);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Entries", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.entries = zv3;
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

impl LocalDiskIDs {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "i");
        o = msgp::append_array_header(o, z.i_ds.len() as u32);
        for zv1 in z.i_ds.iter() {
            o = msgp::append_string(o, zv1);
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
                "i" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["IDs"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.i_ds);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["IDs", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.i_ds = zv3;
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

impl MetadataHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
                    z.volume = v.into();
                    bts = r;
                }
                "ov" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["OrigVolume"])?;
                    z.orig_volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FilePath"])?;
                    z.file_path = v.into();
                    bts = r;
                }
                "uo" => {
                    bts = msgp::wrap(z.update_opts.unmarshal_msg(bts), &["UpdateOpts"])?;
                }
                "fi" => {
                    bts = msgp::wrap(z.fi.unmarshal_msg(bts), &["FI"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RawFileInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "b" => {
                    if msgp::is_nil(bts) {
                        bts = &bts[1..];
                        z.buf = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.buf);
                        let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Buf"])?;
                        zv2 = v;
                        bts = r;
                        z.buf = Some(zv2);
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

impl ReadAllHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
                    z.volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FilePath"])?;
                    z.file_path = v.into();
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

impl ReadPartsReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "p");
        o = msgp::append_array_header(o, z.paths.len() as u32);
        for zv1 in z.paths.iter() {
            o = msgp::append_string(o, zv1);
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
                "p" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Paths"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.paths);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Paths", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.paths = zv3;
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

impl ReadPartsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "is" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Infos"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.infos);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            if msgp::is_nil(bts) {
                                bts = msgp::read_nil_bytes(bts)?;
                                zv3 = None;
                            } else {
                                let mut zv6 = msgp::opt_box_default(&zv3);
                                bts = msgp::wrap(zv6.unmarshal_msg(bts), &["Infos", &zv5.to_string()])?;
                                zv3 = Some(Box::new(zv6));
                            }
                            zv4.push(zv3);
                        }
                        z.infos = zv4;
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

impl RenameDataHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "sv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SrcVolume"])?;
                    z.src_volume = v.into();
                    bts = r;
                }
                "sp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SrcPath"])?;
                    z.src_path = v.into();
                    bts = r;
                }
                "dv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DstVolume"])?;
                    z.dst_volume = v.into();
                    bts = r;
                }
                "dp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DstPath"])?;
                    z.dst_path = v.into();
                    bts = r;
                }
                "fi" => {
                    bts = msgp::wrap(z.fi.unmarshal_msg(bts), &["FI"])?;
                }
                "ro" => {
                    bts = msgp::wrap(z.opts.unmarshal_msg(bts), &["Opts"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RenameDataInlineHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "p");
        o = msgp::wrap(z.rename_data_handler_params.marshal_msg(o), &[])?;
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
                "p" => {
                    bts = msgp::wrap(z.rename_data_handler_params.unmarshal_msg(bts), &["RenameDataHandlerParams"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RenameDataResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "s");
        o = msgp::append_bytes(o, &(&z.sign)[..]);
        o = msgp::append_string(o, "od");
        o = msgp::append_string(o, &z.old_data_dir);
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
                "s" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Sign"])?;
                    z.sign = v;
                    bts = r;
                }
                "od" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["OldDataDir"])?;
                    z.old_data_dir = v.into();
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

impl RenameFileHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "sv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SrcVolume"])?;
                    z.src_volume = v.into();
                    bts = r;
                }
                "sp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SrcFilePath"])?;
                    z.src_file_path = v.into();
                    bts = r;
                }
                "dv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DstVolume"])?;
                    z.dst_volume = v.into();
                    bts = r;
                }
                "dp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DstFilePath"])?;
                    z.dst_file_path = v.into();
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

impl RenameOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "BaseOptions");
        o = msgp::wrap(z.base_options.marshal_msg(o), &[])?;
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
                "BaseOptions" => {
                    bts = msgp::wrap(z.base_options.unmarshal_msg(bts), &["BaseOptions"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RenamePartHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "sv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SrcVolume"])?;
                    z.src_volume = v.into();
                    bts = r;
                }
                "sp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SrcFilePath"])?;
                    z.src_file_path = v.into();
                    bts = r;
                }
                "dv" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DstVolume"])?;
                    z.dst_volume = v.into();
                    bts = r;
                }
                "dp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DstFilePath"])?;
                    z.dst_file_path = v.into();
                    bts = r;
                }
                "m" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Meta"])?;
                    z.meta = v;
                    bts = r;
                }
                "kp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SkipParent"])?;
                    z.skip_parent = v.into();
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

impl UpdateMetadataOpts {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "np");
        o = msgp::append_bool(o, *(&z.no_persistence));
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
                "np" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["NoPersistence"])?;
                    z.no_persistence = v;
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

impl VolInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_array_header(o, 3);
        o = msgp::append_string(o, &z.name);
        o = msgp::append_go_time(o, (*(&z.created)).clone());
        o = msgp::append_go_time(o, (*(&z.deleted)).clone());
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::wrap(msgp::read_array_header_bytes(bts), &[])?;
        if zb0001 != 3 {
            return Err(Error::new(msgp::ArrayError { wanted: 3, got: zb0001 }));
        }
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
        z.name = v.into();
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Created"])?;
        z.created = v;
        bts = r;
        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Deleted"])?;
        z.deleted = v;
        bts = r;
        Ok(bts)
    }
}

impl WriteAllHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DiskID"])?;
                    z.disk_id = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Volume"])?;
                    z.volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FilePath"])?;
                    z.file_path = v.into();
                    bts = r;
                }
                "b" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Buf"])?;
                    z.buf = v;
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

// MANUAL(msgp_gen): VolsInfo: named slice type []VolInfo (needs a manual codec)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): VolsInfo is a Go slice type ([]VolInfo); the Rust alias of Vec<VolInfo> cannot carry methods, so
// the codec is a pair of free functions. Every element is a tuple (array of 3): Name, Created, Deleted.
pub fn vols_info_marshal_msg(z: &VolsInfo, b: Vec<u8>) -> Result<Vec<u8>> {
    let mut o = b;
    o = msgp::append_array_header(o, z.len() as u32);
    for v in z.iter() {
        // array header, size 3
        o.push(0x93);
        o = msgp::append_string(o, &v.name);
        o = msgp::append_go_time(o, v.created);
        o = msgp::append_go_time(o, v.deleted);
    }
    Ok(o)
}

pub fn vols_info_unmarshal_msg<'a>(z: &mut VolsInfo, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bts) = msgp::wrap(msgp::read_array_header_bytes(bts), &[])?;
    // every element takes at least one byte: a length larger than the input is a truncated message
    if n as usize > bts.len() {
        return Err(msgp::err_short_bytes());
    }
    z.clear();
    for i in 0..n {
        let (sz, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &[&i.to_string()])?;
        if sz != 3 {
            return Err(Error::new(msgp::ArrayError { wanted: 3, got: sz }));
        }
        let mut v = VolInfo::default();
        let (name, r) = msgp::wrap(msgp::read_string_bytes(r), &[&i.to_string(), "Name"])?;
        v.name = name;
        let (c, r) = msgp::wrap(msgp::read_go_time_bytes(r), &[&i.to_string(), "Created"])?;
        v.created = c;
        let (d, r) = msgp::wrap(msgp::read_go_time_bytes(r), &[&i.to_string(), "Deleted"])?;
        v.deleted = d;
        bts = r;
        z.push(v);
    }
    Ok(bts)
}
