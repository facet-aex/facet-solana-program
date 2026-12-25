use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked,
};

use crate::constants::{ACTOR_VERSION_SEED, CONFIG_SEED, ESCROW_SEED, VAULT_SEED};
use crate::errors::FacetError;
use crate::events::TaskEscrowDeposited;
use crate::state::{
    ActorVersionAccount, ProtocolConfig, TaskEscrow, PRICING_FLAG_PAY_PER_RESULT,
    PRICING_FLAG_PAY_PER_RUN, PRICING_MODEL_PAY_PER_RESULT, PRICING_MODEL_PAY_PER_RUN,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct DepositEscrowParams {
    pub run_key: [u8; 32],
    pub open_slot: u64,
    pub pricing_model: u8,
    pub max_items_cap: u16,
    pub timeout_seconds: i64,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(params: DepositEscrowParams)]
pub struct DepositEscrow<'info> {
    #[account(
        mut,
        constraint = fee_payer.key() == config.settlement_operator @ FacetError::Unauthorized,
    )]
    pub fee_payer: Signer<'info>,

    /// Token transfer authority; requires 0 SOL.
    pub payer: Signer<'info>,

    #[account(
        seeds = [CONFIG_SEED],
        bump = config.bump,
        constraint = !config.paused @ FacetError::ProtocolPaused,
    )]
    pub config: Box<Account<'info, ProtocolConfig>>,

    #[account(
        seeds = [ACTOR_VERSION_SEED, &actor_version.version_key],
        bump = actor_version.bump,
        constraint = actor_version.active @ FacetError::ActorVersionInactive,
    )]
    pub actor_version: Box<Account<'info, ActorVersionAccount>>,

    #[account(
        address = config.usdc_mint @ FacetError::InvalidMint,
    )]
    pub usdc_mint: InterfaceAccount<'info, Mint>,

    #[account(
        mut,
        address = anchor_spl::associated_token::get_associated_token_address_with_program_id(
            &payer.key(),
            &config.usdc_mint,
            &token_program.key(),
        ) @ FacetError::InvalidPayerAta,
        token::mint = usdc_mint,
        token::authority = payer,
        token::token_program = token_program,
    )]
    pub payer_usdc_ata: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        init,
        payer = fee_payer,
        space = 8 + TaskEscrow::INIT_SPACE,
        seeds = [ESCROW_SEED, &params.run_key, &params.open_slot.to_le_bytes()],
        bump,
    )]
    pub task_escrow: Box<Account<'info, TaskEscrow>>,

    #[account(
        init,
        payer = fee_payer,
        seeds = [VAULT_SEED, &params.run_key, &params.open_slot.to_le_bytes()],
        bump,
        token::mint = usdc_mint,
        token::authority = task_escrow,
        token::token_program = token_program,
    )]
    pub escrow_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

pub fn handle_deposit_escrow(
    ctx: Context<DepositEscrow>,
    params: DepositEscrowParams,
) -> Result<()> {
    let config = &ctx.accounts.config;
    let actor_version = &ctx.accounts.actor_version;

    let clock = Clock::get()?;
    require!(
        clock.slot >= params.open_slot && clock.slot - params.open_slot <= config.open_slot_window,
        FacetError::OpenSlotExpired
    );

    let (unit_price_atomic, max_items_cap, max_amount) = match params.pricing_model {
        PRICING_MODEL_PAY_PER_RUN => {
            require!(
                (actor_version.pricing_flags & PRICING_FLAG_PAY_PER_RUN) != 0,
                FacetError::PricingModelNotEnabled
            );
            let price = actor_version.pay_per_run_atomic;
            (price, 1u16, price)
        }
        PRICING_MODEL_PAY_PER_RESULT => {
            require!(
                (actor_version.pricing_flags & PRICING_FLAG_PAY_PER_RESULT) != 0,
                FacetError::PricingModelNotEnabled
            );
            require!(
                params.max_items_cap >= 1 && params.max_items_cap <= actor_version.max_items_cap,
                FacetError::InvalidMaxItemsCap
            );
            let price = actor_version.pay_per_result_atomic;
            let total = price
                .checked_mul(params.max_items_cap as u64)
                .ok_or(FacetError::ArithmeticOverflow)?;
            (price, params.max_items_cap, total)
        }
        _ => return err!(FacetError::InvalidPricingModel),
    };

    let timeout = if params.timeout_seconds == 0 {
        config.default_escrow_timeout
    } else {
        require!(
            params.timeout_seconds >= config.min_escrow_timeout
                && params.timeout_seconds <= config.max_escrow_timeout,
            FacetError::InvalidTimeout
        );
        params.timeout_seconds
    };

    let deposited_at = clock.unix_timestamp;
    let expires_at = deposited_at
        .checked_add(timeout)
        .ok_or(FacetError::ArithmeticOverflow)?;

    let cpi_ctx = CpiContext::new(
        ctx.accounts.token_program.key(),
        TransferChecked {
            from: ctx.accounts.payer_usdc_ata.to_account_info(),
            mint: ctx.accounts.usdc_mint.to_account_info(),
            to: ctx.accounts.escrow_vault.to_account_info(),
            authority: ctx.accounts.payer.to_account_info(),
        },
    );
    transfer_checked(cpi_ctx, max_amount, ctx.accounts.usdc_mint.decimals)?;

    let escrow_pda = ctx.accounts.task_escrow.key();
    let actor_version_pda = actor_version.key();
    let version_key = actor_version.version_key;
    let payer = ctx.accounts.payer.key();
    let creator_pay_to = actor_version.creator_pay_to;
    let rent_recipient = ctx.accounts.fee_payer.key();

    let task_escrow = &mut ctx.accounts.task_escrow;
    task_escrow.run_key = params.run_key;
    task_escrow.version_key = version_key;
    task_escrow.actor_version_pda = actor_version_pda;
    task_escrow.payer = payer;
    task_escrow.creator_pay_to = creator_pay_to;
    task_escrow.rent_recipient = rent_recipient;
    task_escrow.pricing_model = params.pricing_model;
    task_escrow.unit_price_atomic = unit_price_atomic;
    task_escrow.max_amount = max_amount;
    task_escrow.max_items_cap = max_items_cap;
    task_escrow.open_slot = params.open_slot;
    task_escrow.deposited_at = deposited_at;
    task_escrow.expires_at = expires_at;
    task_escrow.bump = ctx.bumps.task_escrow;
    task_escrow.vault_bump = ctx.bumps.escrow_vault;

    emit_cpi!(TaskEscrowDeposited {
        run_key: params.run_key,
        version_key,
        escrow_pda,
        payer,
        creator_pay_to,
        pricing_model: params.pricing_model,
        unit_price_atomic,
        max_amount,
        max_items_cap,
        open_slot: params.open_slot,
        deposited_at,
        expires_at,
    });

    Ok(())
}
