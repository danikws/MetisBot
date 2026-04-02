use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use rand::seq::SliceRandom;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::JitoConfig;
use crate::domain::{JitoBundleStatus, JitoBundleStatusResponse};

#[derive(Clone)]
pub struct JitoClient {
    http: Client,
    rpc_url: String,
    auth_key: Option<String>,
    request_id: std::sync::Arc<AtomicU64>,
}

impl JitoClient {
    pub fn new(config: &JitoConfig) -> Result<Self> {
        let http = Client::builder()
            .timeout(config.request_timeout())
            .build()
            .context("failed to build jito http client")?;

        Ok(Self {
            http,
            rpc_url: format!(
                "{}/api/v1/bundles",
                config.block_engine_url.trim_end_matches('/')
            ),
            auth_key: config.auth_key.clone(),
            request_id: std::sync::Arc::new(AtomicU64::new(1)),
        })
    }

    pub async fn get_tip_account(&self) -> Result<String> {
        let accounts: Vec<String> = self.call("getTipAccounts", json!([])).await?;
        let mut rng = rand::thread_rng();
        accounts
            .choose(&mut rng)
            .cloned()
            .context("jito getTipAccounts 返回空列表")
    }

    pub async fn send_bundle(&self, encoded_transactions: &[String]) -> Result<String> {
        self.call(
            "sendBundle",
            json!([encoded_transactions, { "encoding": "base64" }]),
        )
        .await
    }

    pub async fn get_bundle_status(&self, bundle_id: &str) -> Result<Option<JitoBundleStatus>> {
        let response: JitoBundleStatusResponse = self
            .call("getBundleStatuses", json!([[bundle_id.to_string()]]))
            .await?;
        Ok(response.value.into_iter().flatten().next())
    }

    async fn call<T>(&self, method: &str, params: serde_json::Value) -> Result<T>
    where
        T: for<'de> Deserialize<'de>,
    {
        let request = JsonRpcRequest {
            jsonrpc: "2.0",
            id: self.request_id.fetch_add(1, Ordering::Relaxed),
            method,
            params,
        };

        let request_builder = if let Some(auth_key) = &self.auth_key {
            self.http
                .post(&self.rpc_url)
                .header("x-jito-auth", auth_key)
        } else {
            self.http.post(&self.rpc_url)
        };

        let response: JsonRpcResponse<T> = request_builder
            .json(&request)
            .send()
            .await
            .context("jito request failed")?
            .error_for_status()
            .context("jito returned error status")?
            .json()
            .await
            .context("failed to decode jito response")?;

        if let Some(error) = response.error {
            bail!("jito rpc error {}: {}", error.code, error.message);
        }

        response.result.context("jito rpc missing result")
    }
}

#[derive(Debug, Serialize)]
struct JsonRpcRequest<'a> {
    jsonrpc: &'static str,
    id: u64,
    method: &'a str,
    params: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct JsonRpcResponse<T> {
    result: Option<T>,
    error: Option<JsonRpcError>,
}

#[derive(Debug, Deserialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}
