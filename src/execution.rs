use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use solana_sdk::hash::Hash;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::AddressLookupTableAccount;
use solana_sdk::message::VersionedMessage;
use solana_sdk::message::v0;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signature, Signer, read_keypair_file};
use solana_sdk::transaction::VersionedTransaction;
use solana_system_interface::instruction::transfer;
use tokio::time::sleep;
use tracing::info;

use crate::clients::chain::ChainClient;
use crate::clients::jito::JitoClient;
use crate::clients::metis::MetisClient;
use crate::config::{ExecutionConfig, JitoConfig, WalletConfig};
use crate::domain::{
    ArbitrageOpportunity, InstructionPayload, SwapInstructionsRequest, SwapInstructionsResponse,
};

#[derive(Clone)]
pub struct BundleExecutor {
    chain: ChainClient,
    metis: MetisClient,
    jito: JitoClient,
    wallet: Arc<Keypair>,
    execution: ExecutionConfig,
    tip_lamports: u64,
}

impl BundleExecutor {
    pub fn new(
        wallet: &WalletConfig,
        chain: ChainClient,
        metis: MetisClient,
        jito: JitoClient,
        execution: ExecutionConfig,
        jito_config: &JitoConfig,
    ) -> Result<Self> {
        let wallet = Arc::new(read_keypair_file(&wallet.keypair_path).map_err(|error| {
            anyhow!(
                "failed to read keypair {}: {error}",
                wallet.keypair_path.display()
            )
        })?);

        Ok(Self {
            chain,
            metis,
            jito,
            wallet,
            execution,
            tip_lamports: jito_config.tip_lamports,
        })
    }

    pub fn owner(&self) -> Pubkey {
        self.wallet.pubkey()
    }

    pub async fn execute(&self, opportunity: &ArbitrageOpportunity) -> Result<ExecutionReport> {
        let base_mint = opportunity
            .pair
            .base_mint
            .parse::<Pubkey>()
            .with_context(|| format!("invalid base mint {}", opportunity.pair.base_mint))?;
        let balance_before = self
            .chain
            .token_or_sol_balance(&self.owner(), &base_mint)
            .await?;
        let recent_blockhash = self.chain.latest_blockhash().await?;
        let user_public_key = self.owner().to_string();

        let forward_request = SwapInstructionsRequest {
            user_public_key: user_public_key.clone(),
            quote_response: opportunity.forward_quote.clone(),
            wrap_and_unwrap_sol: self.execution.wrap_and_unwrap_sol,
            use_shared_accounts: self.execution.use_shared_accounts,
            dynamic_compute_unit_limit: self.execution.dynamic_compute_unit_limit,
            skip_user_accounts_rpc_calls: self.execution.skip_user_accounts_rpc_calls,
            compute_unit_price_micro_lamports: self.execution.compute_unit_price_micro_lamports,
        };
        let backward_request = SwapInstructionsRequest {
            user_public_key,
            quote_response: opportunity.backward_quote.clone(),
            wrap_and_unwrap_sol: self.execution.wrap_and_unwrap_sol,
            use_shared_accounts: self.execution.use_shared_accounts,
            dynamic_compute_unit_limit: self.execution.dynamic_compute_unit_limit,
            skip_user_accounts_rpc_calls: self.execution.skip_user_accounts_rpc_calls,
            compute_unit_price_micro_lamports: self.execution.compute_unit_price_micro_lamports,
        };

        let (forward_plan, backward_plan) = tokio::try_join!(
            self.metis.swap_instructions(&forward_request),
            self.metis.swap_instructions(&backward_request)
        )?;

        let (forward_tables, backward_tables) = tokio::try_join!(
            self.chain
                .lookup_tables(&forward_plan.address_lookup_table_addresses),
            self.chain
                .lookup_tables(&backward_plan.address_lookup_table_addresses)
        )?;

        let tip_account = self
            .jito
            .get_tip_account()
            .await?
            .parse::<Pubkey>()
            .context("invalid jito tip account")?;
        let tip_instruction = transfer(&self.owner(), &tip_account, self.tip_lamports);

        let forward_transaction =
            self.build_transaction(&forward_plan, forward_tables, recent_blockhash, None)?;
        let backward_transaction = self.build_transaction(
            &backward_plan,
            backward_tables,
            recent_blockhash,
            Some(tip_instruction),
        )?;

        let encoded_transactions = vec![
            self.encode_transaction(&forward_transaction)?,
            self.encode_transaction(&backward_transaction)?,
        ];
        let signatures = self.collect_signatures(&forward_transaction, &backward_transaction);
        let bundle_id = self.jito.send_bundle(&encoded_transactions).await?;
        let bundle_slot = self.await_bundle(&bundle_id).await?;
        let balance_after = self
            .chain
            .token_or_sol_balance(&self.owner(), &base_mint)
            .await?;

        Ok(ExecutionReport {
            bundle_id,
            slot: bundle_slot,
            signatures,
            base_balance_before: balance_before,
            base_balance_after: balance_after,
        })
    }

