use anchor_lang::prelude::*;

use crate::constants::CONFIG_SEED;
use crate::errors::FacetError;
use crate::state::ProtocolConfig;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, Default)]
pub struct UpdateConfigParams {
    pub admin: Option<Pubkey>,
    pub registrar: Option<Pubkey>,
    pub settlement_operator: Option<Pubkey>,
    pub runner_signer: Option<Pubkey>,
    pub treasury: Option<Pubkey>,
    pub platform_fee_bps: Option<u16>,
    pub default_escrow_timeout: Option<i64>,
    pub min_escrow_timeout: Option<i64>,
    pub max_escrow_timeout: Option<i64>,
    pub open_slot_window: Option<u64>,
    pub paused: Option<bool>,
}

#[derive(Accounts)]
pub struct UpdateConfig<'info> {
    pub admin: Signer<'info>,

    #[account(
        mut,
        seeds = [CONFIG_SEED],
        bump = config.bump,
        has_one = admin @ FacetError::Unauthorized
    )]
    pub config: Account<'info, ProtocolConfig>,
}

pub fn handle_update_config(ctx: Context<UpdateConfig>, params: UpdateConfigParams) -> Result<()> {
    let config = &mut ctx.accounts.config;

    if let Some(admin) = params.admin {
        config.admin = admin;
    }
    if let Some(registrar) = params.registrar {
        config.registrar = registrar;
    }
    if let Some(settlement_operator) = params.settlement_operator {
        config.settlement_operator = settlement_operator;
    }
    if let Some(runner_signer) = params.runner_signer {
        config.runner_signer = runner_signer;
    }
    if let Some(treasury) = params.treasury {
        config.treasury = treasury;
    }
    if let Some(platform_fee_bps) = params.platform_fee_bps {
        config.platform_fee_bps = platform_fee_bps;
    }
    if let Some(default_escrow_timeout) = params.default_escrow_timeout {
        config.default_escrow_timeout = default_escrow_timeout;
    }
    if let Some(min_escrow_timeout) = params.min_escrow_timeout {
        config.min_escrow_timeout = min_escrow_timeout;
    }
    if let Some(max_escrow_timeout) = params.max_escrow_timeout {
        config.max_escrow_timeout = max_escrow_timeout;
    }
    if let Some(open_slot_window) = params.open_slot_window {
        config.open_slot_window = open_slot_window;
    }
    if let Some(paused) = params.paused {
        config.paused = paused;
    }

    config.validate()?;
    Ok(())
}
