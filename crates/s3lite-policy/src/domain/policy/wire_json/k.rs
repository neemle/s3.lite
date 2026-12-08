use crate::domain::policy::wire_json::Node;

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
