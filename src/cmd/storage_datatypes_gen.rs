//! PORT OF go-src/cmd/last-minute_gen.go, go-src/cmd/storage-datatypes_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl AccElem {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Total");
        o = msgp::AppendInt64(o, (*(&z.Total)) as i64);
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "N");
        o = msgp::AppendInt64(o, (*(&z.N)) as i64);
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
                "Total" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Total"])?;
                    z.Total = v as _;
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "N" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["N"])?;
                    z.N = v as _;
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

impl LastMinuteHistogram {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, (&self.0).len() as u32);
        for zv1 in (&self.0).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["LastMinuteHistogram"])?;
            bts = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { Wanted: self.0.len() as u32, Got: n }));
            }
            for zv2 in 0..n {
                bts = msgp::Wrap(self.0[zv2 as usize].UnmarshalMsg(bts), &["LastMinuteHistogram", &zv2.to_string()])?;
            }
        }
        Ok(bts)
    }
}

impl lastMinuteLatency {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Totals");
        o = msgp::AppendArrayHeader(o, (&z.Totals).len() as u32);
        for zv1 in (&z.Totals).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "LastSec");
        o = msgp::AppendInt64(o, (*(&z.LastSec)) as i64);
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
                "Totals" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Totals"])?;
                        bts = r;
                        if n as usize != z.Totals.len() {
                            return Err(Error::new(msgp::ArrayError { Wanted: z.Totals.len() as u32, Got: n }));
                        }
                        for zv2 in 0..n {
                            bts = msgp::Wrap(z.Totals[zv2 as usize].UnmarshalMsg(bts), &["Totals", &zv2.to_string()])?;
                        }
                    }
                }
                "LastSec" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["LastSec"])?;
                    z.LastSec = v as _;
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

impl BaseOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 0);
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
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl CheckPartsHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "v");
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, "fp");
        o = msgp::AppendString(o, (&z.FilePath));
        o = msgp::AppendString(o, "fi");
        o = msgp::Wrap((&z.FI).MarshalMsg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
                    z.Volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilePath"])?;
                    z.FilePath = v.into();
                    bts = r;
                }
                "fi" => {
                    bts = msgp::Wrap(z.FI.UnmarshalMsg(bts), &["FI"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl CheckPartsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "r");
        o = msgp::AppendArrayHeader(o, (&z.Results).len() as u32);
        for zv1 in (&z.Results).iter() {
            o = msgp::AppendInt(o, (*zv1) as i64);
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
                "r" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Results"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Results);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Results", &zv4.to_string()])?;
                            zv2 = v as _;
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.Results = zv3;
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

impl DeleteBulkReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "p");
        o = msgp::AppendArrayHeader(o, (&z.Paths).len() as u32);
        for zv1 in (&z.Paths).iter() {
            o = msgp::AppendString(o, zv1);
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
                "p" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Paths"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Paths);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Paths", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.Paths = zv3;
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

impl DeleteFileHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "v");
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, "fp");
        o = msgp::AppendString(o, (&z.FilePath));
        o = msgp::AppendString(o, "do");
        o = msgp::Wrap((&z.Opts).MarshalMsg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
                    z.Volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilePath"])?;
                    z.FilePath = v.into();
                    bts = r;
                }
                "do" => {
                    bts = msgp::Wrap(z.Opts.UnmarshalMsg(bts), &["Opts"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl DeleteOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        let mut zb0001Len: u32 = 5;
        let omitOldDataDir = z.OldDataDir.is_empty();
        if omitOldDataDir {
            zb0001Len -= 1;
        }
        o = msgp::AppendMapHeader(o, zb0001Len);
        o = msgp::AppendString(o, "BaseOptions");
        o = msgp::Wrap((&z.BaseOptions).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "r");
        o = msgp::AppendBool(o, *(&z.Recursive));
        o = msgp::AppendString(o, "i");
        o = msgp::AppendBool(o, *(&z.Immediate));
        o = msgp::AppendString(o, "u");
        o = msgp::AppendBool(o, *(&z.UndoWrite));
        if !omitOldDataDir {
            o = msgp::AppendString(o, "o");
            o = msgp::AppendString(o, (&z.OldDataDir));
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u32 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "BaseOptions" => {
                    bts = msgp::Wrap(z.BaseOptions.UnmarshalMsg(bts), &["BaseOptions"])?;
                }
                "r" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Recursive"])?;
                    z.Recursive = v;
                    bts = r;
                }
                "i" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Immediate"])?;
                    z.Immediate = v;
                    bts = r;
                }
                "u" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["UndoWrite"])?;
                    z.UndoWrite = v;
                    bts = r;
                }
                "o" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["OldDataDir"])?;
                    z.OldDataDir = v.into();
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
            z.OldDataDir = Default::default();
        }
        Ok(bts)
    }
}

