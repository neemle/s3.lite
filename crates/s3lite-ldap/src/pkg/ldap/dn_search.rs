use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::time::Duration;
use crate::pkg::ldap::constants::{DN_DELIMITER, LOOKUP_BIND_ERROR, LOOKUP_BIND_SUGGESTION};
use crate::pkg::ldap::validate_dn::{parse_base_dn_list_offline, validate_and_parse_base_dn_list};
use crate::pkg::ldap::DNSearchResult;
use crate::pkg::ldap::BaseDNInfo;
use crate::pkg::ldap::ResultKind;
use crate::pkg::ldap::Validation;
use crate::pkg::ldap::TlsConfig;

/// noAttrsSpec should be used in an LDAP search when no attributes are requested to be fetched. Ref:
/// https://www.rfc-editor.org/rfc/rfc4511#section-4.5.1.8
pub(super) fn no_attrs_spec() -> Vec<String> {
    vec!["1.1".to_string()]
}

/// NormalizeDN normalizes the DN. The ldap library here mainly lowercases the attribute type names in the DN.
pub fn normalize_dn(dn: &str) -> Result<String> {
    match goldap::parse_dn(dn) {
        Ok(parsed_dn) => Ok(parsed_dn.string()),
        Err(error) => Err(anyhow!("DN ({}) parse failure: {}", dn, error)),
    }
}

// stripLeadingAndTrailingSpaces: strings.Trim(inVal, " ") that keeps an escaped trailing space.
fn strip_leading_and_trailing_spaces(in_val: &str) -> String {
    let mut no_spaces = in_val.trim_matches(' ').to_string();
    // Re-add the trailing space if it was an escaped space
    if no_spaces.ends_with('\\') && in_val.ends_with(' ') {
        no_spaces.push(' ');
    }
    no_spaces
}

