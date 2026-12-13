//! The container of an `xl.meta` file: the block of versions, its checksum and the inline data.

use crate::msgpack::{Reader, Value, unpack};

pub const MAGIC: &[u8] = b"XL2 ";

pub struct XlMeta {
    pub format: String,
    pub block_marker: u8,
    pub checksum_marker: u8,
    pub header_version: Value,
    pub meta_version: Value,
    /// (header, body) of each version, newest first
    pub versions: Vec<(Value, Value)>,
    pub inline: Vec<(Value, Value)>,
}

fn byte(data: &[u8], at: usize) -> Result<u8, String> {
    data.get(at).copied().ok_or_else(|| format!("xl.meta cut off at byte {at}"))
}

pub fn parse(data: &[u8]) -> Result<XlMeta, String> {
    if !data.starts_with(MAGIC) || data.len() < 8 {
        return Err("not an xl.meta".to_string());
    }
    let format = format!("{}.{}", u16::from_le_bytes([data[4], data[5]]), u16::from_le_bytes([data[6], data[7]]));
    let mut outer = Reader::new(data, 8);
    let block = outer.value()?;
    let block = block.binary("the block of versions")?;
    let checksum_marker = byte(data, outer.position())?;
    outer.value()?.int().ok_or("the checksum is not a number")?;
    let at = outer.position();
    let inline = match data.get(at) {
        None => Vec::new(),
        Some(1) => Reader::new(data, at + 1).value()?.map_of("the inline data")?.to_vec(),
        Some(other) => return Err(format!("inline data of version {other}")),
    };
    let mut inner = Reader::new(block, 0);
    let header_version = inner.value()?;
    let meta_version = inner.value()?;
    let count = inner.value()?.int().ok_or("the number of versions is not a number")?;
    let mut versions = Vec::new();
    for _ in 0..usize::try_from(count).map_err(|_| "the number of versions is out of range")? {
        let header = inner.value()?;
        let body = inner.value()?;
        let open = |value: &Value| unpack(value.binary("a version")?);
        versions.push((open(&header)?, open(&body)?));
    }
    let block_marker = byte(data, 8)?;
    Ok(XlMeta { format, block_marker, checksum_marker, header_version, meta_version, versions, inline })
}
