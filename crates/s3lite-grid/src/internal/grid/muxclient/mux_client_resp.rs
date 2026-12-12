use crate::internal::grid::muxclient::ChanTx;
use crate::internal::grid::muxclient::Response;

// State guarded by respMu.
pub(crate) struct MuxClientResp {
    pub resp_wait: Option<ChanTx<Response>>,
    pub closed: bool,
    // closed by a new connection of the remote while the call was unfinished
    pub cut_off: bool,
}
