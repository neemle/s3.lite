use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{RedisArgs, RedisTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use crate::redis_target::redis::Redis;
use crate::redis_target::target_an::{args_for, target_for};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_server_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("redis-full");
    let target = target_for(&dead_addr(), NAMESPACE_FORMAT, |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    // no replay may run in the background: the test drives the replay of the stored event itself
    target.quit_ch.cancel();
    target.save(ev("b", "one")).unwrap();
    assert!(target.save(ev("b", "two")).unwrap_err().to_string().contains("limit"));
    let key = target.store().unwrap().list_all().pop().unwrap();
    assert!(target.send_from_store(key).is_err());
    assert_eq!(target.store().unwrap().length(), 1, "an event that could not be sent stays queued");
    target.close().unwrap();
}

#[test]
fn a_password_without_a_user_is_sent_as_the_only_argument_of_auth() {
    let _e = clean();
    let redis = Redis::start();
    redis.behaviour.lock().password = Some("s3cret".to_string());
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |args| args.password = "s3cret".to_string());
    assert!(target.is_active().unwrap());
    assert_eq!(redis.words_of("AUTH")[0], ["AUTH", "s3cret"]);
}

#[test]
fn the_pool_hands_out_idle_connections_and_drops_stale_sick_and_surplus_ones() {
    let _e = clean();
    let redis = Redis::start();
    let dials = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let sick = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (address, counted, unwell) = (redis.address.clone(), dials.clone(), sick.clone());
    let pool = target::RedisPool::new(
        1,
        std::time::Duration::from_millis(100),
        Box::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(::redis::Client::open(format!("redis://{address}"))?.get_connection()?)
        }),
        Box::new(move |connection, _used| if unwell.load(std::sync::atomic::Ordering::SeqCst) { anyhow::bail!("sick") } else { Ok(::redis::cmd("PING").query::<()>(connection)?) }),
    );
    let dialed = || dials.load(std::sync::atomic::Ordering::SeqCst);
    let first = pool.get_value().unwrap();
    assert_eq!(dialed(), 1);
    pool.put(first);
    let borrowed = pool.get_value().unwrap();
    assert_eq!(dialed(), 1, "the idle connection is borrowed, after a health check");
    let surplus = pool.get_value().unwrap();
    assert_eq!(dialed(), 2);
    pool.put(borrowed);
    pool.put(surplus);
    pool.put(pool.get_value().unwrap());
    assert_eq!(dialed(), 2, "only one connection is kept idle");
    std::thread::sleep(std::time::Duration::from_millis(150));
    pool.put(pool.get_value().unwrap());
    assert_eq!(dialed(), 3, "a connection idle for too long is dropped and a new one is dialed");
    sick.store(true, std::sync::atomic::Ordering::SeqCst);
    let replacement = pool.get_value().unwrap();
    assert_eq!(dialed(), 4, "a connection that fails the health check is dropped and a new one is dialed");
    pool.close().unwrap();
    pool.put(replacement);
    assert!(pool.get_value().err().expect("a closed pool dials nothing").to_string().contains("get on closed pool"));
}

#[test]
fn a_relative_queue_directory_is_refused_and_an_absolute_one_is_not() {
    let mut args = args_for("redis.test:6379", NAMESPACE_FORMAT);
    args.queue_dir = "/absolute/queue".to_string();
    args.ensure_valid().unwrap();
    args.queue_dir = "relative".to_string();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

#[test]
fn a_pool_without_an_idle_timeout_keeps_its_connections_for_good() {
    let _e = clean();
    let redis = Redis::start();
    let dials = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (address, counted) = (redis.address.clone(), dials.clone());
    let pool = target::RedisPool::new(
        2,
        std::time::Duration::ZERO,
        Box::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(::redis::Client::open(format!("redis://{address}"))?.get_connection()?)
        }),
        Box::new(|connection, _used| Ok(::redis::cmd("PING").query::<()>(connection)?)),
    );
    pool.put(pool.get_value().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(30));
    pool.put(pool.get_value().unwrap());
    assert_eq!(dials.load(std::sync::atomic::Ordering::SeqCst), 1, "an idle connection is reused however long it has been idle");
}
