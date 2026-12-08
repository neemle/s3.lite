use s3lite_ctx::Ctx;
use std::collections::HashMap;
use crate::internal::grid::manager::UpgradeFn;

// "/<vendor>/grid/lock/" + apiVersion

// ---------------------------------------------------------------------------
// net/http stand-ins used by Handler/AddToMux.
// TODO(port): replace with the real http server types (hyper/axum) incl. the websocket upgrade (ws.UpgradeHTTP).
// ---------------------------------------------------------------------------
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub remote_addr: String,
    pub header: HashMap<String, String>,
    pub ctx: Ctx,
    pub proto_major: i32,
    pub proto_minor: i32,
    pub host: String,
    // Switches the connection to the websocket protocol (ws.UpgradeHTTP(req, w)): writes the 101 reply with the
    // given headers and resolves to the raw connection once the reply was sent. None when the server cannot hand
    // the connection over.
    pub upgrade: parking_lot::Mutex<Option<UpgradeFn>>,
}
