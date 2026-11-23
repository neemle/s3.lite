use std::fmt::Write as _;
use crate::domain::policy::gojson::Node;

pub(super) enum Frame {
    Arr(usize, Vec<Node>),
    Obj(usize, Vec<(String, Node)>, String),
}
