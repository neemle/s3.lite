use super::{MySQLArgs, MySQLTarget};
use super::super::new_my_sql_target;
use crate::internal::store;
use std::sync::Arc;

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

#[test]
fn mysql_initializes_the_namespace_table_and_prepares_keyed_changes() {
    let target = target("namespace");
    let error = target.check_active().unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));

    let mut statements = Vec::new();
    target.execute_stmts_with(|sql| {
        statements.push(sql.to_string());
        if sql.starts_with("SELECT") {
            anyhow::bail!("table does not exist");
        }
        Ok(())
    }).unwrap();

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
    let mut queries = Vec::new();
    target.execute_stmts_with(|sql| {
        queries.push(sql.to_string());
        Ok(())
    }).unwrap();
    assert_eq!(queries, ["SELECT 1 FROM object_journal;"]);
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
    use super::super::mysql_transport::MySqlConnection;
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
