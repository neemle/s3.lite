//! The server administration API of `/api/v1` (info, storage, usage, metrics, health info, service, update, heal,
//! locks, speed tests, trace and log) as native handlers: their routes, the JSON errors they answer without an object layer,
//! the helpers that parse their input and the streamed reply the long calls share.

mod routes_query;
mod heal_params;
mod constants;

use routes_query::{call, fresh, query};
use heal_params::{admin_call};
use constants::{API_ROOT, ROUTES};
