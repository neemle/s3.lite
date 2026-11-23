use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::constants_scope::{APPLICATION_SEARCH_RESULT_DONE, APPLICATION_SEARCH_RESULT_ENTRY, APPLICATION_SEARCH_RESULT_REFERENCE, CONTROL_TYPE_PAGING, ERROR_FILTER_COMPILE, ERROR_NETWORK, ERROR_UNEXPECTED_RESPONSE, LDAP_RESULT_REFERRAL, LDAP_RESULT_TIMEOUT};
use crate::pkg::go_ldap::constants_application::{TAG_BOOLEAN, TAG_OCTET_STRING, TAG_SEQUENCE};
use crate::pkg::go_ldap::error_fold::new_error;
use crate::pkg::go_ldap::compile_filter::compile_filter_expression;
use crate::pkg::go_ldap::control_string::ControlString;
use crate::pkg::go_ldap::search_request::SearchRequest;
use crate::pkg::go_ldap::search_result::SearchResult;
use crate::pkg::go_ldap::conn::Conn;
use crate::pkg::go_ldap::conn_stream::ConnStream;
use crate::pkg::go_ldap::ldap_result::LDAPResult;
use crate::pkg::go_ldap::message::Message;
use crate::pkg::go_ldap::request_control::RequestControl;
use crate::pkg::go_ldap::response_control::ResponseControl;
use crate::pkg::go_ldap::elem::Elem;

pub(super) fn encode_controls(controls: &[(String, bool, Option<Vec<u8>>)]) -> Vec<u8> {
    if controls.is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    for (oid, crit, value) in controls {
        let mut children = vec![enc_octets(TAG_OCTET_STRING, oid.as_bytes())];
        if *crit {
            children.push(enc_bool(true));
        }
        if let Some(control_value) = value {
            children.push(enc_octets(TAG_OCTET_STRING, control_value));
        }
        parts.push(tlv(TAG_SEQUENCE, &concat(&children)));
    }
    tlv(0xa0, &concat(&parts))
}

// readError - the client error of a failed read.
fn read_error(error: std::io::Error) -> anyhow::Error {
    if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) {
        new_error(LDAP_RESULT_TIMEOUT, "ldap: connection timed out")
    } else {
        new_error(ERROR_NETWORK, format!("ldap: could not read response: {}", error))
    }
}

// decodeControl - (oid, criticality, value) of one control, None for an empty sequence.
fn decode_control(ctl: &Elem<'_>) -> Result<Option<ResponseControl>> {
    let f = ctl.children()?;
    let Some((oid, rest)) = f.split_first() else {
        return Ok(None);
    };
    let mut crit = false;
    let mut value = Vec::new();
    for x in rest {
        match x.tag {
            TAG_BOOLEAN => crit = x.content.first().map(|byte| *byte != 0).unwrap_or(false),
            TAG_OCTET_STRING => value = x.content.to_vec(),
            _ => {}
        }
    }
    Ok(Some((oid.string(), crit, value)))
}

// decodeControls - the controls of an LDAPMessage (the [0] element).
pub(super) fn decode_controls(element: &Elem<'_>) -> Result<Vec<ResponseControl>> {
    let mut controls = Vec::new();
    for ctl in element.children()? {
        controls.extend(decode_control(&ctl)?);
    }
    Ok(controls)
}

// requestControls - the controls the client can send: those of the request (ControlString only), then `extra`.
pub(super) fn request_controls(request: &SearchRequest, extra: &[RequestControl]) -> Vec<RequestControl> {
    let mut controls: Vec<RequestControl> = request
        .controls
        .iter()
        .filter_map(|control| control.as_control_string())
        .map(|cs| {
            let value = if cs.control_value.is_empty() { None } else { Some(cs.control_value.clone().into_bytes()) };
            (cs.control_type.clone(), cs.criticality, value)
        })
        .collect();
    controls.extend_from_slice(extra);
    controls
}

// finishSearch - the SearchResultDone message: response controls and referrals go to the result, then the code is checked.
fn finish_search(result: &mut SearchResult, message: Message) -> Result<Vec<ResponseControl>> {
    let res = LDAPResult::parse(&Elem { tag: message.op_tag, content: &message.op_content })?;
    for (oid, crit, value) in &message.controls {
        result.controls.push(Box::new(ControlString {
            control_type: oid.clone(),
            criticality: *crit,
            control_value: String::from_utf8_lossy(value).into_owned(),
        }));
    }
    if res.code == LDAP_RESULT_REFERRAL {
        result.referrals.extend(res.referrals.iter().cloned());
    }
    res.check()?;
    Ok(message.controls)
}

// absorbSearchMessage - adds a search response message to the result; the response controls once the search is done.
pub(super) fn absorb_search_message(result: &mut SearchResult, message: Message) -> Result<Option<Vec<ResponseControl>>> {
    match message.op_tag {
        APPLICATION_SEARCH_RESULT_ENTRY => {
            result.entries.push(Conn::decode_entry(&message.op_content)?);
            Ok(None)
        }
        APPLICATION_SEARCH_RESULT_REFERENCE => {
            let refs = Elem { tag: message.op_tag, content: &message.op_content }.children()?;
            result.referrals.extend(refs.iter().map(Elem::string));
            Ok(None)
        }
        APPLICATION_SEARCH_RESULT_DONE => finish_search(result, message).map(Some),
        other => Err(new_error(ERROR_UNEXPECTED_RESPONSE, format!("ldap: unexpected search response op 0x{:02x}", other))),
    }
}

