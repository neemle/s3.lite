//! PORT OF go-src/cmd/crossdomain-xml-handler.go (48 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::net_http as http;

/// Standard cross domain policy information located at https://s3.amazonaws.com/crossdomain.xml
pub const crossDomainXML: &str = r#"<?xml version="1.0"?><!DOCTYPE cross-domain-policy SYSTEM "http://www.adobe.com/xml/dtds/cross-domain-policy.dtd"><cross-domain-policy><allow-access-from domain="*" secure="false" /></cross-domain-policy>"#;

/// Standard path where an app would find cross domain policy information.
pub const crossDomainXMLEntity: &str = "/crossdomain.xml";

/// A cross-domain policy file is an XML document that grants a web client, such as Adobe Flash Player
/// or Adobe Acrobat (though not necessarily limited to these), permission to handle data across domains.
/// When clients request content hosted on a particular source domain and that content make requests
/// directed towards a domain other than its own, the remote domain needs to host a cross-domain
/// policy file that grants access to the source domain, allowing the client to continue the transaction.
pub fn setCrossDomainPolicyMiddleware(rt: &'static RuntimeState, h: http::Handler) -> http::Handler {
    http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
        let mut cxml = crossDomainXML.to_string();
        if rt.server_ctxt.read().CrossDomainXML != "" {
            cxml = rt.server_ctxt.read().CrossDomainXML.clone();
        }
        // Look for 'crossdomain.xml' in the incoming request.
        if r.URL.Path == crossDomainXMLEntity {
            // Write the standard cross domain policy xml.
            let _ = w.Write(cxml.as_bytes()); // Go ignores the returned error
            // Request completed, no need to serve to other handlers.
            return;
        }
        h.ServeHTTP(w, r);
    }).into()
}
