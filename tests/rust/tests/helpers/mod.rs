#![allow(dead_code)]

use std::path::PathBuf;
use std::str::FromStr;

use borsh::{BorshDeserialize, BorshSerialize};
use litesvm::types::TransactionResult;
use litesvm::LiteSVM;
use sha2::{Digest, Sha256};
use solana_account::Account;
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_system_interface::instruction as system_instruction;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;

pub const SYSTEM_PROGRAM_ID: Pubkey = Pubkey::from_str_const("11111111111111111111111111111111");
pub const TOKEN_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const ASSOCIATED_TOKEN_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
pub const ED25519_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("Ed25519SigVerify111111111111111111111111111");
pub const INSTRUCTIONS_SYSVAR_ID: Pubkey =
    Pubkey::from_str_const("Sysvar1nstructions1111111111111111111111111");

/// Builds a canonical single-signature `Ed25519SigVerify` precompile instruction
/// with all `*_instruction_index` fields set to `u16::MAX` (current instruction).
pub fn build_ed25519_ix(pubkey: &[u8; 32], signature: &[u8; 64], message: &[u8]) -> Instruction {
    const HEADER_LEN: u16 = 16;
    const PUBKEY_LEN: u16 = 32;
    const SIG_LEN: u16 = 64;

    let pk_offset = HEADER_LEN;
    let sig_offset = pk_offset + PUBKEY_LEN;
    let msg_offset = sig_offset + SIG_LEN;
    let msg_len = u16::try_from(message.len()).expect("ed25519 message fits in u16");

    let mut data = Vec::with_capacity(msg_offset as usize + message.len());
    data.push(1); // num_signatures
    data.push(0); // padding
    data.extend_from_slice(&sig_offset.to_le_bytes());
    data.extend_from_slice(&u16::MAX.to_le_bytes());
    data.extend_from_slice(&pk_offset.to_le_bytes());
    data.extend_from_slice(&u16::MAX.to_le_bytes());
    data.extend_from_slice(&msg_offset.to_le_bytes());
    data.extend_from_slice(&msg_len.to_le_bytes());
    data.extend_from_slice(&u16::MAX.to_le_bytes());
    data.extend_from_slice(pubkey);
    data.extend_from_slice(signature);
    data.extend_from_slice(message);

    Instruction {
        program_id: ED25519_PROGRAM_ID,
        accounts: vec![],
        data,
    }
}

pub const PROGRAM_ID_STR: &str = "GQKDf2XbU5yLGz31Eweqr9imDdgkKfkpR6L3NzZU3K3P";
pub const CONFIG_SEED: &[u8] = b"config";
pub const ACTOR_SEED: &[u8] = b"actor";
pub const ACTOR_VERSION_SEED: &[u8] = b"actor_version";
pub const ESCROW_SEED: &[u8] = b"escrow";
pub const VAULT_SEED: &[u8] = b"vault";
pub const EVENT_AUTHORITY_SEED: &[u8] = b"__event_authority";
pub const REG_ATTESTATION_DOMAIN: &[u8] = b"FACET_SOL_REG_V1";
pub const USAGE_PROOF_DOMAIN: &[u8] = b"FACET_SOL_USAGE_V1";
pub const COMPUTE_BUDGET_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");
pub const USDC_DECIMALS: u8 = 6;
pub const INITIAL_SOL_LAMPORTS: u64 = 10_000_000_000; // 10 SOL

pub fn actor_pda(actor_key: &[u8; 32]) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[ACTOR_SEED, actor_key], &program_id())
}

pub fn actor_version_pda(version_key: &[u8; 32]) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[ACTOR_VERSION_SEED, version_key], &program_id())
}

pub fn escrow_pda(run_key: &[u8; 32], open_slot: u64) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[ESCROW_SEED, run_key, &open_slot.to_le_bytes()],
        &program_id(),
    )
}

pub fn vault_pda(run_key: &[u8; 32], open_slot: u64) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[VAULT_SEED, run_key, &open_slot.to_le_bytes()],
        &program_id(),
    )
}

pub fn event_authority_pda() -> (Pubkey, u8) {
    Pubkey::find_program_address(&[EVENT_AUTHORITY_SEED], &program_id())
}

pub fn associated_token_address(wallet: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[
            &wallet.to_bytes(),
            &TOKEN_PROGRAM_ID.to_bytes(),
            &mint.to_bytes(),
        ],
        &ASSOCIATED_TOKEN_PROGRAM_ID,
    )
    .0
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn compute_unit_limit_ix(units: u32) -> Instruction {
    let mut data = Vec::with_capacity(5);
    data.push(2); // SetComputeUnitLimit
    data.extend_from_slice(&units.to_le_bytes());
    Instruction {
        program_id: COMPUTE_BUDGET_PROGRAM_ID,
        accounts: vec![],
        data,
    }
}

