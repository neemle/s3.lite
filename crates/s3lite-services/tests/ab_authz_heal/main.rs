//! Coverage tests of the authorization, heal, admin server info, API error and reply header services.
mod prelude;
mod support;

mod admin_server_info;
mod api_error_answers;
mod heal_sequences;
mod background_heal;
mod shared_tracker;
mod auth_derived;
mod admin_requests;
mod lifecycle_headers;
mod remote_nodes;
mod reply_header_gaps;
mod auth_gaps;
mod auth_head_gaps;
mod iam_faults;
#[allow(dead_code)]
#[path = "../iam_sweeps/scenarios.rs"]
mod scenarios;
