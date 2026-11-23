use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::constants::MAX_XML_DEPTH;
use crate::domain::bucket_rules::cors::cors::xml_name::XmlName;
use crate::domain::bucket_rules::cors::cors::config::Config;
use crate::domain::bucket_rules::cors::cors::rule::Rule;
use crate::domain::bucket_rules::cors::cors::cors_xml_unknown::CorsXMLUnknown;
use crate::domain::bucket_rules::cors::cors::cors_xml_value::CorsXMLValue;
use crate::domain::bucket_rules::cors::cors::config_xml::ConfigXML;
use crate::domain::bucket_rules::cors::cors::rule_xml::RuleXML;
use crate::domain::bucket_rules::cors::cors::x_elem::XElem;

/// supportedMethods are the HTTP methods permitted in an AllowedMethod element.
pub(crate) fn supported_methods(method: &str) -> bool {
    matches!(method, "GET" | "PUT" | "HEAD" | "POST" | "DELETE")
}

pub(super) fn read_elem<R: std::io::BufRead>(reader: &mut Reader<R>, name: String, buffer: &mut Vec<u8>, depth: usize) -> Result<XElem> {
    if depth > MAX_XML_DEPTH {
        return Err(anyhow!("XML syntax error: elements nested deeper than {} levels", MAX_XML_DEPTH));
    }
    let mut el = XElem::leaf(name);
    loop {
        buffer.clear();
        match reader.read_event_into(buffer)? {
            Event::Start(tag) => {
                let n = tag.local_name().as_ref().to_string();
                let mut b2 = Vec::new();
                el.children.push(read_elem(reader, n, &mut b2, depth + 1)?);
            }
            Event::Empty(tag) => {
                let n = tag.local_name().as_ref().to_string();
                el.children.push(XElem::leaf(n));
            }
            Event::End(_) => return Ok(el),
            Event::Text(text) => el.text.push_str(&text.into_inner()),
            Event::GeneralRef(reference) => el.text.push_str(&s3lite_xmlio::ref_text(&reference).map_err(|tag| anyhow!(tag))?),
            Event::CData(text) => el.text.push_str(&text.into_inner()),
            Event::Eof => return Err(anyhow!("XML syntax error: unexpected EOF")),
            _ => {}
        }
    }
}

pub(super) fn to_value(element: &XElem) -> CorsXMLValue {
    CorsXMLValue {
        text: element.text.clone(),
        unknown: element
            .children
            .iter()
            .map(|child| CorsXMLUnknown {
                xml_name: XmlName {
                    space: String::new(),
                    local: child.name.clone(),
                },
            })
            .collect(),
    }
}

pub(super) fn to_rule_xml(element: &XElem) -> RuleXML {
    let mut rule_xml = RuleXML::default();
    rule_xml.text = element.text.clone();
    for child in &element.children {
        match child.name.as_str() {
            "ID" => rule_xml.id.push(to_value(child)),
            "AllowedHeader" => rule_xml.allowed_headers.push(to_value(child)),
            "AllowedMethod" => rule_xml.allowed_methods.push(to_value(child)),
            "AllowedOrigin" => rule_xml.allowed_origins.push(to_value(child)),
            "ExposeHeader" => rule_xml.expose_headers.push(to_value(child)),
            "MaxAgeSeconds" => rule_xml.max_age_seconds.push(to_value(child)),
            _ => rule_xml.unknown.push(CorsXMLUnknown {
                xml_name: XmlName {
                    space: String::new(),
                    local: child.name.clone(),
                },
            }),
        }
    }
    rule_xml
}

/// ParseBucketCorsConfig parses a CORS configuration from the given reader.
pub fn parse_bucket_cors_config<R: Read>(reader: R) -> Result<Config> {
    let mut decoder = Reader::from_reader(BufReader::new(reader));
    let mut buffer = Vec::new();
    let parsed = read_config_xml(&mut decoder, &mut buffer)?;
    check_config_xml(&parsed)?;

    let mut config = Config {
        xml_name: parsed.xml_name.clone(),
        cors_rules: Vec::with_capacity(parsed.cors_rules.len()),
    };
    for rule_xml in parsed.cors_rules.iter() {
        config.cors_rules.push(parse_cors_rule_xml(rule_xml)?);
    }

    expect_document_end(&mut decoder, &mut buffer)?;
    Ok(config)
}

/// read_config_xml - decoder.Decode(&parsed): skips to the first start element and decodes it.
fn read_config_xml<R: std::io::BufRead>(decoder: &mut Reader<R>, buffer: &mut Vec<u8>) -> Result<ConfigXML> {
    loop {
        buffer.clear();
        match decoder.read_event_into(buffer)? {
            Event::Start(tag) => {
                let n = tag.local_name().as_ref().to_string();
                let mut b2 = Vec::new();
                let el = read_elem(decoder, n, &mut b2, 1)?;
                return config_xml_from_elem(&el);
            }
            Event::Empty(tag) => {
                let n = tag.local_name().as_ref().to_string();
                if n != "CORSConfiguration" {
                    return Err(anyhow!("expected element type <CORSConfiguration> but have <{}>", n));
                }
                let mut parsed = ConfigXML::default();
                parsed.xml_name = XmlName {
                    space: String::new(),
                    local: n,
                };
                return Ok(parsed);
            }
            Event::Eof => return Err(anyhow!("EOF")),
            _ => {}
        }
    }
}

