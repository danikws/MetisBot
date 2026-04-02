use anyhow::Result;
use tokio::signal;
use tokio::time::{MissedTickBehavior, interval};
use tracing::{error, info, warn};

use crate::clients::chain::ChainClient;
use crate::clients::jito::JitoClient;
use crate::clients::metis::MetisClient;
use crate::config::Settings;
use crate::execution::BundleExecutor;
use crate::risk::RiskManager;
use crate::strategy::ArbitrageStrategy;

pub struct ArbBotApp {
    strategy: ArbitrageStrategy,
    executor: BundleExecutor,
    risk: RiskManager,
    chain: ChainClient,
    settings: Settings,
}

impl ArbBotApp {
    pub async fn bootstrap(settings: Settings) -> Result<Self> {
        let metis = MetisClient::new(&settings.metis)?;
        let jito = JitoClient::new(&settings.jito)?;
        let chain = ChainClient::new(&settings.rpc)?;
        let strategy = ArbitrageStrategy::new(metis.clone(), settings.strategy.clone());
        let executor = BundleExecutor::new(
            &settings.wallet,
            chain.clone(),
            metis,
            jito,
            settings.execution.clone(),
            &settings.jito,
        )?;
        let risk = RiskManager::new(settings.risk.clone());

        Ok(Self {
            strategy,
            executor,
            risk,
            chain,
            settings,
        })
    }

    pub async fn run(self) -> Result<()> {
        info!(
            owner = %self.executor.owner(),
            pair_count = self.settings.strategy.pairs.len(),
            "arb bot started"
        );

        let mut ticker = interval(self.settings.strategy.scan_interval());
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                _ = signal::ctrl_c() => {
                    info!("received shutdown signal");
                    return Ok(());
                }
                _ = ticker.tick() => {
                    if let Err(error) = self.run_cycle().await {
                        error!(?error, "scan cycle failed");
                    }
                }
            }
        }
    }

    async fn run_cycle(&self) -> Result<()> {
        if let Err(error) = self
            .risk
            .pre_trade_check(&self.chain, &self.executor.owner())
            .await
        {
            warn!(?error, "risk check blocked this scan cycle");
            return Ok(());
        }

        let Some(opportunity) = self.strategy.find_best_opportunity().await? else {
            info!("no profitable opportunity found");
            return Ok(());
        };

        info!(summary = %opportunity.summary(), "opportunity selected");
        let _bundle_guard = self.risk.acquire_bundle_slot()?;

        match self.executor.execute(&opportunity).await {
            Ok(report) => {
                self.risk.record_success();
                info!(
                    bundle_id = %report.bundle_id,
                    slot = report.slot,
                    realized_pnl_raw = report.realized_pnl_raw(),
                    signatures = ?report.signatures,
                    "bundle executed successfully"
                );
            }
            Err(error) => {
                self.risk.record_failure();
                error!(?error, "bundle execution failed");
            }
        }

        Ok(())
    }
}
