//! Listeners (multi-address accept, idle timeouts, close) and dialers (host:port helpers, DNS-cache dialing,
//! internode dial context) on the loopback interface.

mod listener_address;
mod lookup_dialer;

use listener_address::{base_dialer, lookup};
