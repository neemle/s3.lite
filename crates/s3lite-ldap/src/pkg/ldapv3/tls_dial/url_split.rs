use anyhow::Result;
use crate::pkg::ldapv3::constants_scope::ERROR_NETWORK;
use crate::pkg::ldapv3::error_fold::new_error;

// splitURL - "scheme://host[:port]" -> (scheme, host, port).  IPv6 hosts are written "[::1]".
pub(crate) fn split_url(address: &str) -> Result<(String, String, u16)> {
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme, remainder)) => (scheme.to_ascii_lowercase(), remainder),
        None => return Err(new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}: missing scheme", address))),
    };
    let rest = rest.trim_end_matches('/');
    let def_port = match scheme.as_str() {
        "ldap" => 389,
        "ldaps" => 636,
        "ldapi" => return Err(new_error(ERROR_NETWORK, "ldap: ldapi:// (unix socket) is not supported")),
        _ => return Err(new_error(ERROR_NETWORK, format!("ldap: unsupported URL scheme {:?}", scheme))),
    };
    let (host, port_text) = if let Some(inner) = rest.strip_prefix('[') {
        // [v6]:port
        let (host, suffix) = inner.split_once(']').ok_or_else(|| new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}", address)))?;
        let port_text = if suffix.is_empty() {
            None
        } else {
            Some(suffix.strip_prefix(':').ok_or_else(|| new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}", address)))?)
        };
        (host, port_text)
    } else {
        match rest.rsplit_once(':') {
            Some((host, port_text)) => (host, Some(port_text)),
            None => (rest, None),
        }
    };
    let port = port_text.map(str::parse::<u16>).transpose().map_err(|_| new_error(ERROR_NETWORK, format!("ldap: invalid port in URL {:?}", address)))?;
    if host.is_empty() {
        return Err(new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}: empty host", address)));
    }
    Ok((scheme, host.to_string(), port.unwrap_or(def_port)))
}
