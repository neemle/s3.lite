//! `peerRESTClient` over the grid: the request keys of the notification calls (one typed handler per call), the
//! lenient answers without a connection, and the typed answers of the info calls.

mod calls_carry;
mod notification_outcomes;

use calls_carry::{gctx, pair, refuse_every_notification};
