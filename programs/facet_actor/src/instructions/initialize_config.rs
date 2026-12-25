use anchor_lang::prelude::*;

use crate::constants::CONFIG_SEED;
use crate::state::ProtocolConfig;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct InitializeConfigParams {
    pub registrar: Pubkey,
    pub settlement_operator: Pubkey,
    pub runner_signer: Pubkey,
    pub treasury: Pubkey,
    pub platform_fee_bps: u16,
    pub default_escrow_timeout: i64,
    pub min_escrow_timeout: i64,
    pub max_escrow_timeout: i64,
    pub open_slot_window: u64,
}

#[derive(Accounts)]
pub struct InitializeConfig<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,

    /// CHECK: Verified non-default; validated as an SPL mint in token instructions.
    pub usdc_mint: UncheckedAccount<'info>,

    #[account(
        init,
        payer = admin,
        space = 8 + ProtocolConfig::INIT_SPACE,
        seeds = [CONFIG_SEED],
        bump
    )]
    pub config: Account<'info, ProtocolConfig>,

    pub system_program: Program<'info, System>,
}

pub fn handle_initialize_config(
    ctx: Context<InitializeConfig>,
    params: InitializeConfigParams,
) -> Result<()> {
    let config = &mut ctx.accounts.config;
    config.admin = ctx.accounts.admin.key();
    config.registrar = params.registrar;
    config.settlement_operator = params.settlement_operator;
    config.runner_signer = params.runner_signer;
    config.treasury = params.treasury;
    config.usdc_mint = ctx.accounts.usdc_mint.key();
    config.platform_fee_bps = params.platform_fee_bps;
    config.default_escrow_timeout = params.default_escrow_timeout;
    config.min_escrow_timeout = params.min_escrow_timeout;
    config.max_escrow_timeout = params.max_escrow_timeout;
    config.open_slot_window = params.open_slot_window;
    config.paused = false;
    config.bump = ctx.bumps.config;

    config.validate()?;
    Ok(())
}
