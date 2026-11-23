use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::EventFormat;
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_conn_err};
#[cfg(feature = "mysql")]
use mysql::prelude::Queryable;
use crate::internal::event::target::mysql::my_sql_args::MySQLArgs;
#[cfg(feature = "mysql")]
use crate::internal::event::target::mysql::my_sql_target::MySQLTarget;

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
    let (dbname, _params) = match rest.find('?') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let (userinfo, netaddr) = match left.rfind('@') {
        Some(i) => (&left[..i], &left[i + 1..]),
        None => ("", left),
    };
    let (user, pass) = match userinfo.find(':') {
        Some(i) => (&userinfo[..i], &userinfo[i + 1..]),
        None => (userinfo, ""),
    };
    let (host, port) = mysql_host_port(mysql_net_addr(netaddr));
    let builder = ::mysql::OptsBuilder::new()
        .user(Some(user))
        .pass(Some(pass))
        .ip_or_hostname(Some(host))
        .tcp_port(port)
        .db_name(if dbname == "" { None } else { Some(dbname) });
    Ok(builder.into())
}

// net(addr) -> addr
#[cfg(feature = "mysql")]
fn mysql_net_addr(netaddr: &str) -> &str {
    match (netaddr.find('('), netaddr.rfind(')')) {
        (Some(open), Some(close)) if close > open => &netaddr[open + 1..close],
        _ => "127.0.0.1:3306",
    }
}

#[cfg(feature = "mysql")]
fn mysql_host_port(address: &str) -> (&str, u16) {
    match address.rfind(':') {
        Some(i) => (&address[..i], address[i + 1..].parse::<u16>().unwrap_or(3306)),
        None => (address, 3306),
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
