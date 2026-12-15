use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::{Arc, Mutex};
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::EventFormat;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{json_bytes};
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_conn_err};
use crate::internal::event::target::mysql::SqlStmt;
use crate::internal::event::target::mysql::constants::{MYSQL_CREATE_ACCESS_TABLE, MYSQL_CREATE_NAMESPACE_TABLE, MYSQL_DELETE_ROW, MYSQL_INSERT_ROW, MYSQL_TABLE_EXISTS, MYSQL_UPDATE_ROW};
use crate::internal::event::target::mysql::mysql_dsn::{mysql_fmt, prepared};
#[cfg(feature = "mysql")]
use crate::internal::event::target::mysql::mysql_dsn::mysql_parse_dsn_for_dial;
#[cfg(feature = "mysql")]
use s3lite_notify_adapters::mysql::{Connection, Dial, connect};
use crate::internal::event::target::mysql::MySQLArgs;

#[cfg(all(test, feature = "mysql"))]
#[path = "my_sql_target_tests.rs"]
mod tests;

// MySQLTarget - MySQL target.
#[cfg(feature = "mysql")]
pub struct MySQLTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: MySQLArgs,
    pub update_stmt: std::sync::Mutex<Option<SqlStmt>>,
    pub delete_stmt: std::sync::Mutex<Option<SqlStmt>>,
    pub insert_stmt: std::sync::Mutex<Option<SqlStmt>>,
    dial: Dial,
    db: Mutex<Option<Connection>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,

    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "mysql")]
impl MySQLTarget {
    pub(super) fn new(
        id: &str,
        args: MySQLArgs,
        logger_once: logger::LogOnce,
        store: Option<Arc<dyn store::Store<event::Event>>>,
    ) -> Self {
        Self {
            init_once: Default::default(),
            id: event::TargetID { id: id.to_string(), name: "mysql".to_string() },
            args,
            update_stmt: Mutex::new(None),
            delete_stmt: Mutex::new(None),
            insert_stmt: Mutex::new(None),
            dial: Arc::new(connect),
            db: Mutex::new(None),
            store,
            logger_once,
            quit_ch: tokio_util::sync::CancellationToken::new(),
        }
    }

// ID - returns target ID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

// Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

// Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

// The connection pool; a closed database has none.
    fn pool(&self) -> Result<Connection> {
        self.db.lock().unwrap().clone().ok_or_else(|| anyhow!("sql: database is closed"))
    }

// db.Ping()
    pub(super) fn db_ping(&self) -> Result<()> {
        self.pool()?.ping()
    }

// db.Exec(query, params...)
    pub(super) fn db_exec<P: Into<::mysql::params::Params>>(&self, query: &str, parameters: P) -> Result<()> {
        self.pool()?.execute(query, parameters.into())
    }

// IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

pub fn check_active(&self) -> Result<()> {
        self.db_ping().map_err(not_connected_if_conn_err)
    }

// Save - saves the events to the store which will be replayed when the SQL connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

// send - sends an event to the mysql.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        EventFormat::parse(&self.args.format).and_then(|format| match format {
            EventFormat::Namespace => self.send_namespace(event_data),
            EventFormat::Access => self.send_access(event_data),
        })
    }

// The namespace format: a row per object, deleted with the object.
    fn send_namespace(&self, event_data: event::Event) -> Result<()> {
        crate::pkg::url::query_unescape(&event_data.s3.object.key).and_then(|object_name| {
            let key = event_data.s3.bucket.name.clone() + "/" + &object_name;

            if event_data.event_name == event::OBJECT_REMOVED_DELETE {
                return prepared(&self.delete_stmt).and_then(|stmt| self.db_exec(&stmt, (key,)));
            }
            let data = json_bytes(&serde_json::json!({ "Records": vec![event_data] }));

            prepared(&self.update_stmt).and_then(|stmt| self.db_exec(&stmt, (key, data)))
        })
    }

// The access format: a row per event.
    fn send_access(&self, event_data: event::Event) -> Result<()> {
        // time.Parse(event.AMZTimeFormat, ...)
        chrono::NaiveDateTime::parse_from_str(&event_data.event_time, "%Y-%m-%dT%H:%M:%S%.3fZ").map_err(Error::from).and_then(|event_time| {
            let data = json_bytes(&serde_json::json!({ "Records": vec![event_data] }));

            prepared(&self.insert_stmt).and_then(|stmt| self.db_exec(&stmt, (event_time.format("%Y-%m-%d %H:%M:%S%.6f").to_string(), data)))
        })
    }

