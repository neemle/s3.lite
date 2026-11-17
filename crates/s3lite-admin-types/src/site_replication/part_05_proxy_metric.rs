use crate::prelude::*;
use s3lite_msgp as msgp;
use super::ReplProxyMetric;

// ProxyMetric holds stats for replication proxying
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxyMetric {
    #[serde(rename = "putTaggingProxyTotal", alias = "ptc")]
    pub PutTagTotal: u64,
    #[serde(rename = "getTaggingProxyTotal", alias = "gtc")]
    pub GetTagTotal: u64,
    #[serde(rename = "removeTaggingProxyTotal", alias = "rtc")]
    pub RmvTagTotal: u64,
    #[serde(rename = "getProxyTotal", alias = "gc")]
    pub GetTotal: u64,
    #[serde(rename = "headProxyTotal", alias = "hc")]
    pub HeadTotal: u64,
    #[serde(rename = "putTaggingProxyFailed", alias = "ptf")]
    pub PutTagFailedTotal: u64,
    #[serde(rename = "getTaggingProxyFailed", alias = "gtf")]
    pub GetTagFailedTotal: u64,
    #[serde(rename = "removeTaggingProxyFailed", alias = "rtf")]
    pub RmvTagFailedTotal: u64,
    #[serde(rename = "getProxyFailed", alias = "gf")]
    pub GetFailedTotal: u64,
    #[serde(rename = "headProxyFailed", alias = "hf")]
    pub HeadFailedTotal: u64,
}

impl ProxyMetric {
    pub fn add(&mut self, p2: ProxyMetric) {
        let p = self;
        p.GetTotal += p2.GetTotal;
        p.HeadTotal += p2.HeadTotal;
        p.GetTagTotal += p2.GetTagTotal;
        p.PutTagTotal += p2.PutTagTotal;
        p.RmvTagTotal += p2.RmvTagTotal;
        p.GetFailedTotal += p2.GetFailedTotal;
        p.HeadFailedTotal += p2.HeadFailedTotal;
        p.GetTagFailedTotal += p2.GetTagFailedTotal;
        p.PutTagFailedTotal += p2.PutTagFailedTotal;
        p.RmvTagFailedTotal += p2.RmvTagFailedTotal;
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 10);
        o = msgp::AppendString(o, "ptc");
        o = msgp::AppendUint64(o, (*(&z.PutTagTotal)) as u64);
        o = msgp::AppendString(o, "gtc");
        o = msgp::AppendUint64(o, (*(&z.GetTagTotal)) as u64);
        o = msgp::AppendString(o, "rtc");
        o = msgp::AppendUint64(o, (*(&z.RmvTagTotal)) as u64);
        o = msgp::AppendString(o, "gc");
        o = msgp::AppendUint64(o, (*(&z.GetTotal)) as u64);
        o = msgp::AppendString(o, "hc");
        o = msgp::AppendUint64(o, (*(&z.HeadTotal)) as u64);
        o = msgp::AppendString(o, "ptf");
        o = msgp::AppendUint64(o, (*(&z.PutTagFailedTotal)) as u64);
        o = msgp::AppendString(o, "gtf");
        o = msgp::AppendUint64(o, (*(&z.GetTagFailedTotal)) as u64);
        o = msgp::AppendString(o, "rtf");
        o = msgp::AppendUint64(o, (*(&z.RmvTagFailedTotal)) as u64);
        o = msgp::AppendString(o, "gf");
        o = msgp::AppendUint64(o, (*(&z.GetFailedTotal)) as u64);
        o = msgp::AppendString(o, "hf");
        o = msgp::AppendUint64(o, (*(&z.HeadFailedTotal)) as u64);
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
                "ptc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["PutTagTotal"])?;
                    z.PutTagTotal = v as _;
                    bts = r;
                }
                "gtc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetTagTotal"])?;
                    z.GetTagTotal = v as _;
                    bts = r;
                }
                "rtc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["RmvTagTotal"])?;
                    z.RmvTagTotal = v as _;
                    bts = r;
                }
                "gc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetTotal"])?;
                    z.GetTotal = v as _;
                    bts = r;
                }
                "hc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["HeadTotal"])?;
                    z.HeadTotal = v as _;
                    bts = r;
                }
                "ptf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["PutTagFailedTotal"])?;
                    z.PutTagFailedTotal = v as _;
                    bts = r;
                }
                "gtf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetTagFailedTotal"])?;
                    z.GetTagFailedTotal = v as _;
                    bts = r;
                }
                "rtf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["RmvTagFailedTotal"])?;
                    z.RmvTagFailedTotal = v as _;
                    bts = r;
                }
                "gf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetFailedTotal"])?;
                    z.GetFailedTotal = v as _;
                    bts = r;
                }
                "hf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["HeadFailedTotal"])?;
                    z.HeadFailedTotal = v as _;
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

// Go: `admin_types.ReplProxyMetric(peer.Proxied)` - conversion from the replication package's ProxyMetric.
impl From<ProxyMetric> for ReplProxyMetric {
    fn from(p: ProxyMetric) -> Self {
        ReplProxyMetric {
            PutTagTotal: p.PutTagTotal,
            GetTagTotal: p.GetTagTotal,
            RmvTagTotal: p.RmvTagTotal,
            GetTotal: p.GetTotal,
            HeadTotal: p.HeadTotal,
            PutTagFailedTotal: p.PutTagFailedTotal,
            GetTagFailedTotal: p.GetTagFailedTotal,
            RmvTagFailedTotal: p.RmvTagFailedTotal,
            GetFailedTotal: p.GetFailedTotal,
            HeadFailedTotal: p.HeadFailedTotal,
        }
    }
}
