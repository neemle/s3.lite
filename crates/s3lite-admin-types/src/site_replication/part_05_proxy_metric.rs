use crate::prelude::*;
use s3lite_msgp as msgp;
use super::ReplProxyMetric;

// ProxyMetric holds stats for replication proxying
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxyMetric {
    #[serde(rename = "putTaggingProxyTotal", alias = "ptc")]
    pub put_tag_total: u64,
    #[serde(rename = "getTaggingProxyTotal", alias = "gtc")]
    pub get_tag_total: u64,
    #[serde(rename = "removeTaggingProxyTotal", alias = "rtc")]
    pub rmv_tag_total: u64,
    #[serde(rename = "getProxyTotal", alias = "gc")]
    pub get_total: u64,
    #[serde(rename = "headProxyTotal", alias = "hc")]
    pub head_total: u64,
    #[serde(rename = "putTaggingProxyFailed", alias = "ptf")]
    pub put_tag_failed_total: u64,
    #[serde(rename = "getTaggingProxyFailed", alias = "gtf")]
    pub get_tag_failed_total: u64,
    #[serde(rename = "removeTaggingProxyFailed", alias = "rtf")]
    pub rmv_tag_failed_total: u64,
    #[serde(rename = "getProxyFailed", alias = "gf")]
    pub get_failed_total: u64,
    #[serde(rename = "headProxyFailed", alias = "hf")]
    pub head_failed_total: u64,
}

impl ProxyMetric {
    pub fn add(&mut self, p2: ProxyMetric) {
        let p = self;
        p.get_total += p2.get_total;
        p.head_total += p2.head_total;
        p.get_tag_total += p2.get_tag_total;
        p.put_tag_total += p2.put_tag_total;
        p.rmv_tag_total += p2.rmv_tag_total;
        p.get_failed_total += p2.get_failed_total;
        p.head_failed_total += p2.head_failed_total;
        p.get_tag_failed_total += p2.get_tag_failed_total;
        p.put_tag_failed_total += p2.put_tag_failed_total;
        p.rmv_tag_failed_total += p2.rmv_tag_failed_total;
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 10);
        o = msgp::append_string(o, "ptc");
        o = msgp::append_uint64(o, (*(&z.put_tag_total)) as u64);
        o = msgp::append_string(o, "gtc");
        o = msgp::append_uint64(o, (*(&z.get_tag_total)) as u64);
        o = msgp::append_string(o, "rtc");
        o = msgp::append_uint64(o, (*(&z.rmv_tag_total)) as u64);
        o = msgp::append_string(o, "gc");
        o = msgp::append_uint64(o, (*(&z.get_total)) as u64);
        o = msgp::append_string(o, "hc");
        o = msgp::append_uint64(o, (*(&z.head_total)) as u64);
        o = msgp::append_string(o, "ptf");
        o = msgp::append_uint64(o, (*(&z.put_tag_failed_total)) as u64);
        o = msgp::append_string(o, "gtf");
        o = msgp::append_uint64(o, (*(&z.get_tag_failed_total)) as u64);
        o = msgp::append_string(o, "rtf");
        o = msgp::append_uint64(o, (*(&z.rmv_tag_failed_total)) as u64);
        o = msgp::append_string(o, "gf");
        o = msgp::append_uint64(o, (*(&z.get_failed_total)) as u64);
        o = msgp::append_string(o, "hf");
        o = msgp::append_uint64(o, (*(&z.head_failed_total)) as u64);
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
            bytes = match z.counter(msgp::unsafe_string(field)) {
                Some((slot, name)) => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &[name])?;
                    *slot = v as _;
                    r
                }
                None => msgp::wrap(msgp::skip(bytes), &[])?,
            };
        }
        Ok(bytes)
    }

    // counter is the field of a msgp key, with the name it is reported under in decoding errors.
    fn counter(&mut self, key: &str) -> Option<(&mut u64, &'static str)> {
        Some(match key {
            "ptc" => (&mut self.put_tag_total, "PutTagTotal"),
            "gtc" => (&mut self.get_tag_total, "GetTagTotal"),
            "rtc" => (&mut self.rmv_tag_total, "RmvTagTotal"),
            "gc" => (&mut self.get_total, "GetTotal"),
            "hc" => (&mut self.head_total, "HeadTotal"),
            "ptf" => (&mut self.put_tag_failed_total, "PutTagFailedTotal"),
            "gtf" => (&mut self.get_tag_failed_total, "GetTagFailedTotal"),
            "rtf" => (&mut self.rmv_tag_failed_total, "RmvTagFailedTotal"),
            "gf" => (&mut self.get_failed_total, "GetFailedTotal"),
            "hf" => (&mut self.head_failed_total, "HeadFailedTotal"),
            _ => return None,
        })
    }
}

// Go: `admin_types.ReplProxyMetric(peer.Proxied)` - conversion from the replication package's ProxyMetric.
impl From<ProxyMetric> for ReplProxyMetric {
    fn from(p: ProxyMetric) -> Self {
        ReplProxyMetric {
            put_tag_total: p.put_tag_total,
            get_tag_total: p.get_tag_total,
            rmv_tag_total: p.rmv_tag_total,
            get_total: p.get_total,
            head_total: p.head_total,
            put_tag_failed_total: p.put_tag_failed_total,
            get_tag_failed_total: p.get_tag_failed_total,
            rmv_tag_failed_total: p.rmv_tag_failed_total,
            get_failed_total: p.get_failed_total,
            head_failed_total: p.head_failed_total,
        }
    }
}
