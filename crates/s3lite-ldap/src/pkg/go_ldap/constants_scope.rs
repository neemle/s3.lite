use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

// ------------------------------------------------------------------------------------------------
// Constants
// ------------------------------------------------------------------------------------------------

// Search scopes
pub const SCOPE_BASE_OBJECT: i32 = 0;

pub const SCOPE_WHOLE_SUBTREE: i32 = 2;

// LDAP result codes
pub(crate) const LDAP_RESULT_SUCCESS: u16 = 0;

pub(crate) const LDAP_RESULT_OPERATIONS_ERROR: u16 = 1;

pub(crate) const LDAP_RESULT_PROTOCOL_ERROR: u16 = 2;

pub(crate) const LDAP_RESULT_TIME_LIMIT_EXCEEDED: u16 = 3;

pub(crate) const LDAP_RESULT_SIZE_LIMIT_EXCEEDED: u16 = 4;

pub(crate) const LDAP_RESULT_COMPARE_FALSE: u16 = 5;

pub(crate) const LDAP_RESULT_COMPARE_TRUE: u16 = 6;

pub(crate) const LDAP_RESULT_AUTH_METHOD_NOT_SUPPORTED: u16 = 7;

pub(crate) const LDAP_RESULT_STRONG_AUTH_REQUIRED: u16 = 8;

pub const LDAP_RESULT_REFERRAL: u16 = 10;

pub const LDAP_RESULT_ADMIN_LIMIT_EXCEEDED: u16 = 11;

pub(crate) const LDAP_RESULT_UNAVAILABLE_CRITICAL_EXTENSION: u16 = 12;

pub(crate) const LDAP_RESULT_CONFIDENTIALITY_REQUIRED: u16 = 13;

pub(crate) const LDAP_RESULT_SASL_BIND_IN_PROGRESS: u16 = 14;

pub(crate) const LDAP_RESULT_NO_SUCH_ATTRIBUTE: u16 = 16;

pub(crate) const LDAP_RESULT_UNDEFINED_ATTRIBUTE_TYPE: u16 = 17;

pub(crate) const LDAP_RESULT_INAPPROPRIATE_MATCHING: u16 = 18;

pub(crate) const LDAP_RESULT_CONSTRAINT_VIOLATION: u16 = 19;

pub(crate) const LDAP_RESULT_ATTRIBUTE_OR_VALUE_EXISTS: u16 = 20;

pub(crate) const LDAP_RESULT_INVALID_ATTRIBUTE_SYNTAX: u16 = 21;

pub const LDAP_RESULT_NO_SUCH_OBJECT: u16 = 32;

pub(crate) const LDAP_RESULT_ALIAS_PROBLEM: u16 = 33;

pub const LDAP_RESULT_INVALID_DN_SYNTAX: u16 = 34;

pub(crate) const LDAP_RESULT_IS_LEAF: u16 = 35;

pub(crate) const LDAP_RESULT_ALIAS_DEREFERENCING_PROBLEM: u16 = 36;

pub(crate) const LDAP_RESULT_INAPPROPRIATE_AUTHENTICATION: u16 = 48;

pub const LDAP_RESULT_INVALID_CREDENTIALS: u16 = 49;

pub(crate) const LDAP_RESULT_INSUFFICIENT_ACCESS_RIGHTS: u16 = 50;

pub(crate) const LDAP_RESULT_BUSY: u16 = 51;

pub(crate) const LDAP_RESULT_UNAVAILABLE: u16 = 52;

pub const LDAP_RESULT_UNWILLING_TO_PERFORM: u16 = 53;

pub(crate) const LDAP_RESULT_LOOP_DETECT: u16 = 54;

pub(crate) const LDAP_RESULT_NAMING_VIOLATION: u16 = 64;

pub(crate) const LDAP_RESULT_OBJECT_CLASS_VIOLATION: u16 = 65;

pub(crate) const LDAP_RESULT_NOT_ALLOWED_ON_NON_LEAF: u16 = 66;

pub(crate) const LDAP_RESULT_NOT_ALLOWED_ON_RDN: u16 = 67;

pub(crate) const LDAP_RESULT_ENTRY_ALREADY_EXISTS: u16 = 68;

pub(crate) const LDAP_RESULT_OBJECT_CLASS_MODS_PROHIBITED: u16 = 69;

pub(crate) const LDAP_RESULT_AFFECTS_MULTIPLE_DS_AS: u16 = 71;

pub(crate) const LDAP_RESULT_OTHER: u16 = 80;

pub(crate) const LDAP_RESULT_SERVER_DOWN: u16 = 81;

pub(crate) const LDAP_RESULT_LOCAL_ERROR: u16 = 82;

pub(crate) const LDAP_RESULT_ENCODING_ERROR: u16 = 83;

pub(crate) const LDAP_RESULT_DECODING_ERROR: u16 = 84;

pub const LDAP_RESULT_TIMEOUT: u16 = 85;

pub(crate) const LDAP_RESULT_AUTH_UNKNOWN: u16 = 86;