pub fn compute_unit_price_ix(micro_lamports: u64) -> Instruction {
    let mut data = Vec::with_capacity(9);
    data.push(3); // SetComputeUnitPrice
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction {
        program_id: COMPUTE_BUDGET_PROGRAM_ID,
        accounts: vec![],
        data,
    }
}

pub fn program_id() -> Pubkey {
    Pubkey::from_str(PROGRAM_ID_STR).expect("valid program id")
}

pub fn token_program_id() -> Pubkey {
    TOKEN_PROGRAM_ID
}

pub fn associated_token_program_id() -> Pubkey {
    ASSOCIATED_TOKEN_PROGRAM_ID
}

pub fn config_pda() -> (Pubkey, u8) {
    Pubkey::find_program_address(&[CONFIG_SEED], &program_id())
}

pub fn ix_discriminator(name: &str) -> [u8; 8] {
    let mut hasher = Sha256::new();
    hasher.update(format!("global:{name}").as_bytes());
    let hash = hasher.finalize();
    let mut out = [0u8; 8];
    out.copy_from_slice(&hash[..8]);
    out
}

pub fn encode_ix_data<T: BorshSerialize>(name: &str, params: &T) -> Vec<u8> {
    let mut data = Vec::with_capacity(8 + 256);
    data.extend_from_slice(&ix_discriminator(name));
    params.serialize(&mut data).expect("serialize ix params");
    data
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct InitializeConfigParams {
    pub registrar: [u8; 32],
    pub settlement_operator: [u8; 32],
    pub runner_signer: [u8; 32],
    pub treasury: [u8; 32],
    pub platform_fee_bps: u16,
    pub default_escrow_timeout: i64,
    pub min_escrow_timeout: i64,
    pub max_escrow_timeout: i64,
    pub open_slot_window: u64,
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateConfigParams {
    pub admin: Option<[u8; 32]>,
    pub registrar: Option<[u8; 32]>,
    pub settlement_operator: Option<[u8; 32]>,
    pub runner_signer: Option<[u8; 32]>,
    pub treasury: Option<[u8; 32]>,
    pub platform_fee_bps: Option<u16>,
    pub default_escrow_timeout: Option<i64>,
    pub min_escrow_timeout: Option<i64>,
    pub max_escrow_timeout: Option<i64>,
    pub open_slot_window: Option<u64>,
    pub paused: Option<bool>,
}

#[derive(BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProtocolConfig {
    pub admin: [u8; 32],
    pub registrar: [u8; 32],
    pub settlement_operator: [u8; 32],
    pub runner_signer: [u8; 32],
    pub treasury: [u8; 32],
    pub usdc_mint: [u8; 32],
    pub platform_fee_bps: u16,
    pub default_escrow_timeout: i64,
    pub min_escrow_timeout: i64,
    pub max_escrow_timeout: i64,
    pub open_slot_window: u64,
    pub paused: bool,
    pub bump: u8,
}

pub fn deserialize_account<T: BorshDeserialize>(data: &[u8]) -> T {
    assert!(data.len() >= 8, "account data shorter than 8-byte discriminator");
    let mut slice = &data[8..];
    T::deserialize(&mut slice).expect("deserialize account data")
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct SettleEscrowParams {
    pub input_hash: [u8; 32],
    pub output_hash: [u8; 32],
    pub item_count: u64,
}

#[derive(BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct RunReceiptLogged {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub payer: [u8; 32],
    pub creator_pay_to: [u8; 32],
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

#[allow(clippy::too_many_arguments)]
pub fn encode_usage_proof(
    prog_id: &Pubkey,
    esc_pda: &Pubkey,
    run_key: &[u8; 32],
    version_key: &[u8; 32],
    payer: &Pubkey,
    deposited_at: i64,
    input_hash: &[u8; 32],
    output_hash: &[u8; 32],
    item_count: u64,
) -> [u8; 258] {
    let mut out = [0u8; 258];
    let mut offset = 0usize;
    let mut push = |bytes: &[u8]| {
        let end = offset + bytes.len();
        out[offset..end].copy_from_slice(bytes);
        offset = end;
    };

    push(USAGE_PROOF_DOMAIN);
    push(&prog_id.to_bytes());
    push(&esc_pda.to_bytes());
    push(run_key);
    push(version_key);
    push(&payer.to_bytes());
    push(&deposited_at.to_le_bytes());
    push(input_hash);
    push(output_hash);
    push(&item_count.to_le_bytes());
    assert_eq!(offset, 258);
    out
}

pub fn event_discriminator(name: &str) -> [u8; 8] {
    let mut hasher = Sha256::new();
    hasher.update(format!("event:{name}").as_bytes());
    let hash = hasher.finalize();
    let mut out = [0u8; 8];
    out.copy_from_slice(&hash[..8]);
    out
}

/// Anchor `emit_cpi!` event CPI tag (first 8 bytes of self-CPI instruction data).
pub const ANCHOR_EVENT_IX_TAG: [u8; 8] = [228, 69, 165, 46, 81, 203, 154, 29];

pub fn parse_run_receipt_event(
    meta: &litesvm::types::TransactionMetadata,
) -> Option<RunReceiptLogged> {
    let want_disc = event_discriminator("RunReceiptLogged");
    for inner_group in &meta.inner_instructions {
        for inner in inner_group {
            let data = &inner.instruction.data;
            if data.len() >= 16
                && data[..8] == ANCHOR_EVENT_IX_TAG
                && data[8..16] == want_disc
            {
                let mut slice = &data[16..];
                return Some(
                    RunReceiptLogged::deserialize(&mut slice)
                        .expect("deserialize RunReceiptLogged event"),
                );
            }
        }
    }
    None
}

#[derive(BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct TaskEscrowRefunded {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub caller: [u8; 32],
    pub refund_amount: u64,
    pub expired: bool,
    pub refunded_at: i64,
}

pub fn parse_refund_event(
    meta: &litesvm::types::TransactionMetadata,
) -> Option<TaskEscrowRefunded> {
    let want_disc = event_discriminator("TaskEscrowRefunded");
    for inner_group in &meta.inner_instructions {
        for inner in inner_group {
            let data = &inner.instruction.data;
            if data.len() >= 16
                && data[..8] == ANCHOR_EVENT_IX_TAG
                && data[8..16] == want_disc
            {
                let mut slice = &data[16..];
                return Some(
                    TaskEscrowRefunded::deserialize(&mut slice)
                        .expect("deserialize TaskEscrowRefunded event"),
                );
            }
        }
    }
    None
}

pub fn build_refund_escrow_ix_full(
    caller: &Pubkey,
    esc_pda: &Pubkey,
    vlt_pda: &Pubkey,
    usdc_mint: &Pubkey,
    payer: &Pubkey,
    rent_recipient: &Pubkey,
) -> Instruction {
    let (cfg_pda, _) = config_pda();
    let payer_ata = associated_token_address(payer, usdc_mint);
    let (ev_auth, _) = event_authority_pda();

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new_readonly(*caller, true),
            AccountMeta::new_readonly(cfg_pda, false),
            AccountMeta::new(*esc_pda, false),
            AccountMeta::new(*vlt_pda, false),
            AccountMeta::new_readonly(*usdc_mint, false),
            AccountMeta::new(payer_ata, false),
            AccountMeta::new(*rent_recipient, false),
            AccountMeta::new_readonly(TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(ev_auth, false),
            AccountMeta::new_readonly(program_id(), false),
        ],
        data: ix_discriminator("refund_escrow").to_vec(),
    }
}

