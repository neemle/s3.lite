use std::time::Duration;

// xnet "pkg/net"




// TODO(port): elasticsearch7 -> plain REST calls over `reqwest`. context.Context (with 5s timeout)
// is represented by the request timeout `Duration`.
pub(crate) type Ctx = Duration;
