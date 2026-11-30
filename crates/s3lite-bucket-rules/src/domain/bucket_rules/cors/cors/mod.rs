//! PORT OF go-src/internal/bucket/cors/cors.go (364 lines)

#![warn(unused_must_use)]

mod constants;
mod xml_cors;
mod validate_wildcard;
mod xml_name;
mod config;
mod rule;
mod cors_xml_unknown;
mod cors_xml_value;
mod config_xml;
mod rule_xml;
mod x_elem;

pub(crate) use constants::MAX_CORS_RULES;
pub(crate) use xml_cors::supported_methods;
pub use xml_cors::parse_bucket_cors_config;
pub use validate_wildcard::match_single_wildcard;
pub use xml_name::XmlName;
pub use config::Config;
pub use rule::Rule;
pub(crate) use cors_xml_unknown::CorsXMLUnknown;
pub(crate) use cors_xml_value::CorsXMLValue;
pub(crate) use config_xml::ConfigXML;
pub(crate) use rule_xml::RuleXML;

#[cfg(test)]
mod cors_tests;

