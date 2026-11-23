//! What a batch job may do: its submitter's policies are evaluated without a request, so a statement that needs request
//! context is dropped (an Allow) or refuses the action (a Deny), and a session policy limits what the mapped policies allow.

mod user_policy;
mod job_are;

use user_policy::{document, parse, reason, statement, user_with};