// SendFromStore - reads an event from store and sends it to MySQL.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()
            .and_then(|()| self.check_active())
            .and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data).map_err(not_connected_if_conn_err)))
    }

// Close - closes underneath connections to MySQL database.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        // FIXME: log returned error. ignore time being.
        *self.update_stmt.lock().unwrap() = None;
        *self.delete_stmt.lock().unwrap() = None;
        *self.insert_stmt.lock().unwrap() = None;
        *self.db.lock().unwrap() = None; // db.Close(): pool dropped
        Ok(())
    }

// Executes the table creation statements.
    pub(crate) fn execute_stmts(&self) -> Result<()> {
        self.execute_stmts_with(|sql| self.db_exec(sql, ()))
    }

    fn execute_stmts_with(&self, mut execute: impl FnMut(&str) -> Result<()>) -> Result<()> {
        let table = &self.args.table;
        let exists = execute(&mysql_fmt(MYSQL_TABLE_EXISTS, table)).is_ok();
        let format = EventFormat::parse(&self.args.format)?;
        if !exists {
            let create = match format {
                EventFormat::Namespace => MYSQL_CREATE_NAMESPACE_TABLE,
                EventFormat::Access => MYSQL_CREATE_ACCESS_TABLE,
            };
            execute(&mysql_fmt(create, table))?;
        }
        match format {
            EventFormat::Namespace => {
                *self.update_stmt.lock().unwrap() = Some(mysql_fmt(MYSQL_UPDATE_ROW, table));
                *self.delete_stmt.lock().unwrap() = Some(mysql_fmt(MYSQL_DELETE_ROW, table));
            }
            EventFormat::Access => {
                *self.insert_stmt.lock().unwrap() = Some(mysql_fmt(MYSQL_INSERT_ROW, table));
            }
        }
        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_my_sql()).map_err(not_connected_if_conn_err)
    }

pub(crate) fn init_my_sql(&self) -> Result<()> {
        // if args.MaxOpenConnections > 0 { target.db.SetMaxOpenConns(...) } -> applied via PoolConstraints in open_pool
        self.open_pool()
            .and_then(|pool| {
                *self.db.lock().unwrap() = Some(pool);
                // target.db.Close() when the first ping or the table creation fails
                self.ping_and_prepare().inspect_err(|_| *self.db.lock().unwrap() = None)
            })
            .and_then(|()| self.check_active())
    }

// sql.Open("mysql", args.DSN); failures are logged.
    fn open_pool(&self) -> Result<Connection> {
        let args = &self.args;
        let constraints = ::mysql::PoolConstraints::new(0, if args.max_open_connections > 0 { args.max_open_connections as usize } else { 100 }).unwrap_or_default();
        mysql_parse_dsn_for_dial(&args.dsn)
            .and_then(|options| {
                let pool_options = ::mysql::PoolOpts::default().with_constraints(constraints);
                let options = ::mysql::OptsBuilder::from_opts(options).pool_opts(pool_options);
                (self.dial)(options.into())
            })
            .inspect_err(|err| self.log_failure(err))
    }

// Pings the server, then creates the tables and statements; the error of the first step that fails.
    // A refused or reset connection is the normal "target offline" case and not logged.
    fn ping_and_prepare(&self) -> Result<()> {
        self.db_ping()
            .inspect_err(|error| log_unless_offline(&self.logger_once, &self.id, error))
            .and_then(|()| self.execute_stmts().inspect_err(|error| self.log_failure(error)))
    }

fn log_failure(&self, err: &Error) {
        (self.logger_once)(&Ctx::background(), Some(err), &self.id().string(), &[]);
    }
}

#[cfg(feature = "mysql")]
impl store::Target for MySQLTarget {
    fn name(&self) -> String {
        MySQLTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        MySQLTarget::send_from_store(self, key)
    }
}

#[cfg(all(test, feature = "mysql"))]
#[path = "mysql_pool_tests.rs"]
mod pool_tests;
