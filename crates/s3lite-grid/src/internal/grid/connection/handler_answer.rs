use crate::internal::grid::handlers::RemoteErr;

// Runs a synchronous single-shot handler on the blocking pool: handler bodies take locks, read drives and call
// `s3lite_rt::block_on`, so running them on a tokio worker starves every other task of that worker. A panic of the
// handler is answered as an error (the connection keeps serving).
pub(super) type HandlerAnswer = (Option<Vec<u8>>, Option<RemoteErr>);
