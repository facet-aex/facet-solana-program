use anchor_lang::prelude::*;

use crate::constants::{MAX_PLATFORM_FEE_BPS, MAX_TIMEOUT_CEIL, MIN_TIMEOUT_FLOOR};
use crate::errors::FacetError;

#[account]
#[derive(InitSpace)]
pub struct ProtocolConfig {
    pub admin: Pubkey,
    pub registrar: Pubkey,
    pub settlement_operator: Pubkey,
    pub runner_signer: Pubkey,
    pub treasury: Pubkey,
    pub usdc_mint: Pubkey,
    pub platform_fee_bps: u16,
    pub default_escrow_timeout: i64,
    pub min_escrow_timeout: i64,
    pub max_escrow_timeout: i64,
    pub open_slot_window: u64,
    pub paused: bool,
    pub bump: u8,
}

impl ProtocolConfig {
    pub fn validate(&self) -> Result<()> {
        require!(self.admin != Pubkey::default(), FacetError::InvalidPubkey);
        require!(
            self.registrar != Pubkey::default(),
            FacetError::InvalidPubkey
        );
        require!(
            self.settlement_operator != Pubkey::default(),
            FacetError::InvalidPubkey
        );
        require!(
            self.runner_signer != Pubkey::default(),
            FacetError::InvalidPubkey
        );
        require!(
            self.treasury != Pubkey::default(),
            FacetError::InvalidPubkey
        );
        require!(
            self.usdc_mint != Pubkey::default(),
            FacetError::InvalidPubkey
        );

        require!(
            self.platform_fee_bps <= MAX_PLATFORM_FEE_BPS,
            FacetError::InvalidFeeBps
        );
        require!(
            self.min_escrow_timeout >= MIN_TIMEOUT_FLOOR
                && self.min_escrow_timeout <= self.default_escrow_timeout
                && self.default_escrow_timeout <= self.max_escrow_timeout
                && self.max_escrow_timeout <= MAX_TIMEOUT_CEIL,
            FacetError::InvalidTimeoutBounds
        );
        require!(self.open_slot_window > 0, FacetError::InvalidOpenSlotWindow);

        Ok(())
    }
}
