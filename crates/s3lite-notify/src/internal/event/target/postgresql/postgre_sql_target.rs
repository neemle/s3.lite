use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::{Arc, Mutex};
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{EventFormat, deliver_stored, log_unless_offline, not_connected_if_conn_err};
use crate::internal::event::target::postgresql::PsqlStmt;
use crate::internal::event::target::postgresql::psql_conn::{prepared, psql_fmt};
#[cfg(feature = "postgres")]
use s3lite_notify_adapters::postgres::{Connection, Dial};
#[cfg(feature = "postgres")]
use crate::internal::event::target::postgresql::psql_tls::dial;
use crate::internal::event::target::postgresql::constants::{PSQL_CREATE_ACCESS_TABLE, PSQL_CREATE_NAMESPACE_TABLE, PSQL_DELETE_ROW, PSQL_INSERT_ROW, PSQL_TABLE_EXISTS, PSQL_UPDATE_ROW};
use crate::internal::event::target::postgresql::PostgreSQLArgs;

#[cfg(all(test, feature = "postgres"))]
#[path = "postgre_sql_target_tests.rs"]
mod tests;

#[cfg(all(test, feature = "postgres"))]
#[path = "postgres_delivery_tests.rs"]
mod delivery_tests;

// PostgreSQLTarget - PostgreSQL target.
#[cfg(feature = "postgres")]
pub struct PostgreSQLTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: PostgreSQLArgs,
    pub update_stmt: std::sync::Mutex<Option<PsqlStmt>>,
    pub delete_stmt: std::sync::Mutex<Option<PsqlStmt>>,
    pub insert_stmt: std::sync::Mutex<Option<PsqlStmt>>,
    dial: Dial,
    db: Mutex<Option<Connection>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub conn_string: String,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "postgres")]
impl PostgreSQLTarget {
    pub(super) fn new(
        id: &str,
        args: PostgreSQLArgs,
        conn_string: String,
        logger_once: logger::LogOnce,
        store: Option<Arc<dyn store::Store<event::Event>>>,
    ) -> Self {
        Self {
            init_once: Default::default(),
            id: event::TargetID { id: id.to_string(), name: "postgresql".to_string() },
            args,
            update_stmt: Mutex::new(None),
            delete_stmt: Mutex::new(None),
            insert_stmt: Mutex::new(None),
            dial: Arc::new(dial),
            db: Mutex::new(None),
            store,
            conn_string,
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

fn db_client(&self) -> Result<Connection> {
        self.db.lock().unwrap().clone().ok_or_else(|| anyhow!("sql: database is closed"))
    }

// db.Ping()
    pub(super) fn db_ping(&self) -> Result<()> {
        self.db_client().and_then(|client| {
            if client.is_closed() {
                return Err(anyhow!("invalid connection"));
            }
            client.ping()
        })
    }

// IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

pub fn check_active(&self) -> Result<()> {
        self.db_ping().map_err(not_connected_if_conn_err)
    }

// Save - saves the events to the store if questore is configured, which will be replayed when the PostgreSQL connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }

        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

// send - sends an event to the PostgreSQL.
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
            let delete = event_data.event_name == event::OBJECT_REMOVED_DELETE;
            let data = serde_json::json!({ "Records": vec![event_data] });

            prepared(if delete { &self.delete_stmt } else { &self.update_stmt }).and_then(|stmt| {
                self.db_client().and_then(|client| {
                    if delete {
                        return client.execute(&stmt, &[&key]);
                    }
                    client.execute(&stmt, &[&key, &data])
                })
            })
        })
    }

// The access format: a row per event.
    fn send_access(&self, event_data: event::Event) -> Result<()> {
        // time.Parse(event.AMZTimeFormat, ...)
        chrono::NaiveDateTime::parse_from_str(&event_data.event_time, "%Y-%m-%dT%H:%M:%S%.3fZ").map_err(Error::from).and_then(|event_time| {
            let event_time = chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(event_time, chrono::Utc);

            let data = serde_json::json!({ "Records": vec![event_data] });

            prepared(&self.insert_stmt).and_then(|stmt| {
                self.db_client().and_then(|client| client.execute(&stmt, &[&event_time, &data]))
            })
        })
    }

// SendFromStore - reads an event from store and sends it to PostgreSQL.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()
            .and_then(|()| self.check_active())
            .and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data).map_err(not_connected_if_conn_err)))
    }

// Close - closes underneath connections to PostgreSQL database.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        // FIXME: log returned error. ignore time being.
        *self.update_stmt.lock().unwrap() = None;
        *self.delete_stmt.lock().unwrap() = None;
        *self.insert_stmt.lock().unwrap() = None;
        *self.db.lock().unwrap() = None; // target.db.Close(): client dropped, connection task ends
        Ok(())
    }

// Executes the table creation statements.
    pub(crate) fn execute_stmts(&self) -> Result<()> {
        let client = self.db_client()?;
        self.execute_stmts_with(|sql| client.execute(sql, &[]))
    }

    fn execute_stmts_with(&self, mut execute: impl FnMut(&str) -> Result<()>) -> Result<()> {
        let table = &self.args.table;
        let exists = execute(&psql_fmt(PSQL_TABLE_EXISTS, table)).is_ok();
        let format = EventFormat::parse(&self.args.format)?;
        if !exists {
            let create = match format {
                EventFormat::Namespace => PSQL_CREATE_NAMESPACE_TABLE,
                EventFormat::Access => PSQL_CREATE_ACCESS_TABLE,
            };
            execute(&psql_fmt(create, table))?;
        }
        match format {
            EventFormat::Namespace => {
                *self.update_stmt.lock().unwrap() = Some(psql_fmt(PSQL_UPDATE_ROW, table));
                *self.delete_stmt.lock().unwrap() = Some(psql_fmt(PSQL_DELETE_ROW, table));
            }
            EventFormat::Access => {
                *self.insert_stmt.lock().unwrap() = Some(psql_fmt(PSQL_INSERT_ROW, table));
            }
        }
        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_postgre_sql()).map_err(not_connected_if_conn_err)
    }

pub(crate) fn init_postgre_sql(&self) -> Result<()> {
        (self.dial)(&self.conn_string)
            .and_then(|client| {
                *self.db.lock().unwrap() = Some(client);
                // target.db.Close() when the first ping or the table creation fails
                self.ping_and_prepare().inspect_err(|_| *self.db.lock().unwrap() = None)
            })
            .and_then(|()| self.check_active())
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

#[cfg(feature = "postgres")]
impl store::Target for PostgreSQLTarget {
    fn name(&self) -> String {
        PostgreSQLTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        PostgreSQLTarget::send_from_store(self, key)
    }
}