pub fn build_settle_escrow_ix_full(
    settler: &Pubkey,
    esc_pda: &Pubkey,
    vlt_pda: &Pubkey,
    usdc_mint: &Pubkey,
    creator_pay_to: &Pubkey,
    treasury: &Pubkey,
    payer: &Pubkey,
    rent_recipient: &Pubkey,
    input_hash: &[u8; 32],
    output_hash: &[u8; 32],
    item_count: u64,
) -> Instruction {
    let (cfg_pda, _) = config_pda();
    let creator_ata = associated_token_address(creator_pay_to, usdc_mint);
    let treasury_ata = associated_token_address(treasury, usdc_mint);
    let payer_ata = associated_token_address(payer, usdc_mint);
    let (ev_auth, _) = event_authority_pda();

    let params = SettleEscrowParams {
        input_hash: *input_hash,
        output_hash: *output_hash,
        item_count,
    };

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new_readonly(*settler, true),
            AccountMeta::new_readonly(cfg_pda, false),
            AccountMeta::new(*esc_pda, false),
            AccountMeta::new(*vlt_pda, false),
            AccountMeta::new_readonly(*usdc_mint, false),
            AccountMeta::new(creator_ata, false),
            AccountMeta::new(treasury_ata, false),
            AccountMeta::new(payer_ata, false),
            AccountMeta::new(*rent_recipient, false),
            AccountMeta::new_readonly(INSTRUCTIONS_SYSVAR_ID, false),
            AccountMeta::new_readonly(TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(ev_auth, false),
            AccountMeta::new_readonly(program_id(), false),
        ],
        data: encode_ix_data("settle_escrow", &params),
    }
}

/// Custom Anchor error code offset.
pub const ANCHOR_ERROR_OFFSET: u32 = 6000;

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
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

#[derive(BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct ActorAccount {
    pub actor_key: [u8; 32],
    pub creator: [u8; 32],
    pub latest_version_key: [u8; 32],
    pub version_count: u32,
    pub status: u8,
    pub created_at: i64,
    pub bump: u8,
}

