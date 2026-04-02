use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use serde::Deserialize;
use solana_commitment_config::CommitmentConfig;

#[derive(Debug, Parser)]
#[command(author, version, about = "Metis + Jito Solana arbitrage bot")]
pub struct Cli {
    #[arg(long, env = "ARB_BOT_CONFIG", default_value = "config/example.toml")]
    pub config: PathBuf,
}

impl Cli {
    pub fn load_settings(&self) -> Result<Settings> {
        Settings::load(&self.config)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Settings {
    pub wallet: WalletConfig,
    pub rpc: RpcConfig,
    pub metis: MetisConfig,
    pub jito: JitoConfig,
    pub strategy: StrategyConfig,
    pub execution: ExecutionConfig,
    pub risk: RiskConfig,
    #[serde(default)]
    pub observability: ObservabilityConfig,
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read config file {}", path.display()))?;
        let settings: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse config file {}", path.display()))?;
        settings.validate()?;
        Ok(settings)
    }

    fn validate(&self) -> Result<()> {
        if self.strategy.pairs.is_empty() {
            bail!("strategy.pairs 不能为空");
        }

        if self.strategy.scan_interval_ms == 0 {
            bail!("strategy.scan_interval_ms 必须大于 0");
        }

        if self.execution.bundle_status_timeout_ms <= self.execution.bundle_status_poll_interval_ms
        {
            bail!("execution.bundle_status_timeout_ms 必须大于 poll interval");
        }

        for pair in &self.strategy.pairs {
            if pair.trade_amounts.is_empty() {
                bail!("pair {} 的 trade_amounts 不能为空", pair.name);
            }
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct WalletConfig {
    pub keypair_path: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RpcConfig {
    pub url: String,
    #[serde(default = "default_commitment")]
    pub commitment: String,
    #[serde(default = "default_rpc_timeout_ms")]
    pub request_timeout_ms: u64,
}

impl RpcConfig {
    pub fn commitment_config(&self) -> Result<CommitmentConfig> {
        match self.commitment.as_str() {
            "processed" => Ok(CommitmentConfig::processed()),
            "confirmed" => Ok(CommitmentConfig::confirmed()),
            "finalized" => Ok(CommitmentConfig::finalized()),
            other => Err(anyhow!("不支持的 commitment: {other}")),
        }
    }

    pub fn request_timeout(&self) -> Duration {
        Duration::from_millis(self.request_timeout_ms)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetisConfig {
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_http_timeout_ms")]
    pub request_timeout_ms: u64,
}

impl MetisConfig {
    pub fn request_timeout(&self) -> Duration {
        Duration::from_millis(self.request_timeout_ms)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct JitoConfig {
    pub block_engine_url: String,
    #[serde(default)]
    pub auth_key: Option<String>,
    #[serde(default = "default_http_timeout_ms")]
    pub request_timeout_ms: u64,
    pub tip_lamports: u64,
}

impl JitoConfig {
    pub fn request_timeout(&self) -> Duration {
        Duration::from_millis(self.request_timeout_ms)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StrategyConfig {
    pub scan_interval_ms: u64,
    pub min_profit_raw: u64,
    pub slippage_bps: u16,
    #[serde(default)]
    pub restrict_intermediate_tokens: bool,
    #[serde(default = "default_instruction_version")]
    pub instruction_version: String,
    #[serde(default)]
    pub only_direct_routes: bool,
    #[serde(default)]
    pub max_accounts: Option<u8>,
    #[serde(default)]
    pub max_price_impact_bps: Option<u16>,
    #[serde(default)]
    pub quote_cost_buffer_raw: u64,
    pub pairs: Vec<ArbitragePairConfig>,
}

impl StrategyConfig {
    pub fn scan_interval(&self) -> Duration {
        Duration::from_millis(self.scan_interval_ms)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArbitragePairConfig {
    pub name: String,
    pub base_mint: String,
    pub quote_mint: String,
    pub trade_amounts: Vec<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExecutionConfig {
    pub compute_unit_price_micro_lamports: u64,
    #[serde(default = "default_true")]
    pub dynamic_compute_unit_limit: bool,
    #[serde(default = "default_true")]
    pub use_shared_accounts: bool,
    #[serde(default = "default_true")]
    pub wrap_and_unwrap_sol: bool,
    #[serde(default = "default_true")]
    pub skip_user_accounts_rpc_calls: bool,
    #[serde(default = "default_bundle_status_timeout_ms")]
    pub bundle_status_timeout_ms: u64,
    #[serde(default = "default_bundle_status_poll_interval_ms")]
    pub bundle_status_poll_interval_ms: u64,
}

impl ExecutionConfig {
    pub fn bundle_status_timeout(&self) -> Duration {
        Duration::from_millis(self.bundle_status_timeout_ms)
    }

    pub fn bundle_status_poll_interval(&self) -> Duration {
        Duration::from_millis(self.bundle_status_poll_interval_ms)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RiskConfig {
    pub min_sol_reserve_lamports: u64,
    pub max_consecutive_failures: u32,
    pub max_inflight_bundles: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ObservabilityConfig {
    #[serde(default = "default_log_filter")]
    pub log_filter: String,
    #[serde(default)]
    pub json_logs: bool,
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self {
            log_filter: default_log_filter(),
            json_logs: false,
        }
    }
}

fn default_commitment() -> String {
    "confirmed".to_string()
}

fn default_http_timeout_ms() -> u64 {
    1_500
}

fn default_rpc_timeout_ms() -> u64 {
    1_500
}

fn default_instruction_version() -> String {
    "V2".to_string()
}

fn default_bundle_status_timeout_ms() -> u64 {
    20_000
}

fn default_bundle_status_poll_interval_ms() -> u64 {
    500
}

fn default_log_filter() -> String {
    "info,hyper_util=warn,reqwest=warn,solana_client=warn".to_string()
}

fn default_true() -> bool {
    true
}
