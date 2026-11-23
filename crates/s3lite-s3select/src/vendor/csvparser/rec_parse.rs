use crate::prelude::{Error, Result};
use anyhow::{anyhow};

// the state of one record while it is parsed: the current line (read position `pos`) and the record under construction
pub(super) struct RecParse {
    pub(super) line: Vec<u8>,
    pub(super) pos: usize,
    pub(super) buf: Vec<u8>,
    pub(super) idx: Vec<usize>,
}
