
// A control of a request (oid, criticality, value) and of a response.
pub(super) type RequestControl = (String, bool, Option<Vec<u8>>);