impl DeleteVersionHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "v");
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, "fp");
        o = msgp::AppendString(o, (&z.FilePath));
        o = msgp::AppendString(o, "fdm");
        o = msgp::AppendBool(o, *(&z.ForceDelMarker));
        o = msgp::AppendString(o, "do");
        o = msgp::Wrap((&z.Opts).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "fi");
        o = msgp::Wrap((&z.FI).MarshalMsg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
                    z.Volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilePath"])?;
                    z.FilePath = v.into();
                    bts = r;
                }
                "fdm" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ForceDelMarker"])?;
                    z.ForceDelMarker = v;
                    bts = r;
                }
                "do" => {
                    bts = msgp::Wrap(z.Opts.UnmarshalMsg(bts), &["Opts"])?;
                }
                "fi" => {
                    bts = msgp::Wrap(z.FI.UnmarshalMsg(bts), &["FI"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl DeleteVersionsErrsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "e");
        o = msgp::AppendArrayHeader(o, (&z.Errs).len() as u32);
        for zv1 in (&z.Errs).iter() {
            o = msgp::AppendString(o, zv1);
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
                "e" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Errs"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Errs);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Errs", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.Errs = zv3;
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

impl DiskInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendArrayHeader(o, 18);
        o = msgp::AppendUint64(o, (*(&z.Total)) as u64);
        o = msgp::AppendUint64(o, (*(&z.Free)) as u64);
        o = msgp::AppendUint64(o, (*(&z.Used)) as u64);
        o = msgp::AppendUint64(o, (*(&z.UsedInodes)) as u64);
        o = msgp::AppendUint64(o, (*(&z.FreeInodes)) as u64);
        o = msgp::AppendUint32(o, (*(&z.Major)) as u32);
        o = msgp::AppendUint32(o, (*(&z.Minor)) as u32);
        o = msgp::AppendUint64(o, (*(&z.NRRequests)) as u64);
        o = msgp::AppendString(o, (&z.FSType));
        o = msgp::AppendBool(o, *(&z.RootDisk));
        o = msgp::AppendBool(o, *(&z.Healing));
        o = msgp::AppendBool(o, *(&z.Scanning));
        o = msgp::AppendString(o, (&z.Endpoint));
        o = msgp::AppendString(o, (&z.MountPath));
        o = msgp::AppendString(o, (&z.ID));
        o = msgp::AppendBool(o, *(&z.Rotational));
        o = msgp::Wrap((&z.Metrics).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, (&z.Error));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
        if zb0001 != 18 {
            return Err(Error::new(msgp::ArrayError { Wanted: 18, Got: zb0001 }));
        }
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Total"])?;
        z.Total = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Free"])?;
        z.Free = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Used"])?;
        z.Used = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["UsedInodes"])?;
        z.UsedInodes = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["FreeInodes"])?;
        z.FreeInodes = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["Major"])?;
        z.Major = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["Minor"])?;
        z.Minor = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["NRRequests"])?;
        z.NRRequests = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FSType"])?;
        z.FSType = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["RootDisk"])?;
        z.RootDisk = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Healing"])?;
        z.Healing = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Scanning"])?;
        z.Scanning = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?;
        z.Endpoint = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["MountPath"])?;
        z.MountPath = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ID"])?;
        z.ID = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Rotational"])?;
        z.Rotational = v;
        bts = r;
        bts = msgp::Wrap(z.Metrics.UnmarshalMsg(bts), &["Metrics"])?;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Error"])?;
        z.Error = v.into();
        bts = r;
        Ok(bts)
    }
}

