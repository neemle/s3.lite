use crate::pkg::net as xnet;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{EventFormat, deliver_stored, log_unless_offline, not_connected_if_conn_err};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::postgresql::psql_stmt::PsqlStmt;
use crate::internal::event::target::postgresql::postgre_sql_args::PostgreSQLArgs;
#[cfg(feature = "postgres")]
use crate::internal::event::target::postgresql::postgre_sql_target::PostgreSQLTarget;

// Go blocking calls -> async tokio-postgres; bridge with block_on.
pub(super) fn psql_block<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

// fmt.Sprintf(tmpl, table) for the single-%s templates above
pub(super) fn psql_fmt(tmpl: &str, table: &str) -> String {
    tmpl.replacen("%s", table, 1)
}

// The statement of a slot; a closed target has none (Go: "sql: statement is closed").
pub(super) fn prepared(slot: &std::sync::Mutex<Option<PsqlStmt>>) -> Result<PsqlStmt> {
    slot.lock().unwrap().clone().ok_or_else(|| anyhow!("sql: statement is closed"))
}

// IsConnErr - To detect a connection error.
pub fn is_conn_err(err: &Error) -> bool {
    xnet::is_conn_refused_err(err)
        || err.to_string() == "sql: database is closed"
        || err.to_string() == "sql: statement is closed"
        || err.to_string() == "invalid connection"
}

// quoteConnParam renders a value for a libpq keyword/value connection string.
// Parameters are separated by whitespace, so an unquoted value containing a
// space is read as the start of the next keyword and the connection fails on a
// string the operator never wrote. Single quotes make the value opaque;
// backslash and the quote itself are the only characters that need escaping
// inside them.
//
// Quoting unconditionally rather than only when required keeps the two cases
// from diverging: libpq treats 'localhost' and localhost identically, so there
// is nothing to gain by deciding per value which form to emit.
pub fn quote_conn_param(value: &str) -> String {
    "'".to_string() + &value.replace('\\', "\\\\").replace('\'', "\\'") + "'"
}

// The libpq keyword/value connection string: the configured one, or one made of the separate settings.
pub fn psql_conn_string(args: &PostgreSQLArgs) -> String {
    if args.connection_string != "" {
        return args.connection_string.clone();
    }
    // libpq's keyword for the user is "user"; "username" is rejected by the server
    // as an unrecognized configuration parameter.
    let settings = [
        ("host", if args.host.is_blank() { String::new() } else { args.host.string() }),
        ("port", args.port.clone()),
        ("user", args.username.clone()),
        ("password", args.password.clone()),
        ("dbname", args.database.clone()),
    ];
    let parameters: Vec<String> = settings
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{key}={}", quote_conn_param(value)))
        .collect();
    parameters.join(" ")
}

// NewPostgreSQLTarget - creates new PostgreSQL target.
#[cfg(feature = "postgres")]
pub fn new_postgre_sql_target(id: &str, args: PostgreSQLArgs, logger_once: logger::LogOnce) -> Result<Arc<PostgreSQLTarget>> {
    let conn_str = psql_conn_string(&args);
    let queue_store = open_psql_queue_store(id, &args)?;

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(PostgreSQLTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "postgresql".to_string() },
        args,
        update_stmt: std::sync::Mutex::new(None),
        delete_stmt: std::sync::Mutex::new(None),
        insert_stmt: std::sync::Mutex::new(None),
        db: std::sync::Mutex::new(None),
        store: queue_store,
        conn_string: conn_str,
        logger_once,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

// The queue store of the target; None when no queue dir is configured.
#[cfg(feature = "postgres")]
fn open_psql_queue_store(id: &str, args: &PostgreSQLArgs) -> Result<Option<Arc<dyn store::Store<event::Event>>>> {
    if args.queue_dir.is_empty() {
        return Ok(None);
    }
    let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-postgresql-", id));
    let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
    if let Err(error) = qs.open() {
        return Err(anyhow!("unable to initialize the queue store of PostgreSQL `{id}`: {error}"));
    }
    Ok(Some(Arc::new(qs)))
}

// var errInvalidPsqlTablename = errors.New("invalid PostgreSQL table")
pub(crate) fn err_invalid_psql_tablename() -> Error {
    anyhow!("invalid PostgreSQL table")
}

pub fn validate_psql_table_name(name: &str) -> Result<()> {
    // check for quoted string (string may not contain a quote)
    let quoted = name.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).is_some_and(|inner| !inner.is_empty() && !inner.contains('"'));
    if quoted {
        return Ok(());
    }

    // normalize the name to letters, digits, _ or $
    let mut valid = true;
    let mut cleaned = String::new();
    for character in name.chars() {
        if character.is_alphabetic() {
            cleaned.push('a');
        } else if character.is_numeric() {
            cleaned.push('0');
        } else if character == '_' || character == '$' {
            cleaned.push(character);
        } else {
            valid = false;
            // return -1: dropped
        }
    }

    // check for simple name or quoted name
    // - letter/underscore followed by one or more letter/digit/underscore
    // - any text between quotes (text cannot contain a quote itself)
    // (the normalization above leaves letters, digits, `_` and `$` only)
    if valid && cleaned.starts_with(['a', '_']) {
        return Ok(());
    }

    Err(err_invalid_psql_tablename())
}
