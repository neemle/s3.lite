use super::{MySQLArgs, MySQLTarget};
use super::super::new_my_sql_target;
use crate::internal::store;
use std::sync::{Arc, Mutex};

#[path = "mysql_delivery_tests.rs"]
mod delivery_tests;

fn target(format: &str) -> Arc<MySQLTarget> {
    let settings = MySQLArgs {
        enable: true,
        dsn: "archive@tcp(mysql.example:3306)/events".into(),
        table: "object_journal".into(),
        format: format.into(),
        ..Default::default()
    };
    settings.ensure_valid().unwrap();
    new_my_sql_target("archive", settings, Arc::new(|_, _, _, _| {})).unwrap()
}


// One recorder for every setup test. The closure type is the helper's, so the tests of the table setup drive a
// single instantiation of execute_stmts_with instead of one per test, and together they reach every arm of it.
fn recorder(calls: Arc<Mutex<Vec<String>>>, table_missing: bool, refuse_create: bool) -> impl FnMut(&str) -> anyhow::Result<()> {
    move |sql: &str| {
        let statement = sql.to_string();
        calls.lock().unwrap().push(statement);
        if sql.starts_with("SELECT") && table_missing {
            anyhow::bail!("table does not exist");
        }
        if sql.starts_with("CREATE") && refuse_create {
            anyhow::bail!("command denied to user");
        }
        Ok(())
    }
}

#[test]
fn mysql_initializes_the_namespace_table_and_prepares_keyed_changes() {
    let target = target("namespace");
    let error = target.check_active().unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));

    let statements = Arc::new(Mutex::new(Vec::new()));
    target.execute_stmts_with(recorder(statements.clone(), true, false)).unwrap();

    let statements = statements.lock().unwrap();
    assert_eq!(statements[0], "SELECT 1 FROM object_journal;");
    assert_eq!(statements.len(), 2);
    assert!(statements[1].starts_with("CREATE TABLE object_journal ("));
    assert!(statements[1].contains("key_hash"));
    let update = target.update_stmt.lock().unwrap();
    assert!(update.as_ref().unwrap().contains("ON DUPLICATE KEY UPDATE"));
    let delete = target.delete_stmt.lock().unwrap();
    assert!(delete.as_ref().unwrap().contains("WHERE key_hash = SHA2(?, 256)"));
    assert!(target.insert_stmt.lock().unwrap().is_none());
}

#[test]
fn mysql_keeps_an_existing_access_table_and_prepares_an_append_statement() {
    let target = target("access");
    let queries = Arc::new(Mutex::new(Vec::new()));
    target.execute_stmts_with(recorder(queries.clone(), false, false)).unwrap();

    assert_eq!(*queries.lock().unwrap(), vec!["SELECT 1 FROM object_journal;".to_string()]);
    assert_eq!(
        target.insert_stmt.lock().unwrap().as_deref(),
        Some("INSERT INTO object_journal (event_time, event_data) VALUES (?, ?);")
    );
    assert!(target.update_stmt.lock().unwrap().is_none());
    assert!(target.delete_stmt.lock().unwrap().is_none());

    target.close().unwrap();

    assert!(target.insert_stmt.lock().unwrap().is_none());
}

