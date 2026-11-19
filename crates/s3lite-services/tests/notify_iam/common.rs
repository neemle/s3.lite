//! Small helpers every test of this binary uses.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, NoPayload};
use s3lite_services::cmd::NotificationPeerErr;

pub fn ctx() -> Ctx {
    Ctx::background()
}

/// The answer of a peer that accepted a call that has no payload.
pub fn accepted() -> Result<NoPayload, String> {
    Ok(grid::new_no_payload())
}

/// The peers whose call failed, by their address, with the text of their error.
pub fn failures(errs: &[NotificationPeerErr]) -> Vec<(String, String)> {
    errs.iter().filter_map(|peer_err| peer_err.err.as_ref().map(|error| (peer_err.host.string(), error.to_string()))).collect()
}

/// The address every slot of `errs` names, in order.
pub fn hosts(errs: &[NotificationPeerErr]) -> Vec<String> {
    errs.iter().map(|peer_err| peer_err.host.string()).collect()
}