impl DiskInfoOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "m");
        o = msgp::AppendBool(o, *(&z.Metrics));
        o = msgp::AppendString(o, "np");
        o = msgp::AppendBool(o, *(&z.NoOp));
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "m" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Metrics"])?;
                    z.Metrics = v;
                    bts = r;
                }
                "np" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["NoOp"])?;
                    z.NoOp = v;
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

impl DiskMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "LastMinute");
        o = msgp::AppendMapHeader(o, (&z.LastMinute).len() as u32);
        for (zv1, zv2) in (&z.LastMinute).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "APICalls");
        o = msgp::AppendMapHeader(o, (&z.APICalls).len() as u32);
        for (zv3, zv4) in (&z.APICalls).iter() {
            o = msgp::AppendString(o, zv3);
            o = msgp::AppendUint64(o, (*zv4) as u64);
        }
        o = msgp::AppendString(o, "TotalWaiting");
        o = msgp::AppendUint32(o, (*(&z.TotalWaiting)) as u32);
        o = msgp::AppendString(o, "TotalErrorsAvailability");
        o = msgp::AppendUint64(o, (*(&z.TotalErrorsAvailability)) as u64);
        o = msgp::AppendString(o, "TotalErrorsTimeout");
        o = msgp::AppendUint64(o, (*(&z.TotalErrorsTimeout)) as u64);
        o = msgp::AppendString(o, "TotalWrites");
        o = msgp::AppendUint64(o, (*(&z.TotalWrites)) as u64);
        o = msgp::AppendString(o, "TotalDeletes");
        o = msgp::AppendUint64(o, (*(&z.TotalDeletes)) as u64);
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
                "LastMinute" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["LastMinute"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.LastMinute);
                        zv7.clear();
                        for _ in 0..n {
                            let mut zv5 = msgp::KeyDefault::key_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["LastMinute"])?;
                            zv5 = v.into();
                            bts = r;
                            let mut zv6 = msgp::ValDefault::val_default(&zv7);
                            bts = msgp::Wrap(zv6.UnmarshalMsg(bts), &["LastMinute"])?;
                            zv7.insert(zv5, zv6);
                        }
                        z.LastMinute = zv7;
                    }
                }
                "APICalls" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["APICalls"])?;
                        bts = r;
                        let mut zv10 = std::mem::take(&mut z.APICalls);
                        zv10.clear();
                        for _ in 0..n {
                            let mut zv8 = msgp::KeyDefault::key_default(&zv10);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["APICalls"])?;
                            zv8 = v.into();
                            bts = r;
                            let mut zv9 = msgp::ValDefault::val_default(&zv10);
                            let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["APICalls"])?;
                            zv9 = v as _;
                            bts = r;
                            zv10.insert(zv8, zv9);
                        }
                        z.APICalls = zv10;
                    }
                }
                "TotalWaiting" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["TotalWaiting"])?;
                    z.TotalWaiting = v as _;
                    bts = r;
                }
                "TotalErrorsAvailability" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalErrorsAvailability"])?;
                    z.TotalErrorsAvailability = v as _;
                    bts = r;
                }
                "TotalErrorsTimeout" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalErrorsTimeout"])?;
                    z.TotalErrorsTimeout = v as _;
                    bts = r;
                }
                "TotalWrites" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalWrites"])?;
                    z.TotalWrites = v as _;
                    bts = r;
                }
                "TotalDeletes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalDeletes"])?;
                    z.TotalDeletes = v as _;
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