pub(crate) const LDAP_RESULT_FILTER_ERROR: u16 = 87;

pub(crate) const LDAP_RESULT_USER_CANCELED: u16 = 88;

pub(crate) const LDAP_RESULT_PARAM_ERROR: u16 = 89;

pub(crate) const LDAP_RESULT_NO_MEMORY: u16 = 90;

pub const LDAP_RESULT_CONNECT_ERROR: u16 = 91;

pub(crate) const LDAP_RESULT_NOT_SUPPORTED: u16 = 92;

pub(crate) const LDAP_RESULT_CONTROL_NOT_FOUND: u16 = 93;

pub(crate) const LDAP_RESULT_NO_RESULTS_RETURNED: u16 = 94;

pub(crate) const LDAP_RESULT_MORE_RESULTS_TO_RETURN: u16 = 95;

pub(crate) const LDAP_RESULT_CLIENT_LOOP: u16 = 96;

pub(crate) const LDAP_RESULT_REFERRAL_LIMIT_EXCEEDED: u16 = 97;

pub(crate) const LDAP_RESULT_CANCELED: u16 = 118;

pub(crate) const LDAP_RESULT_NO_SUCH_OPERATION: u16 = 119;

pub(crate) const LDAP_RESULT_TOO_LATE: u16 = 120;

pub(crate) const LDAP_RESULT_CANNOT_CANCEL: u16 = 121;

pub(crate) const LDAP_RESULT_ASSERTION_FAILED: u16 = 122;

pub(crate) const LDAP_RESULT_AUTHORIZATION_DENIED: u16 = 123;

pub(crate) const LDAP_RESULT_SYNC_REFRESH_REQUIRED: u16 = 4096;

// Client-side error codes
pub const ERROR_NETWORK: u16 = 200;

pub const ERROR_FILTER_COMPILE: u16 = 201;

pub(crate) const ERROR_FILTER_DECOMPILE: u16 = 202;

pub(crate) const ERROR_DEBUGGING: u16 = 203;

pub(crate) const ERROR_UNEXPECTED_MESSAGE: u16 = 204;

pub const ERROR_UNEXPECTED_RESPONSE: u16 = 205;

pub const ERROR_EMPTY_PASSWORD: u16 = 206;

