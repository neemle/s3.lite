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
use crate::internal::event::target::postgresql::psql_conn::{prepared, psql_block, psql_fmt};
use crate::internal::event::target::postgresql::constants::{PSQL_CREATE_ACCESS_TABLE, PSQL_CREATE_NAMESPACE_TABLE, PSQL_DELETE_ROW, PSQL_INSERT_ROW, PSQL_TABLE_EXISTS, PSQL_UPDATE_ROW};
use crate::internal::event::target::postgresql::postgre_sql_args::PostgreSQLArgs;

// PostgreSQLTarget - PostgreSQL target.
#[cfg(feature = "postgres")]
pub struct PostgreSQLTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: PostgreSQLArgs,
    pub update_stmt: std::sync::Mutex<Option<PsqlStmt>>,
    pub delete_stmt: std::sync::Mutex<Option<PsqlStmt>>,
    pub insert_stmt: std::sync::Mutex<Option<PsqlStmt>>,
    pub db: std::sync::Mutex<Option<Arc<tokio_postgres::Client>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub conn_string: String,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "postgres")]
impl PostgreSQLTarget {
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

pub(super) fn db_client(&self) -> Result<Arc<tokio_postgres::Client>> {
        self.db.lock().unwrap().clone().ok_or_else(|| anyhow!("sql: database is closed"))
    }

// db.Ping()
    pub(super) fn db_ping(&self) -> Result<()> {
        self.db_client().and_then(|client| {
            if client.is_closed() {
                return Err(anyhow!("invalid connection"));
            }
            psql_block(client.simple_query("SELECT 1")).map(|_rows| ()).map_err(Error::from)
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
                        return psql_block(client.execute(stmt.as_str(), &[&key])).map(|_rows| ()).map_err(Error::from);
                    }
                    psql_block(client.execute(stmt.as_str(), &[&key, &data])).map(|_rows| ()).map_err(Error::from)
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
                self.db_client().and_then(|client| psql_block(client.execute(stmt.as_str(), &[&event_time, &data])).map(|_rows| ()).map_err(Error::from))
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
        self.db_client().and_then(|client| {
            let exists = psql_block(client.execute(psql_fmt(PSQL_TABLE_EXISTS, &self.args.table).as_str(), &[]));
            EventFormat::parse(&self.args.format).and_then(|format| {
                let created = if exists.is_err() {
                    let create_stmt = match format {
                        EventFormat::Namespace => PSQL_CREATE_NAMESPACE_TABLE,
                        EventFormat::Access => PSQL_CREATE_ACCESS_TABLE,
                    };
                    psql_block(client.execute(psql_fmt(create_stmt, &self.args.table).as_str(), &[])).map(|_rows| ()).map_err(Error::from)
                } else {
                    Ok(())
                };
                created.map(|()| match format {
                    EventFormat::Namespace => {
                        // insert or update statement
                        *self.update_stmt.lock().unwrap() = Some(psql_fmt(PSQL_UPDATE_ROW, &self.args.table)); // db.Prepare
                        // delete statement
                        *self.delete_stmt.lock().unwrap() = Some(psql_fmt(PSQL_DELETE_ROW, &self.args.table)); // db.Prepare
                    }
                    EventFormat::Access => {
                        // insert statement
                        *self.insert_stmt.lock().unwrap() = Some(psql_fmt(PSQL_INSERT_ROW, &self.args.table)); // db.Prepare
                    }
                })
            })
        })
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_postgre_sql())
    }

pub(crate) fn init_postgre_sql(&self) -> Result<()> {
        // TODO(port): SetMaxOpenConns - a single connection is used
        self.connect()
            .and_then(|client| {
                *self.db.lock().unwrap() = Some(Arc::new(client));
                // target.db.Close() when the first ping or the table creation fails
                self.ping_and_prepare().inspect_err(|_| *self.db.lock().unwrap() = None)
            })
            .and_then(|()| self.check_active())
    }

// sql.Open("postgres", target.connString)
    // TODO(port): lib/pq sslmode handling; NoTls is used here
    // the connection task must be spawned from inside the runtime context (init runs on a plain thread)
    fn connect(&self) -> Result<tokio_postgres::Client> {
        let conn_string = self.conn_string.clone();
        psql_block(async move {
            let (client, connection) = tokio_postgres::connect(&conn_string, tokio_postgres::NoTls).await?;
            tokio::spawn(async move {
                let _ = connection.await;
            });
            Ok::<_, tokio_postgres::Error>(client)
        })
        .map_err(Error::from)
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