/// pushRune - the UTF-8 bytes of `c` go to the builder.
fn push_rune(character: char, builder: &mut Vec<u8>) {
    let mut buffer = [0u8; 4];
    builder.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

// decodeEscape - the escape sequence at s[i] (a backslash) goes to the builder, returns the number of runes it took.
fn decode_escape(characters: &[char], i: usize, builder: &mut Vec<u8>) -> Result<usize> {
    // If the escape character is the last character, it's a corrupted escaped character
    if i + 1 >= characters.len() {
        let all: String = characters.iter().collect();
        return Err(goldap::new_error(34, format!("got corrupted escaped character: '{}'", all)));
    }
    // If the escaped character is a special character, just add it to the builder and continue
    if matches!(characters[i + 1], ' ' | '"' | '#' | '+' | ',' | ';' | '<' | '=' | '>' | '\\') {
        push_rune(characters[i + 1], builder);
        return Ok(2);
    }
    // If the escaped character is not a special character, it should be a hex-encoded character of the form \XX
    // if it's not at least two characters long, it's a corrupted escaped character
    if i + 2 >= characters.len() {
        return Err(goldap::new_error(34, format!("unable to decode escaped character: encoding/hex: invalid byte: {}", characters[i + 1])));
    }
    // Get the runes for the two characters after the escape character and convert them to a byte slice
    let xx: String = characters[i + 1..i + 3].iter().collect();
    let xx = xx.as_bytes();
    // If the two runes are not hex characters and result in more than two bytes when converted to a byte slice,
    // it's a corrupted escaped character
    if xx.len() != 2 {
        return Err(goldap::new_error(34, format!("unable to decode escaped character: invalid byte: {}", String::from_utf8_lossy(xx))));
    }
    // Decode the hex-encoded character and add it to the builder
    let (Some(high), Some(low)) = (hex_digit(xx[0]), hex_digit(xx[1])) else {
        // hex.InvalidByteError: "encoding/hex: invalid byte: %#U" of the first invalid byte.
        let bad = if hex_digit(xx[0]).is_none() { xx[0] } else { xx[1] };
        return Err(goldap::new_error(34, format!("unable to decode escaped character: encoding/hex: invalid byte: {}", fmt_sharp_u(bad))));
    };
    builder.push(high << 4 | low);
    Ok(3)
}

/// DecodeDN - remove leading and trailing spaces from the attribute type and value and unescape any escaped
/// characters in these fields (pulled from the go-ldap library by pkg).
pub fn decode_dn(str_: &str) -> Result<String> {
    let characters: Vec<char> = strip_leading_and_trailing_spaces(str_).chars().collect();
    let mut builder: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < characters.len() {
        if characters[i] == '\\' {
            i += decode_escape(&characters, i, &mut builder)?;
        } else {
            // If the character is not an escape character, just add it to the builder and continue
            push_rune(characters[i], &mut builder);
            i += 1;
        }
    }
    // Go's strings.Builder holds raw bytes; invalid UTF-8 can only be reported lossily.
    Ok(String::from_utf8_lossy(&builder).into_owned())
}

// fmt's %#U of a byte value: "U+0067 'g'" (the character is only shown when printable).
fn fmt_sharp_u(byte: u8) -> String {
    let character = byte as char;
    if (0x20..0x7f).contains(&byte) {
        format!("U+{:04X} '{}'", byte, character)
    } else {
        format!("U+{:04X}", byte)
    }
}

/// LookupDN looks a given DN and returns its normalized form along with any requested attributes. It only performs
/// a base object search to check if the DN exists. If the DN does not exist on the server, it returns a None result
/// and no error.
pub fn lookup_dn(connection: &mut goldap::Conn, dn: &str, attrs: &[String]) -> Result<Option<DNSearchResult>> {
    let attrs_to_fetch = if attrs.len() > 0 { attrs.to_vec() } else { no_attrs_spec() };

    // Check if the DN is valid.
    let search_request = goldap::SearchRequest {
        base_dn: dn.to_string(),
        scope: goldap::SCOPE_BASE_OBJECT,
        filter: "(objectClass=*)".to_string(),
        attributes: attrs_to_fetch,
        ..Default::default()
    };

    // This search should return at most one result as it is a base object search.
    let search_result = match connection.search_entries(&search_request) {
        Ok(value) => value,
        Err(error) => {
            // For a search, if the base DN does not exist, we get a 32 error code.
            // Ref: https://ldap.com/ldap-result-code-reference/
            //
            // Return no DN and nil error.
            if goldap::is_error_with_code(&error, goldap::LDAP_RESULT_NO_SUCH_OBJECT) {
                return Ok(None);
            }
            return Err(anyhow!("ldap client: {}", error));
        }
    };

    if search_result.entries.len() != 1 {
        return Err(anyhow!("multiple DNs found for {} - this should not happen for a base object search", dn));
    }

    dn_search_result_of(&search_result.entries[0]).map(Some)
}

// dnSearchResultOf - the normalized DN and the attributes of a search result entry.
pub(super) fn dn_search_result_of(entry: &goldap::Entry) -> Result<DNSearchResult> {
    let parsed = goldap::parse_dn(&entry.dn).map_err(|error| anyhow!("DN ({}) parse failure: {}", entry.dn, error))?;
    let mut attrs: HashMap<String, Vec<String>> = HashMap::with_capacity(entry.attributes.len());
    for attribute in entry.attributes.iter() {
        attrs.insert(attribute.name.clone(), attribute.values.clone());
    }
    Ok(DNSearchResult { norm_dn: parsed.string(), parsed, actual_dn: entry.dn.clone(), attributes: attrs })
}

// dialStartTLS - dials plain, then upgrades the connection with StartTLS.
pub(super) fn dial_start_tls(ldap_addr: &str, options: Vec<goldap::DialOpt>, tls_config: &TlsConfig) -> Result<goldap::Conn> {
    let mut connection = goldap::dial_url(&format!("ldap://{}", ldap_addr), options)?;
    // The timeout has to be armed before StartTLS, not after (see pkg).
    connection.set_timeout(Duration::from_secs(30));
    if let Err(error) = connection.start_tls(tls_config.to_rustls()) {
        // A failed upgrade has to be closed here or the socket is left behind on every attempt.
        let _ = connection.close();
        return Err(error);
    }
    Ok(connection)
}

// The host of `address` and `address` with the default LDAP port "636" when it has none.
pub(super) fn host_and_address(address: &str) -> Result<(String, String)> {
    match crate::domain::kernel::net::split_host_and_port(address) {
        Ok((host, _)) => Ok((host, address.to_string())),
        Err(error) if error.to_string().contains("missing port in address") => {
            Ok((address.to_string(), crate::domain::kernel::net::join_host_and_port(address, "636")))
        }
        Err(error) => Err(error),
    }
}

// wholeSubtreeSearch - a search of the subtree below `baseDN`.
pub(super) fn whole_subtree_search(base_dn: &str, filter: &str, attributes: Vec<String>) -> goldap::SearchRequest {
    goldap::SearchRequest {
        base_dn: base_dn.to_string(),
        scope: goldap::SCOPE_WHOLE_SUBTREE,
        filter: filter.to_string(),
        attributes: attributes,
        ..Default::default()
    }
}

// searchUserBase - the entries of the user DN search below one base DN.
pub(super) fn search_user_base(connection: &mut goldap::Conn, base: &BaseDNInfo, filter: &str, attributes: &[String]) -> Result<Vec<DNSearchResult>> {
    let search_request = whole_subtree_search(&base.server_dn, filter, attributes.to_vec());
    let search_result = connection.search_entries(&search_request).map_err(|error| {
        // For a search, if the base DN does not exist, we get a 32 error code.
        // Ref: https://ldap.com/ldap-result-code-reference/
        //
        // This situation is an error because the base DN should exist - it's existence is checked during
        // configuration validation but it is possible that the base DN was deleted after the validation.
        if goldap::is_error_with_code(&error, 32) {
            return anyhow!("base DN ({}) for user DN search does not exist: {}", search_request.base_dn, error);
        }
        error
    })?;
    search_result.entries.iter().map(dn_search_result_of).collect()
}

pub(super) fn get_groups(connection: &mut goldap::Conn, sreq: &goldap::SearchRequest) -> Result<Vec<String>> {
    let mut groups: Vec<String> = Vec::new();
    let sres = match connection.search_entries(sreq) {
        Ok(value) => value,
        Err(error) => {
            // For a search, if the base DN does not exist, we get a 32 error code.
            // Ref: https://ldap.com/ldap-result-code-reference/
            if goldap::is_error_with_code(&error, 32) {
                return Err(anyhow!("base DN ({}) for group search does not exist: {}", sreq.base_dn, error));
            }
            return Err(anyhow!("ldap client: {}", error));
        }
    };
    for entry in sres.entries.iter() {
        // We only queried one attribute, so we only look up the first one.
        groups.push(normalize_dn(&entry.dn)?);
    }
    Ok(groups)
}

// failure - a validation result that carries the error that caused it.
pub(super) fn failure(result: ResultKind, detail: String, err: &anyhow::Error, suggestion: &str) -> Validation {
    Validation { result: result, detail: detail, err_cause: Some(err.to_string()), suggestion: suggestion.to_string() }
}

// lookupBindFailure - the validation result of a failed bind as the lookup user.
pub(super) fn lookup_bind_failure(err: &anyhow::Error) -> Validation {
    failure(LOOKUP_BIND_ERROR, format!("Error connecting as LDAP Lookup Bind user: {}", err), err, LOOKUP_BIND_SUGGESTION)
}

// parseBaseDNs - parses the base DN list; online it is also checked against the server.
pub(super) fn parse_base_d_ns(offline: bool, connection: Option<&mut goldap::Conn>, list: &[String]) -> Result<Vec<BaseDNInfo>> {
    if offline { parse_base_dn_list_offline(list) } else { validate_and_parse_base_dn_list(connection.unwrap(), list) }
}

// Splits on given delimiter, trims leading/trailing whitespace and removes empty values.
pub(super) fn split_and_trim(text: &str, sep: &str) -> Vec<String> {
    text.split(sep).map(|part| part.trim_matches(|character: char| character.is_whitespace()).to_string()).filter(|entry| entry.len() > 0).collect()
}

pub(super) fn split_base_dn_list(text: &str) -> Vec<String> {
    let mut escaped = false;
    text.split(|character| {
        let separator = character == DN_DELIMITER && !escaped;
        escaped = character == '\\' && !escaped;
        separator
    })
    .map(str::trim)
    .filter(|part| !part.is_empty())
    .map(str::to_owned)
    .collect()
}
