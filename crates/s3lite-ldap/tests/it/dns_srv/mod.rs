//! LDAP `srv_record_name`: the DNS SRV client behind `Config::Connect` (DOS-83) against the real Go resolver.
//! tests/fixtures/go_dnssrv/cases.json is produced by scripts/gen_go_dnssrv.sh (tests/fixtures/go_dnssrv/gen/main.go): the
//! answers and error texts of Go's `net.Resolver.LookupSRV` for scripted DNS replies; a UDP stub replays the same replies here.
//! The other tests cover what the Go fixture cannot: the TCP fallback, several servers, timeouts, retries, search lists
//! and broken replies.

mod conf_are;
mod replies_are;

use conf_are::{conf, lookup};
