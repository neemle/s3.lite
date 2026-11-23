//! The information calls of `peerRESTClient` (JSON answers over the grid, gob and filler-protocol answers over REST),
//! the traced and console log streams, and the lazy grid connection of a peer.

mod info_outcomes;
mod calls_trace;
mod gob_answers;

use info_outcomes::{binary_release, build_gob_answers, check_drive_speed_test, check_netperf_and_profiles, check_replication_mrf, check_simple_calls, check_verify_binary, gctx, gob_reply, pair, peer_with, profile_data, release_url};
use gob_answers::{GobAnswers};
