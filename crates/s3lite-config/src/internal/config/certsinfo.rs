//! PORT OF go-src/internal/config/certsinfo.go (94 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::color;
// extra crate: x509-parser (not in Cargo.toml)
use x509_parser::prelude::*;

// Extra ASN1 OIDs that we may need to handle
pub static oidEmailAddress: [u64; 7] = [1, 2, 840, 113549, 1, 9, 1];

/// printName prints the fields of a distinguished name, which include such
/// things as its common name and locality.
/// TODO(port): Go takes []pkix.AttributeTypeAndValue; here the parsed X509Name is used.
pub fn printName(names: &X509Name, buf: &mut String) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    for name in names.iter_attributes() {
        let oid: Vec<u64> = name.attr_type().iter().map(|i| i.collect::<Vec<u64>>()).unwrap_or_default();
        let value = name.as_str().unwrap_or("").to_string();
        //nolint:gocritic
        if oid.len() == 4 && oid[0] == 2 && oid[1] == 5 && oid[2] == 4 {
            match oid[3] {
                3 => values.push(format!("CN={}", value)),
                6 => values.push(format!("C={}", value)),
                8 => values.push(format!("ST={}", value)),
                10 => values.push(format!("O={}", value)),
                11 => values.push(format!("OU={}", value)),
                _ => values.push(format!("UnknownOID={}", name.attr_type().to_id_string())),
            }
        } else if oid == oidEmailAddress.to_vec() {
            values.push(format!("emailAddress={}", value));
        } else {
            values.push(format!("UnknownOID={}", name.attr_type().to_id_string()));
        }
    }
    if values.len() > 0 {
        buf.push_str(&values[0]);
        for i in 1..values.len() {
            buf.push_str(&format!(", {}", values[i]));
        }
        buf.push_str("\n");
    }
    values
}

/// CertificateText returns a human-readable string representation
/// of the certificate cert. The format is similar to the OpenSSL
/// way of printing certificates (not identical).
/// `cert` is the DER encoding of the certificate (see ParsePublicCertFile).
pub fn CertificateText(cert: &[u8]) -> String {
    let mut buf = String::new();

    let (_, cert) = match x509_parser::parse_x509_certificate(cert) {
        Ok(c) => c,
        Err(_) => return buf,
    };

    buf.push_str(&color::Blue("\nCertificate:\n"));
    // x509.UnknownSignatureAlgorithm check
    // TODO(port): cert.SignatureAlgorithm printed by Go name (e.g. SHA256-RSA); OID string used here
    let sigAlg = cert.signature_algorithm.algorithm.to_id_string();
    if sigAlg != "" {
        buf.push_str(&(color::Blue(&format!("{:4}Signature Algorithm: ", "")) + &color::Bold(&format!("{}\n", sigAlg))));
    }

    // Issuer information
    buf.push_str(&color::Blue(&format!("{:4}Issuer: ", "")));
    printName(cert.issuer(), &mut buf);

    // Validity information
    buf.push_str(&color::Blue(&format!("{:4}Validity\n", "")));
    let fmtTime = |t: ASN1Time| -> String {
        // http.TimeFormat
        let dt = chrono::DateTime::<chrono::Utc>::from_timestamp(t.timestamp(), 0).unwrap_or_default();
        dt.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
    };
    buf.push_str(&color::Bold(&format!("{:8}Not Before: {}\n", "", fmtTime(cert.validity().not_before))));
    buf.push_str(&color::Bold(&format!("{:8}Not After : {}\n", "", fmtTime(cert.validity().not_after))));

    buf
}
