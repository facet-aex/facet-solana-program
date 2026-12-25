use anchor_lang::prelude::*;
use anchor_spl::associated_token::AssociatedToken;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};
use solana_sha256_hasher::hash;

use crate::constants::{
    ACTOR_SEED, ACTOR_VERSION_SEED, CONFIG_SEED, MAX_ITEMS_CAP_LIMIT, MAX_SCHEMA_URI_LEN,
};
use crate::ed25519::{
    encode_registration_attestation, verify_ed25519_instruction, RegistrationAttestationFields,
};
use crate::errors::FacetError;
use crate::events::ActorVersionRegistered;
use crate::state::{
    ActorAccount, ActorVersionAccount, ProtocolConfig, PRICING_FLAGS_ALLOWED_MASK,
    PRICING_FLAG_PAY_PER_RESULT, PRICING_FLAG_PAY_PER_RUN,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct RegisterActorVersionParams {
    pub actor_key: [u8; 32],
    pub version_key: [u8; 32],
    pub image_digest: [u8; 32],
    pub commit_sha: [u8; 20],
    pub manifest_hash: [u8; 32],
    pub pricing_flags: u8,
    pub pay_per_run_atomic: u64,
    pub pay_per_result_atomic: u64,
    pub max_items_cap: u16,
    pub egress_mode: u8,
    pub schema_uri: String,
    pub expires_at: i64,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(params: RegisterActorVersionParams)]
pub struct RegisterActorVersion<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,

    #[account(
        seeds = [CONFIG_SEED],
        bump = config.bump,
        constraint = !config.paused @ FacetError::ProtocolPaused,
    )]
    pub config: Box<Account<'info, ProtocolConfig>>,

    #[account(
        constraint = usdc_mint.key() == config.usdc_mint @ FacetError::InvalidMint,
    )]
    pub usdc_mint: InterfaceAccount<'info, Mint>,

    #[account(
        init_if_needed,
        payer = creator,
        associated_token::mint = usdc_mint,
        associated_token::authority = creator,
        associated_token::token_program = token_program,
    )]
    pub creator_usdc_ata: InterfaceAccount<'info, TokenAccount>,

    #[account(
        init_if_needed,
        payer = creator,
        space = 8 + ActorAccount::INIT_SPACE,
        seeds = [ACTOR_SEED, &params.actor_key],
        bump,
    )]
    pub actor_account: Box<Account<'info, ActorAccount>>,

    #[account(
        init,
        payer = creator,
        space = 8 + ActorVersionAccount::INIT_SPACE,
        seeds = [ACTOR_VERSION_SEED, &params.version_key],
        bump,
    )]
    pub actor_version: Box<Account<'info, ActorVersionAccount>>,

    /// CHECK: Validated strictly against `solana_instructions_sysvar::ID`.
    #[account(address = solana_instructions_sysvar::ID @ FacetError::InvalidInstructionsSysvar)]
    pub instructions_sysvar: UncheckedAccount<'info>,

    pub token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

fn validate_register_params(params: &RegisterActorVersionParams) -> Result<()> {
    require!(
        params.pricing_flags != 0 && (params.pricing_flags & !PRICING_FLAGS_ALLOWED_MASK) == 0,
        FacetError::InvalidPricingFlags
    );

    if (params.pricing_flags & PRICING_FLAG_PAY_PER_RUN) != 0 {
        require!(params.pay_per_run_atomic > 0, FacetError::InvalidPrice);
    }

    if (params.pricing_flags & PRICING_FLAG_PAY_PER_RESULT) != 0 {
        require!(params.pay_per_result_atomic > 0, FacetError::InvalidPrice);
        require!(
            params.max_items_cap >= 1 && params.max_items_cap <= MAX_ITEMS_CAP_LIMIT,
            FacetError::InvalidMaxItemsCap
        );
    }

    require!(params.egress_mode <= 1, FacetError::InvalidEgressMode);
    require!(
        params.schema_uri.len() <= MAX_SCHEMA_URI_LEN,
        FacetError::InvalidSchemaUri
    );

    Ok(())
}

pub fn handle_register_actor_version(
    ctx: Context<RegisterActorVersion>,
    params: RegisterActorVersionParams,
) -> Result<()> {
    validate_register_params(&params)?;

    let now = Clock::get()?.unix_timestamp;
    require!(now <= params.expires_at, FacetError::AttestationExpired);

    let schema_uri_hash = hash(params.schema_uri.as_bytes()).to_bytes();
    let expected_msg = encode_registration_attestation(&RegistrationAttestationFields {
        program_id: crate::ID,
        actor_key: params.actor_key,
        version_key: params.version_key,
        creator: ctx.accounts.creator.key(),
        image_digest: params.image_digest,
        commit_sha: params.commit_sha,
        manifest_hash: params.manifest_hash,
        pricing_flags: params.pricing_flags,
        pay_per_run_atomic: params.pay_per_run_atomic,
        pay_per_result_atomic: params.pay_per_result_atomic,
        max_items_cap: params.max_items_cap,
        egress_mode: params.egress_mode,
        schema_uri_hash,
        expires_at: params.expires_at,
    });

    verify_ed25519_instruction(
        &ctx.accounts.instructions_sysvar.to_account_info(),
        &ctx.accounts.config.registrar,
        &expected_msg,
    )?;

    let actor_account = &mut ctx.accounts.actor_account;
    if actor_account.version_count > 0 {
        require_keys_eq!(
            actor_account.creator,
            ctx.accounts.creator.key(),
            FacetError::ActorOwnerMismatch
        );
    } else {
        actor_account.actor_key = params.actor_key;
        actor_account.creator = ctx.accounts.creator.key();
        actor_account.status = 0;
        actor_account.created_at = now;
        actor_account.bump = ctx.bumps.actor_account;
    }

    actor_account.version_count = actor_account
        .version_count
        .checked_add(1)
        .ok_or(FacetError::ArithmeticOverflow)?;
    actor_account.latest_version_key = params.version_key;

    let actor_pda = actor_account.key();
    let actor_version_pda = ctx.accounts.actor_version.key();
    let creator_pay_to = ctx.accounts.creator.key();

    let actor_version = &mut ctx.accounts.actor_version;
    actor_version.version_key = params.version_key;
    actor_version.actor_pda = actor_pda;
    actor_version.creator_pay_to = creator_pay_to;
    actor_version.image_digest = params.image_digest;
    actor_version.commit_sha = params.commit_sha;
    actor_version.manifest_hash = params.manifest_hash;
    actor_version.pricing_flags = params.pricing_flags;
    actor_version.pay_per_run_atomic = params.pay_per_run_atomic;
    actor_version.pay_per_result_atomic = params.pay_per_result_atomic;
    actor_version.max_items_cap = params.max_items_cap;
    actor_version.egress_mode = params.egress_mode;
    actor_version.active = true;
    actor_version.registered_at = now;
    actor_version.bump = ctx.bumps.actor_version;
    actor_version.schema_uri = params.schema_uri.clone();

    emit_cpi!(ActorVersionRegistered {
        actor_key: params.actor_key,
        version_key: params.version_key,
        actor_pda,
        actor_version_pda,
        creator_pay_to,
        image_digest: params.image_digest,
        commit_sha: params.commit_sha,
        manifest_hash: params.manifest_hash,
        pricing_flags: params.pricing_flags,
        pay_per_run_atomic: params.pay_per_run_atomic,
        pay_per_result_atomic: params.pay_per_result_atomic,
        max_items_cap: params.max_items_cap,
        egress_mode: params.egress_mode,
        schema_uri: params.schema_uri,
        registered_at: now,
    });

    Ok(())
}
