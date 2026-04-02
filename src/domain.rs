use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::ArbitragePairConfig;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteRequest {
    pub input_mint: String,
    pub output_mint: String,
    pub amount: u64,
    pub slippage_bps: u16,
    pub restrict_intermediate_tokens: bool,
    pub instruction_version: String,
    pub only_direct_routes: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_accounts: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_jito_bundle: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteResponse {
    pub input_mint: String,
    pub in_amount: String,
    pub output_mint: String,
    pub out_amount: String,
    pub other_amount_threshold: String,
    pub swap_mode: String,
    pub slippage_bps: u16,
    pub price_impact_pct: String,
    pub route_plan: Vec<RoutePlanStep>,
    #[serde(default)]
    pub context_slot: Option<u64>,
    #[serde(default)]
    pub time_taken: Option<f64>,
}

impl QuoteResponse {
    pub fn in_amount_u64(&self) -> Result<u64> {
        self.in_amount
            .parse()
            .with_context(|| format!("invalid inAmount {}", self.in_amount))
    }

    pub fn out_amount_u64(&self) -> Result<u64> {
        self.out_amount
            .parse()
            .with_context(|| format!("invalid outAmount {}", self.out_amount))
    }

    pub fn other_amount_threshold_u64(&self) -> Result<u64> {
        self.other_amount_threshold.parse().with_context(|| {
            format!(
                "invalid otherAmountThreshold {}",
                self.other_amount_threshold
            )
        })
    }

    pub fn price_impact_bps(&self) -> Result<u16> {
        let value = self
            .price_impact_pct
            .parse::<f64>()
            .with_context(|| format!("invalid priceImpactPct {}", self.price_impact_pct))?;
        Ok((value * 10_000.0).round().clamp(0.0, u16::MAX as f64) as u16)
    }

    pub fn route_labels(&self) -> Vec<String> {
        self.route_plan
            .iter()
            .map(|step| step.swap_info.label.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutePlanStep {
    pub swap_info: RoutePlanSwapInfo,
    pub percent: u16,
    #[serde(default)]
    pub bps: Option<u16>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutePlanSwapInfo {
    pub amm_key: String,
    pub label: String,
    pub input_mint: String,
    pub output_mint: String,
    pub in_amount: String,
    pub out_amount: String,
    #[serde(default)]
    pub fee_amount: Option<String>,
    #[serde(default)]
    pub fee_mint: Option<String>,
    #[serde(default)]
    pub out_amount_after_slippage: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapInstructionsRequest {
    pub user_public_key: String,
    pub quote_response: QuoteResponse,
    pub wrap_and_unwrap_sol: bool,
    pub use_shared_accounts: bool,
    pub dynamic_compute_unit_limit: bool,
    pub skip_user_accounts_rpc_calls: bool,
    pub compute_unit_price_micro_lamports: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapInstructionsResponse {
    #[serde(default)]
    pub compute_budget_instructions: Vec<InstructionPayload>,
    #[serde(default)]
    pub setup_instructions: Vec<InstructionPayload>,
    pub swap_instruction: InstructionPayload,
    #[serde(default)]
    pub cleanup_instruction: Option<InstructionPayload>,
    #[serde(default)]
    pub other_instructions: Vec<InstructionPayload>,
    #[serde(default)]
    pub address_lookup_table_addresses: Vec<String>,
}

impl SwapInstructionsResponse {
    pub fn ordered_instructions(&self) -> Vec<InstructionPayload> {
        let mut instructions = Vec::with_capacity(
            self.compute_budget_instructions.len()
                + self.setup_instructions.len()
                + self.other_instructions.len()
                + 1
                + usize::from(self.cleanup_instruction.is_some()),
        );
        instructions.extend(self.compute_budget_instructions.clone());
        instructions.extend(self.setup_instructions.clone());
        instructions.extend(self.other_instructions.clone());
        instructions.push(self.swap_instruction.clone());
        if let Some(cleanup) = &self.cleanup_instruction {
            instructions.push(cleanup.clone());
        }
        instructions
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstructionPayload {
    pub program_id: String,
    pub accounts: Vec<AccountMetaPayload>,
    pub data: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountMetaPayload {
    pub pubkey: String,
    pub is_signer: bool,
    pub is_writable: bool,
}

#[derive(Debug, Clone)]
pub struct ArbitrageOpportunity {
    pub pair: ArbitragePairConfig,
    pub input_amount: u64,
    pub conservative_intermediate_amount: u64,
    pub gross_profit_raw: i128,
    pub net_profit_raw: i128,
    pub forward_quote: QuoteResponse,
    pub backward_quote: QuoteResponse,
}

impl ArbitrageOpportunity {
    pub fn summary(&self) -> String {
        format!(
            "{} amount={} gross={} net={} forward_route={:?} backward_route={:?}",
            self.pair.name,
            self.input_amount,
            self.gross_profit_raw,
            self.net_profit_raw,
            self.forward_quote.route_labels(),
            self.backward_quote.route_labels()
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct JitoBundleStatusResponse {
    pub value: Vec<Option<JitoBundleStatus>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JitoBundleStatus {
    pub bundle_id: String,
    pub transactions: Vec<String>,
    pub slot: u64,
    pub confirmation_status: String,
    pub err: Option<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_impact_pct_is_converted_to_bps() {
        let quote = sample_quote("0.0125");
        assert_eq!(quote.price_impact_bps().unwrap(), 125);
    }

    #[test]
    fn instruction_order_matches_expected_layout() {
        let response = SwapInstructionsResponse {
            compute_budget_instructions: vec![sample_instruction("compute")],
            setup_instructions: vec![sample_instruction("setup")],
            swap_instruction: sample_instruction("swap"),
            cleanup_instruction: Some(sample_instruction("cleanup")),
            other_instructions: vec![sample_instruction("other")],
            address_lookup_table_addresses: vec![],
        };

        let ordered = response
            .ordered_instructions()
            .into_iter()
            .map(|item| item.data)
            .collect::<Vec<_>>();

        assert_eq!(
            ordered,
            vec!["compute", "setup", "other", "swap", "cleanup"]
        );
    }

    fn sample_quote(price_impact_pct: &str) -> QuoteResponse {
        QuoteResponse {
            input_mint: "in".to_string(),
            in_amount: "100".to_string(),
            output_mint: "out".to_string(),
            out_amount: "110".to_string(),
            other_amount_threshold: "108".to_string(),
            swap_mode: "ExactIn".to_string(),
            slippage_bps: 30,
            price_impact_pct: price_impact_pct.to_string(),
            route_plan: vec![RoutePlanStep {
                swap_info: RoutePlanSwapInfo {
                    amm_key: "amm".to_string(),
                    label: "label".to_string(),
                    input_mint: "in".to_string(),
                    output_mint: "out".to_string(),
                    in_amount: "100".to_string(),
                    out_amount: "110".to_string(),
                    fee_amount: None,
                    fee_mint: None,
                    out_amount_after_slippage: None,
                },
                percent: 100,
                bps: None,
            }],
            context_slot: Some(1),
            time_taken: Some(0.1),
        }
    }

    fn sample_instruction(data: &str) -> InstructionPayload {
        InstructionPayload {
            program_id: "program".to_string(),
            accounts: vec![],
            data: data.to_string(),
        }
    }
}
