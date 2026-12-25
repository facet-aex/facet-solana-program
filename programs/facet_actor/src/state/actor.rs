use anchor_lang::prelude::*;

/// Pricing bitflags for `ActorVersionAccount.pricing_flags`.
pub const PRICING_FLAG_PAY_PER_RUN: u8 = 0b01;
pub const PRICING_FLAG_PAY_PER_RESULT: u8 = 0b10;
pub const PRICING_FLAGS_ALLOWED_MASK: u8 = PRICING_FLAG_PAY_PER_RUN | PRICING_FLAG_PAY_PER_RESULT;

/// Tier-1 logical Actor identity account (`[b"actor", actor_key]`).
#[account]
#[derive(InitSpace)]
pub struct ActorAccount {
    pub actor_key: [u8; 32],
    pub creator: Pubkey,
    pub latest_version_key: [u8; 32],
    pub version_count: u32,
    pub status: u8,
    pub created_at: i64,
    pub bump: u8,
}

/// Tier-2 immutable Actor version account (`[b"actor_version", version_key]`).
/// Fixed-size prefix byte offsets (for `memcmp` filters):
/// - `0..8`    discriminator
/// - `8..40`   `version_key`
/// - `40..72`  `actor_pda`
/// - `72..104` `creator_pay_to`
/// - `104..136` `image_digest`
/// - `136..156` `commit_sha`
/// - `156..188` `manifest_hash`
/// - `188`     `pricing_flags`
/// - `189..197` `pay_per_run_atomic`
/// - `197..205` `pay_per_result_atomic`
/// - `205..207` `max_items_cap`
/// - `207`     `egress_mode`
/// - `208`     `active`
/// - `209..217` `registered_at`
/// - `217`     `bump`
/// - `218..`   `schema_uri` (`#[max_len(160)]`)
#[account]
#[derive(InitSpace)]
pub struct ActorVersionAccount {
    pub version_key: [u8; 32],
    pub actor_pda: Pubkey,
    pub creator_pay_to: Pubkey,
    pub image_digest: [u8; 32],
    pub commit_sha: [u8; 20],
    pub manifest_hash: [u8; 32],
    pub pricing_flags: u8,
    pub pay_per_run_atomic: u64,
    pub pay_per_result_atomic: u64,
    pub max_items_cap: u16,
    pub egress_mode: u8,
    pub active: bool,
    pub registered_at: i64,
    pub bump: u8,
    #[max_len(160)]
    pub schema_uri: String,
}
