//! PORT OF go-src/cmd/bootstrap-peer-server_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl ServerSystemConfig {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "NEndpoints");
        o = msgp::append_int(o, (*(&z.n_endpoints)) as i64);
        o = msgp::append_string(o, "CmdLines");
        o = msgp::append_array_header(o, z.cmd_lines.len() as u32);
        for zv1 in z.cmd_lines.iter() {
            o = msgp::append_string(o, zv1);
        }
        o = msgp::append_string(o, "MinioEnv");
        o = msgp::append_map_header(o, z.srv_env.len() as u32);
        for (zv2, zv3) in z.srv_env.iter() {
            o = msgp::append_string(o, zv2);
            o = msgp::append_string(o, zv3);
        }
        o = msgp::append_string(o, "Checksum");
        o = msgp::append_string(o, &z.checksum);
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
                "NEndpoints" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["NEndpoints"])?;
                    z.n_endpoints = v as _;
                    bytes = r;
                }
                "CmdLines" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["CmdLines"])?;
                        bytes = r;
                        let mut zv5 = std::mem::take(&mut z.cmd_lines);
                        zv5.clear();
                        for zv6 in 0..n {
                            let mut zv4 = msgp::vec_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["CmdLines", &zv6.to_string()])?;
                            zv4 = v.into();
                            bytes = r;
                            zv5.push(zv4);
                        }
                        z.cmd_lines = zv5;
                    }
                }
                "MinioEnv" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["MinioEnv"])?;
                        bytes = r;
                        let mut zv9 = std::mem::take(&mut z.srv_env);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["MinioEnv"])?;
                            zv7 = v.into();
                            bytes = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["MinioEnv"])?;
                            zv8 = v.into();
                            bytes = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.srv_env = zv9;
                    }
                }
                "Checksum" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Checksum"])?;
                    z.checksum = v.into();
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

