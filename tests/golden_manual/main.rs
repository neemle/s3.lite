//! Tests for the msgp types that are ported by hand (DOS-83 M2b): VolsInfo, rstats, localLockMap, metacache,
//! WalkOptions, the bucket/site replication stats, the Prometheus metric types, TierConfigMgr and the scalar
//! aliases. The expected bytes are DERIVED from the reference bodies (map sizes and key order as the generated
//! MarshalMsg writes them, tinylib encodings of the values), they are not captured from a running the reference
//! server: no fixture of these types ships in the reference tree. The admin_types types (TimedErrStats, RStat,
//! LatencyStat, TierConfig) come from the madmin module, which is not in the reference tree: their wire names are
//! UNVERIFIED.

#[path = "../vendor_fixture/mod.rs"]
mod vendor_fixture;
mod replication_assert;
mod assert_roundtrip;
mod xor_shift;
mod time_field;

