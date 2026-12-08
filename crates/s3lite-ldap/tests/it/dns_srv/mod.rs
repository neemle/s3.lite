//! LDAP `srv_record_name`: the DNS SRV client behind `Config::Connect` (DOS-83) against the reference resolver.
//! tests/fixtures/reference_dnssrv/cases.json is produced by the generator (tests/fixtures/reference_dnssrv/gen/main.go): the answers and error
//! texts of `net.Resolver.LookupSRV` for scripted DNS replies; a UDP stub replays the same replies here. The other tests cover
//! what the reference fixture cannot: the TCP fallback, several servers, timeouts, retries, search lists and broken replies.

mod conf_are;
mod replies_are;

