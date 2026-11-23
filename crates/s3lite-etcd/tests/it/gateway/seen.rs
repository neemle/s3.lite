
/// One request seen by the operator webhook: method, request target, `Authorization` header.
pub type Seen = (String, String, Option<String>);
