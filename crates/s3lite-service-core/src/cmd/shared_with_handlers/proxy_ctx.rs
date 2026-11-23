use crate::cmd::*;
use s3lite_ctx::Ctx;

// getClusterMetaInfo gets information of the current cluster and
// returns it.
// This is not a critical function, and it is allowed
// to fail with a ten seconds timeout, returning nil.

/// What a proxied request needs from the node it runs on: the proxy endpoints (`rt`) and the context of the request.
pub struct ProxyCtx<'a> {
    pub rt: HostPorts<'a>,
    pub ctx: &'a Ctx,
}