impl FileInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendArrayHeader(o, 28);
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, (&z.VersionID));
        o = msgp::AppendBool(o, *(&z.IsLatest));
        o = msgp::AppendBool(o, *(&z.Deleted));
        o = msgp::AppendString(o, (&z.TransitionStatus));
        o = msgp::AppendString(o, (&z.TransitionedObjName));
        o = msgp::AppendString(o, (&z.TransitionTier));
        o = msgp::AppendString(o, (&z.TransitionVersionID));
        o = msgp::AppendBool(o, *(&z.ExpireRestored));
        o = msgp::AppendString(o, (&z.DataDir));
        o = msgp::AppendBool(o, *(&z.XLV1));
        o = msgp::AppendGoTime(o, (*(&z.ModTime)).clone());
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendUint32(o, (*(&z.Mode)) as u32);
        o = msgp::AppendUint64(o, (*(&z.WrittenByVersion)) as u64);
        o = msgp::AppendMapHeader(o, (&z.Metadata).len() as u32);
        for (zv1, zv2) in (&z.Metadata).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::AppendString(o, zv2);
        }
        o = msgp::AppendArrayHeader(o, (&z.Parts).len() as u32);
        for zv3 in (&z.Parts).iter() {
            o = msgp::Wrap(zv3.MarshalMsg(o), &[])?;
        }
        o = msgp::Wrap((&z.Erasure).MarshalMsg(o), &[])?;
        o = msgp::AppendBool(o, *(&z.MarkDeleted));
        o = msgp::Wrap((&z.ReplicationState).MarshalMsg(o), &[])?;
        match z.Data.as_ref() {
            None => {
            o = msgp::AppendNil(o);
            }
            Some(zv4) => {
            o = msgp::AppendBytes(o, &zv4[..]);
            }
        }
        o = msgp::AppendInt(o, (*(&z.NumVersions)) as i64);
        o = msgp::AppendGoTime(o, (*(&z.SuccessorModTime)).clone());
        o = msgp::AppendBool(o, *(&z.Fresh));
        o = msgp::AppendInt(o, (*(&z.Idx)) as i64);
        match z.Checksum.as_ref() {
            None => {
            o = msgp::AppendNil(o);
            }
            Some(zv5) => {
            o = msgp::AppendBytes(o, &zv5[..]);
            }
        }
        o = msgp::AppendBool(o, *(&z.Versioned));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
        if zb0001 != 28 {
            return Err(Error::new(msgp::ArrayError { Wanted: 28, Got: zb0001 }));
        }
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
        z.Volume = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
        z.Name = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
        z.VersionID = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsLatest"])?;
        z.IsLatest = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Deleted"])?;
        z.Deleted = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TransitionStatus"])?;
        z.TransitionStatus = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TransitionedObjName"])?;
        z.TransitionedObjName = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TransitionTier"])?;
        z.TransitionTier = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TransitionVersionID"])?;
        z.TransitionVersionID = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ExpireRestored"])?;
        z.ExpireRestored = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DataDir"])?;
        z.DataDir = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["XLV1"])?;
        z.XLV1 = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ModTime"])?;
        z.ModTime = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
        z.Size = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["Mode"])?;
        z.Mode = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["WrittenByVersion"])?;
        z.WrittenByVersion = v as _;
        bts = r;
        {
            let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Metadata"])?;
            bts = r;
            let mut zv8 = std::mem::take(&mut z.Metadata);
            zv8.clear();
            for _ in 0..n {
                let mut zv6 = msgp::KeyDefault::key_default(&zv8);
                let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Metadata"])?;
                zv6 = v.into();
                bts = r;
                let mut zv7 = msgp::ValDefault::val_default(&zv8);
                let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Metadata"])?;
                zv7 = v.into();
                bts = r;
                zv8.insert(zv6, zv7);
            }
            z.Metadata = zv8;
        }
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
        bts = msgp::Wrap(z.Erasure.UnmarshalMsg(bts), &["Erasure"])?;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["MarkDeleted"])?;
        z.MarkDeleted = v;
        bts = r;
        bts = msgp::Wrap(z.ReplicationState.UnmarshalMsg(bts), &["ReplicationState"])?;
        if msgp::IsNil(bts) {
            bts = &bts[1..];
            z.Data = None;
        } else {
            let mut zv12 = msgp::opt_default(&z.Data);
            let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Data"])?;
            zv12 = v;
            bts = r;
            z.Data = Some(zv12);
        }
        let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["NumVersions"])?;
        z.NumVersions = v as _;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["SuccessorModTime"])?;
        z.SuccessorModTime = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Fresh"])?;
        z.Fresh = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Idx"])?;
        z.Idx = v as _;
        bts = r;
        if msgp::IsNil(bts) {
            bts = &bts[1..];
            z.Checksum = None;
        } else {
            let mut zv13 = msgp::opt_default(&z.Checksum);
            let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Checksum"])?;
            zv13 = v;
            bts = r;
            z.Checksum = Some(zv13);
        }
        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Versioned"])?;
        z.Versioned = v;
        bts = r;
        Ok(bts)
    }
}

