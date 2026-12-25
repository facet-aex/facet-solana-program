use anchor_lang::prelude::*;
use anchor_spl::associated_token::get_associated_token_address_with_program_id;
use anchor_spl::token_interface::spl_token_2022::extension::StateWithExtensions;
use anchor_spl::token_interface::spl_token_2022::state::Account as SplTokenAccount;
use anchor_spl::token_interface::{
    close_account, transfer_checked, CloseAccount, Mint, TokenAccount, TokenInterface,
    TransferChecked,
};

use crate::constants::{CONFIG_SEED, ESCROW_SEED, VAULT_SEED};
use crate::ed25519::{encode_usage_proof, verify_ed25519_instruction, UsageProofFields};
use crate::errors::FacetError;
use crate::events::RunReceiptLogged;
use crate::state::{
    ProtocolConfig, TaskEscrow, PRICING_MODEL_PAY_PER_RESULT, PRICING_MODEL_PAY_PER_RUN,
};

#[event_cpi]
#[derive(Accounts)]
pub struct SettleEscrow<'info> {
    #[account(
        constraint = settler.key() == config.settlement_operator
            || settler.key() == task_escrow.creator_pay_to @ FacetError::Unauthorized,
    )]
    pub settler: Signer<'info>,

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
        dup,
        token::mint = usdc_mint,
        token::authority = task_escrow.creator_pay_to,
        token::token_program = token_program,
    )]
    pub creator_usdc_ata: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        dup,
        token::mint = usdc_mint,
        token::authority = config.treasury,
        token::token_program = token_program,
    )]
    pub treasury_usdc_ata: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: Strictly validated against the canonical ATA for (task_escrow.payer, config.usdc_mint, token_program).
    /// May be closed or frozen; if unreceivable during refund, funds are swept to treasury_usdc_ata.
    #[account(
        mut,
        dup,
        address = get_associated_token_address_with_program_id(
            &task_escrow.payer,
            &config.usdc_mint,
            &token_program.key(),
        ) @ FacetError::InvalidPayerAta,
    )]
    pub payer_usdc_ata: UncheckedAccount<'info>,

    /// CHECK: Strictly validated against task_escrow.rent_recipient.
    #[account(
        mut,
        address = task_escrow.rent_recipient @ FacetError::InvalidRentRecipient,
    )]
    pub rent_recipient: UncheckedAccount<'info>,

    /// CHECK: Pinned to the canonical Solana Instructions sysvar.
    #[account(
        address = solana_instructions_sysvar::ID @ FacetError::InvalidInstructionsSysvar,
    )]
    pub instructions_sysvar: UncheckedAccount<'info>,

    pub token_program: Interface<'info, TokenInterface>,
}

fn is_payer_ata_receivable(
    payer_ata_info: &AccountInfo,
    token_program_key: &Pubkey,
    expected_mint: &Pubkey,
    expected_owner: &Pubkey,
) -> bool {
    if payer_ata_info.owner != token_program_key {
        return false;
    }
    let data = match payer_ata_info.try_borrow_data() {
        Ok(d) => d,
        Err(_) => return false,
    };
    if data.len() < 165 {
        return false;
    }
    match StateWithExtensions::<SplTokenAccount>::unpack(&data) {
        Ok(account) => {
            account.base.mint == *expected_mint
                && account.base.owner == *expected_owner
                && !account.base.is_frozen()
        }
        Err(_) => false,
    }
}

