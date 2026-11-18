//! Handlers of the admin REST API and the internode servers driven through the router of a server that runs in the test
//! process (`server::TestServer`): real object layer on temporary drives, signed requests, replies as a caller sees them.
mod bootstrap_config;
mod guarded_storage;
mod lock_server;
mod peer_calls;
mod peer_waiting;
mod scripted_drive;
mod server;
mod server_info;
mod storage_guard;