#[derive(BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct ActorVersionAccount {
    pub version_key: [u8; 32],
    pub actor_pda: [u8; 32],
    pub creator_pay_to: [u8; 32],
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
    pub schema_uri: String,
}

pub fn encode_registration_attestation(
    prog_id: &Pubkey,
    creator: &Pubkey,
    params: &RegisterActorVersionParams,
) -> [u8; 288] {
    let mut out = [0u8; 288];
    let mut offset = 0usize;
    let mut push = |bytes: &[u8]| {
        let end = offset + bytes.len();
        out[offset..end].copy_from_slice(bytes);
        offset = end;
    };

    let schema_uri_hash = sha256_bytes(params.schema_uri.as_bytes());
    push(REG_ATTESTATION_DOMAIN);
    push(&prog_id.to_bytes());
    push(&params.actor_key);
    push(&params.version_key);
    push(&creator.to_bytes());
    push(&params.image_digest);
    push(&params.commit_sha);
    push(&params.manifest_hash);
    push(&[params.pricing_flags]);
    push(&params.pay_per_run_atomic.to_le_bytes());
    push(&params.pay_per_result_atomic.to_le_bytes());
    push(&params.max_items_cap.to_le_bytes());
    push(&[params.egress_mode]);
    push(&schema_uri_hash);
    push(&params.expires_at.to_le_bytes());
    assert_eq!(offset, 288);
    out
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct DepositEscrowParams {
    pub run_key: [u8; 32],
    pub open_slot: u64,
    pub pricing_model: u8,
    pub max_items_cap: u16,
    pub timeout_seconds: i64,
}

#[derive(BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct TaskEscrow {
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub actor_version_pda: [u8; 32],
    pub payer: [u8; 32],
    pub creator_pay_to: [u8; 32],
    pub rent_recipient: [u8; 32],
    pub pricing_model: u8,
    pub unit_price_atomic: u64,
    pub max_amount: u64,
    pub max_items_cap: u16,
    pub open_slot: u64,
    pub deposited_at: i64,
    pub expires_at: i64,
    pub bump: u8,
    pub vault_bump: u8,
}

/// Mirror of `FacetError` variant codes (must match `programs/facet_actor/src/errors.rs`).
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum FacetErrorCode {
    Unauthorized = 6000,
    InvalidPubkey = 6001,
    InvalidFeeBps = 6002,
    InvalidTimeoutBounds = 6003,
    InvalidOpenSlotWindow = 6004,
    InvalidInstructionsSysvar = 6005,
    MissingEd25519Instruction = 6006,
    InvalidEd25519Format = 6007,
    InvalidEd25519Signer = 6008,
    InvalidEd25519Message = 6009,
    ProtocolPaused = 6010,
    ActorOwnerMismatch = 6011,
    AttestationExpired = 6012,
    InvalidPricingFlags = 6013,
    InvalidPrice = 6014,
    InvalidMaxItemsCap = 6015,
    InvalidEgressMode = 6016,
    InvalidSchemaUri = 6017,
    InvalidMint = 6018,
    ArithmeticOverflow = 6019,
    ActorVersionInactive = 6020,
    PricingModelNotEnabled = 6021,
    InvalidPricingModel = 6022,
    OpenSlotExpired = 6023,
    InvalidTimeout = 6024,
    EscrowExpired = 6025,
    InvalidPayerAta = 6026,
    InvalidRentRecipient = 6027,
    EscrowNotExpired = 6028,
}

pub fn assert_custom_error(res: TransactionResult, expected_code: u32) {
    let err = res.expect_err(&format!("expected custom error {expected_code}, got Ok"));
    match err.err {
        TransactionError::InstructionError(_, InstructionError::Custom(code)) => {
            assert_eq!(
                code, expected_code,
                "expected custom error code {expected_code}, got {code}. logs:\n{}",
                err.meta.pretty_logs()
            );
        }
        other => panic!(
            "expected Custom({expected_code}), got {other:?}. logs:\n{}",
            err.meta.pretty_logs()
        ),
    }
}

pub struct TestEnv {
    pub svm: LiteSVM,
    pub admin: Keypair,
    pub registrar: Keypair,
    pub settlement_operator: Keypair,
    pub runner_signer: Keypair,
    pub treasury: Keypair,
    pub mint_authority: Keypair,
    pub usdc_mint: Pubkey,
}

