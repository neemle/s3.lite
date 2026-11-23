use std::fmt::Write as _;
use crate::domain::policy::gojson::k::K;

/// Node - a decoded JSON value and the byte range it occupied in the input (`start..end`).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub k: K,
    pub start: usize,
    pub end: usize,
}

impl Node {
/// kind - the word Go uses in UnmarshalTypeError.Value.
    pub fn kind(&self) -> &'static str {
        match &self.k {
            K::Null => "null",
            K::Bool(_) => "bool",
            K::Num(_) => "number",
            K::Str(_) => "string",
            K::Arr(_) => "array",
            K::Obj(_) => "object",
        }
    }

/// raw - the input bytes of this value.
    pub fn raw<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.start.min(data.len())..self.end.min(data.len())]
    }
}
