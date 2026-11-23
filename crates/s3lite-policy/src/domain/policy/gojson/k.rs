use std::fmt::Write as _;
use crate::domain::policy::gojson::node::Node;

/// K - the value of a JSON node (object members keep their order and duplicates, numbers keep their text).
#[derive(Clone, Debug, PartialEq)]
pub enum K {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Node>),
    Obj(Vec<(String, Node)>),
}
