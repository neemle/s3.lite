use anyhow::Result;

pub(super) type Answer = Box<dyn Fn(usize) -> Result<(u16, Vec<u8>)> + Send + Sync>;
