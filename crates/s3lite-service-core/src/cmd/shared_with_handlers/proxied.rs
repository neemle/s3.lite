use crate::cmd::shared_with_handlers::proxied_reply::ProxiedReply;

/// What proxying a request to another node came to: whether it was sent there, whether that worked, and the reply of the
/// other node (with `returnErr` the error of a failed proxying is a reply as well).
#[derive(Default)]
pub struct Proxied {
    pub proxied: bool,
    pub success: bool,
    pub reply: Option<ProxiedReply>,
}
