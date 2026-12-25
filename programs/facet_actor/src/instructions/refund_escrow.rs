use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    close_account, transfer_checked, CloseAccount, Mint, TokenAccount, TokenInterface,
    TransferChecked,
};

use crate::constants::{CONFIG_SEED, ESCROW_SEED, VAULT_SEED};
use crate::errors::FacetError;
use crate::events::TaskEscrowRefunded;
use crate::state::{ProtocolConfig, TaskEscrow};

#[event_cpi]
#[derive(Accounts)]
pub struct RefundEscrow<'info> {
    pub caller: Signer<'info>,

    #[account(
        seeds = [CONFIG_SEED],
        bump = config.bump,
    )]
    pub config: Box<Account<'info, ProtocolConfig>>,

    #[account(
        mut,
        close = rent_recipient,
        seeds = [ESCROW_SEED, &task_escrow.run_key, &task_escrow.open_slot.to_le_bytes()],
        bump = task_escrow.bump,
    )]
    pub task_escrow: Box<Account<'info, TaskEscrow>>,

    #[account(
        mut,
        seeds = [VAULT_SEED, &task_escrow.run_key, &task_escrow.open_slot.to_le_bytes()],
        bump = task_escrow.vault_bump,
        token::mint = usdc_mint,
        token::authority = task_escrow,
        token::token_program = token_program,
    )]
    pub escrow_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        address = config.usdc_mint @ FacetError::InvalidMint,
    )]
    pub usdc_mint: InterfaceAccount<'info, Mint>,

    #[account(
        mut,
        token::mint = usdc_mint,
        token::authority = task_escrow.payer,
        token::token_program = token_program,
    )]
    pub payer_usdc_ata: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: Strictly validated against task_escrow.rent_recipient.
    #[account(
        mut,
        address = task_escrow.rent_recipient @ FacetError::InvalidRentRecipient,
    )]
    pub rent_recipient: UncheckedAccount<'info>,

    pub token_program: Interface<'info, TokenInterface>,
}

pub fn handle_refund_escrow(ctx: Context<RefundEscrow>) -> Result<()> {
    let config = &ctx.accounts.config;
    let task_escrow = &ctx.accounts.task_escrow;

    let refunded_at = Clock::get()?.unix_timestamp;
    let expired = refunded_at >= task_escrow.expires_at;
    if !expired {
        require!(
            ctx.accounts.caller.key() == config.settlement_operator,
            FacetError::EscrowNotExpired
        );
    }

    let refund_amount = ctx.accounts.escrow_vault.amount;
    let token_program_key = ctx.accounts.token_program.key();
    let open_slot_bytes = task_escrow.open_slot.to_le_bytes();
    let bump_slice = [task_escrow.bump];
    let signer_seeds: &[&[&[u8]]] = &[&[
        ESCROW_SEED,
        &task_escrow.run_key,
        &open_slot_bytes,
        &bump_slice,
    ]];

    if refund_amount > 0 {
        let cpi_ctx = CpiContext::new_with_signer(
            token_program_key,
            TransferChecked {
                from: ctx.accounts.escrow_vault.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.payer_usdc_ata.to_account_info(),
                authority: ctx.accounts.task_escrow.to_account_info(),
            },
            signer_seeds,
        );
        transfer_checked(cpi_ctx, refund_amount, ctx.accounts.usdc_mint.decimals)?;
    }

    emit_cpi!(TaskEscrowRefunded {
        run_key: task_escrow.run_key,
        version_key: task_escrow.version_key,
        caller: ctx.accounts.caller.key(),
        refund_amount,
        expired,
        refunded_at,
    });

    let close_ctx = CpiContext::new_with_signer(
        token_program_key,
        CloseAccount {
            account: ctx.accounts.escrow_vault.to_account_info(),
            destination: ctx.accounts.rent_recipient.to_account_info(),
            authority: ctx.accounts.task_escrow.to_account_info(),
        },
        signer_seeds,
    );
    close_account(close_ctx)?;

    Ok(())
}
