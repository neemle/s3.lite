use super::{PostgreSQLArgs, PostgreSQLTarget};
use super::super::new_postgre_sql_target;
use crate::internal::store;
use std::sync::{Arc, Mutex};

fn target(format: &str) -> Arc<PostgreSQLTarget> {
    let settings = PostgreSQLArgs {
        enable: true,
        connection_string: "host=pg.example dbname=events".into(),
        table: r#""Object Journal""#.into(),
        format: format.into(),
        ..Default::default()
    };
    settings.ensure_valid().unwrap();
    new_postgre_sql_target("archive", settings, Arc::new(|_, _, _, _| {})).unwrap()
}


// One recorder for every setup test. The closure type is the helper's, so the tests of the table setup drive a
// single instantiation of execute_stmts_with instead of one per test, and together they reach every arm of it.
fn recorder(calls: Arc<Mutex<Vec<String>>>, table_missing: bool, refuse_create: bool) -> impl FnMut(&str) -> anyhow::Result<()> {
    move |sql: &str| {
        let statement = sql.to_string();
        calls.lock().unwrap().push(statement);
        if sql.starts_with("SELECT") && table_missing {
            anyhow::bail!("relation does not exist");
        }
        if sql.starts_with("CREATE") && refuse_create {
            anyhow::bail!("permission denied for schema public");
        }
        Ok(())
    }
}

#[test]
fn postgres_initializes_an_access_table_with_timestamp_and_json_columns() {
    let target = target("access");
    let statements = Arc::new(Mutex::new(Vec::new()));
    target.execute_stmts_with(recorder(statements.clone(), true, false)).unwrap();

    let statements = statements.lock().unwrap();
    assert_eq!(statements.len(), 2);
    assert_eq!(statements[0], r#"SELECT 1 FROM "Object Journal";"#);
    assert!(statements[1].starts_with(r#"CREATE TABLE "Object Journal""#));
    assert!(statements[1].contains("TIMESTAMP WITH TIME ZONE"));
    assert!(statements[1].contains("event_data JSONB"));
    assert_eq!(
        target.insert_stmt.lock().unwrap().as_deref(),
        Some(r#"INSERT INTO "Object Journal" (event_time, event_data) VALUES ($1, $2);"#)
    );
    assert!(target.update_stmt.lock().unwrap().is_none());
}

#[test]
fn postgres_keeps_an_existing_namespace_table_and_prepares_keyed_changes() {
    let target = target("namespace");
    let statements = Arc::new(Mutex::new(Vec::new()));
    target.execute_stmts_with(recorder(statements.clone(), false, false)).unwrap();

    assert_eq!(*statements.lock().unwrap(), vec![r#"SELECT 1 FROM "Object Journal";"#.to_string()]);
    assert!(target.update_stmt.lock().unwrap().as_ref().unwrap().contains("ON CONFLICT (key)"));
    assert_eq!(
        target.delete_stmt.lock().unwrap().as_deref(),
        Some(r#"DELETE FROM "Object Journal" WHERE key = $1;"#)
    );
    assert!(target.insert_stmt.lock().unwrap().is_none());

    target.close().unwrap();
    let error = target.check_active().unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.update_stmt.lock().unwrap().is_none());
    assert!(target.delete_stmt.lock().unwrap().is_none());
}

#[test]
fn postgres_save_reports_a_refused_initial_connection_as_offline() {
    let mut target = target("namespace");
    Arc::get_mut(&mut target).unwrap().dial =
        Arc::new(|_| Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()));

    let mut notification = crate::internal::event::Event::default();
    notification.event_name = crate::internal::event::OBJECT_CREATED_PUT;
    notification.s3.bucket.name = "photos".into();
    notification.s3.object.key = "cat.jpg".into();
    let error = target.save(notification).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

// The namespace layout keys the row by the object, so a missing namespace table is created with the key column
// and gets the two keyed statements, never the append one.
#[test]
fn postgres_creates_a_missing_namespace_table_and_prepares_the_keyed_statements() {
    let target = target("namespace");
    let statements = Arc::new(Mutex::new(Vec::new()));
    target.execute_stmts_with(recorder(statements.clone(), true, false)).unwrap();

    let statements = statements.lock().unwrap();
    assert_eq!(statements.len(), 2);
    assert!(statements[1].starts_with(r#"CREATE TABLE "Object Journal""#), "{}", statements[1]);
    assert!(statements[1].contains("key"), "{}", statements[1]);
    assert!(!statements[1].contains("TIMESTAMP WITH TIME ZONE"), "the namespace table stores no event time");
    assert!(target.update_stmt.lock().unwrap().as_ref().unwrap().contains("ON CONFLICT (key)"));
    assert!(target.delete_stmt.lock().unwrap().is_some());
    assert!(target.insert_stmt.lock().unwrap().is_none());
}

// A create the server refuses ends the setup before any statement is prepared: the target reports the refusal
// of the server and keeps no half-built statement.
#[test]
fn postgres_refuses_the_setup_when_the_missing_table_cannot_be_created() {
    let target = target("access");
    let statements = Arc::new(Mutex::new(Vec::new()));

    let error = target.execute_stmts_with(recorder(statements.clone(), true, true)).unwrap_err();

    assert_eq!(error.to_string(), "permission denied for schema public");
    let statements = statements.lock().unwrap();
    assert_eq!(statements.len(), 2, "the existence probe and the refused create");
    assert!(statements[1].starts_with(r#"CREATE TABLE "Object Journal""#));
    assert!(target.insert_stmt.lock().unwrap().is_none(), "no statement is prepared after a refused create");
}

// The table setup needs a live client: without one the target refuses before a single statement is built.
#[test]
fn postgres_refuses_the_table_setup_without_a_client() {
    let error = target("access").execute_stmts().unwrap_err();

    assert_eq!(error.to_string(), "sql: database is closed");
}

#[test]
fn postgres_refuses_to_lay_out_a_table_for_a_format_it_does_not_write() {
    // The format is read again where the table is laid out: an unknown one must not create a table of either layout.
    let mut target = target("namespace");
    Arc::get_mut(&mut target).unwrap().args.format = "parquet".into();
    let statements = Arc::new(Mutex::new(Vec::new()));

    let error = target.execute_stmts_with(recorder(statements.clone(), false, false)).unwrap_err();

    assert_eq!(error.to_string(), "unrecognized format");
    let statements = statements.lock().unwrap();
    assert_eq!(statements.len(), 1, "only the existence probe ran");
    assert!(statements[0].starts_with("SELECT 1 FROM"), "{}", statements[0]);
    assert!(target.update_stmt.lock().unwrap().is_none());
    assert!(target.insert_stmt.lock().unwrap().is_none());
}