impl FileInfoVersions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendArrayHeader(o, 5);
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendGoTime(o, (*(&z.LatestModTime)).clone());
        o = msgp::AppendArrayHeader(o, (&z.Versions).len() as u32);
        for zv1 in (&z.Versions).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendArrayHeader(o, (&z.FreeVersions).len() as u32);
        for zv2 in (&z.FreeVersions).iter() {
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
        if zb0001 != 5 {
            return Err(Error::new(msgp::ArrayError { Wanted: 5, Got: zb0001 }));
        }
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
        z.Volume = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
        z.Name = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LatestModTime"])?;
        z.LatestModTime = v;
        bts = r;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Versions"])?;
            bts = r;
            let mut zv4 = std::mem::take(&mut z.Versions);
            zv4.clear();
            for zv5 in 0..n {
                let mut zv3 = msgp::vec_default(&zv4);
                bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Versions", &zv5.to_string()])?;
                zv4.push(zv3);
            }
            z.Versions = zv4;
        }
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["FreeVersions"])?;
            bts = r;
            let mut zv7 = std::mem::take(&mut z.FreeVersions);
            zv7.clear();
            for zv8 in 0..n {
                let mut zv6 = msgp::vec_default(&zv7);
                bts = msgp::Wrap(zv6.UnmarshalMsg(bts), &["FreeVersions", &zv8.to_string()])?;
                zv7.push(zv6);
            }
            z.FreeVersions = zv7;
        }
        Ok(bts)
    }
}

impl FilesInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Files");
        o = msgp::AppendArrayHeader(o, (&z.Files).len() as u32);
        for zv1 in (&z.Files).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "IsTruncated");
        o = msgp::AppendBool(o, *(&z.IsTruncated));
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
                "Files" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Files"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Files);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Files", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.Files = zv3;
                    }
                }
                "IsTruncated" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IsTruncated"])?;
                    z.IsTruncated = v;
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

impl ListDirResult {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "e");
        o = msgp::AppendArrayHeader(o, (&z.Entries).len() as u32);
        for zv1 in (&z.Entries).iter() {
            o = msgp::AppendString(o, zv1);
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
                "e" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Entries"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Entries);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Entries", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.Entries = zv3;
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

impl LocalDiskIDs {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "i");
        o = msgp::AppendArrayHeader(o, (&z.IDs).len() as u32);
        for zv1 in (&z.IDs).iter() {
            o = msgp::AppendString(o, zv1);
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
                "i" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["IDs"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.IDs);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["IDs", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.IDs = zv3;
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

impl MetadataHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "v");
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, "ov");
        o = msgp::AppendString(o, (&z.OrigVolume));
        o = msgp::AppendString(o, "fp");
        o = msgp::AppendString(o, (&z.FilePath));
        o = msgp::AppendString(o, "uo");
        o = msgp::Wrap((&z.UpdateOpts).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "fi");
        o = msgp::Wrap((&z.FI).MarshalMsg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
                    z.Volume = v.into();
                    bts = r;
                }
                "ov" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["OrigVolume"])?;
                    z.OrigVolume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilePath"])?;
                    z.FilePath = v.into();
                    bts = r;
                }
                "uo" => {
                    bts = msgp::Wrap(z.UpdateOpts.UnmarshalMsg(bts), &["UpdateOpts"])?;
                }
                "fi" => {
                    bts = msgp::Wrap(z.FI.UnmarshalMsg(bts), &["FI"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RawFileInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "b");
        match z.Buf.as_ref() {
            None => {
            o = msgp::AppendNil(o);
            }
            Some(zv1) => {
            o = msgp::AppendBytes(o, &zv1[..]);
            }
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
                "b" => {
                    if msgp::IsNil(bts) {
                        bts = &bts[1..];
                        z.Buf = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.Buf);
                        let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Buf"])?;
                        zv2 = v;
                        bts = r;
                        z.Buf = Some(zv2);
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

impl ReadAllHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "v");
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, "fp");
        o = msgp::AppendString(o, (&z.FilePath));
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
                    z.Volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilePath"])?;
                    z.FilePath = v.into();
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

impl ReadPartsReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "p");
        o = msgp::AppendArrayHeader(o, (&z.Paths).len() as u32);
        for zv1 in (&z.Paths).iter() {
            o = msgp::AppendString(o, zv1);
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
                "p" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Paths"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Paths);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Paths", &zv4.to_string()])?;
                            zv2 = v.into();
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.Paths = zv3;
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

