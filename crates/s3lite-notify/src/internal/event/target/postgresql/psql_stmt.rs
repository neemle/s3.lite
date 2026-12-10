
// xnet "pkg/net"



// sql.Stmt is represented by its SQL text (prepared per execution).
// Cargo features needed: tokio-postgres = { features = ["with-chrono-0_4", "with-serde_json-1"] }
pub(crate) type PsqlStmt = String;
