
#[derive(Default)]
pub(super) struct Behaviour {
    /// `SELECT 1 FROM <table>` fails with "undefined table" until a CREATE TABLE ran.
    pub(super) table_missing: bool,
    /// Every statement that is not a ping or a CREATE answers with this error text.
    pub(super) statement_error: Option<String>,
    /// The password the server asks for in clear text.
    pub(super) password: Option<String>,
    /// The ping `SELECT 1` is answered with an error.
    pub(super) ping_error: bool,
}
