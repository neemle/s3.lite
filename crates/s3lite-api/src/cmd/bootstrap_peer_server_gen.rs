//! PORT OF go-src/cmd/bootstrap-peer-server_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), in
//! the field order of the Go generator output (the wire format of the bootstrap verification).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl ServerSystemConfig {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut out = bytes;
        out = msgp::append_map_header(out, 4);
        out = msgp::append_string(out, "NEndpoints");
        out = msgp::append_int(out, self.n_endpoints);
        out = msgp::append_string(out, "CmdLines");
        out = msgp::append_array_header(out, self.cmd_lines.len() as u32);
        for cmd_line in self.cmd_lines.iter() {
            out = msgp::append_string(out, cmd_line);
        }
        out = msgp::append_string(out, "MinioEnv");
        out = msgp::append_map_header(out, self.srv_env.len() as u32);
        for (name, value) in self.srv_env.iter() {
            out = msgp::append_string(out, name);
            out = msgp::append_string(out, value);
        }
        out = msgp::append_string(out, "Checksum");
        out = msgp::append_string(out, &self.checksum);
        Ok(out)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut fields_left, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while fields_left > 0 {
            fields_left -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = match msgp::unsafe_string(field) {
                "NEndpoints" => self.unmarshal_n_endpoints(rest)?,
                "CmdLines" => self.unmarshal_cmd_lines(rest)?,
                "MinioEnv" => self.unmarshal_srv_env(rest)?,
                "Checksum" => self.unmarshal_checksum(rest)?,
                _ => msgp::wrap(msgp::skip(rest), &[])?,
            };
        }
        Ok(bytes)
    }

    fn unmarshal_n_endpoints<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["NEndpoints"])?;
        self.n_endpoints = value as _;
        Ok(rest)
    }

    fn unmarshal_cmd_lines<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (count, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["CmdLines"])?;
        let mut cmd_lines = std::mem::take(&mut self.cmd_lines);
        cmd_lines.clear();
        for index in 0..count {
            let (cmd_line, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["CmdLines", &index.to_string()])?;
            bytes = rest;
            cmd_lines.push(cmd_line.into());
        }
        self.cmd_lines = cmd_lines;
        Ok(bytes)
    }

    fn unmarshal_srv_env<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (count, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["MinioEnv"])?;
        let mut srv_env = std::mem::take(&mut self.srv_env);
        srv_env.clear();
        for _ in 0..count {
            let (name, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["MinioEnv"])?;
            let (value, rest) = msgp::wrap(msgp::read_string_bytes(rest), &["MinioEnv"])?;
            bytes = rest;
            srv_env.insert(name.into(), value.into());
        }
        self.srv_env = srv_env;
        Ok(bytes)
    }

    fn unmarshal_checksum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (checksum, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Checksum"])?;
        self.checksum = checksum.into();
        Ok(rest)
    }
}
