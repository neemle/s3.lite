//! When a replicated version may replace a protected stored one: only when it changes neither the protection (retention,
//! customer-key encryption and its framing) nor a single byte of the data. The content of both is read and compared, never the
//! ETag or the checksum a sender asserts.

mod same_that;
mod an_one;
mod counters;
mod constants;
mod guard_lookup;

