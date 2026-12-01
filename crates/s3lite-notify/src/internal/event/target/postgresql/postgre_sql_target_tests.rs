use super::{PostgreSQLArgs, PostgreSQLTarget};
use super::super::new_postgre_sql_target;
use crate::internal::store;
use std::sync::Arc;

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

#[test]
fn postgres_initializes_an_access_table_with_timestamp_and_json_columns() {
    let target = target("access");
    let mut statements = Vec::new();
    target.execute_stmts_with(|sql| {
        statements.push(sql.to_string());
        if sql.starts_with("SELECT") {
            anyhow::bail!("relation does not exist");
        }
        Ok(())
    }).unwrap();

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
    let mut statements = Vec::new();
    target.execute_stmts_with(|sql| {
        statements.push(sql.to_string());
        Ok(())
    }).unwrap();
    assert_eq!(statements, [r#"SELECT 1 FROM "Object Journal";"#]);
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
