//! Typed handlers, remote errors, handler ids, subroutes and manager registration over a two node grid.

mod text;
mod unwritable;
mod subroute_assert;
mod assert_remote;
mod registration_cannot;
mod named_rounds_serve;
mod rounds_serve;

use text::{Text};
use unwritable::{Unwritable};
use subroute_assert::{assert_stream_callback_and_handler_failures, assert_stream_results_async, assert_stream_results_in_order, named_rounds_server, two_nodes};
use assert_remote::{assert_local_registry, assert_lone_manager_has_no_targets, assert_manager_option_errors, assert_registration_refusals};
use named_rounds_serve::{NamedRoundsServe};
use rounds_serve::{RoundsServe};
