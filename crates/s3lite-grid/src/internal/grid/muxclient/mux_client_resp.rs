use crate::internal::grid::muxclient::ChanTx;
use crate::internal::grid::muxclient::Response;
use crate::prelude::Error;

// State guarded by respMu.
pub(crate) struct MuxClientResp {
    pub resp_wait: Option<ChanTx<Response>>,
    pub closed: bool,
    // closed by a new connection of the remote while the call was unfinished
    pub cut_off: bool,
    // the error of a response that could not be queued, still to be handed to the requester
    pub lost: Option<Error>,
}
