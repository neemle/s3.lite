use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::attribute_type_and_value::AttributeTypeAndValue;

/// RelativeDN - a set of attribute type/value pairs (joined with '+').
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RelativeDN {
    pub attributes: Vec<AttributeTypeAndValue>,
}

impl RelativeDN {
pub(super) fn has_all_attributes(&self, attrs: &[AttributeTypeAndValue], eq: impl Fn(&AttributeTypeAndValue, &AttributeTypeAndValue) -> bool) -> bool {
        let mut matched = vec![false; self.attributes.len()];
        for attribute in attrs {
            let free = self.attributes.iter().enumerate().position(|(i, mine)| !matched[i] && eq(mine, attribute));
            let Some(i) = free else {
                return false;
            };
            matched[i] = true;
        }
        true
    }

/// Equal returns true if the RelativeDN is equivalent to the specified RelativeDN.
    /// Order of attributes is not significant.
    pub fn equal(&self, other: &RelativeDN) -> bool {
        if self.attributes.len() != other.attributes.len() {
            return false;
        }
        self.has_all_attributes(&other.attributes, AttributeTypeAndValue::equal) && other.has_all_attributes(&self.attributes, AttributeTypeAndValue::equal)
    }

/// EqualFold is like Equal but ignores case.
    pub fn equal_fold(&self, other: &RelativeDN) -> bool {
        if self.attributes.len() != other.attributes.len() {
            return false;
        }
        self.has_all_attributes(&other.attributes, AttributeTypeAndValue::equal_fold) && other.has_all_attributes(&self.attributes, AttributeTypeAndValue::equal_fold)
    }

pub fn string(&self) -> String {
        let mut attrs: Vec<String> = self.attributes.iter().map(AttributeTypeAndValue::string).collect();
        attrs.sort();
        attrs.join("+")
    }
}

impl fmt::Display for RelativeDN {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string())
    }
}
