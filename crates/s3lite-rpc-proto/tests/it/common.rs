//! Test double for the usage-cache payload: the scanner messages only need Go's `MarshalMsg` / `UnmarshalMsg` shape.
use s3lite_gostd::vendor::msgp;
use s3lite_rpc_proto::UsageMsgp;

/// Encodes as the msgp map `{"k": <n>}` (0x81 0xa1 'k' <int>); decoding ignores unknown keys like generated codecs.
#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Payload {
    pub n: i64,
}

impl UsageMsgp for Payload {
    fn MarshalMsg(&self, b: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        let o = msgp::AppendMapHeader(b, 1);
        let o = msgp::AppendString(o, "k");
        Ok(msgp::AppendInt64(o, self.n))
    }

    fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        let (mut sz, mut bts) = msgp::ReadMapHeaderBytes(bts)?;
        while sz > 0 {
            sz -= 1;
            let (key, rest) = msgp::ReadMapKeyZC(bts)?;
            bts = rest;
            if key != b"k" {
                bts = msgp::Skip(bts)?;
                continue;
            }
            let (v, rest) = msgp::ReadInt64Bytes(bts)?;
            self.n = v;
            bts = rest;
        }
        Ok(bts)
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}
