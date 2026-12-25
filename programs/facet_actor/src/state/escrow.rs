use anchor_lang::prelude::*;

pub const PRICING_MODEL_PAY_PER_RUN: u8 = 0;
pub const PRICING_MODEL_PAY_PER_RESULT: u8 = 1;

/// Per-run escrow state PDA (`[b"escrow", run_key, &open_slot.to_le_bytes()]`).
#[account]
#[derive(InitSpace)]
pub struct TaskEscrow {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub actor_version_pda: Pubkey,
    pub payer: Pubkey,
    pub creator_pay_to: Pubkey,
    pub rent_recipient: Pubkey,
    pub pricing_model: u8,
    pub unit_price_atomic: u64,
    pub max_amount: u64,
    pub max_items_cap: u16,
    pub open_slot: u64,
    pub deposited_at: i64,
    pub expires_at: i64,
    pub bump: u8,
    pub vault_bump: u8,
}
