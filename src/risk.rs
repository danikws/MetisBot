use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use solana_sdk::pubkey::Pubkey;

use crate::clients::chain::ChainClient;
use crate::config::RiskConfig;

#[derive(Clone)]
pub struct RiskManager {
    config: RiskConfig,
    state: Arc<Mutex<RiskState>>,
}

impl RiskManager {
    pub fn new(config: RiskConfig) -> Self {
        Self {
            config,
            state: Arc::new(Mutex::new(RiskState::default())),
        }
    }

    pub async fn pre_trade_check(&self, chain: &ChainClient, owner: &Pubkey) -> Result<()> {
        let sol_balance = chain.sol_balance(owner).await?;
        if sol_balance < self.config.min_sol_reserve_lamports {
            bail!(
                "SOL 余额不足，当前={}，保底={}",
                sol_balance,
                self.config.min_sol_reserve_lamports
            );
        }

        let state = self.state.lock().expect("risk state poisoned");
        if state.consecutive_failures >= self.config.max_consecutive_failures {
            bail!(
                "连续失败次数达到上限，current={} limit={}",
                state.consecutive_failures,
                self.config.max_consecutive_failures
            );
        }

        if state.inflight_bundles >= self.config.max_inflight_bundles {
            bail!(
                "当前在途 bundle 数量达到上限，current={} limit={}",
                state.inflight_bundles,
                self.config.max_inflight_bundles
            );
        }

        Ok(())
    }

    pub fn acquire_bundle_slot(&self) -> Result<BundleGuard> {
        let mut state = self.state.lock().expect("risk state poisoned");
        if state.inflight_bundles >= self.config.max_inflight_bundles {
            bail!(
                "当前在途 bundle 数量达到上限，current={} limit={}",
                state.inflight_bundles,
                self.config.max_inflight_bundles
            );
        }

        state.inflight_bundles += 1;
        Ok(BundleGuard {
            state: Arc::clone(&self.state),
        })
    }

    pub fn record_success(&self) {
        let mut state = self.state.lock().expect("risk state poisoned");
        state.consecutive_failures = 0;
    }

    pub fn record_failure(&self) {
        let mut state = self.state.lock().expect("risk state poisoned");
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
    }
}

#[derive(Default)]
struct RiskState {
    consecutive_failures: u32,
    inflight_bundles: usize,
}

pub struct BundleGuard {
    state: Arc<Mutex<RiskState>>,
}

impl Drop for BundleGuard {
    fn drop(&mut self) {
        let mut state = self.state.lock().expect("risk state poisoned");
        state.inflight_bundles = state.inflight_bundles.saturating_sub(1);
    }
}
