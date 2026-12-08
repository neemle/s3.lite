use crate::domain::policy::wire_json::Node;

pub(super) enum Frame {
    Arr(usize, Vec<Node>),
    Obj(usize, Vec<(String, Node)>, String),
}
