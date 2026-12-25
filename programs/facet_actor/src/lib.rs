use anchor_lang::prelude::*;

pub mod constants;
pub mod ed25519;
pub mod errors;
pub mod events;
pub mod instructions;
pub mod state;

pub use constants::*;
pub use ed25519::*;
pub use errors::*;
pub use events::*;
pub use instructions::*;
pub use state::*;

declare_id!("GQKDf2XbU5yLGz31Eweqr9imDdgkKfkpR6L3NzZU3K3P");

#[program]
pub mod facet_actor {
    use super::*;

    pub fn initialize_config(
        ctx: Context<InitializeConfig>,
        params: InitializeConfigParams,
    ) -> Result<()> {
        instructions::initialize_config::handle_initialize_config(ctx, params)
    }

    pub fn update_config(ctx: Context<UpdateConfig>, params: UpdateConfigParams) -> Result<()> {
        instructions::update_config::handle_update_config(ctx, params)
    }

    pub fn register_actor_version(
        ctx: Context<RegisterActorVersion>,
        params: RegisterActorVersionParams,
    ) -> Result<()> {
        instructions::register_actor_version::handle_register_actor_version(ctx, params)
    }

    pub fn deactivate_actor_version(
        ctx: Context<DeactivateActorVersion>,
        version_key: [u8; 32],
    ) -> Result<()> {
        instructions::deactivate_actor_version::handle_deactivate_actor_version(ctx, version_key)
    }

    pub fn deposit_escrow(
        ctx: Context<DepositEscrow>,
        params: DepositEscrowParams,
    ) -> Result<()> {
        instructions::deposit_escrow::handle_deposit_escrow(ctx, params)
    }

    pub fn settle_escrow(
        ctx: Context<SettleEscrow>,
        input_hash: [u8; 32],
        output_hash: [u8; 32],
        item_count: u64,
    ) -> Result<()> {
        instructions::settle_escrow::handle_settle_escrow(ctx, input_hash, output_hash, item_count)
    }

    pub fn refund_escrow(ctx: Context<RefundEscrow>) -> Result<()> {
        instructions::refund_escrow::handle_refund_escrow(ctx)
    }
}
