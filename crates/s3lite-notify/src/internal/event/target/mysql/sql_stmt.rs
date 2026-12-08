
// xnet "pkg/net"




// TODO(port): + database/sql -> `mysql` crate (sync, pooled). sql.Stmt is represented by its SQL
// text (prepared lazily per execution).
pub(crate) type SqlStmt = String;
