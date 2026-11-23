use crate::sql_features::{CSV_NONE, CSV_USE, DOCUMENTS, JSON_LINES, JSON_OUT, PEOPLE, Table, check};
use crate::support::CSV_OUT;

#[tokio::test]
async fn columns_without_names_and_odd_statements() {
    let table: Table = &[
        ("select s._1 + 1, s._2 from s3object s where s._1 = '1'", "2,alice\n"),
        ("select s.\"_1\", s.\"x\"\"y\" from s3object s limit 1", "|stream InternalError: column x\"y not found"),
        ("select \"S3OBJECT\".id from s3object limit 1", "|stream InternalError: column id not found"),
        ("select S.id from s3object s limit 1", "|reject InvalidQuery: A provided keypath is invalid"),
        ("select s.id from S3Object[*] s limit 1", "|stream InternalError: column id not found"),
        ("select s.id from s3object[0] s limit 1", "|reject BadTableName: The table name is not supported: keypath table name is invalid - please check the service documentation"),
        ("select s.id from s3object.a s limit 1", "|reject BadTableName: The table name is not supported: keypath table name is invalid - please check the service documentation"),
        ("select s.id from s3object[*].a[*] s limit 1", "|stream DataSourcePathUnsupported: Data source: path not supported"),
        ("select s.id from nothing s limit 1", "|reject BadTableName: The table name is not supported: table name must be `s3object`"),
        ("select s.id as 'it''s' from s3object s limit 1", "|stream InternalError: column id not found"),
    ];
    check("odd statements", PEOPLE, CSV_NONE, CSV_OUT, table).await;
}
