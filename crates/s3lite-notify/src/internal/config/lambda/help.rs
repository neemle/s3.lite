//! PORT OF go-src/internal/config/lambda/help.go (63 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};
use crate::internal::event::target;

// Help template inputs for all lambda targets
pub static HelpWebhook: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            Key: target::WebhookEndpoint.to_string(),
            Description: "webhook server endpoint e.g. http://localhost:8080/minio/lambda".to_string(),
            Type: "url".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        HelpKV {
            Key: target::WebhookAuthToken.to_string(),
            Description: "opaque string or JWT authorization token".to_string(),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: true,
            Secret: true,
            ..Default::default()
        },
        HelpKV {
            Key: config::Comment.to_string(),
            Description: config::DefaultComment.to_string(),
            Optional: true,
            Type: "sentence".to_string(),
            ..Default::default()
        },
        HelpKV {
            Key: target::WebhookClientCert.to_string(),
            Description: "client cert for Webhook mTLS auth".to_string(),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        HelpKV {
            Key: target::WebhookClientKey.to_string(),
            Description: "client cert key for Webhook mTLS auth".to_string(),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: true,
            ..Default::default()
        },
    ])
});
