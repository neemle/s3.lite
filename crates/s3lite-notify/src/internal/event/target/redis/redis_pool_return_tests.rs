use super::RedisPool;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::Duration;

struct Connection(Arc<AtomicBool>);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn redis_pool_drops_a_returned_connection_when_shutdown_wins_the_idle_lock() {
    let connection_dropped = Arc::new(AtomicBool::new(false));
    let pool = RedisPool::new(
        1,
        Duration::ZERO,
        Box::new(|| panic!("returning a connection does not dial")),
        Box::new(|_, _| Ok(())),
    );

    pool.put_with(Connection(Arc::clone(&connection_dropped)), || {
        // Close wins the mutex while a caller is returning a borrowed connection.
        pool.close().unwrap();
        pool.idle.lock().unwrap()
    });

    assert!(connection_dropped.load(Ordering::SeqCst));
    assert!(pool.idle.lock().unwrap().is_empty());
}
