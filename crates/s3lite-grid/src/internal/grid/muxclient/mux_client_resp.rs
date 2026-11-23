use crate::internal::grid::muxclient::ChanTx;
use crate::internal::grid::muxclient::Response;

// State guarded by respMu.
pub(crate) struct MuxClientResp {
    pub resp_wait: Option<ChanTx<Response>>,
    pub closed: bool,
}
