//! The start of the storage: what is reported about the endpoints that fail, the wait for the formats of the drives (the
//! first server formats them, the others wait for it, a lost quorum is waited for), the cleanup of a drive at start, and
//! the check that a peer answers.

mod that_drives;
mod that_cleanup;
mod deployment_id_tests;
pub(crate) mod dirs;
mod node;
pub(crate) mod engine_port_tests;
pub(crate) mod memory_drive_tests;
mod reserved_lookup_tests;


thread_local! {
    static EXITS: std::cell::RefCell<Vec<i32>> = const { std::cell::RefCell::new(Vec::new()) };
}
