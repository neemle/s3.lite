use std::sync::Arc;
use crate::internal::grid::handlers::RemoteErr;

// SingleHandlerFn is handlers for one to one requests.
// A non-nil error value will be returned as RemoteErr(msg) to client.
// No client information or cancellation (deadline) is available.
// Include this in payload if needed.
// Payload should be recycled with PutByteBuffer if not needed after the call.
pub type SingleHandlerFn = Arc<dyn Fn(Vec<u8>) -> (Option<Vec<u8>>, Option<RemoteErr>) + Send + Sync>;
