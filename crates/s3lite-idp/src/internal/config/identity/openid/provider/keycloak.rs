//! PORT OF go-src/internal/config/identity/openid/provider/keycloak.go (186 lines)
#![warn(unused_must_use)]
use crate::internal::config::identity::openid::provider::provider::{User, err_access_token_expired};
use anyhow::anyhow;
use crate::prelude::Result;
use crate::internal::config::endpoint::send_request;
use serde::Deserialize;

/// Token - parses the output from IDP id_token.
#[derive(Default, Deserialize)]
struct Token {
    #[serde(rename = "access_token", default)]
    access_token: String,
}

/// KeycloakProvider looks up users in the admin API of a KeyCloak realm, authenticating with the client credentials
/// of the OpenID client (service account).
pub struct KeycloakProvider {
    // sync.Mutex (embedded) guards accessToken
    access_token: parking_lot::Mutex<Token>, // internal value refreshed
    client: reqwest::Client,
    token_endpoint: String,
    users_url: url::Url,
}

impl KeycloakProvider {
    /// KeyCloak initializes a new keycloak provider; an empty realm is the `master` realm.
    pub(crate) fn new(admin_url: &str, realm: &str, token_endpoint: &str, client: reqwest::Client) -> Result<KeycloakProvider> {
        if admin_url.is_empty() {
            return Err(anyhow!("Admin URL cannot be empty"));
        }

        let mut users_url = match url::Url::parse(admin_url) {
            Ok(parsed) if !parsed.cannot_be_a_base() => parsed,
            Ok(_) => return Err(anyhow!("Unable to parse the adminURL {}: not a hierarchical URL", admin_url)),
            Err(error) => return Err(anyhow!("Unable to parse the adminURL {}: {}", admin_url, error)),
        };

        if token_endpoint.is_empty() {
            return Err(anyhow!("missing OpenID token endpoint"));
        }

        let realm = if realm.is_empty() { "master" } else { realm };
        if !is_path_identifier(realm) {
            return Err(anyhow!("Invalid Keycloak realm"));
        }
        users_url.path_segments_mut()
            .expect("the admin URL is hierarchical")
            .pop_if_empty()
            .extend(["realms", realm, "users"]);

        Ok(KeycloakProvider {
            access_token: parking_lot::Mutex::new(Token::default()),
            client,
            token_endpoint: token_endpoint.to_string(),
            users_url,
        })
    }

    /// LoginWithClientID is implemented by Keycloak service account support
    pub(crate) async fn login_with_client_id(&self, client_id: &str, client_secret: &str) -> Result<()> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([("client_id", client_id), ("client_secret", client_secret), ("grant_type", "client_credentials")])
            .finish();
        let request = self.client.post(&self.token_endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body);
        let response = send_request(request).await?;
        // defer resp.Body.Close()

        let access_token: Token = response.json().await?;

        // k.Lock()
        *self.access_token.lock() = access_token;
        // k.Unlock()
        Ok(())
    }

    fn user_url(&self, user_id: &str) -> Result<url::Url> {
        if !is_path_identifier(user_id) {
            return Err(anyhow!("Invalid Keycloak user ID"));
        }
        let mut user_url = self.users_url.clone();
        user_url.path_segments_mut()
            .expect("the users URL is hierarchical")
            .push(user_id);
        Ok(user_url)
    }

    /// LookupUser lookup user by their userid.
    pub(crate) async fn lookup_user(&self, user_id: &str) -> Result<User> {
        let user_url = self.user_url(user_id)?;
        let access_token = self.access_token.lock().access_token.clone();
        if access_token.is_empty() {
            return Err(err_access_token_expired());
        }
        let request = self.client.get(user_url).header("Authorization", format!("Bearer {}", access_token));
        let response = send_request(request).await?;
        // defer resp.Body.Close()
        let status = response.status();
        match status.as_u16() {
            200 | 206 => Ok(response.json().await?),
            404 => Ok(User { id: user_id.to_string(), enabled: false, ..Default::default() }),
            401 => Err(err_access_token_expired()),
            _ => Err(anyhow!("Unable to lookup - keycloak user lookup returned {}", status)),
        }
    }
}

fn is_path_identifier(identifier: &str) -> bool {
    // The URL parser can remove dot segments, tabs and newlines during path construction.
    !matches!(identifier, "" | "." | "..") && !identifier.bytes().any(|byte| byte.is_ascii_control())
}

#[cfg(test)]
#[path = "keycloak_tests.rs"]
mod tests;