pub fn handle_settle_escrow(
    ctx: Context<SettleEscrow>,
    input_hash: [u8; 32],
    output_hash: [u8; 32],
    item_count: u64,
) -> Result<()> {
    let config = &ctx.accounts.config;
    let task_escrow = &ctx.accounts.task_escrow;

    let clock = Clock::get()?;
    let settled_at = clock.unix_timestamp;
    require!(
        settled_at < task_escrow.expires_at,
        FacetError::EscrowExpired
    );

    let usage_message = encode_usage_proof(&UsageProofFields {
        program_id: crate::ID,
        escrow_pda: task_escrow.key(),
        run_key: task_escrow.run_key,
        version_key: task_escrow.version_key,
        payer: task_escrow.payer,
        deposited_at: task_escrow.deposited_at,
        input_hash,
        output_hash,
        item_count,
    });
    verify_ed25519_instruction(
        &ctx.accounts.instructions_sysvar.to_account_info(),
        &config.runner_signer,
        &usage_message,
    )?;

    let actual_amount: u64 = match task_escrow.pricing_model {
        PRICING_MODEL_PAY_PER_RUN => task_escrow.max_amount,
        PRICING_MODEL_PAY_PER_RESULT => {
            let raw = (item_count as u128)
                .checked_mul(task_escrow.unit_price_atomic as u128)
                .ok_or(FacetError::ArithmeticOverflow)?;
            raw.min(task_escrow.max_amount as u128) as u64
        }
        _ => return err!(FacetError::InvalidPricingModel),
    };

    let platform_fee: u64 = ((actual_amount as u128)
        .checked_mul(config.platform_fee_bps as u128)
        .ok_or(FacetError::ArithmeticOverflow)?
        / 10_000u128) as u64;
    let creator_amount = actual_amount
        .checked_sub(platform_fee)
        .ok_or(FacetError::ArithmeticOverflow)?;
    let refund_amount = task_escrow
        .max_amount
        .checked_sub(actual_amount)
        .ok_or(FacetError::ArithmeticOverflow)?;

    // Sweep any unsolicited USDC dust transferred directly to escrow_vault so close_account never fails.
    let surplus = ctx
        .accounts
        .escrow_vault
        .amount
        .saturating_sub(task_escrow.max_amount);
    let treasury_total = platform_fee
        .checked_add(surplus)
        .ok_or(FacetError::ArithmeticOverflow)?;

    let decimals = ctx.accounts.usdc_mint.decimals;
    let token_program_key = ctx.accounts.token_program.key();
    let open_slot_bytes = task_escrow.open_slot.to_le_bytes();
    let bump_slice = [task_escrow.bump];
    let signer_seeds: &[&[&[u8]]] = &[&[
        ESCROW_SEED,
        &task_escrow.run_key,
        &open_slot_bytes,
        &bump_slice,
    ]];

    if creator_amount > 0 {
        let cpi_ctx = CpiContext::new_with_signer(
            token_program_key,
            TransferChecked {
                from: ctx.accounts.escrow_vault.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.creator_usdc_ata.to_account_info(),
                authority: ctx.accounts.task_escrow.to_account_info(),
            },
            signer_seeds,
        );
        transfer_checked(cpi_ctx, creator_amount, decimals)?;
    }

    if treasury_total > 0 {
        let cpi_ctx = CpiContext::new_with_signer(
            token_program_key,
            TransferChecked {
                from: ctx.accounts.escrow_vault.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.treasury_usdc_ata.to_account_info(),
                authority: ctx.accounts.task_escrow.to_account_info(),
            },
            signer_seeds,
        );
        transfer_checked(cpi_ctx, treasury_total, decimals)?;
    }

    let mut refund_swept = false;
    if refund_amount > 0 {
        let payer_ata_info = ctx.accounts.payer_usdc_ata.to_account_info();
        let to_info = if is_payer_ata_receivable(
            &payer_ata_info,
            &token_program_key,
            &config.usdc_mint,
            &task_escrow.payer,
        ) {
            payer_ata_info
        } else {
            refund_swept = true;
            ctx.accounts.treasury_usdc_ata.to_account_info()
        };

        let cpi_ctx = CpiContext::new_with_signer(
            token_program_key,
            TransferChecked {
                from: ctx.accounts.escrow_vault.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: to_info,
                authority: ctx.accounts.task_escrow.to_account_info(),
            },
            signer_seeds,
        );
        transfer_checked(cpi_ctx, refund_amount, decimals)?;
    }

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

    emit_cpi!(RunReceiptLogged {
        run_key: task_escrow.run_key,
        version_key: task_escrow.version_key,
        payer: task_escrow.payer,
        creator_pay_to: task_escrow.creator_pay_to,
        input_hash,
        output_hash,
        item_count,
        actual_amount,
        creator_amount,
        platform_fee,
        refund_amount,
        refund_swept,
        settled_at,
    });

    Ok(())
}
