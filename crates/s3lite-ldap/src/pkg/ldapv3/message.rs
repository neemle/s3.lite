
// A decoded LDAPMessage: id, protocolOp (tag + raw contents), controls.
pub(super) struct Message {
    pub(super) id: i32,
    pub(super) op_tag: u8,
    pub(super) op_content: Vec<u8>,
    pub(super) controls: Vec<(String, bool, Vec<u8>)>,
}