impl ReadPartsResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "is");
        o = msgp::AppendArrayHeader(o, (&z.Infos).len() as u32);
        for zv1 in (&z.Infos).iter() {
            match zv1.as_ref() {
                None => { o = msgp::AppendNil(o); }
                Some(zv2) => {
                o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
                }
            }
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
                "is" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Infos"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Infos);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            if msgp::IsNil(bts) {
                                bts = msgp::ReadNilBytes(bts)?;
                                zv3 = None;
                            } else {
                                let mut zv6 = msgp::opt_box_default(&zv3);
                                bts = msgp::Wrap(zv6.UnmarshalMsg(bts), &["Infos", &zv5.to_string()])?;
                                zv3 = Some(Box::new(zv6));
                            }
                            zv4.push(zv3);
                        }
                        z.Infos = zv4;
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

impl RenameDataHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "sv");
        o = msgp::AppendString(o, (&z.SrcVolume));
        o = msgp::AppendString(o, "sp");
        o = msgp::AppendString(o, (&z.SrcPath));
        o = msgp::AppendString(o, "dv");
        o = msgp::AppendString(o, (&z.DstVolume));
        o = msgp::AppendString(o, "dp");
        o = msgp::AppendString(o, (&z.DstPath));
        o = msgp::AppendString(o, "fi");
        o = msgp::Wrap((&z.FI).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "ro");
        o = msgp::Wrap((&z.Opts).MarshalMsg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "sv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SrcVolume"])?;
                    z.SrcVolume = v.into();
                    bts = r;
                }
                "sp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SrcPath"])?;
                    z.SrcPath = v.into();
                    bts = r;
                }
                "dv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DstVolume"])?;
                    z.DstVolume = v.into();
                    bts = r;
                }
                "dp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DstPath"])?;
                    z.DstPath = v.into();
                    bts = r;
                }
                "fi" => {
                    bts = msgp::Wrap(z.FI.UnmarshalMsg(bts), &["FI"])?;
                }
                "ro" => {
                    bts = msgp::Wrap(z.Opts.UnmarshalMsg(bts), &["Opts"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RenameDataInlineHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "p");
        o = msgp::Wrap((&z.RenameDataHandlerParams).MarshalMsg(o), &[])?;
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
                "p" => {
                    bts = msgp::Wrap(z.RenameDataHandlerParams.UnmarshalMsg(bts), &["RenameDataHandlerParams"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RenameDataResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "s");
        o = msgp::AppendBytes(o, &(&z.Sign)[..]);
        o = msgp::AppendString(o, "od");
        o = msgp::AppendString(o, (&z.OldDataDir));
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
                "s" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Sign"])?;
                    z.Sign = v;
                    bts = r;
                }
                "od" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["OldDataDir"])?;
                    z.OldDataDir = v.into();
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

impl RenameFileHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "sv");
        o = msgp::AppendString(o, (&z.SrcVolume));
        o = msgp::AppendString(o, "sp");
        o = msgp::AppendString(o, (&z.SrcFilePath));
        o = msgp::AppendString(o, "dv");
        o = msgp::AppendString(o, (&z.DstVolume));
        o = msgp::AppendString(o, "dp");
        o = msgp::AppendString(o, (&z.DstFilePath));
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "sv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SrcVolume"])?;
                    z.SrcVolume = v.into();
                    bts = r;
                }
                "sp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SrcFilePath"])?;
                    z.SrcFilePath = v.into();
                    bts = r;
                }
                "dv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DstVolume"])?;
                    z.DstVolume = v.into();
                    bts = r;
                }
                "dp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DstFilePath"])?;
                    z.DstFilePath = v.into();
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

