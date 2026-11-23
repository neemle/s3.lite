use crate::cmd::rest_kit::PeerErr;
use axum::response::Response;

pub(super) type Reply = std::result::Result<Response, PeerErr>;
