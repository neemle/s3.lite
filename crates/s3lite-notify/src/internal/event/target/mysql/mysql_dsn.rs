use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, store};
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::store_dir;
use crate::internal::event::target::mysql::MySQLArgs;
#[cfg(feature = "mysql")]
use crate::internal::event::target::mysql::MySQLTarget;

#[cfg(all(test, feature = "mysql"))]
#[path = "mysql_dsn_tests.rs"]
mod tests;

// fmt.Sprintf(tmpl, table) for the single-%s templates above
pub(super) fn mysql_fmt(tmpl: &str, table: &str) -> String {
    tmpl.replacen("%s", table, 1)
}

// mysql.ParseDSN: [user[:password]@][net[(addr)]]/dbname[?param1=value1&...]
#[cfg(feature = "mysql")]
pub fn mysql_parse_dsn(dsn: &str) -> Result<::mysql::Opts> {
    parse_dsn(dsn, false)
}

// The parse a connection needs: the port of a TCP address must be one a connection can use, which the parse of a DSN alone
// does not ask (a DSN with a port of no use is valid, and its connection fails).
#[cfg(feature = "mysql")]
pub(super) fn mysql_parse_dsn_for_dial(dsn: &str) -> Result<::mysql::Opts> {
    parse_dsn(dsn, true)
}

#[cfg(feature = "mysql")]
fn parse_dsn(dsn: &str, dialing: bool) -> Result<::mysql::Opts> {
    let Some(slash) = dsn.rfind('/') else {
        return Err(anyhow!("invalid DSN: missing the slash separating the database name"));
    };
    let (left, rest) = (&dsn[..slash], &dsn[slash + 1..]);
    let (dbname, params) = match rest.find('?') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    if url::form_urlencoded::parse(params.as_bytes()).any(|(key, value)| {
        key == "tls" && value != "0" && !value.eq_ignore_ascii_case("false") && !value.eq_ignore_ascii_case("f")
    }) {
        return Err(anyhow!("MySQL notification TLS is unsupported by this build"));
    }
    let (userinfo, netaddr) = match left.rfind('@') {
        Some(i) => (&left[..i], &left[i + 1..]),
        None => ("", left),
    };
    let (user, pass) = match userinfo.find(':') {
        Some(i) => (&userinfo[..i], &userinfo[i + 1..]),
        None => (userinfo, ""),
    };
    let builder = ::mysql::OptsBuilder::new()
        .user(Some(user))
        .pass(Some(pass))
        .db_name(if dbname == "" { None } else { Some(dbname) });
    if let Some(socket) = netaddr.strip_prefix("unix(").and_then(|addr| addr.strip_suffix(')')) {
        return Ok(builder.socket(Some(socket)).into());
    }
    let (host, port) = dsn_endpoint(netaddr, dialing)?;
    Ok(builder.ip_or_hostname(Some(host)).tcp_port(port).into())
}

// The host and the port of the network address of a DSN.
#[cfg(feature = "mysql")]
fn dsn_endpoint(netaddr: &str, dialing: bool) -> Result<(&str, u16)> {
    let address = mysql_net_addr(netaddr)?;
    match mysql_host_port(address) {
        Err(error) if dialing => Err(error),
        // the address keeps its host, the connection cannot be made; a parse alone takes the default port
        Err(_) => Ok((address.rsplit_once(':').map_or(address, |(host, _)| host), DEFAULT_PORT)),
        Ok(parts) => Ok(parts),
    }
}

// net(addr) -> addr
#[cfg(feature = "mysql")]
fn mysql_net_addr(netaddr: &str) -> Result<&str> {
    // A network address must end the connection prefix. An unescaped slash in a query value can otherwise hide TLS settings.
    if let Some((_, address)) = netaddr.split_once('(') {
        return address.strip_suffix(')').ok_or_else(|| anyhow!("invalid DSN: malformed MySQL network address"));
    }
    if netaddr.contains(['/', '?', ')']) {
        return Err(anyhow!("invalid DSN: malformed MySQL network address"));
    }
    Ok("127.0.0.1:3306")
}

#[cfg(feature = "mysql")]
const DEFAULT_PORT: u16 = 3306;

#[cfg(feature = "mysql")]
fn mysql_host_port(address: &str) -> Result<(&str, u16)> {
    if address.starts_with('[') && address.ends_with(']') {
        return Ok((address, DEFAULT_PORT));
    }
    match address.rsplit_once(':') {
        Some((host, "")) => Ok((host, DEFAULT_PORT)),
        Some((host, port)) => port.parse::<u16>()
            .map(|port| (host, port))
            .map_err(|_| anyhow!("invalid MySQL TCP port")),
        None => Ok((address, DEFAULT_PORT)),
    }
}

// The statement of a slot; a closed target has none.
pub(super) fn prepared(slot: &std::sync::Mutex<Option<String>>) -> Result<String> {
    slot.lock().unwrap().clone().ok_or_else(|| anyhow!("sql: statement is closed"))
}

// NewMySQLTarget - creates new MySQL target.
#[cfg(feature = "mysql")]
pub fn new_my_sql_target(id: &str, args: MySQLArgs, logger_once: logger::LogOnce) -> Result<Arc<MySQLTarget>> {
    let mut args = args;
    let queue_store = open_my_sql_queue_store(id, &args)?;

    if args.dsn == "" {
        args.dsn = mysql_dsn_from_fields(&args);
    }

    let target = Arc::new(MySQLTarget::new(id, args, logger_once, queue_store));

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

// The queue store of the target; None when no queue dir is configured.
#[cfg(feature = "mysql")]
fn open_my_sql_queue_store(id: &str, args: &MySQLArgs) -> Result<Option<Arc<dyn store::Store<event::Event>>>> {
    if args.queue_dir.is_empty() {
        return Ok(None);
    }
    let queue_dir = store_dir(&args.queue_dir, "mysql", id);
    let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
    if let Err(error) = qs.open() {
        return Err(anyhow!("unable to initialize the queue store of MySQL `{id}`: {error}"));
    }
    Ok(Some(Arc::new(qs)))
}

// mysql.Config{User, Passwd, Net: "tcp", Addr, DBName, AllowNativePasswords: true, CheckConnLiveness: true}.FormatDSN()
#[cfg(feature = "mysql")]
fn mysql_dsn_from_fields(args: &MySQLArgs) -> String {
    let address = args.host.string() + ":" + &args.port;
    let mut dsn = String::new();
    if args.user != "" || args.password != "" {
        dsn += &args.user;
        if args.password != "" {
            dsn += ":";
            dsn += &args.password;
        }
        dsn += "@";
    }
    dsn += &format!("tcp({address})");
    dsn += "/";
    dsn += &args.database;
    dsn
}
