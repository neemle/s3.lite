use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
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
        let metric = self;
        metric.get_total += p2.get_total;
        metric.head_total += p2.head_total;
        metric.get_tag_total += p2.get_tag_total;
        metric.put_tag_total += p2.put_tag_total;
        metric.rmv_tag_total += p2.rmv_tag_total;
        metric.get_failed_total += p2.get_failed_total;
        metric.head_failed_total += p2.head_failed_total;
        metric.get_tag_failed_total += p2.get_tag_failed_total;
        metric.put_tag_failed_total += p2.put_tag_failed_total;
        metric.rmv_tag_failed_total += p2.rmv_tag_failed_total;
    }

    /// Appends the encoding to `bytes`; writing into memory cannot fail.
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 10);
        remaining = msgp::append_string(remaining, "ptc");
        remaining = msgp::append_uint64(remaining, (*(&z.put_tag_total)) as u64);
        remaining = msgp::append_string(remaining, "gtc");
        remaining = msgp::append_uint64(remaining, (*(&z.get_tag_total)) as u64);
        remaining = msgp::append_string(remaining, "rtc");
        remaining = msgp::append_uint64(remaining, (*(&z.rmv_tag_total)) as u64);
        remaining = msgp::append_string(remaining, "gc");
        remaining = msgp::append_uint64(remaining, (*(&z.get_total)) as u64);
        remaining = msgp::append_string(remaining, "hc");
        remaining = msgp::append_uint64(remaining, (*(&z.head_total)) as u64);
        remaining = msgp::append_string(remaining, "ptf");
        remaining = msgp::append_uint64(remaining, (*(&z.put_tag_failed_total)) as u64);
        remaining = msgp::append_string(remaining, "gtf");
        remaining = msgp::append_uint64(remaining, (*(&z.get_tag_failed_total)) as u64);
        remaining = msgp::append_string(remaining, "rtf");
        remaining = msgp::append_uint64(remaining, (*(&z.rmv_tag_failed_total)) as u64);
        remaining = msgp::append_string(remaining, "gf");
        remaining = msgp::append_uint64(remaining, (*(&z.get_failed_total)) as u64);
        remaining = msgp::append_string(remaining, "hf");
        remaining = msgp::append_uint64(remaining, (*(&z.head_failed_total)) as u64);
        remaining
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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
                    let (value, rest) = msgp::wrap(msgp::read_uint64_bytes(bytes), &[name])?;
                    *slot = value as _;
                    rest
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
    fn from(metric: ProxyMetric) -> Self {
        ReplProxyMetric {
            put_tag_total: metric.put_tag_total,
            get_tag_total: metric.get_tag_total,
            rmv_tag_total: metric.rmv_tag_total,
            get_total: metric.get_total,
            head_total: metric.head_total,
            put_tag_failed_total: metric.put_tag_failed_total,
            get_tag_failed_total: metric.get_tag_failed_total,
            rmv_tag_failed_total: metric.rmv_tag_failed_total,
            get_failed_total: metric.get_failed_total,
            head_failed_total: metric.head_failed_total,
        }
    }
}
