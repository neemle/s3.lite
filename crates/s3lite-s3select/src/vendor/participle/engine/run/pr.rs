use crate::vendor::participle::engine::build::{Conv, FieldRef, Grammar, Mode, Node, NodeId};
use crate::vendor::participle::engine::stringer::stringer;
use crate::vendor::participle::lexer::Token;
use crate::vendor::participle::engine::goquote::{check_float, parse_int_base0, quote};
use std::collections::HashSet;
use crate::vendor::participle::engine::run::out::Out;
use crate::vendor::participle::engine::run::p_err::PErr;

pub(super) type PR = (Out, Option<PErr>);
