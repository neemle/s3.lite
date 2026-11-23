use std::time::Duration;

// xnet "pkg/net"




// TODO(port): elasticsearch7 (go-elasticsearch/v7) -> plain REST calls over `reqwest`.
// Go's context.Context (with 5s timeout) is represented by the request timeout `Duration`.
pub(crate) type Ctx = Duration;
