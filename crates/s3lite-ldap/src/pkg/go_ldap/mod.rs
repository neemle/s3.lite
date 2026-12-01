//! pkg shim `go_ldap` (owner: G5) -- github.com/go-ldap/ldap/v3
//! DN parsing / comparison and the network client (`Conn`, Dial*: hand-written BER over TCP / rustls, simple bind,
//! search with paging, StartTLS) are real.  No `ldap3` dependency.

#![warn(unused_must_use)]

#[cfg(test)]
mod dial_url_tests;
#[cfg(test)]
mod ber_tests;

mod constants_scope;
mod constants_application;
mod error_fold;
mod tls_dial;
mod decode_enc;
mod compile_filter;
mod error;
mod attribute_type_and_value;
mod relative_dn;
mod dn;
mod dn_parser;
mod control;
mod control_string;
mod search_request;
mod entry_attribute;
mod entry;
mod search_result;
mod dial_opt;
mod conn;
mod conn_stream;
mod no_verify;
mod ldap_result;
mod message;
mod request_control;
mod response_control;
mod elem;
mod pkt;
mod read_state;
mod simple_filter;

pub use constants_scope::{
    CONTROL_TYPE_PAGING, ERROR_EMPTY_PASSWORD, ERROR_FILTER_COMPILE, ERROR_NETWORK,
    ERROR_UNEXPECTED_RESPONSE, LDAP_RESULT_ADMIN_LIMIT_EXCEEDED, LDAP_RESULT_CONNECT_ERROR,
    LDAP_RESULT_INVALID_CREDENTIALS, LDAP_RESULT_INVALID_DN_SYNTAX, LDAP_RESULT_NO_SUCH_OBJECT,
    LDAP_RESULT_REFERRAL, LDAP_RESULT_TIMEOUT, LDAP_RESULT_UNWILLING_TO_PERFORM,
    SCOPE_BASE_OBJECT, SCOPE_WHOLE_SUBTREE,
};
pub use error_fold::{
    escape_dn, escape_filter, get_ldap_error, is_error_any_of, is_error_with_code,
    ldap_result_code_map, new_error,
};
pub(super) use error_fold::strip_leading_and_trailing_spaces;
pub use tls_dial::{dial, dial_tls, dial_url, parse_dn};
pub(crate) use tls_dial::tls_config_with_roots;
#[cfg(test)]
pub(crate) use tls_dial::insecure_tls_config;
pub use decode_enc::compile_filter;
pub use error::Error;
pub use attribute_type_and_value::AttributeTypeAndValue;
pub use relative_dn::RelativeDN;
pub use dn::DN;
pub use control::Control;
pub use control_string::ControlString;
pub use search_request::SearchRequest;
pub use entry_attribute::EntryAttribute;
pub use entry::Entry;
pub use search_result::SearchResult;
pub use dial_opt::DialOpt;
pub use conn::Conn;

#[cfg(test)]
use constants_application::{TAG_SET};
#[cfg(test)]
use conn_stream::ConnStream;
#[cfg(test)]
use ldap_result::LDAPResult;
use elem::{Elem};
