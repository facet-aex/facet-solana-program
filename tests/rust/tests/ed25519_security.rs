mod helpers;

use helpers::{build_ed25519_ix, TestEnv, ED25519_PROGRAM_ID, INSTRUCTIONS_SYSVAR_ID};
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;

const COMPUTE_BUDGET_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");

fn compute_unit_limit_ix(units: u32) -> Instruction {
    let mut data = Vec::with_capacity(5);
    data.push(2); // SetComputeUnitLimit
    data.extend_from_slice(&units.to_le_bytes());
    Instruction {
        program_id: COMPUTE_BUDGET_PROGRAM_ID,
        accounts: vec![],
        data,
    }
}

fn compute_unit_price_ix(micro_lamports: u64) -> Instruction {
    let mut data = Vec::with_capacity(9);
    data.push(3); // SetComputeUnitPrice
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction {
        program_id: COMPUTE_BUDGET_PROGRAM_ID,
        accounts: vec![],
        data,
    }
}

#[test]
fn test_verify_accepts_valid_ed25519_at_nonzero_index() {
    let mut env = TestEnv::new();
    let signer = Keypair::new();
    let message = b"FACET_SOL_REG_V1-nonzero-index-check";
    let signature = signer.sign_message(message);
    let sig_bytes: [u8; 64] = signature.into();

    let ed25519_ix = build_ed25519_ix(&signer.pubkey().to_bytes(), &sig_bytes, message);
    assert_eq!(ed25519_ix.program_id, ED25519_PROGRAM_ID);
    assert!(ed25519_ix.accounts.is_empty());

    // Transaction layout: [ComputeUnitLimit (0), ComputeUnitPrice (1), Ed25519SigVerify (2)]
    let blockhash = env.svm.latest_blockhash();
    let msg = Message::new(
        &[
            compute_unit_limit_ix(200_000),
            compute_unit_price_ix(1_000),
            ed25519_ix,
        ],
        Some(&env.admin.pubkey()),
    );
    let tx = Transaction::new(&[&env.admin], msg, blockhash);
    let res = env.svm.send_transaction(tx);
    assert!(
        res.is_ok(),
        "expected native Ed25519 precompile at index 2 to succeed: {res:?}"
    );
}

#[test]
fn test_ed25519_precompile_rejects_one_byte_tampered_message() {
    let mut env = TestEnv::new();
    let signer = Keypair::new();
    let message = b"FACET_SOL_USAGE_V1-original-payload";
    let signature = signer.sign_message(message);
    let sig_bytes: [u8; 64] = signature.into();

    let mut tampered = message.to_vec();
    let last_idx = tampered.len() - 1;
    tampered[last_idx] ^= 0x01;
    let ed25519_ix = build_ed25519_ix(&signer.pubkey().to_bytes(), &sig_bytes, &tampered);

    let blockhash = env.svm.latest_blockhash();
    let msg = Message::new(&[ed25519_ix], Some(&env.admin.pubkey()));
    let tx = Transaction::new(&[&env.admin], msg, blockhash);
    let res = env.svm.send_transaction(tx);
    let err = res.expect_err("tampered message must be rejected by Ed25519 precompile");
    assert_eq!(
        err.err,
        TransactionError::InstructionError(0, InstructionError::Custom(2)),
        "expected PrecompileError::InvalidSignature (Custom(2)), got {:?}",
        err.err
    );
}

#[test]
fn test_ed25519_precompile_rejects_wrong_pubkey() {
    let mut env = TestEnv::new();
    let signer = Keypair::new();
    let other = Keypair::new();
    let message = b"FACET_SOL_USAGE_V1-wrong-signer";
    let signature = signer.sign_message(message);
    let sig_bytes: [u8; 64] = signature.into();

    let ed25519_ix = build_ed25519_ix(&other.pubkey().to_bytes(), &sig_bytes, message);

    let blockhash = env.svm.latest_blockhash();
    let msg = Message::new(&[ed25519_ix], Some(&env.admin.pubkey()));
    let tx = Transaction::new(&[&env.admin], msg, blockhash);
    let res = env.svm.send_transaction(tx);
    let err = res.expect_err("wrong pubkey must be rejected by Ed25519 precompile");
    assert_eq!(
        err.err,
        TransactionError::InstructionError(0, InstructionError::Custom(2)),
        "expected PrecompileError::InvalidSignature (Custom(2)), got {:?}",
        err.err
    );
}

#[test]
fn test_instructions_sysvar_id_matches_canonical_address() {
    assert_eq!(
        INSTRUCTIONS_SYSVAR_ID.to_string(),
        "Sysvar1nstructions1111111111111111111111111"
    );
    let _ = AccountMeta::new_readonly(INSTRUCTIONS_SYSVAR_ID, false);
}