impl RenameOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "BaseOptions");
        o = msgp::Wrap((&z.BaseOptions).MarshalMsg(o), &[])?;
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
                "BaseOptions" => {
                    bts = msgp::Wrap(z.BaseOptions.UnmarshalMsg(bts), &["BaseOptions"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RenamePartHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "sv");
        o = msgp::AppendString(o, (&z.SrcVolume));
        o = msgp::AppendString(o, "sp");
        o = msgp::AppendString(o, (&z.SrcFilePath));
        o = msgp::AppendString(o, "dv");
        o = msgp::AppendString(o, (&z.DstVolume));
        o = msgp::AppendString(o, "dp");
        o = msgp::AppendString(o, (&z.DstFilePath));
        o = msgp::AppendString(o, "m");
        o = msgp::AppendBytes(o, &(&z.Meta)[..]);
        o = msgp::AppendString(o, "kp");
        o = msgp::AppendString(o, (&z.SkipParent));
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "sv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SrcVolume"])?;
                    z.SrcVolume = v.into();
                    bts = r;
                }
                "sp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SrcFilePath"])?;
                    z.SrcFilePath = v.into();
                    bts = r;
                }
                "dv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DstVolume"])?;
                    z.DstVolume = v.into();
                    bts = r;
                }
                "dp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DstFilePath"])?;
                    z.DstFilePath = v.into();
                    bts = r;
                }
                "m" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Meta"])?;
                    z.Meta = v;
                    bts = r;
                }
                "kp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SkipParent"])?;
                    z.SkipParent = v.into();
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

impl UpdateMetadataOpts {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "np");
        o = msgp::AppendBool(o, *(&z.NoPersistence));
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
                "np" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["NoPersistence"])?;
                    z.NoPersistence = v;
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

impl VolInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendArrayHeader(o, 3);
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendGoTime(o, (*(&z.Created)).clone());
        o = msgp::AppendGoTime(o, (*(&z.Deleted)).clone());
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (zb0001, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
        if zb0001 != 3 {
            return Err(Error::new(msgp::ArrayError { Wanted: 3, Got: zb0001 }));
        }
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
        z.Name = v.into();
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Created"])?;
        z.Created = v;
        bts = r;
        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Deleted"])?;
        z.Deleted = v;
        bts = r;
        Ok(bts)
    }
}

impl WriteAllHandlerParams {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "v");
        o = msgp::AppendString(o, (&z.Volume));
        o = msgp::AppendString(o, "fp");
        o = msgp::AppendString(o, (&z.FilePath));
        o = msgp::AppendString(o, "b");
        o = msgp::AppendBytes(o, &(&z.Buf)[..]);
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Volume"])?;
                    z.Volume = v.into();
                    bts = r;
                }
                "fp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilePath"])?;
                    z.FilePath = v.into();
                    bts = r;
                }
                "b" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Buf"])?;
                    z.Buf = v;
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

// MANUAL(msgp_gen): VolsInfo: named slice type []VolInfo (needs a manual codec)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): VolsInfo is a Go slice type ([]VolInfo); the Rust alias of Vec<VolInfo> cannot carry methods, so
// the codec is a pair of free functions. Every element is a tuple (array of 3): Name, Created, Deleted.
pub fn VolsInfo_MarshalMsg(z: &VolsInfo, b: Vec<u8>) -> Result<Vec<u8>> {
    let mut o = b;
    o = msgp::AppendArrayHeader(o, z.len() as u32);
    for v in z.iter() {
        // array header, size 3
        o.push(0x93);
        o = msgp::AppendString(o, &v.Name);
        o = msgp::AppendGoTime(o, v.Created);
        o = msgp::AppendGoTime(o, v.Deleted);
    }
    Ok(o)
}

pub fn VolsInfo_UnmarshalMsg<'a>(z: &mut VolsInfo, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
    // every element takes at least one byte: a length larger than the input is a truncated message
    if n as usize > bts.len() {
        return Err(msgp::ErrShortBytes());
    }
    z.clear();
    for i in 0..n {
        let (sz, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[&i.to_string()])?;
        if sz != 3 {
            return Err(Error::new(msgp::ArrayError { Wanted: 3, Got: sz }));
        }
        let mut v = VolInfo::default();
        let (name, r) = msgp::Wrap(msgp::ReadStringBytes(r), &[&i.to_string(), "Name"])?;
        v.Name = name;
        let (c, r) = msgp::Wrap(msgp::ReadGoTimeBytes(r), &[&i.to_string(), "Created"])?;
        v.Created = c;
        let (d, r) = msgp::Wrap(msgp::ReadGoTimeBytes(r), &[&i.to_string(), "Deleted"])?;
        v.Deleted = d;
        bts = r;
        z.push(v);
    }
    Ok(bts)
}
