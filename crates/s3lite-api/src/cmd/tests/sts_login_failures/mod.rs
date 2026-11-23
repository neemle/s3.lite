//! What the logins of the STS API answer when their request, their role or the server fails them: forms that do not parse or whose
//! version or action is not the route's, roles whose policy is not defined or denies the login, an authorization plugin that
//! decides instead of the policies, and a server that cannot sign or store the credentials.

mod constants;
mod login_policy;
mod assume_role;
mod identities;

use constants::{BROKEN_CLIENT_ID, CLIENT_ID, DENY_POLICY, GHOST_CLIENT_ID, ROLE_CLIENT_ID};
use login_policy::{claims, error_code, error_message, ldap_line};
use identities::{Identities};