impl TestEnv {
    pub fn new() -> Self {
        let mut svm = LiteSVM::new();

        let so_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/deploy/facet_actor.so");
        let so_bytes = std::fs::read(&so_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}. Run `anchor build` first.", so_path.display()));
        svm.add_program(program_id(), &so_bytes)
            .expect("load facet_actor.so into LiteSVM");

        let admin = Keypair::new();
        let registrar = Keypair::new();
        let settlement_operator = Keypair::new();
        let runner_signer = Keypair::new();
        let treasury = Keypair::new();
        let mint_authority = Keypair::new();

        for kp in [&admin, &settlement_operator, &treasury, &mint_authority] {
            svm.airdrop(&kp.pubkey(), INITIAL_SOL_LAMPORTS)
                .expect("airdrop SOL");
        }

        let usdc_mint_kp = Keypair::new();
        let usdc_mint = usdc_mint_kp.pubkey();
        Self::create_mint(&mut svm, &mint_authority, &usdc_mint_kp, USDC_DECIMALS);

        Self {
            svm,
            admin,
            registrar,
            settlement_operator,
            runner_signer,
            treasury,
            mint_authority,
            usdc_mint,
        }
    }

    fn create_mint(svm: &mut LiteSVM, payer: &Keypair, mint_kp: &Keypair, decimals: u8) {
        let mint_len: usize = 82; // SPL Token Mint::LEN
        let lamports = svm.minimum_balance_for_rent_exemption(mint_len);
        let create_ix = system_instruction::create_account(
            &payer.pubkey(),
            &mint_kp.pubkey(),
            lamports,
            mint_len as u64,
            &token_program_id(),
        );
        // SPL Token InitializeMint2 (tag = 20): decimals(u8), mint_authority(32), freeze_authority COption(1 + 32)
        let mut data = Vec::with_capacity(67);
        data.push(20);
        data.push(decimals);
        data.extend_from_slice(&payer.pubkey().to_bytes());
        data.push(0); // None freeze authority
        let init_ix = Instruction {
            program_id: token_program_id(),
            accounts: vec![AccountMeta::new(mint_kp.pubkey(), false)],
            data,
        };

        let blockhash = svm.latest_blockhash();
        let msg = Message::new(&[create_ix, init_ix], Some(&payer.pubkey()));
        let tx = Transaction::new(&[payer, mint_kp], msg, blockhash);
        svm.send_transaction(tx).expect("create USDC mint");
    }

    pub fn new_with_freeze_authority() -> Self {
        let mut svm = LiteSVM::new();

        let so_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/deploy/facet_actor.so");
        let so_bytes = std::fs::read(&so_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}. Run `anchor build` first.", so_path.display()));
        svm.add_program(program_id(), &so_bytes)
            .expect("load facet_actor.so into LiteSVM");

        let admin = Keypair::new();
        let registrar = Keypair::new();
        let settlement_operator = Keypair::new();
        let runner_signer = Keypair::new();
        let treasury = Keypair::new();
        let mint_authority = Keypair::new();

        for kp in [&admin, &settlement_operator, &treasury, &mint_authority] {
            svm.airdrop(&kp.pubkey(), INITIAL_SOL_LAMPORTS)
                .expect("airdrop SOL");
        }

        let usdc_mint_kp = Keypair::new();
        let usdc_mint = usdc_mint_kp.pubkey();
        let mint_len: usize = 82;
        let lamports = svm.minimum_balance_for_rent_exemption(mint_len);
        let create_ix = system_instruction::create_account(
            &mint_authority.pubkey(),
            &usdc_mint,
            lamports,
            mint_len as u64,
            &token_program_id(),
        );
        let mut data = Vec::with_capacity(67);
        data.push(20); // InitializeMint2
        data.push(USDC_DECIMALS);
        data.extend_from_slice(&mint_authority.pubkey().to_bytes());
        data.push(1); // Some freeze authority
        data.extend_from_slice(&mint_authority.pubkey().to_bytes());
        let init_ix = Instruction {
            program_id: token_program_id(),
            accounts: vec![AccountMeta::new(usdc_mint, false)],
            data,
        };
        let blockhash = svm.latest_blockhash();
        let msg = Message::new(&[create_ix, init_ix], Some(&mint_authority.pubkey()));
        let tx = Transaction::new(&[&mint_authority, &usdc_mint_kp], msg, blockhash);
        svm.send_transaction(tx).expect("create USDC mint with freeze authority");

        Self {
            svm,
            admin,
            registrar,
            settlement_operator,
            runner_signer,
            treasury,
            mint_authority,
            usdc_mint,
        }
    }

