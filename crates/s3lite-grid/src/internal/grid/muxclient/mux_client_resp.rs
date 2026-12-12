use crate::internal::grid::muxclient::ChanTx;
use crate::internal::grid::muxclient::Response;

// State guarded by respMu.
pub(crate) struct MuxClientResp {
    pub resp_wait: Option<ChanTx<Response>>,
    pub closed: bool,
    // closed by this side while the call was unfinished: the reason is the cause of the client's context
    pub cut_off: bool,
}
