//! Tests for the msgp types that are ported by hand (DOS-83 M2b): VolsInfo, rstats, localLockMap, metacache,
//! WalkOptions, the bucket/site replication stats, the Prometheus metric types, TierConfigMgr and the
//! scalar aliases. The expected bytes are DERIVED from the Go `*_gen.go` bodies (map sizes and key order as
//! the generated MarshalMsg writes them, tinylib encodings of the values), they are not captured from a running
//! Go server: no fixture of these types ships in go-src. The admin_types types (TimedErrStats, RStat, LatencyStat,
//! TierConfig) come from the madmin-go module, which is not in go-src: their wire names are UNVERIFIED.

mod replication_assert;
mod assert_roundtrip;
mod xor_shift;
mod go_time_field;

