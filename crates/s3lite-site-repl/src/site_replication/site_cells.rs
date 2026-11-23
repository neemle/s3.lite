use std::collections::HashMap;

/// For every entity (bucket, policy, user, ...) one cell per site, in the order of the site reports.
pub(super) type SiteCells<Cell> = HashMap<String, Vec<Cell>>;