/// Human readable names of the result codes (see `LDAPResultCodeMap`).
pub(super) const RESULT_CODE_NAMES: &[(u16, &str)] = &[
    (LDAP_RESULT_SUCCESS, "Success"),
    (LDAP_RESULT_OPERATIONS_ERROR, "Operations Error"),
    (LDAP_RESULT_PROTOCOL_ERROR, "Protocol Error"),
    (LDAP_RESULT_TIME_LIMIT_EXCEEDED, "Time Limit Exceeded"),
    (LDAP_RESULT_SIZE_LIMIT_EXCEEDED, "Size Limit Exceeded"),
    (LDAP_RESULT_COMPARE_FALSE, "Compare False"),
    (LDAP_RESULT_COMPARE_TRUE, "Compare True"),
    (LDAP_RESULT_AUTH_METHOD_NOT_SUPPORTED, "Auth Method Not Supported"),
    (LDAP_RESULT_STRONG_AUTH_REQUIRED, "Strong Auth Required"),
    (LDAP_RESULT_REFERRAL, "Referral"),
    (LDAP_RESULT_ADMIN_LIMIT_EXCEEDED, "Admin Limit Exceeded"),
    (LDAP_RESULT_UNAVAILABLE_CRITICAL_EXTENSION, "Unavailable Critical Extension"),
    (LDAP_RESULT_CONFIDENTIALITY_REQUIRED, "Confidentiality Required"),
    (LDAP_RESULT_SASL_BIND_IN_PROGRESS, "Sasl Bind In Progress"),
    (LDAP_RESULT_NO_SUCH_ATTRIBUTE, "No Such Attribute"),
    (LDAP_RESULT_UNDEFINED_ATTRIBUTE_TYPE, "Undefined Attribute Type"),
    (LDAP_RESULT_INAPPROPRIATE_MATCHING, "Inappropriate Matching"),
    (LDAP_RESULT_CONSTRAINT_VIOLATION, "Constraint Violation"),
    (LDAP_RESULT_ATTRIBUTE_OR_VALUE_EXISTS, "Attribute Or Value Exists"),
    (LDAP_RESULT_INVALID_ATTRIBUTE_SYNTAX, "Invalid Attribute Syntax"),
    (LDAP_RESULT_NO_SUCH_OBJECT, "No Such Object"),
    (LDAP_RESULT_ALIAS_PROBLEM, "Alias Problem"),
    (LDAP_RESULT_INVALID_DN_SYNTAX, "Invalid DN Syntax"),
    (LDAP_RESULT_IS_LEAF, "Is Leaf"),
    (LDAP_RESULT_ALIAS_DEREFERENCING_PROBLEM, "Alias Dereferencing Problem"),
    (LDAP_RESULT_INAPPROPRIATE_AUTHENTICATION, "Inappropriate Authentication"),
    (LDAP_RESULT_INVALID_CREDENTIALS, "Invalid Credentials"),
    (LDAP_RESULT_INSUFFICIENT_ACCESS_RIGHTS, "Insufficient Access Rights"),
    (LDAP_RESULT_BUSY, "Busy"),
    (LDAP_RESULT_UNAVAILABLE, "Unavailable"),
    (LDAP_RESULT_UNWILLING_TO_PERFORM, "Unwilling To Perform"),
    (LDAP_RESULT_LOOP_DETECT, "Loop Detect"),
    (LDAP_RESULT_NAMING_VIOLATION, "Naming Violation"),
    (LDAP_RESULT_OBJECT_CLASS_VIOLATION, "Object Class Violation"),
    (LDAP_RESULT_NOT_ALLOWED_ON_NON_LEAF, "Not Allowed On Non Leaf"),
    (LDAP_RESULT_NOT_ALLOWED_ON_RDN, "Not Allowed On RDN"),
    (LDAP_RESULT_ENTRY_ALREADY_EXISTS, "Entry Already Exists"),
    (LDAP_RESULT_OBJECT_CLASS_MODS_PROHIBITED, "Object Class Mods Prohibited"),
    (LDAP_RESULT_AFFECTS_MULTIPLE_DS_AS, "Affects Multiple DSAs"),
    (LDAP_RESULT_OTHER, "Other"),
    (LDAP_RESULT_SERVER_DOWN, "Server Down"),
    (LDAP_RESULT_LOCAL_ERROR, "Local Error"),
    (LDAP_RESULT_ENCODING_ERROR, "Encoding Error"),
    (LDAP_RESULT_DECODING_ERROR, "Decoding Error"),
    (LDAP_RESULT_TIMEOUT, "Timeout"),
    (LDAP_RESULT_AUTH_UNKNOWN, "Auth Unknown"),
    (LDAP_RESULT_FILTER_ERROR, "Filter Error"),
    (LDAP_RESULT_USER_CANCELED, "User Canceled"),
    (LDAP_RESULT_PARAM_ERROR, "Param Error"),
    (LDAP_RESULT_NO_MEMORY, "No Memory"),
    (LDAP_RESULT_CONNECT_ERROR, "Connect Error"),
    (LDAP_RESULT_NOT_SUPPORTED, "Not Supported"),
    (LDAP_RESULT_CONTROL_NOT_FOUND, "Control Not Found"),
    (LDAP_RESULT_NO_RESULTS_RETURNED, "No Results Returned"),
    (LDAP_RESULT_MORE_RESULTS_TO_RETURN, "More Results To Return"),
    (LDAP_RESULT_CLIENT_LOOP, "Client Loop"),
    (LDAP_RESULT_REFERRAL_LIMIT_EXCEEDED, "Referral Limit Exceeded"),
    (LDAP_RESULT_CANCELED, "Canceled"),
    (LDAP_RESULT_NO_SUCH_OPERATION, "No Such Operation"),
    (LDAP_RESULT_TOO_LATE, "Too Late"),
    (LDAP_RESULT_CANNOT_CANCEL, "Cannot Cancel"),
    (LDAP_RESULT_ASSERTION_FAILED, "Assertion Failed"),
    (LDAP_RESULT_AUTHORIZATION_DENIED, "Authorization Denied"),
    (LDAP_RESULT_SYNC_REFRESH_REQUIRED, "Sync Refresh Required"),
    (ERROR_NETWORK, "Network Error"),
    (ERROR_FILTER_COMPILE, "Filter Compile Error"),
    (ERROR_FILTER_DECOMPILE, "Filter Decompile Error"),
    (ERROR_DEBUGGING, "Debugging Error"),
    (ERROR_UNEXPECTED_MESSAGE, "Unexpected Message"),
    (ERROR_UNEXPECTED_RESPONSE, "Unexpected Response"),
    (ERROR_EMPTY_PASSWORD, "Empty password not allowed by the client"),
];

/// OID of the Simple Paged Results control (RFC 2696).
pub const CONTROL_TYPE_PAGING: &str = "1.2.840.113556.1.4.319";

/// OID of the StartTLS extended operation (RFC 4511 4.14).
pub(crate) const START_TLSOID: &str = "1.3.6.1.4.1.1466.20037";

pub(super) const APPLICATION_BIND_REQUEST: u8 = 0x60;

pub(super) const APPLICATION_BIND_RESPONSE: u8 = 0x61;

pub(super) const APPLICATION_UNBIND_REQUEST: u8 = 0x42;

pub(super) const APPLICATION_SEARCH_REQUEST: u8 = 0x63;

pub(super) const APPLICATION_SEARCH_RESULT_ENTRY: u8 = 0x64;

pub(super) const APPLICATION_SEARCH_RESULT_DONE: u8 = 0x65;

pub(super) const APPLICATION_SEARCH_RESULT_REFERENCE: u8 = 0x73;

pub(super) const APPLICATION_EXTENDED_REQUEST: u8 = 0x77;
