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
pub const USDC_DECIMALS: u8 = 6;
pub const INITIAL_SOL_LAMPORTS: u64 = 10_000_000_000; // 10 SOL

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
    T::try_from_slice(&data[8..]).expect("deserialize account data")
}

/// Custom Anchor error code offset.
pub const ANCHOR_ERROR_OFFSET: u32 = 6000;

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
}


