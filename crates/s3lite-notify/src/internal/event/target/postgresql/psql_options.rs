use crate::prelude::Result;
use anyhow::anyhow;
use tokio_postgres::Config;
use tokio_postgres::config::{Host, SslMode};

const DEFAULT_SSL_MODE: &str = "require";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ServerCheck {
    Nothing,
    Issuer,
    IssuerAndName,
}

#[derive(Debug, Default)]
struct SslSettings {
    mode: Option<String>,
    root_cert: Option<String>,
}

impl SslSettings {
    fn take(&mut self, key: &str, value: &str) -> bool {
        let value = Some(value.to_string()).filter(|text| !text.is_empty());
        match key {
            "sslmode" => self.mode = value,
            "sslrootcert" => self.root_cert = value,
            _ => return false,
        }
        true
    }
}

pub(super) struct DialPlan {
    pub(super) config: Config,
    pub(super) check: ServerCheck,
    pub(super) root_cert: Option<String>,
}

pub(super) fn dial_plan(conn_string: &str) -> Result<DialPlan> {
    let (rest, settings) = split_ssl_settings(conn_string)?;
    let mode = settings.mode.as_deref().unwrap_or(DEFAULT_SSL_MODE);
    let (ssl_mode, check) = match mode {
        "disable" => (SslMode::Disable, ServerCheck::Nothing),
        "prefer" => (SslMode::Prefer, ServerCheck::Nothing),
        "require" if settings.root_cert.is_none() => (SslMode::Require, ServerCheck::Nothing),
        "require" | "verify-ca" => (SslMode::Require, ServerCheck::Issuer),
        "verify-full" => (SslMode::Require, ServerCheck::IssuerAndName),
        other => return Err(anyhow!("unsupported sslmode `{other}`")),
    };
    let mut config: Config = rest.parse()?;
    config.ssl_mode(if over_local_sockets(&config) { SslMode::Disable } else { ssl_mode });
    name_the_addresses(&mut config);
    Ok(DialPlan { config, check, root_cert: settings.root_cert })
}

fn over_local_sockets(config: &Config) -> bool {
    let hosts = config.get_hosts();
    !hosts.is_empty() && hosts.iter().all(|host| !matches!(host, Host::Tcp(_)))
}

fn name_the_addresses(config: &mut Config) {
    if !config.get_hosts().is_empty() {
        return;
    }
    for address in config.get_hostaddrs().to_vec() {
        config.host(address.to_string());
    }
}

fn split_ssl_settings(conn_string: &str) -> Result<(String, SslSettings)> {
    if conn_string.starts_with("postgres://") || conn_string.starts_with("postgresql://") {
        return Ok(split_url(conn_string));
    }
    split_keywords(conn_string).ok_or_else(|| anyhow!("invalid connection string"))
}

fn split_url(url: &str) -> (String, SslSettings) {
    let mut settings = SslSettings::default();
    let credentials_end = url.find('@').map_or(0, |at| at + 1);
    let Some(query_start) = url[credentials_end..].find('?').map(|at| at + credentials_end) else {
        return (url.to_string(), settings);
    };
    let decoded = |text: &str| percent_encoding::percent_decode_str(text).decode_utf8_lossy().into_owned();
    let kept: Vec<&str> = url[query_start + 1..]
        .split('&')
        .filter(|pair| {
            !pair.split_once('=').is_some_and(|(key, value)| settings.take(&decoded(key), &decoded(value)))
        })
        .collect();
    let query = if kept.is_empty() { String::new() } else { format!("?{}", kept.join("&")) };
    (format!("{}{query}", &url[..query_start]), settings)
}

fn split_keywords(text: &str) -> Option<(String, SslSettings)> {
    let mut settings = SslSettings::default();
    let mut kept = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let (value, tail) = value_of(after.trim_start())?;
        if !settings.take(key.trim_end(), &value) {
            kept.push(&rest[..rest.len() - tail.len()]);
        }
        rest = tail.trim_start();
    }
    Some((kept.join(" "), settings))
}

fn value_of(text: &str) -> Option<(String, &str)> {
    let quoted = text.starts_with('\'');
    let mut value = String::new();
    let mut characters = text.char_indices().skip(usize::from(quoted));
    while let Some((at, character)) = characters.next() {
        match character {
            '\\' => value.push(characters.next()?.1),
            '\'' if quoted => return Some((value, &text[at + 1..])),
            space if space.is_whitespace() && !quoted => return Some((value, &text[at..])),
            other => value.push(other),
        }
    }
    (!quoted).then_some((value, ""))
}

#[cfg(test)]
#[path = "psql_options_tests.rs"]
mod tests;
