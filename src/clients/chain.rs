use std::sync::Arc;

use anyhow::{Context, Result};
use solana_address_lookup_table_interface::state::AddressLookupTable;
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_commitment_config::CommitmentConfig;
use solana_sdk::hash::Hash;
use solana_sdk::message::AddressLookupTableAccount;
use solana_sdk::pubkey::Pubkey;
use spl_associated_token_account_interface::address::get_associated_token_address;

use crate::config::RpcConfig;

pub struct ChainClient {
    rpc: Arc<RpcClient>,
}

impl ChainClient {
    pub fn new(config: &RpcConfig) -> Result<Self> {
        let rpc = Arc::new(RpcClient::new_with_timeout_and_commitment(
            config.url.clone(),
            config.request_timeout(),
            config.commitment_config()?,
        ));
        Ok(Self { rpc })
    }

    pub fn rpc(&self) -> &RpcClient {
        &self.rpc
    }

    pub async fn latest_blockhash(&self) -> Result<Hash> {
        self.rpc
            .get_latest_blockhash()
            .await
            .context("failed to fetch latest blockhash")
    }

    pub async fn sol_balance(&self, owner: &Pubkey) -> Result<u64> {
        self.rpc
            .get_balance(owner)
            .await
            .with_context(|| format!("failed to fetch sol balance for {owner}"))
    }

    pub async fn token_or_sol_balance(&self, owner: &Pubkey, mint: &Pubkey) -> Result<u64> {
        if mint == &native_sol_mint() {
            return self.sol_balance(owner).await;
        }

        let token_account = get_associated_token_address(owner, mint);
        let balance = self
            .rpc
            .get_token_account_balance(&token_account)
            .await
            .with_context(|| format!("failed to fetch token balance for {token_account}"))?;

        balance
            .amount
            .parse()
            .with_context(|| format!("invalid token balance amount {}", balance.amount))
    }

    pub async fn lookup_tables(
        &self,
        addresses: &[String],
    ) -> Result<Vec<AddressLookupTableAccount>> {
        let mut tables = Vec::with_capacity(addresses.len());

        for address in addresses {
            let pubkey = address
                .parse::<Pubkey>()
                .with_context(|| format!("invalid lookup table address {address}"))?;
            let response = self
                .rpc
                .get_account(&pubkey)
                .await
                .with_context(|| format!("failed to load lookup table {pubkey}"))?;
            let table = AddressLookupTable::deserialize(&response.data)
                .with_context(|| format!("failed to deserialize lookup table {pubkey}"))?;
            tables.push(AddressLookupTableAccount {
                key: pubkey,
                addresses: table.addresses.to_vec(),
            });
        }

        Ok(tables)
    }

    pub fn commitment(&self) -> CommitmentConfig {
        self.rpc.commitment()
    }
}

impl Clone for ChainClient {
    fn clone(&self) -> Self {
        Self {
            rpc: Arc::clone(&self.rpc),
        }
    }
}

fn native_sol_mint() -> Pubkey {
    "So11111111111111111111111111111111111111112"
        .parse()
        .expect("invalid native sol mint")
}
