use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, store};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;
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
    let (host, port) = mysql_host_port(mysql_net_addr(netaddr)?)?;
    Ok(builder.ip_or_hostname(Some(host)).tcp_port(port).into())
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
fn mysql_host_port(address: &str) -> Result<(&str, u16)> {
    const DEFAULT_PORT: u16 = 3306;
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

// The statement of a slot; a closed target has none (Go: "sql: statement is closed").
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

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(MySQLTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "mysql".to_string() },
        args,
        update_stmt: std::sync::Mutex::new(None),
        delete_stmt: std::sync::Mutex::new(None),
        insert_stmt: std::sync::Mutex::new(None),
        db: std::sync::Mutex::new(None),
        store: queue_store,
        logger_once,
        quit_ch,
    });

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
    let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-mysql-", id));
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
