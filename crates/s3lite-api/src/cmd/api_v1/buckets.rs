//! The `/api/v1` routes of the buckets family.
use super::super::rest_kit::routes::RouteTable;
use super::super::*;

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let _ = (table, app);
}
