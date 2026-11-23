use crate::vendor::participle::engine::build::{Conv, FieldRef, Grammar, Mode, Node, NodeId};
use crate::vendor::participle::engine::stringer::stringer;
use crate::vendor::participle::lexer::Token;
use crate::vendor::participle::engine::goquote::{check_float, parse_int_base0, quote};
use std::collections::HashSet;

pub(super) const LOOKAHEAD: usize = 1;