#[test]
fn mysql_save_reports_a_refused_first_connection_as_offline() {
    use s3lite_notify_adapters::mysql::MySqlConnection;
    use crate::internal::event::{Event, OBJECT_CREATED_PUT};
    use std::io::{Error, ErrorKind};

    struct RefusedConnection;

    impl MySqlConnection for RefusedConnection {
        fn ping(&self) -> anyhow::Result<()> {
            Err(Error::from(ErrorKind::ConnectionRefused).into())
        }

        fn execute(&self, sql: &str, _: mysql::Params) -> anyhow::Result<()> {
            panic!("attempted MySQL statement after refusal: {sql}");
        }
    }

    let mut target = target("namespace");
    Arc::get_mut(&mut target).unwrap().dial = Arc::new(|_| Ok(Arc::new(RefusedConnection)));
    let mut event = Event { event_name: OBJECT_CREATED_PUT, ..Default::default() };
    event.s3.bucket.name = "photos".into();
    event.s3.object.key = "cat.jpg".into();

    let error = target.save(event).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

// The access layout stores one row per event, so a missing access table is created with the append statement -
// the namespace columns never appear for it.
#[test]
fn mysql_creates_a_missing_access_table_and_prepares_the_append_statement() {
    let target = target("access");
    let statements = Arc::new(Mutex::new(Vec::new()));
    target.execute_stmts_with(recorder(statements.clone(), true, false)).unwrap();

    let statements = statements.lock().unwrap();
    assert_eq!(statements.len(), 2);
    assert!(statements[1].starts_with("CREATE TABLE object_journal ("), "{}", statements[1]);
    assert!(statements[1].contains("event_time"), "{}", statements[1]);
    assert!(!statements[1].contains("key_hash"), "the access table stores no object key");
    assert_eq!(
        target.insert_stmt.lock().unwrap().as_deref(),
        Some("INSERT INTO object_journal (event_time, event_data) VALUES (?, ?);")
    );
    assert!(target.update_stmt.lock().unwrap().is_none());
    assert!(target.delete_stmt.lock().unwrap().is_none());
}

// A table the server refuses to create ends the setup: no statement is prepared for a table that does not
// exist, because the next event would fail on every write.
#[test]
fn mysql_refuses_the_setup_when_the_missing_table_cannot_be_created() {
    let target = target("namespace");
    let statements = Arc::new(Mutex::new(Vec::new()));

    let error = target.execute_stmts_with(recorder(statements.clone(), true, true)).unwrap_err();

    assert_eq!(error.to_string(), "command denied to user");
    let statements = statements.lock().unwrap();
    assert_eq!(statements.len(), 2, "the existence probe and the refused create");
    assert!(statements[1].starts_with("CREATE TABLE object_journal ("));
    assert!(target.update_stmt.lock().unwrap().is_none(), "no statement is prepared after a refused create");
    assert!(target.delete_stmt.lock().unwrap().is_none());
}

// A closed database has no pool: a statement is refused by the target itself, before the driver is asked.
#[test]
fn a_closed_mysql_target_refuses_a_statement_without_a_pool() {
    let error = target("namespace").db_exec("SELECT 1 FROM object_journal;", ()).unwrap_err();

    assert_eq!(error.to_string(), "sql: database is closed");
}

// A server that answers the ping and then refuses the table probe: the setup failed for a reason that is not
// the ordinary offline case, so it is logged once with the failure that ended it.
#[test]
fn mysql_logs_a_refused_table_probe_after_a_successful_ping() {
    use s3lite_notify_adapters::mysql::MySqlConnection;
    use crate::internal::logger;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct AnsweringConnection {
        statements: AtomicUsize,
    }

    impl MySqlConnection for AnsweringConnection {
        fn ping(&self) -> anyhow::Result<()> {
            Ok(())
        }

        fn execute(&self, sql: &str, _: mysql::Params) -> anyhow::Result<()> {
            self.statements.fetch_add(1, Ordering::SeqCst);
            Err(anyhow::anyhow!("command denied to user: {sql}"))
        }
    }

    let settings = MySQLArgs {
        enable: true,
        dsn: "archive@tcp(mysql.example:3306)/events".into(),
        table: "object_journal".into(),
        format: "namespace".into(),
        ..Default::default()
    };
    settings.ensure_valid().unwrap();
    let logged = Arc::new(Mutex::new(Vec::new()));
    let recorder = Arc::clone(&logged);
    let logger: logger::LogOnce = Arc::new(move |_, error, id, _| {
        recorder.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    });
    let mut target = new_my_sql_target("archive", settings, logger).unwrap();
    let connection = Arc::new(AnsweringConnection { statements: AtomicUsize::new(0) });
    let dialed = Arc::clone(&connection);
    Arc::get_mut(&mut target).unwrap().dial = Arc::new(move |_| Ok(Arc::clone(&dialed) as Arc<dyn MySqlConnection>));

    let error = target.init().unwrap_err();

    assert!(error.to_string().starts_with("command denied to user"), "the refusal of the server reaches the caller: {error}");
    assert_eq!(connection.statements.load(Ordering::SeqCst), 2, "the probe and the create it fell back to");
    assert_eq!(*logged.lock().unwrap(), [("archive:mysql".to_string(), error.to_string())], "the failed setup is logged once");
    assert!(target.update_stmt.lock().unwrap().is_none(), "no statement is prepared for a refused setup");
}

#[test]
fn mysql_refuses_to_lay_out_a_table_for_a_format_it_does_not_write() {
    // The format is read again where the table is laid out: an unknown one must not create a table of either layout.
    let mut target = target("namespace");
    Arc::get_mut(&mut target).unwrap().args.format = "parquet".into();
    let statements = Arc::new(Mutex::new(Vec::new()));

    let error = target.execute_stmts_with(recorder(statements.clone(), false, false)).unwrap_err();

    assert_eq!(error.to_string(), "unrecognized format");
    assert_eq!(*statements.lock().unwrap(), vec!["SELECT 1 FROM object_journal;".to_string()]);
    assert!(target.update_stmt.lock().unwrap().is_none());
    assert!(target.insert_stmt.lock().unwrap().is_none());
}