// pagingCookie - the cookie of the paged results control among the response controls, if the server sent one.
pub(super) fn paging_cookie(ctls: &[ResponseControl]) -> Result<Option<Vec<u8>>> {
    let mut next = None;
    for (_, _, value) in ctls.iter().filter(|control| control.0 == CONTROL_TYPE_PAGING) {
        let k = decode_elem(value).and_then(|(seq, _)| seq.children())?;
        if k.len() >= 2 {
            next = Some(k[1].content.to_vec());
        }
    }
    Ok(next)
}

// The content of the next LDAPMessage (a sequence) of the stream.
pub(super) fn read_frame_from(stream: &mut ConnStream) -> Result<Vec<u8>> {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).map_err(read_error)?;
    if hdr[0] != TAG_SEQUENCE {
        return Err(new_error(ERROR_UNEXPECTED_RESPONSE, format!("ldap: unexpected response tag 0x{:02x}", hdr[0])));
    }
    let len = if hdr[1] & 0x80 == 0 {
        hdr[1] as usize
    } else {
        let n = (hdr[1] & 0x7f) as usize;
        if n == 0 || n > 4 {
            return Err(new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: unsupported BER length"));
        }
        let mut lb = vec![0u8; n];
        stream.read_exact(&mut lb).map_err(read_error)?;
        lb.iter().fold(0usize, |accumulator, byte| (accumulator << 8) | *byte as usize)
    };
    if len > 64 << 20 {
        return Err(new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: response too large"));
    }
    let mut content = vec![0u8; len];
    stream.read_exact(&mut content).map_err(read_error)?;
    Ok(content)
}

pub(super) fn enc_len(out: &mut Vec<u8>, n: usize) {
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes = (n as u64).to_be_bytes();
        let skip = bytes.iter().take_while(|x| **x == 0).count();
        out.push(0x80 | (8 - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
}

/// tlv - tag + length + contents.
pub(super) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    enc_len(&mut out, content.len());
    out.extend_from_slice(content);
    out
}

pub(super) fn enc_int(tag: u8, value: i64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let mut start = 0;
    while start < 7 && ((bytes[start] == 0 && bytes[start + 1] & 0x80 == 0) || (bytes[start] == 0xff && bytes[start + 1] & 0x80 != 0)) {
        start += 1;
    }
    tlv(tag, &bytes[start..])
}

pub(super) fn enc_bool(value: bool) -> Vec<u8> {
    tlv(TAG_BOOLEAN, &[if value { 0xff } else { 0x00 }])
}

pub(super) fn enc_octets(tag: u8, content: &[u8]) -> Vec<u8> {
    tlv(tag, content)
}

pub(super) fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.iter().flat_map(|part| part.iter().copied()).collect()
}

/// decodeElem - decodes one element from the front of `buf`, returns it and the remaining bytes.
pub(super) fn decode_elem(buffer: &[u8]) -> Result<(Elem<'_>, &[u8])> {
    if buffer.len() < 2 {
        return Err(anyhow!("ber: short buffer"));
    }
    let tag = buffer[0];
    if tag & 0x1f == 0x1f {
        return Err(anyhow!("ber: multi-byte tags are not supported"));
    }
    let (len, hdr) = if buffer[1] & 0x80 == 0 {
        (buffer[1] as usize, 2usize)
    } else {
        let n = (buffer[1] & 0x7f) as usize;
        if n == 0 || n > 4 || buffer.len() < 2 + n {
            return Err(anyhow!("ber: unsupported length encoding"));
        }
        let mut length = 0usize;
        for byte in &buffer[2..2 + n] {
            length = (length << 8) | *byte as usize;
        }
        (length, 2 + n)
    };
    if buffer.len() < hdr + len {
        return Err(anyhow!("ber: truncated element"));
    }
    Ok((Elem { tag, content: &buffer[hdr..hdr + len] }, &buffer[hdr + len..]))
}

// ------------------------------------------------------------------------------------------------
// Filter compiler (RFC 4515 string representation -> RFC 4511 Filter)
// ------------------------------------------------------------------------------------------------

/// CompileFilter - compiles an LDAP string filter into its BER encoding (go-ldap v3.4.15 filter.go).
pub fn compile_filter(filter: &str) -> Result<Vec<u8>> {
    if filter.is_empty() || filter.as_bytes()[0] != b'(' {
        return Err(new_error(ERROR_FILTER_COMPILE, "ldap: filter does not start with an '('"));
    }
    let (packet, pos) = compile_filter_expression(filter, 1)?;
    if pos < filter.len() {
        // Go: filter[pos:] is a byte slice of the string
        return Err(new_error(ERROR_FILTER_COMPILE, format!("ldap: finished compiling filter with extra at end: {}", String::from_utf8_lossy(&filter.as_bytes()[pos..]))));
    }
    Ok(packet)
}

pub(super) fn filter_err(message: impl std::fmt::Display) -> anyhow::Error {
    new_error(ERROR_FILTER_COMPILE, message)
}

// DecodeRuneInString: (RuneError, 0) at the end of the string.
pub(super) fn decode_rune(text: &str, pos: usize) -> (char, usize) {
    text.get(pos..)
        .and_then(|text| text.chars().next())
        .map_or(('\u{fffd}', 0), |character| (character, character.len_utf8()))
}

// closeParen - the position after the ')' expected at `pos`.
pub(super) fn close_paren(filter: &str, pos: usize) -> Result<usize> {
    let bytes = filter.as_bytes();
    if pos >= bytes.len() {
        return Err(filter_err("ldap: unexpected end of filter"));
    }
    if bytes[pos] != b')' {
        return Err(filter_err(format!("ldap: expected ')' at position {}", pos)));
    }
    Ok(pos + 1)
}
