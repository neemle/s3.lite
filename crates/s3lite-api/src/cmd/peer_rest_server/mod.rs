//! PORT OF go-src/cmd/peer-rest-server.go (1454 lines)

#![warn(unused_must_use)]

use crate::cmd::peer_rest_server::peer_log::peer_block_on;


/// Registers a request/response grid call of the peer server (grid handlers are sync closures, see peerBlockOn).
macro_rules! register_peer_call {
    ($registration:expr, $rpc:expr_2021, $method:ident) => {{
        let server = $registration.server.clone();
        logger::fatal_if(
            $rpc.register_handler($registration.manager, Arc::new(move |params: &mut _| peer_block_on(server.$method(params))), &[]).err().as_ref(),
            "unable to register handler",
            &[],
        );
    }};
}

mod peer_log;
mod peer_rest_server;
mod peer_rest_server_get;
mod peer_rest_server_reload_load;
mod peer_rest_server_get_load;
mod peer_rest_server_valid_health;
mod peer_reply;
mod signal_error;
mod peer_registration;
mod update_error;
mod reply;
mod handler;
mod mrf_buffer;
mod constants;

pub(crate) use peer_log::{
    encode_mrf_entries, failed_speed_test, is_unstable_disconnect, no_payload, peer_http_router,
    register_peer_rest_handlers, reload_tier_config, reply, required_value, speed_test_duration,
    stream_console_log, waiting_drives_node,
};
pub(crate) use peer_rest_server::PeerRESTServer;
pub(crate) use peer_reply::PeerReply;
pub(crate) use signal_error::SignalError;
pub(crate) use update_error::UpdateError;
pub(crate) use mrf_buffer::MrfBuffer;

use peer_log::{pools_of};
use peer_registration::{PeerRegistration};
use reply::{Reply};
use handler::{Handler};
use constants::{ROUTES};
