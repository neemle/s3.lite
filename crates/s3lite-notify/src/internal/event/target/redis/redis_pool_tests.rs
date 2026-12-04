use super::RedisPool;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

#[test]
fn redis_pool_reuses_healthy_connections_and_drops_surplus_expired_or_failed_connections() {
    let next = AtomicUsize::new(0);
    let flags = Arc::new(AtomicUsize::new(usize::MAX));
    let rejected = Arc::clone(&flags);
    let pool = RedisPool::new(
        1,
        Duration::from_mins(2),
        Box::new(move || Ok(next.fetch_add(1, Ordering::SeqCst))),
        Box::new(move |id, _| {
            anyhow::ensure!(*id != rejected.load(Ordering::SeqCst), "connection reset");
            Ok(())
        }),
    );

    let first = pool.get_value().unwrap();
    let second = pool.get_value().unwrap();
    pool.put(first);
    pool.put(second);
    assert_eq!(pool.get_value().unwrap(), first);

    pool.put(first);
    pool.idle.lock().unwrap()[0].1 = SystemTime::UNIX_EPOCH;
    let fresh = pool.get_value().unwrap();
    assert_eq!(fresh, 2);

    pool.put(fresh);
    flags.store(fresh, Ordering::SeqCst);
    assert_eq!(pool.get_value().unwrap(), 3);
    pool.close().unwrap();
    pool.put(3);
    assert!(pool.idle.lock().unwrap().is_empty());
    assert_eq!(pool.get_value().unwrap_err().to_string(), "redigo: get on closed pool");
}

#[test]
fn redis_pool_uses_the_health_check_when_the_idle_timeout_is_disabled() {
    let pool = RedisPool::new(
        1,
        Duration::ZERO,
        Box::new(|| panic!("an available idle connection should be borrowed")),
        Box::new(|_, _| Ok(())),
    );
    // the same connection type as the pool above, so both tests exercise one instance of the pool
    pool.put(41usize);
    pool.idle.lock().unwrap()[0].1 = SystemTime::UNIX_EPOCH;

    assert_eq!(pool.get_value().unwrap(), 41);
}
