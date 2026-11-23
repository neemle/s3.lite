use crate::vendor::participle::engine::build::{Conv, FieldRef, Grammar, Mode, Node, NodeId};
use crate::vendor::participle::engine::stringer;
use crate::vendor::participle::lexer::Token;
use crate::vendor::participle::engine::goquote::{check_float, parse_int_base0, quote};
use std::collections::HashSet;

/// A value flowing out of a node; only its presence / token text matters to the recognizer.
#[derive(Clone, Debug)]
pub(super) struct Val(pub(super) Option<String>);

impl Val {
/// What a node that is not a token produces.
    pub(crate) const OTHER: Val = Val(None);

pub(super) fn tok(text: String) -> Val { Val(Some(text)) }

pub(super) fn token(&self) -> Option<String> { self.0.clone() }
}
