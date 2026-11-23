
// TODO(port): redigo redis.Conn / redis.Pool -> `redis` crate; thin aliases kept so the structure matches.
#[cfg(feature = "redis")]
pub(crate) type RedisConn = ::redis::Connection;