/// config_xml_from_elem - the document element must be <CORSConfiguration>.
fn config_xml_from_elem(el: &XElem) -> Result<ConfigXML> {
    if el.name != "CORSConfiguration" {
        return Err(anyhow!(
            "expected element type <CORSConfiguration> but have <{}>",
            el.name
        ));
    }
    let mut parsed = ConfigXML::default();
    parsed.xml_name = XmlName {
        space: String::new(),
        local: el.name.clone(),
    };
    parsed.text = el.text.clone();
    for child in &el.children {
        if child.name == "CORSRule" {
            parsed.cors_rules.push(to_rule_xml(child));
        } else {
            parsed.unknown.push(CorsXMLUnknown {
                xml_name: XmlName {
                    space: String::new(),
                    local: child.name.clone(),
                },
            });
        }
    }
    Ok(parsed)
}

/// check_config_xml - no character data and no unknown elements directly inside <CORSConfiguration>.
fn check_config_xml(parsed: &ConfigXML) -> Result<()> {
    if parsed.text.trim() != "" {
        return Err(anyhow!("unexpected character data in CORSConfiguration"));
    }
    if parsed.unknown.len() > 0 {
        return Err(anyhow!(
            "unexpected element <{}> in CORSConfiguration",
            parsed.unknown[0].xml_name.local
        ));
    }
    Ok(())
}

/// expect_document_end - Decode consumes one document element. Only XML whitespace, comments, and
/// processing instructions are permitted after it.
fn expect_document_end<R: std::io::BufRead>(decoder: &mut Reader<R>, buffer: &mut Vec<u8>) -> Result<()> {
    loop {
        buffer.clear();
        match decoder.read_event_into(buffer)? {
            Event::Eof => return Ok(()),
            Event::Text(text) => {
                // xml.CharData
                if text.into_inner().trim() != "" {
                    return Err(anyhow!("unexpected XML content after CORSConfiguration"));
                }
            }
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) => {}
            _ => return Err(anyhow!("unexpected XML content after CORSConfiguration")),
        }
    }
}

/// check_rule_xml - a <CORSRule> has no character data, no unknown elements and at most one ID / MaxAgeSeconds.
fn check_rule_xml(parsed: &RuleXML) -> Result<()> {
    if parsed.text.trim() != "" {
        return Err(anyhow!("unexpected character data in CORSRule"));
    }
    if let Some(unknown) = parsed.unknown.first() {
        return Err(anyhow!("unexpected element <{}> in CORSRule", unknown.xml_name.local));
    }
    if parsed.id.len() > 1 {
        return Err(anyhow!("duplicate ID element in CORSRule"));
    }
    if parsed.max_age_seconds.len() > 1 {
        return Err(anyhow!("duplicate MaxAgeSeconds element in CORSRule"));
    }
    Ok(())
}

pub(crate) fn parse_cors_rule_xml(parsed: &RuleXML) -> Result<Rule> {
    check_rule_xml(parsed)?;

    let mut rule = Rule::default();
    if parsed.id.len() == 1 {
        rule.id = cors_xml_text("ID", &parsed.id[0])?;
    }
    rule.allowed_headers = cors_xml_texts("AllowedHeader", &parsed.allowed_headers)?;
    rule.allowed_methods = cors_xml_texts("AllowedMethod", &parsed.allowed_methods)?;
    rule.allowed_origins = cors_xml_texts("AllowedOrigin", &parsed.allowed_origins)?;
    rule.expose_headers = cors_xml_texts("ExposeHeader", &parsed.expose_headers)?;
    if parsed.max_age_seconds.len() == 1 {
        let value = cors_xml_text("MaxAgeSeconds", &parsed.max_age_seconds[0])?;
        // strconv.ParseInt(.., 10, 32)
        let Ok(age) = value.trim().parse::<i32>() else {
            return Err(anyhow!("invalid MaxAgeSeconds value"));
        };
        rule.max_age_seconds = age as i64;
        rule.max_age_seconds_set = true;
    }
    Ok(rule)
}

pub(crate) fn cors_xml_texts(name: &str, values: &[CorsXMLValue]) -> Result<Vec<String>> {
    let mut result = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        let value = cors_xml_text(name, &values[i])?;
        result.push(value);
    }
    Ok(result)
}

pub(crate) fn cors_xml_text(name: &str, value: &CorsXMLValue) -> Result<String> {
    if value.unknown.len() > 0 {
        return Err(anyhow!(
            "element <{}> must not contain child element <{}>",
            name,
            value.unknown[0].xml_name.local
        ));
    }
    Ok(value.text.clone())
}
