use crate::cmd::rest_kit::StorageErr;
use axum::response::Response;

pub(super) type Reply = std::result::Result<Response, StorageErr>;
