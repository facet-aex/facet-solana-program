use anchor_lang::prelude::*;

#[event]
pub struct ActorVersionRegistered {
    pub actor_key: [u8; 32],
    pub version_key: [u8; 32],
    pub actor_pda: Pubkey,
    pub actor_version_pda: Pubkey,
    pub creator_pay_to: Pubkey,
    pub image_digest: [u8; 32],
    pub commit_sha: [u8; 20],
    pub manifest_hash: [u8; 32],
    pub pricing_flags: u8,
    pub pay_per_run_atomic: u64,
    pub pay_per_result_atomic: u64,
    pub max_items_cap: u16,
    pub egress_mode: u8,
    pub schema_uri: String,
    pub registered_at: i64,
}

#[event]
pub struct ActorVersionDeactivated {
    pub version_key: [u8; 32],
    pub actor_version_pda: Pubkey,
    pub authority: Pubkey,
    pub deactivated_at: i64,
}

#[event]
pub struct TaskEscrowDeposited {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub escrow_pda: Pubkey,
    pub payer: Pubkey,
    pub creator_pay_to: Pubkey,
    pub pricing_model: u8,
    pub unit_price_atomic: u64,
    pub max_amount: u64,
    pub max_items_cap: u16,
    pub open_slot: u64,
    pub deposited_at: i64,
    pub expires_at: i64,
}

#[event]
pub struct RunReceiptLogged {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub payer: Pubkey,
    pub creator_pay_to: Pubkey,
    pub input_hash: [u8; 32],
    pub output_hash: [u8; 32],
    pub item_count: u64,
    pub actual_amount: u64,
    pub creator_amount: u64,
    pub platform_fee: u64,
    pub refund_amount: u64,
    pub refund_swept: bool,
    pub settled_at: i64,
}

#[event]
pub struct TaskEscrowRefunded {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub escrow_pda: Pubkey,
    pub payer: Pubkey,
    pub refund_amount: u64,
    pub expired: bool,
    pub refunded_at: i64,
}
