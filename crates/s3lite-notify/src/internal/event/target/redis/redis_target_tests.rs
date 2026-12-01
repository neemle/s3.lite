use super::super::new_redis_target;
use super::RedisArgs;
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use std::io;
use std::sync::Arc;

#[test]
fn a_refused_redis_dial_is_reported_as_offline() {
    let args = RedisArgs {
        enable: true,
        addr: parse_host("redis.example:6379").unwrap(),
        key: "objects".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let mut target = new_redis_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    Arc::get_mut(pool).unwrap().dial = Box::new(|| {
        let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
        Err(::redis::RedisError::from(refused).into())
    });
    let mut record = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    record.s3.bucket.name = "archive".into();
    record.s3.object.key = "daily.json".into();

    let errors = [
        target.check_active().unwrap_err(),
        target.send(record.clone()).unwrap_err(),
        target.save(record).unwrap_err(),
    ];

    for error in errors {
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
}