    pub fn close_token_account(
        &mut self,
        fee_payer: &Keypair,
        token_account: &Pubkey,
        destination: &Pubkey,
        owner: &Keypair,
    ) {
        let ix = Instruction {
            program_id: TOKEN_PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(*token_account, false),
                AccountMeta::new(*destination, false),
                AccountMeta::new_readonly(owner.pubkey(), true),
            ],
            data: vec![9], // CloseAccount
        };
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(&[ix], Some(&fee_payer.pubkey()));
        let tx = if owner.pubkey() == fee_payer.pubkey() {
            Transaction::new(&[fee_payer], msg, blockhash)
        } else {
            Transaction::new(&[fee_payer, owner], msg, blockhash)
        };
        self.svm.send_transaction(tx).expect("close token account");
    }

    pub fn freeze_token_account(&mut self, token_account: &Pubkey) {
        let mint_auth = self.mint_authority.insecure_clone();
        let ix = Instruction {
            program_id: TOKEN_PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(*token_account, false),
                AccountMeta::new_readonly(self.usdc_mint, false),
                AccountMeta::new_readonly(mint_auth.pubkey(), true),
            ],
            data: vec![10], // FreezeAccount
        };
        self.send_ix(ix, &mint_auth, &[&mint_auth])
            .expect("freeze token account");
    }

    pub fn transfer_usdc(
        &mut self,
        fee_payer: &Keypair,
        from: &Pubkey,
        to: &Pubkey,
        authority: &Keypair,
        amount: u64,
    ) {
        let mut data = Vec::with_capacity(10);
        data.push(12); // TransferChecked
        data.extend_from_slice(&amount.to_le_bytes());
        data.push(USDC_DECIMALS);
        let ix = Instruction {
            program_id: TOKEN_PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(*from, false),
                AccountMeta::new_readonly(self.usdc_mint, false),
                AccountMeta::new(*to, false),
                AccountMeta::new_readonly(authority.pubkey(), true),
            ],
            data,
        };
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(&[ix], Some(&fee_payer.pubkey()));
        let tx = if authority.pubkey() == fee_payer.pubkey() {
            Transaction::new(&[fee_payer], msg, blockhash)
        } else {
            Transaction::new(&[fee_payer, authority], msg, blockhash)
        };
        self.svm.send_transaction(tx).expect("transfer USDC");
    }

    pub fn refund_escrow(
        &mut self,
        fee_payer: &Keypair,
        caller: &Keypair,
        esc_pda: &Pubkey,
        vlt_pda: &Pubkey,
        esc: &TaskEscrow,
        rent_recipient: &Pubkey,
    ) -> TransactionResult {
        let payer_pk = Pubkey::new_from_array(esc.payer);
        let ix = build_refund_escrow_ix_full(
            &caller.pubkey(),
            esc_pda,
            vlt_pda,
            &self.usdc_mint,
            &payer_pk,
            rent_recipient,
        );
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(&[ix], Some(&fee_payer.pubkey()));
        let tx = if caller.pubkey() == fee_payer.pubkey() {
            Transaction::new(&[fee_payer], msg, blockhash)
        } else {
            Transaction::new(&[fee_payer, caller], msg, blockhash)
        };
        self.svm.send_transaction(tx)
    }

    pub fn settle_escrow(
        &mut self,
        fee_payer: &Keypair,
        settler: &Keypair,
        runner_signer: &Keypair,
        esc_pda: &Pubkey,
        vlt_pda: &Pubkey,
        esc: &TaskEscrow,
        input_hash: &[u8; 32],
        output_hash: &[u8; 32],
        item_count: u64,
    ) -> TransactionResult {
        let creator_pk = Pubkey::new_from_array(esc.creator_pay_to);
        let payer_pk = Pubkey::new_from_array(esc.payer);
        let rent_pk = Pubkey::new_from_array(esc.rent_recipient);
        let treasury_pk = self.treasury.pubkey();

        let msg_bytes = encode_usage_proof(
            &program_id(),
            esc_pda,
            &esc.run_key,
            &esc.version_key,
            &payer_pk,
            esc.deposited_at,
            input_hash,
            output_hash,
            item_count,
        );
        let sig: [u8; 64] = runner_signer.sign_message(&msg_bytes).into();
        let ed25519_ix = build_ed25519_ix(&runner_signer.pubkey().to_bytes(), &sig, &msg_bytes);
        let settle_ix = build_settle_escrow_ix_full(
            &settler.pubkey(),
            esc_pda,
            vlt_pda,
            &self.usdc_mint,
            &creator_pk,
            &treasury_pk,
            &payer_pk,
            &rent_pk,
            input_hash,
            output_hash,
            item_count,
        );

        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(
            &[ed25519_ix, settle_ix],
            Some(&fee_payer.pubkey()),
        );
        let tx = if settler.pubkey() == fee_payer.pubkey() {
            Transaction::new(&[fee_payer], msg, blockhash)
        } else {
            Transaction::new(&[fee_payer, settler], msg, blockhash)
        };
        self.svm.send_transaction(tx)
    }

    pub fn send_ix(
        &mut self,
        ix: Instruction,
        payer: &Keypair,
        signers: &[&Keypair],
    ) -> TransactionResult {
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(&[ix], Some(&payer.pubkey()));
        let tx = Transaction::new(signers, msg, blockhash);
        self.svm.send_transaction(tx)
    }

    pub fn get_account(&self, pubkey: &Pubkey) -> Option<Account> {
        self.svm.get_account(pubkey)
    }

    pub fn get_config(&self) -> ProtocolConfig {
        let (pda, _) = config_pda();
        let acc = self
            .get_account(&pda)
            .expect("ProtocolConfig account must exist");
        deserialize_account::<ProtocolConfig>(&acc.data)
    }

    pub fn default_init_params(&self) -> InitializeConfigParams {
        InitializeConfigParams {
            registrar: self.registrar.pubkey().to_bytes(),
            settlement_operator: self.settlement_operator.pubkey().to_bytes(),
            runner_signer: self.runner_signer.pubkey().to_bytes(),
            treasury: self.treasury.pubkey().to_bytes(),
            platform_fee_bps: 500,
            default_escrow_timeout: 900,
            min_escrow_timeout: 300,
            max_escrow_timeout: 3600,
            open_slot_window: 150,
        }
    }

    pub fn build_initialize_config_ix(
        &self,
        admin: &Pubkey,
        usdc_mint: &Pubkey,
        params: &InitializeConfigParams,
    ) -> Instruction {
        let (pda, _) = config_pda();
        Instruction {
            program_id: program_id(),
            accounts: vec![
                AccountMeta::new(*admin, true),
                AccountMeta::new_readonly(*usdc_mint, false),
                AccountMeta::new(pda, false),
                AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
            ],
            data: encode_ix_data("initialize_config", params),
        }
    }

    pub fn initialize_config(&mut self, params: &InitializeConfigParams) -> TransactionResult {
        let ix = self.build_initialize_config_ix(&self.admin.pubkey(), &self.usdc_mint, params);
        let admin = self.admin.insecure_clone();
        self.send_ix(ix, &admin, &[&admin])
    }

    pub fn build_update_config_ix(
        &self,
        admin: &Pubkey,
        params: &UpdateConfigParams,
    ) -> Instruction {
        let (pda, _) = config_pda();
        Instruction {
            program_id: program_id(),
            accounts: vec![
                AccountMeta::new(*admin, true),
                AccountMeta::new(pda, false),
            ],
            data: encode_ix_data("update_config", params),
        }
    }

    pub fn update_config(
        &mut self,
        signer: &Keypair,
        params: &UpdateConfigParams,
    ) -> TransactionResult {
        let ix = self.build_update_config_ix(&signer.pubkey(), params);
        self.send_ix(ix, signer, &[signer])
    }

    pub fn build_register_actor_version_ix(
        &self,
        creator: &Pubkey,
        usdc_mint: &Pubkey,
        params: &RegisterActorVersionParams,
    ) -> Instruction {
        let (cfg_pda, _) = config_pda();
        let (act_pda, _) = actor_pda(&params.actor_key);
        let (ver_pda, _) = actor_version_pda(&params.version_key);
        let creator_ata = associated_token_address(creator, usdc_mint);
        let (ev_auth, _) = event_authority_pda();

        Instruction {
            program_id: program_id(),
            accounts: vec![
                AccountMeta::new(*creator, true),
                AccountMeta::new_readonly(cfg_pda, false),
                AccountMeta::new_readonly(*usdc_mint, false),
                AccountMeta::new(creator_ata, false),
                AccountMeta::new(act_pda, false),
                AccountMeta::new(ver_pda, false),
                AccountMeta::new_readonly(INSTRUCTIONS_SYSVAR_ID, false),
                AccountMeta::new_readonly(TOKEN_PROGRAM_ID, false),
                AccountMeta::new_readonly(ASSOCIATED_TOKEN_PROGRAM_ID, false),
                AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
                AccountMeta::new_readonly(ev_auth, false),
                AccountMeta::new_readonly(program_id(), false),
            ],
            data: encode_ix_data("register_actor_version", params),
        }
    }

    pub fn register_actor_version(
        &mut self,
        creator: &Keypair,
        attestation_signer: &Keypair,
        params: &RegisterActorVersionParams,
    ) -> TransactionResult {
        let msg_bytes = encode_registration_attestation(&program_id(), &creator.pubkey(), params);
        let sig: [u8; 64] = attestation_signer.sign_message(&msg_bytes).into();
        let ed25519_ix = build_ed25519_ix(&attestation_signer.pubkey().to_bytes(), &sig, &msg_bytes);
        let reg_ix = self.build_register_actor_version_ix(&creator.pubkey(), &self.usdc_mint, params);

        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(
            &[
                compute_unit_limit_ix(300_000),
                compute_unit_price_ix(1_000),
                ed25519_ix,
                reg_ix,
            ],
            Some(&creator.pubkey()),
        );
        let tx = Transaction::new(&[creator], msg, blockhash);
        self.svm.send_transaction(tx)
    }

    pub fn build_deactivate_actor_version_ix(
        &self,
        authority: &Pubkey,
        version_key: &[u8; 32],
    ) -> Instruction {
        let (cfg_pda, _) = config_pda();
        let (ver_pda, _) = actor_version_pda(version_key);
        let (ev_auth, _) = event_authority_pda();

        Instruction {
            program_id: program_id(),
            accounts: vec![
                AccountMeta::new_readonly(*authority, true),
                AccountMeta::new_readonly(cfg_pda, false),
                AccountMeta::new(ver_pda, false),
                AccountMeta::new_readonly(ev_auth, false),
                AccountMeta::new_readonly(program_id(), false),
            ],
            data: encode_ix_data("deactivate_actor_version", version_key),
        }
    }

    pub fn deactivate_actor_version(
        &mut self,
        authority: &Keypair,
        version_key: &[u8; 32],
    ) -> TransactionResult {
        let ix = self.build_deactivate_actor_version_ix(&authority.pubkey(), version_key);
        let fee_payer = self.admin.insecure_clone();
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(&[ix], Some(&fee_payer.pubkey()));
        let tx = if authority.pubkey() == fee_payer.pubkey() {
            Transaction::new(&[&fee_payer], msg, blockhash)
        } else {
            Transaction::new(&[&fee_payer, authority], msg, blockhash)
        };
        self.svm.send_transaction(tx)
    }

    pub fn create_ata(&mut self, funder: &Keypair, owner: &Pubkey, mint: &Pubkey) -> Pubkey {
        let ata = associated_token_address(owner, mint);
        let ix = Instruction {
            program_id: ASSOCIATED_TOKEN_PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(funder.pubkey(), true),
                AccountMeta::new(ata, false),
                AccountMeta::new_readonly(*owner, false),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
                AccountMeta::new_readonly(TOKEN_PROGRAM_ID, false),
            ],
            data: vec![1], // CreateIdempotent
        };
        self.send_ix(ix, funder, &[funder])
            .expect("create associated token account");
        ata
    }

    pub fn mint_usdc(&mut self, dest_ata: &Pubkey, amount: u64) {
        // SPL Token MintTo (tag = 7): amount(u64 LE)
        let mut data = Vec::with_capacity(9);
        data.push(7);
        data.extend_from_slice(&amount.to_le_bytes());
        let mint_auth = self.mint_authority.insecure_clone();
        let ix = Instruction {
            program_id: TOKEN_PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(self.usdc_mint, false),
                AccountMeta::new(*dest_ata, false),
                AccountMeta::new_readonly(mint_auth.pubkey(), true),
            ],
            data,
        };
        self.send_ix(ix, &mint_auth, &[&mint_auth])
            .expect("mint USDC to ATA");
    }

    pub fn get_token_balance(&self, token_account: &Pubkey) -> u64 {
        let acc = self
            .get_account(token_account)
            .expect("token account must exist");
        assert!(acc.data.len() >= 72, "token account data too short");
        u64::from_le_bytes(acc.data[64..72].try_into().unwrap())
    }

    pub fn build_deposit_escrow_ix(
        &self,
        fee_payer: &Pubkey,
        payer: &Pubkey,
        version_key: &[u8; 32],
        usdc_mint: &Pubkey,
        params: &DepositEscrowParams,
    ) -> Instruction {
        let (cfg_pda, _) = config_pda();
        let (ver_pda, _) = actor_version_pda(version_key);
        let payer_ata = associated_token_address(payer, usdc_mint);
        let (esc_pda, _) = escrow_pda(&params.run_key, params.open_slot);
        let (vlt_pda, _) = vault_pda(&params.run_key, params.open_slot);
        let (ev_auth, _) = event_authority_pda();

        Instruction {
            program_id: program_id(),
            accounts: vec![
                AccountMeta::new(*fee_payer, true),
                AccountMeta::new_readonly(*payer, true),
                AccountMeta::new_readonly(cfg_pda, false),
                AccountMeta::new_readonly(ver_pda, false),
                AccountMeta::new_readonly(*usdc_mint, false),
                AccountMeta::new(payer_ata, false),
                AccountMeta::new(esc_pda, false),
                AccountMeta::new(vlt_pda, false),
                AccountMeta::new_readonly(TOKEN_PROGRAM_ID, false),
                AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
                AccountMeta::new_readonly(ev_auth, false),
                AccountMeta::new_readonly(program_id(), false),
            ],
            data: encode_ix_data("deposit_escrow", params),
        }
    }

    pub fn deposit_escrow(
        &mut self,
        fee_payer: &Keypair,
        payer: &Keypair,
        version_key: &[u8; 32],
        params: &DepositEscrowParams,
    ) -> TransactionResult {
        let ix = self.build_deposit_escrow_ix(
            &fee_payer.pubkey(),
            &payer.pubkey(),
            version_key,
            &self.usdc_mint,
            params,
        );
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new(&[ix], Some(&fee_payer.pubkey()));
        let tx = if payer.pubkey() == fee_payer.pubkey() {
            Transaction::new(&[fee_payer], msg, blockhash)
        } else {
            Transaction::new(&[fee_payer, payer], msg, blockhash)
        };
        self.svm.send_transaction(tx)
    }
}


