//! pkg shim `go_ldap` (owner: G5) -- github.com/go-ldap/ldap/v3
//! DN parsing / comparison and the network client (`Conn`, Dial*: hand-written BER over TCP / rustls, simple bind,
//! search with paging, StartTLS) are real.  No `ldap3` dependency.

#![warn(unused_must_use)]

#[cfg(test)]
#[path = "part_03_dial_url_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "part_04_ber_tests.rs"]
mod tests;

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
pub(crate) use constants_scope::{
    ERROR_DEBUGGING, ERROR_FILTER_DECOMPILE, ERROR_UNEXPECTED_MESSAGE,
    LDAP_RESULT_AFFECTS_MULTIPLE_DS_AS, LDAP_RESULT_ALIAS_DEREFERENCING_PROBLEM,
    LDAP_RESULT_ALIAS_PROBLEM, LDAP_RESULT_ASSERTION_FAILED,
    LDAP_RESULT_ATTRIBUTE_OR_VALUE_EXISTS, LDAP_RESULT_AUTHORIZATION_DENIED,
    LDAP_RESULT_AUTH_METHOD_NOT_SUPPORTED, LDAP_RESULT_AUTH_UNKNOWN, LDAP_RESULT_BUSY,
    LDAP_RESULT_CANCELED, LDAP_RESULT_CANNOT_CANCEL, LDAP_RESULT_CLIENT_LOOP,
    LDAP_RESULT_COMPARE_FALSE, LDAP_RESULT_COMPARE_TRUE, LDAP_RESULT_CONFIDENTIALITY_REQUIRED,
    LDAP_RESULT_CONSTRAINT_VIOLATION, LDAP_RESULT_CONTROL_NOT_FOUND, LDAP_RESULT_DECODING_ERROR,
    LDAP_RESULT_ENCODING_ERROR, LDAP_RESULT_ENTRY_ALREADY_EXISTS, LDAP_RESULT_FILTER_ERROR,
    LDAP_RESULT_INAPPROPRIATE_AUTHENTICATION, LDAP_RESULT_INAPPROPRIATE_MATCHING,
    LDAP_RESULT_INSUFFICIENT_ACCESS_RIGHTS, LDAP_RESULT_INVALID_ATTRIBUTE_SYNTAX,
    LDAP_RESULT_IS_LEAF, LDAP_RESULT_LOCAL_ERROR, LDAP_RESULT_LOOP_DETECT,
    LDAP_RESULT_MORE_RESULTS_TO_RETURN, LDAP_RESULT_NAMING_VIOLATION,
    LDAP_RESULT_NOT_ALLOWED_ON_NON_LEAF, LDAP_RESULT_NOT_ALLOWED_ON_RDN,
    LDAP_RESULT_NOT_SUPPORTED, LDAP_RESULT_NO_MEMORY, LDAP_RESULT_NO_RESULTS_RETURNED,
    LDAP_RESULT_NO_SUCH_ATTRIBUTE, LDAP_RESULT_NO_SUCH_OPERATION,
    LDAP_RESULT_OBJECT_CLASS_MODS_PROHIBITED, LDAP_RESULT_OBJECT_CLASS_VIOLATION,
    LDAP_RESULT_OPERATIONS_ERROR, LDAP_RESULT_OTHER, LDAP_RESULT_PARAM_ERROR,
    LDAP_RESULT_PROTOCOL_ERROR, LDAP_RESULT_REFERRAL_LIMIT_EXCEEDED,
    LDAP_RESULT_SASL_BIND_IN_PROGRESS, LDAP_RESULT_SERVER_DOWN, LDAP_RESULT_SIZE_LIMIT_EXCEEDED,
    LDAP_RESULT_STRONG_AUTH_REQUIRED, LDAP_RESULT_SUCCESS, LDAP_RESULT_SYNC_REFRESH_REQUIRED,
    LDAP_RESULT_TIME_LIMIT_EXCEEDED, LDAP_RESULT_TOO_LATE, LDAP_RESULT_UNAVAILABLE,
    LDAP_RESULT_UNAVAILABLE_CRITICAL_EXTENSION, LDAP_RESULT_UNDEFINED_ATTRIBUTE_TYPE,
    LDAP_RESULT_USER_CANCELED, START_TLSOID,
};
pub use error_fold::{
    escape_dn, escape_filter, get_ldap_error, is_error_any_of, is_error_with_code,
    ldap_result_code_map, new_error,
};
pub use tls_dial::{dial, dial_tls, dial_url, parse_dn};
pub(crate) use tls_dial::{insecure_tls_config, tls_config_with_roots};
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

use constants_scope::{APPLICATION_BIND_REQUEST, APPLICATION_BIND_RESPONSE, APPLICATION_EXTENDED_REQUEST, APPLICATION_SEARCH_REQUEST, APPLICATION_SEARCH_RESULT_DONE, APPLICATION_SEARCH_RESULT_ENTRY, APPLICATION_SEARCH_RESULT_REFERENCE, APPLICATION_UNBIND_REQUEST, RESULT_CODE_NAMES};
use constants_application::{APPLICATION_EXTENDED_RESPONSE, ATTR_OPERATORS, FILTER_AND, FILTER_EQUALITY_MATCH, FILTER_EXTENSIBLE_MATCH, FILTER_NOT, FILTER_OR, FILTER_PRESENT, FILTER_SUBSTRINGS, TAG_BOOLEAN, TAG_ENUMERATED, TAG_INTEGER, TAG_OCTET_STRING, TAG_SEQUENCE};
#[cfg(test)]
use constants_application::{TAG_SET};
use error_fold::{decode_ber_value, encode_string, fold_string, go_equal_fold, hex_byte, hexval, strip_leading_and_trailing_spaces};
use tls_dial::{decode_string, set_value, take_plain, tls_wrap};
use decode_enc::{absorb_search_message, close_paren, concat, decode_controls, decode_elem, decode_rune, enc_bool, enc_int, enc_len, enc_octets, encode_controls, filter_err, paging_cookie, read_frame_from, request_controls, tlv};
use compile_filter::{compile_filter_expression, decode_escaped_symbols, substring_parts};
use dn_parser::{DnParser};
use conn_stream::{ConnStream};
use no_verify::{NoVerify};
use ldap_result::{LDAPResult};
use message::{Message};
use request_control::{RequestControl};
use response_control::{ResponseControl};
use elem::{Elem};
use pkt::{Pkt};
use read_state::{ReadState};
use simple_filter::{SimpleFilter};
