//! `internal::config::dns` CoreDNS store against the fake gateway: the records it writes, finds and removes, and the
//! key layout they live under (`/<coredns_path>/<reversed domain labels>/<bucket>/<ip>`).

mod put_bucket;
mod domain_that;

use put_bucket::{opts, store};
