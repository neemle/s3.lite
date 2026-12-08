use crate::cmd::bitrot::ReadAt;
use std::sync::Arc;

// Shared handle to a ReadAt (the reference slices of interface values alias; here the readers are
// shared behind a mutex so the parallel reads can borrow them).
pub type ReaderAtShared = Arc<tokio::sync::Mutex<Box<dyn ReadAt>>>;
