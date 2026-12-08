use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use url::Url;

use crate::config::Config;

#[derive(Debug, Clone)]
pub struct OAuthMetadata {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: String,
}

struct CachedMetadata {
    metadata: OAuthMetadata,
    fetched_at: Instant,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: Option<String>,
}

pub struct OAuthClient {
    agent: Arc<ureq::Agent>,
    discovery_url: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    cache: Mutex<Option<CachedMetadata>>,
}

impl OAuthClient {
    pub fn new(config: &Config) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(config.oauth_timeout)
            .build();

        Self {
            agent: Arc::new(agent),
            discovery_url: config.google_discovery_url.clone(),
            client_id: config.google_client_id.clone(),
            client_secret: config.google_client_secret.clone(),
            cache: Mutex::new(None),
        }
    }

    pub fn configured(&self) -> bool {
        self.client_id.is_some() && self.client_secret.is_some()
    }

    async fn metadata(&self) -> Result<OAuthMetadata> {
        {
            let cache = self.cache.lock().await;
            if let Some(cached) = cache.as_ref() {
                if cached.fetched_at.elapsed() < Duration::from_secs(3_600) {
                    return Ok(cached.metadata.clone());
                }
            }
        }

        let agent = Arc::clone(&self.agent);
        let discovery_url = self.discovery_url.clone();
        let value = tokio::task::spawn_blocking(move || -> Result<Value> {
            let response = agent
                .get(&discovery_url)
                .call()
                .map_err(|err| anyhow!("discovery de Google falló: {err}"))?;
            response
                .into_json::<Value>()
                .map_err(|err| anyhow!("discovery no devolvió JSON: {err}"))
        })
        .await
        .context("la tarea de discovery fue cancelada")??;

        let metadata = OAuthMetadata {
            authorization_endpoint: get_string(&value, "authorization_endpoint")?,
            token_endpoint: get_string(&value, "token_endpoint")?,
            userinfo_endpoint: get_string(&value, "userinfo_endpoint")?,
        };

        let mut cache = self.cache.lock().await;
        *cache = Some(CachedMetadata {
            metadata: metadata.clone(),
            fetched_at: Instant::now(),
        });

        Ok(metadata)
    }

    pub async fn authorization_url(
        &self,
        redirect_uri: &str,
        state: &str,
        nonce: &str,
    ) -> Result<String> {
        let metadata = self.metadata().await?;
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| anyhow!("GOOGLE_CLIENT_ID no configurado"))?;

        let mut url = Url::parse(&metadata.authorization_endpoint)
            .context("authorization_endpoint de Google inválido")?;

        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", "openid profile email")
            .append_pair("state", state)
            .append_pair("nonce", nonce);

        Ok(url.to_string())
    }

    pub async fn exchange_code(&self, code: &str, redirect_uri: &str) -> Result<Option<String>> {
        let metadata = self.metadata().await?;
        let client_id = self
            .client_id
            .clone()
            .ok_or_else(|| anyhow!("GOOGLE_CLIENT_ID no configurado"))?;
        let client_secret = self
            .client_secret
            .clone()
            .ok_or_else(|| anyhow!("GOOGLE_CLIENT_SECRET no configurado"))?;

        let agent = Arc::clone(&self.agent);
        let token_endpoint = metadata.token_endpoint;
        let code = code.to_string();
        let redirect_uri = redirect_uri.to_string();

        let response = tokio::task::spawn_blocking(move || -> Result<TokenResponse> {
            let response = agent
                .post(&token_endpoint)
                .send_form(&[
                    ("grant_type", "authorization_code"),
                    ("code", code.as_str()),
                    ("redirect_uri", redirect_uri.as_str()),
                    ("client_id", client_id.as_str()),
                    ("client_secret", client_secret.as_str()),
                ])
                .map_err(|err| anyhow!("intercambio de código con Google falló: {err}"))?;

            response
                .into_json::<TokenResponse>()
                .map_err(|err| anyhow!("respuesta de token inválida: {err}"))
        })
        .await
        .context("la tarea de intercambio de token fue cancelada")??;

        Ok(response.access_token.filter(|token| !token.is_empty()))
    }

    pub async fn userinfo(&self, access_token: &str) -> Result<Value> {
        let metadata = self.metadata().await?;
        let agent = Arc::clone(&self.agent);
        let userinfo_endpoint = metadata.userinfo_endpoint;
        let access_token = access_token.to_string();

        tokio::task::spawn_blocking(move || -> Result<Value> {
            let response = agent
                .get(&userinfo_endpoint)
                .set("Authorization", &format!("Bearer {access_token}"))
                .call()
                .map_err(|err| anyhow!("userinfo de Google falló: {err}"))?;

            response
                .into_json::<Value>()
                .map_err(|err| anyhow!("userinfo no devolvió JSON: {err}"))
        })
        .await
        .context("la tarea de userinfo fue cancelada")?
    }
}

fn get_string(value: &Value, key: &str) -> Result<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("el discovery de Google no incluye {key}"))
}
