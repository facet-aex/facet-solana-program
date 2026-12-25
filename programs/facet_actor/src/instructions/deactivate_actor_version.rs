use anchor_lang::prelude::*;

use crate::constants::{ACTOR_VERSION_SEED, CONFIG_SEED};
use crate::errors::FacetError;
use crate::events::ActorVersionDeactivated;
use crate::state::{ActorVersionAccount, ProtocolConfig};

#[event_cpi]
#[derive(Accounts)]
#[instruction(version_key: [u8; 32])]
pub struct DeactivateActorVersion<'info> {
    pub authority: Signer<'info>,

    #[account(
        seeds = [CONFIG_SEED],
        bump = config.bump,
    )]
    pub config: Box<Account<'info, ProtocolConfig>>,

    #[account(
        mut,
        seeds = [ACTOR_VERSION_SEED, &version_key],
        bump = actor_version.bump,
    )]
    pub actor_version: Box<Account<'info, ActorVersionAccount>>,
}

pub fn handle_deactivate_actor_version(
    ctx: Context<DeactivateActorVersion>,
    version_key: [u8; 32],
) -> Result<()> {
    let authority = ctx.accounts.authority.key();
    let actor_version = &mut ctx.accounts.actor_version;
    let config = &ctx.accounts.config;

    let is_authorized = authority == actor_version.creator_pay_to
        || authority == config.admin
        || authority == config.registrar;
    require!(is_authorized, FacetError::Unauthorized);

    actor_version.active = false;
    let now = Clock::get()?.unix_timestamp;

    emit_cpi!(ActorVersionDeactivated {
        version_key,
        actor_version_pda: actor_version.key(),
        authority,
        deactivated_at: now,
    });

    Ok(())
}
