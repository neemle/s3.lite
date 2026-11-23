//! PORT OF go-src/cmd/storage-rest-server.go (1322 lines)

#![warn(unused_must_use)]

// The grid handler adapters of a drive's server: unary (req) -> (resp, err) and streaming (ctx, req, out) -> err.
macro_rules! unary_handler {
    ($server:expr, $method:ident) => {{
        let server = $server.clone();
        grid_single(move |params| -> BoxFuture<'static, _> {
            let server = server.clone();
            Box::pin(async move { server.$method(params).await })
        })
    }};
}

macro_rules! streaming_handler {
    ($server:expr, $method:ident) => {{
        let server = $server.clone();
        grid_stream(move |ctx, params, out| -> BoxFuture<'static, _> {
            let server = server.clone();
            Box::pin(async move { server.$method(ctx, params, out).await })
        })
    }};
}

mod constants;
mod storage_rest_server;
mod storage_rest_server_rename_read;
mod storage_rest_server_read_delete;
mod validate_storage;
mod close_notifier;
mod drive_fault;
mod drive_error_report;
mod grid_resp;
mod grid_registration;
mod drive_starter;
mod reply;
mod handler;
mod storage_http;

pub use constants::MAX_READ_FILE_LENGTH;
pub(crate) use storage_rest_server::StorageRESTServer;
pub(crate) use validate_storage::{grid_single, grid_stream, log_fatal_errs, register_storage_rest_handlers, storage_request_validate, strconv_parse_bool, validate_storage_request_token};
#[cfg(test)]
pub(crate) use validate_storage::{log_stream_error, storage_http_router};
pub(crate) use close_notifier::CloseNotifier;
pub use grid_resp::GridResp;
pub(crate) use storage_http::StorageHttp;