    fn build_transaction(
        &self,
        plan: &SwapInstructionsResponse,
        lookup_tables: Vec<AddressLookupTableAccount>,
        recent_blockhash: Hash,
        trailing_instruction: Option<Instruction>,
    ) -> Result<VersionedTransaction> {
        let mut instructions = plan
            .ordered_instructions()
            .into_iter()
            .map(Self::convert_instruction)
            .collect::<Result<Vec<_>>>()?;
        if let Some(trailing_instruction) = trailing_instruction {
            instructions.push(trailing_instruction);
        }

        let message = v0::Message::try_compile(
            &self.owner(),
            &instructions,
            &lookup_tables,
            recent_blockhash,
        )
        .context("failed to compile v0 message")?;
        let versioned_message = VersionedMessage::V0(message);

        VersionedTransaction::try_new(versioned_message, &[self.wallet.as_ref()])
            .context("failed to sign versioned transaction")
    }

    fn convert_instruction(payload: InstructionPayload) -> Result<Instruction> {
        let program_id = payload
            .program_id
            .parse::<Pubkey>()
            .with_context(|| format!("invalid program id {}", payload.program_id))?;
        let accounts = payload
            .accounts
            .into_iter()
            .map(|account| {
                let pubkey = account
                    .pubkey
                    .parse::<Pubkey>()
                    .with_context(|| format!("invalid account pubkey {}", account.pubkey))?;
                Ok(AccountMeta {
                    pubkey,
                    is_signer: account.is_signer,
                    is_writable: account.is_writable,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let data = BASE64_STANDARD
            .decode(payload.data)
            .context("failed to decode instruction data")?;

        Ok(Instruction {
            program_id,
            accounts,
            data,
        })
    }

    fn encode_transaction(&self, transaction: &VersionedTransaction) -> Result<String> {
        let bytes = bincode::serialize(transaction).context("failed to serialize transaction")?;
        Ok(BASE64_STANDARD.encode(bytes))
    }

    fn collect_signatures(
        &self,
        forward_transaction: &VersionedTransaction,
        backward_transaction: &VersionedTransaction,
    ) -> Vec<Signature> {
        let mut signatures = Vec::with_capacity(
            forward_transaction.signatures.len() + backward_transaction.signatures.len(),
        );
        signatures.extend(forward_transaction.signatures.iter().copied());
        signatures.extend(backward_transaction.signatures.iter().copied());
        signatures
    }

    async fn await_bundle(&self, bundle_id: &str) -> Result<u64> {
        let started_at = Instant::now();

        loop {
            if started_at.elapsed() > self.execution.bundle_status_timeout() {
                bail!("bundle status timeout, bundle_id={bundle_id}");
            }

            if let Some(status) = self.jito.get_bundle_status(bundle_id).await? {
                if let Some(error) = status.err {
                    return Err(anyhow!("bundle rejected: {error}"));
                }

                match status.confirmation_status.as_str() {
                    "processed" | "confirmed" | "finalized" => {
                        info!(
                            bundle_id = %status.bundle_id,
                            slot = status.slot,
                            confirmation_status = %status.confirmation_status,
                            "bundle landed"
                        );
                        return Ok(status.slot);
                    }
                    _ => {}
                }
            }

            sleep(self.execution.bundle_status_poll_interval()).await;
        }
    }
}

pub struct ExecutionReport {
    pub bundle_id: String,
    pub slot: u64,
    pub signatures: Vec<Signature>,
    pub base_balance_before: u64,
    pub base_balance_after: u64,
}

impl ExecutionReport {
    pub fn realized_pnl_raw(&self) -> i128 {
        i128::from(self.base_balance_after) - i128::from(self.base_balance_before)
    }
}
