use crate::vendor::participle::engine::build::{Conv, FieldRef, Grammar, Mode, Node, NodeId};
use crate::vendor::participle::engine::stringer::stringer;
use crate::vendor::participle::lexer::Token;
use crate::vendor::participle::engine::goquote::{check_float, parse_int_base0, quote};
use std::collections::HashSet;

#[derive(Clone)]
pub(super) struct StdDeferred {
    pub(super) field: FieldRef,
    pub(super) conv: Conv,
    pub(super) values: Vec<String>,
}
