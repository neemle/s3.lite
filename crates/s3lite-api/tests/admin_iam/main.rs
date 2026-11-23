//! The identity and access admin API under `/api/v1` (account, users, groups, policies and their mappings, service accounts,
//! temporary accounts, access keys, tokens, IAM export and import, identity providers, LDAP and OpenID): every route answers
//! by method and query pattern, a server without object layer answers in the JSON error format, the handlers read plain JSON
//! bodies, and the helpers behind them (list kinds, replication items, zip, expiration, policy names).

mod constants;
mod route_json;
mod expiration_adds;

use constants::{BASE, NEEDS_QUERY, OLD_PATHS, ROUTES};
