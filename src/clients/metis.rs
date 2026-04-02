use anyhow::{Context, Result};
use reqwest::Client;
use serde::de::DeserializeOwned;

use crate::config::MetisConfig;
use crate::domain::{
    QuoteRequest, QuoteResponse, SwapInstructionsRequest, SwapInstructionsResponse,
};

#[derive(Clone)]
pub struct MetisClient {
    http: Client,
    base_url: String,
    api_key: Option<String>,
}

impl MetisClient {
    pub fn new(config: &MetisConfig) -> Result<Self> {
        let http = Client::builder()
            .timeout(config.request_timeout())
            .build()
            .context("failed to build metis http client")?;

        Ok(Self {
            http,
            base_url: config.base_url.trim_end_matches('/').to_string(),
            api_key: config.api_key.clone(),
        })
    }

    pub async fn quote(&self, request: &QuoteRequest) -> Result<QuoteResponse> {
        let url = format!("{}/quote", self.base_url);
        self.send(self.http.get(url).query(request)).await
    }

    pub async fn swap_instructions(
        &self,
        request: &SwapInstructionsRequest,
    ) -> Result<SwapInstructionsResponse> {
        let url = format!("{}/swap-instructions", self.base_url);
        self.send(self.http.post(url).json(request)).await
    }

    async fn send<T>(&self, request_builder: reqwest::RequestBuilder) -> Result<T>
    where
        T: DeserializeOwned,
    {
        let request_builder = if let Some(api_key) = &self.api_key {
            request_builder.header("x-api-key", api_key)
        } else {
            request_builder
        };

        let response = request_builder
            .send()
            .await
            .context("metis request failed")?
            .error_for_status()
            .context("metis returned error status")?;

        response
            .json()
            .await
            .context("failed to decode metis response")
    }
}
