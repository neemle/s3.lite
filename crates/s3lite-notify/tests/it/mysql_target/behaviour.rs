
#[derive(Default)]
pub(super) struct Behaviour {
    /// `SELECT 1 FROM <table>` fails with "table does not exist" until a CREATE TABLE ran.
    pub(super) table_missing: bool,
    /// Executing an INSERT or DELETE fails with this text.
    pub(super) statement_error: Option<String>,
    /// The login is refused.
    pub(super) refuse_login: bool,
}
