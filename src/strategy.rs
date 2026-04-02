use anyhow::Result;
use tracing::{debug, warn};

use crate::clients::metis::MetisClient;
use crate::config::{ArbitragePairConfig, StrategyConfig};
use crate::domain::{ArbitrageOpportunity, QuoteRequest, QuoteResponse};

#[derive(Clone)]
pub struct ArbitrageStrategy {
    metis: MetisClient,
    config: StrategyConfig,
}

impl ArbitrageStrategy {
    pub fn new(metis: MetisClient, config: StrategyConfig) -> Self {
        Self { metis, config }
    }

    pub async fn find_best_opportunity(&self) -> Result<Option<ArbitrageOpportunity>> {
        let mut best: Option<ArbitrageOpportunity> = None;

        for pair in &self.config.pairs {
            for amount in &pair.trade_amounts {
                match self.evaluate_cycle(pair, *amount).await {
                    Ok(Some(opportunity)) => {
                        let should_replace = best
                            .as_ref()
                            .map(|current| opportunity.net_profit_raw > current.net_profit_raw)
                            .unwrap_or(true);

                        if should_replace {
                            best = Some(opportunity);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        warn!(pair = %pair.name, amount, ?error, "failed to evaluate cycle")
                    }
                }
            }
        }

        Ok(best)
    }

    async fn evaluate_cycle(
        &self,
        pair: &ArbitragePairConfig,
        input_amount: u64,
    ) -> Result<Option<ArbitrageOpportunity>> {
        let forward_request = QuoteRequest {
            input_mint: pair.base_mint.clone(),
            output_mint: pair.quote_mint.clone(),
            amount: input_amount,
            slippage_bps: self.config.slippage_bps,
            restrict_intermediate_tokens: self.config.restrict_intermediate_tokens,
            instruction_version: self.config.instruction_version.clone(),
            only_direct_routes: self.config.only_direct_routes,
            max_accounts: self.config.max_accounts,
            for_jito_bundle: Some(true),
        };

        let forward_quote = self.metis.quote(&forward_request).await?;
        if !self.quote_within_constraints(&forward_quote)? {
            return Ok(None);
        }

        let conservative_intermediate_amount = forward_quote.other_amount_threshold_u64()?;
        if conservative_intermediate_amount == 0 {
            return Ok(None);
        }

        let backward_request = QuoteRequest {
            input_mint: pair.quote_mint.clone(),
            output_mint: pair.base_mint.clone(),
            amount: conservative_intermediate_amount,
            slippage_bps: self.config.slippage_bps,
            restrict_intermediate_tokens: self.config.restrict_intermediate_tokens,
            instruction_version: self.config.instruction_version.clone(),
            only_direct_routes: self.config.only_direct_routes,
            max_accounts: self.config.max_accounts,
            for_jito_bundle: Some(true),
        };

        let backward_quote = self.metis.quote(&backward_request).await?;
        if !self.quote_within_constraints(&backward_quote)? {
            return Ok(None);
        }

        let gross_profit_raw =
            i128::from(backward_quote.out_amount_u64()?) - i128::from(input_amount);
        let net_profit_raw = gross_profit_raw - i128::from(self.config.quote_cost_buffer_raw);

        debug!(
            pair = %pair.name,
            input_amount,
            gross_profit_raw,
            net_profit_raw,
            forward_route = ?forward_quote.route_labels(),
            backward_route = ?backward_quote.route_labels(),
            "cycle evaluated"
        );

        if net_profit_raw < i128::from(self.config.min_profit_raw) {
            return Ok(None);
        }

        Ok(Some(ArbitrageOpportunity {
            pair: pair.clone(),
            input_amount,
            conservative_intermediate_amount,
            gross_profit_raw,
            net_profit_raw,
            forward_quote,
            backward_quote,
        }))
    }

    fn quote_within_constraints(&self, quote: &QuoteResponse) -> Result<bool> {
        if let Some(max_price_impact_bps) = self.config.max_price_impact_bps {
            if quote.price_impact_bps()? > max_price_impact_bps {
                return Ok(false);
            }
        }

        Ok(true)
    }
}
