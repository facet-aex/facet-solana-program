use anchor_lang::prelude::*;
use solana_instructions_sysvar::{load_current_index_checked, load_instruction_at_checked};
use solana_sha256_hasher::hash;

use crate::constants::{REG_ATTESTATION_DOMAIN, USAGE_PROOF_DOMAIN};
use crate::errors::FacetError;

pub const ED25519_PROGRAM_ID: Pubkey = pubkey!("Ed25519SigVerify111111111111111111111111111");

pub const REG_ATTESTATION_LEN: usize = 288;
pub const USAGE_PROOF_LEN: usize = 258;
pub const ED25519_HEADER_LEN: usize = 16;
pub const ED25519_SIG_LEN: usize = 64;
pub const ED25519_PUBKEY_LEN: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistrationAttestationFields {
    pub program_id: Pubkey,
    pub actor_key: [u8; 32],
    pub version_key: [u8; 32],
    pub creator: Pubkey,
    pub image_digest: [u8; 32],
    pub commit_sha: [u8; 20],
    pub manifest_hash: [u8; 32],
    pub pricing_flags: u8,
    pub pay_per_run_atomic: u64,
    pub pay_per_result_atomic: u64,
    pub max_items_cap: u16,
    pub egress_mode: u8,
    pub schema_uri_hash: [u8; 32],
    pub expires_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageProofFields {
    pub program_id: Pubkey,
    pub escrow_pda: Pubkey,
    pub run_key: [u8; 32],
    pub version_key: [u8; 32],
    pub payer: Pubkey,
    pub deposited_at: i64,
    pub input_hash: [u8; 32],
    pub output_hash: [u8; 32],
    pub item_count: u64,
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    hash(data).to_bytes()
}

fn write_slice<const N: usize>(buf: &mut [u8; N], offset: &mut usize, src: &[u8]) {
    let end = *offset + src.len();
    buf[*offset..end].copy_from_slice(src);
    *offset = end;
}

fn read_u16_le(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

/// Encodes a dual-attested registration payload (`FACET_SOL_REG_V1`, exact 288 bytes).
pub fn encode_registration_attestation(
    params: &RegistrationAttestationFields,
) -> [u8; REG_ATTESTATION_LEN] {
    let mut out = [0u8; REG_ATTESTATION_LEN];
    let mut offset = 0usize;

    write_slice(&mut out, &mut offset, REG_ATTESTATION_DOMAIN);
    write_slice(&mut out, &mut offset, &params.program_id.to_bytes());
    write_slice(&mut out, &mut offset, &params.actor_key);
    write_slice(&mut out, &mut offset, &params.version_key);
    write_slice(&mut out, &mut offset, &params.creator.to_bytes());
    write_slice(&mut out, &mut offset, &params.image_digest);
    write_slice(&mut out, &mut offset, &params.commit_sha);
    write_slice(&mut out, &mut offset, &params.manifest_hash);
    write_slice(&mut out, &mut offset, &[params.pricing_flags]);
    write_slice(
        &mut out,
        &mut offset,
        &params.pay_per_run_atomic.to_le_bytes(),
    );
    write_slice(
        &mut out,
        &mut offset,
        &params.pay_per_result_atomic.to_le_bytes(),
    );
    write_slice(&mut out, &mut offset, &params.max_items_cap.to_le_bytes());
    write_slice(&mut out, &mut offset, &[params.egress_mode]);
    write_slice(&mut out, &mut offset, &params.schema_uri_hash);
    write_slice(&mut out, &mut offset, &params.expires_at.to_le_bytes());

    debug_assert_eq!(offset, REG_ATTESTATION_LEN);
    out
}

/// Encodes a runner usage proof payload (`FACET_SOL_USAGE_V1`, exact 258 bytes).
pub fn encode_usage_proof(params: &UsageProofFields) -> [u8; USAGE_PROOF_LEN] {
    let mut out = [0u8; USAGE_PROOF_LEN];
    let mut offset = 0usize;

    write_slice(&mut out, &mut offset, USAGE_PROOF_DOMAIN);
    write_slice(&mut out, &mut offset, &params.program_id.to_bytes());
    write_slice(&mut out, &mut offset, &params.escrow_pda.to_bytes());
    write_slice(&mut out, &mut offset, &params.run_key);
    write_slice(&mut out, &mut offset, &params.version_key);
    write_slice(&mut out, &mut offset, &params.payer.to_bytes());
    write_slice(&mut out, &mut offset, &params.deposited_at.to_le_bytes());
    write_slice(&mut out, &mut offset, &params.input_hash);
    write_slice(&mut out, &mut offset, &params.output_hash);
    write_slice(&mut out, &mut offset, &params.item_count.to_le_bytes());

    debug_assert_eq!(offset, USAGE_PROOF_LEN);
    out
}

/// Pure parser/matcher for a single `Ed25519SigVerify` instruction payload.
/// Rejects cross-instruction offset splices, multi-signature headers, non-zero padding,
/// non-empty account lists, out-of-bounds offsets, signer mismatch, and message mismatch.
pub fn parse_and_match_ed25519_ix(
    accounts_len: usize,
    data: &[u8],
    expected_pubkey: &[u8; 32],
    expected_message: &[u8],
) -> std::result::Result<(), FacetError> {
    if accounts_len != 0 || data.len() < ED25519_HEADER_LEN {
        return Err(FacetError::InvalidEd25519Format);
    }

    let num_signatures = data[0];
    let padding = data[1];
    if num_signatures != 1 || padding != 0 {
        return Err(FacetError::InvalidEd25519Format);
    }

    let sig_offset = read_u16_le(data, 2) as usize;
    let sig_ix_idx = read_u16_le(data, 4);
    let pk_offset = read_u16_le(data, 6) as usize;
    let pk_ix_idx = read_u16_le(data, 8);
    let msg_offset = read_u16_le(data, 10) as usize;
    let msg_len = read_u16_le(data, 12) as usize;
    let msg_ix_idx = read_u16_le(data, 14);

    if sig_ix_idx != u16::MAX || pk_ix_idx != u16::MAX || msg_ix_idx != u16::MAX {
        return Err(FacetError::InvalidEd25519Format);
    }

    let sig_end = sig_offset
        .checked_add(ED25519_SIG_LEN)
        .ok_or(FacetError::InvalidEd25519Format)?;
    let pk_end = pk_offset
        .checked_add(ED25519_PUBKEY_LEN)
        .ok_or(FacetError::InvalidEd25519Format)?;
    let msg_end = msg_offset
        .checked_add(msg_len)
        .ok_or(FacetError::InvalidEd25519Format)?;

    if sig_end > data.len() || pk_end > data.len() || msg_end > data.len() {
        return Err(FacetError::InvalidEd25519Format);
    }

    let pubkey = &data[pk_offset..pk_end];
    if pubkey != expected_pubkey {
        return Err(FacetError::InvalidEd25519Signer);
    }

    let message = &data[msg_offset..msg_end];
    if message != expected_message {
        return Err(FacetError::InvalidEd25519Message);
    }

    Ok(())
}

fn error_priority(err: &FacetError) -> u8 {
    match err {
        FacetError::InvalidEd25519Message => 3,
        FacetError::InvalidEd25519Signer => 2,
        FacetError::InvalidEd25519Format => 1,
        _ => 0,
    }
}

/// Verifies that some instruction strictly before the current instruction in the
/// `Instructions` sysvar is a canonical single-signature `Ed25519SigVerify` instruction
/// matching `expected_pubkey` and `expected_message` byte-for-byte.
pub fn verify_ed25519_instruction(
    instructions_sysvar: &AccountInfo,
    expected_pubkey: &Pubkey,
    expected_message: &[u8],
) -> Result<()> {
    require_keys_eq!(
        instructions_sysvar.key(),
        solana_instructions_sysvar::ID,
        FacetError::InvalidInstructionsSysvar
    );

    let current_index = load_current_index_checked(instructions_sysvar)?;
    let expected_pk_bytes = expected_pubkey.to_bytes();
    let mut best_err: Option<(u8, FacetError)> = None;

    for idx in 0..current_index {
        let ix = load_instruction_at_checked(idx as usize, instructions_sysvar)?;
        if ix.program_id != ED25519_PROGRAM_ID {
            continue;
        }

        match parse_and_match_ed25519_ix(
            ix.accounts.len(),
            &ix.data,
            &expected_pk_bytes,
            expected_message,
        ) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let prio = error_priority(&err);
                if best_err
                    .as_ref()
                    .is_none_or(|(best_prio, _)| prio > *best_prio)
                {
                    best_err = Some((prio, err));
                }
            }
        }
    }

    match best_err {
        Some((_, err)) => Err(err.into()),
        None => Err(FacetError::MissingEd25519Instruction.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_canonical_ed25519_data(pubkey: &[u8; 32], sig: &[u8; 64], message: &[u8]) -> Vec<u8> {
        let pk_offset = ED25519_HEADER_LEN as u16;
        let sig_offset = pk_offset + ED25519_PUBKEY_LEN as u16;
        let msg_offset = sig_offset + ED25519_SIG_LEN as u16;
        let msg_len = message.len() as u16;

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
        data.extend_from_slice(sig);
        data.extend_from_slice(message);
        data
    }

    #[test]
    fn test_ed25519_program_id_matches_canonical_base58() {
        assert_eq!(
            ED25519_PROGRAM_ID.to_string(),
            "Ed25519SigVerify111111111111111111111111111"
        );
    }

    #[test]
    fn test_encode_registration_attestation_exact_288_bytes() {
        let schema_uri = b"https://staging.facet-solana.briandev.space/v1/actors/demo/1.0.0/schema";
        let schema_uri_hash = sha256_bytes(schema_uri);
        let fields = RegistrationAttestationFields {
            program_id: Pubkey::new_from_array([0x11; 32]),
            actor_key: [0x22; 32],
            version_key: [0x33; 32],
            creator: Pubkey::new_from_array([0x44; 32]),
            image_digest: [0x55; 32],
            commit_sha: [0x66; 20],
            manifest_hash: [0x77; 32],
            pricing_flags: 0b0000_0011,
            pay_per_run_atomic: 1_500_000,
            pay_per_result_atomic: 25_000,
            max_items_cap: 250,
            egress_mode: 1,
            schema_uri_hash,
            expires_at: 1_766_650_000,
        };

        let encoded = encode_registration_attestation(&fields);
        assert_eq!(encoded.len(), 288);
        assert_eq!(&encoded[0..16], b"FACET_SOL_REG_V1");
        assert_eq!(&encoded[16..48], &[0x11; 32]);
        assert_eq!(&encoded[48..80], &[0x22; 32]);
        assert_eq!(&encoded[80..112], &[0x33; 32]);
        assert_eq!(&encoded[112..144], &[0x44; 32]);
        assert_eq!(&encoded[144..176], &[0x55; 32]);
        assert_eq!(&encoded[176..196], &[0x66; 20]);
        assert_eq!(&encoded[196..228], &[0x77; 32]);
        assert_eq!(encoded[228], 0b0000_0011);
        assert_eq!(&encoded[229..237], &1_500_000u64.to_le_bytes());
        assert_eq!(&encoded[237..245], &25_000u64.to_le_bytes());
        assert_eq!(&encoded[245..247], &250u16.to_le_bytes());
        assert_eq!(encoded[247], 1);
        assert_eq!(&encoded[248..280], &schema_uri_hash);
        assert_eq!(&encoded[280..288], &1_766_650_000i64.to_le_bytes());
    }

    #[test]
    fn test_encode_usage_proof_exact_258_bytes() {
        let fields = UsageProofFields {
            program_id: Pubkey::new_from_array([0xA1; 32]),
            escrow_pda: Pubkey::new_from_array([0xA2; 32]),
            run_key: [0xA3; 32],
            version_key: [0xA4; 32],
            payer: Pubkey::new_from_array([0xA5; 32]),
            deposited_at: 1_766_600_123,
            input_hash: [0xA6; 32],
            output_hash: [0xA7; 32],
            item_count: 42,
        };

        let encoded = encode_usage_proof(&fields);
        assert_eq!(encoded.len(), 258);
        assert_eq!(&encoded[0..18], b"FACET_SOL_USAGE_V1");
        assert_eq!(&encoded[18..50], &[0xA1; 32]);
        assert_eq!(&encoded[50..82], &[0xA2; 32]);
        assert_eq!(&encoded[82..114], &[0xA3; 32]);
        assert_eq!(&encoded[114..146], &[0xA4; 32]);
        assert_eq!(&encoded[146..178], &[0xA5; 32]);
        assert_eq!(&encoded[178..186], &1_766_600_123i64.to_le_bytes());
        assert_eq!(&encoded[186..218], &[0xA6; 32]);
        assert_eq!(&encoded[218..250], &[0xA7; 32]);
        assert_eq!(&encoded[250..258], &42u64.to_le_bytes());
    }

    #[test]
    fn test_parse_ed25519_accepts_valid_canonical_ix() {
        let pk = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"hello facet solana";
        let data = build_canonical_ed25519_data(&pk, &sig, msg);
        assert_eq!(parse_and_match_ed25519_ix(0, &data, &pk, msg), Ok(()));
    }

    #[test]
    fn test_parse_ed25519_rejects_nonempty_accounts() {
        let pk = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"hello";
        let data = build_canonical_ed25519_data(&pk, &sig, msg);
        assert_eq!(
            parse_and_match_ed25519_ix(1, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );
    }

    #[test]
    fn test_parse_ed25519_rejects_short_header() {
        let pk = [0x09; 32];
        assert_eq!(
            parse_and_match_ed25519_ix(0, &[1u8; 15], &pk, b"hello"),
            Err(FacetError::InvalidEd25519Format)
        );
    }

    #[test]
    fn test_parse_ed25519_rejects_multi_signature_header() {
        let pk = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"hello";
        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[0] = 2;
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );
    }

    #[test]
    fn test_parse_ed25519_rejects_nonzero_padding() {
        let pk = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"hello";
        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[1] = 1;
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );
    }

    #[test]
    fn test_parse_ed25519_rejects_cross_instruction_offset_splice() {
        let pk = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"hello";

        // signature_instruction_index != u16::MAX
        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[4..6].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );

        // public_key_instruction_index != u16::MAX
        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[8..10].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );

        // message_instruction_index != u16::MAX
        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[14..16].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );
    }

    #[test]
    fn test_parse_ed25519_rejects_oob_offsets() {
        let pk = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"hello";

        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[2..4].copy_from_slice(&(u16::MAX - 10).to_le_bytes());
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );

        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        data[6..8].copy_from_slice(&(u16::MAX - 10).to_le_bytes());
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );

        let mut data = build_canonical_ed25519_data(&pk, &sig, msg);
        let data_len = data.len() as u16;
        data[10..12].copy_from_slice(&data_len.to_le_bytes());
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, msg),
            Err(FacetError::InvalidEd25519Format)
        );
    }

    #[test]
    fn test_parse_ed25519_rejects_wrong_pubkey_and_tampered_message() {
        let pk = [0x09; 32];
        let wrong_pk = [0x0A; 32];
        let sig = [0x08; 64];
        let msg = b"hello facet";
        let data = build_canonical_ed25519_data(&pk, &sig, msg);

        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &wrong_pk, msg),
            Err(FacetError::InvalidEd25519Signer)
        );

        let mut tampered_msg = msg.to_vec();
        tampered_msg[5] ^= 0x01;
        assert_eq!(
            parse_and_match_ed25519_ix(0, &data, &pk, &tampered_msg),
            Err(FacetError::InvalidEd25519Message)
        );
    }

    #[test]
    fn test_verify_rejects_spoofed_instructions_sysvar() {
        let dummy_key = Pubkey::new_from_array([0xDE; 32]);
        let owner = Pubkey::default();
        let mut lamports = 0u64;
        let mut data = vec![0u8; 32];
        let info = AccountInfo::new(
            &dummy_key,
            false,
            false,
            &mut lamports,
            &mut data,
            &owner,
            false,
        );
        let expected_pk = Pubkey::new_from_array([0x01; 32]);
        let err = verify_ed25519_instruction(&info, &expected_pk, b"msg")
            .expect_err("spoofed sysvar must fail");
        assert_eq!(err, Error::from(FacetError::InvalidInstructionsSysvar));
    }

    fn build_instructions_sysvar_bytes(ixs: &[(&Pubkey, &[u8])], current_index: u16) -> Vec<u8> {
        let mut out = Vec::new();
        let count = ixs.len() as u16;
        out.extend_from_slice(&count.to_le_bytes());

        let offsets_start = out.len();
        out.resize(offsets_start + ixs.len() * 2, 0);

        for (i, (program_id, data)) in ixs.iter().enumerate() {
            let offset = out.len() as u16;
            let pos = offsets_start + i * 2;
            out[pos..pos + 2].copy_from_slice(&offset.to_le_bytes());

            out.extend_from_slice(&0u16.to_le_bytes()); // num_accounts
            out.extend_from_slice(&program_id.to_bytes());
            out.extend_from_slice(&(data.len() as u16).to_le_bytes());
            out.extend_from_slice(data);
        }

        out.extend_from_slice(&current_index.to_le_bytes());
        out
    }

    fn with_sysvar_account_info<F, R>(data: &mut [u8], f: F) -> R
    where
        F: FnOnce(&AccountInfo<'_>) -> R,
    {
        let key = solana_instructions_sysvar::ID;
        let owner = Pubkey::default();
        let mut lamports = 0u64;
        let info = AccountInfo::new(&key, false, false, &mut lamports, data, &owner, false);
        f(&info)
    }

    #[test]
    fn test_verify_returns_missing_when_no_prior_ed25519_ix() {
        let other_program = Pubkey::new_from_array([0x55; 32]);
        let mut sysvar_data = build_instructions_sysvar_bytes(
            &[(&other_program, b"noop"), (&other_program, b"target")],
            1,
        );
        let expected_pk = Pubkey::new_from_array([0x01; 32]);
        let err = with_sysvar_account_info(&mut sysvar_data, |info| {
            verify_ed25519_instruction(info, &expected_pk, b"msg")
        })
        .expect_err("missing ed25519 ix must fail");
        assert_eq!(err, Error::from(FacetError::MissingEd25519Instruction));
    }

    #[test]
    fn test_verify_skips_unrelated_and_malformed_prior_ixs_to_match_valid_one() {
        let other_program = Pubkey::new_from_array([0x55; 32]);
        let pk_bytes = [0x09; 32];
        let other_pk_bytes = [0x0A; 32];
        let sig = [0x08; 64];
        let msg = b"valid-message";

        let malformed_data = vec![2u8; 16]; // num_signatures = 2 -> InvalidEd25519Format
        let wrong_signer_data = build_canonical_ed25519_data(&other_pk_bytes, &sig, msg);
        let valid_data = build_canonical_ed25519_data(&pk_bytes, &sig, msg);

        let mut sysvar_data = build_instructions_sysvar_bytes(
            &[
                (&other_program, b"compute-budget"),
                (&ED25519_PROGRAM_ID, &malformed_data),
                (&ED25519_PROGRAM_ID, &wrong_signer_data),
                (&ED25519_PROGRAM_ID, &valid_data),
                (&other_program, b"target"),
            ],
            4,
        );
        let expected_pk = Pubkey::new_from_array(pk_bytes);
        let res = with_sysvar_account_info(&mut sysvar_data, |info| {
            verify_ed25519_instruction(info, &expected_pk, msg)
        });
        assert!(res.is_ok(), "expected match at index 3: {res:?}");
    }

    #[test]
    fn test_verify_rejects_ed25519_ix_placed_after_current_index() {
        let other_program = Pubkey::new_from_array([0x55; 32]);
        let pk_bytes = [0x09; 32];
        let sig = [0x08; 64];
        let msg = b"after-current-index";
        let valid_data = build_canonical_ed25519_data(&pk_bytes, &sig, msg);

        let mut sysvar_data = build_instructions_sysvar_bytes(
            &[
                (&other_program, b"target"),
                (&ED25519_PROGRAM_ID, &valid_data),
            ],
            0, // target is at index 0, valid Ed25519 is after at index 1
        );
        let expected_pk = Pubkey::new_from_array(pk_bytes);
        let err = with_sysvar_account_info(&mut sysvar_data, |info| {
            verify_ed25519_instruction(info, &expected_pk, msg)
        })
        .expect_err("ed25519 ix after current_index must be ignored");
        assert_eq!(err, Error::from(FacetError::MissingEd25519Instruction));
    }

    #[test]
    fn test_verify_reports_highest_priority_error() {
        let other_program = Pubkey::new_from_array([0x55; 32]);
        let pk_bytes = [0x09; 32];
        let other_pk_bytes = [0x0A; 32];
        let sig = [0x08; 64];
        let msg = b"expected-msg";

        let malformed_data = vec![2u8; 16]; // priority 1: InvalidEd25519Format
        let wrong_signer_data = build_canonical_ed25519_data(&other_pk_bytes, &sig, msg); // priority 2
        let wrong_msg_data = build_canonical_ed25519_data(&pk_bytes, &sig, b"tampered-msg"); // priority 3
        let expected_pk = Pubkey::new_from_array(pk_bytes);

        // Format + Signer -> Signer wins
        let mut sysvar_data = build_instructions_sysvar_bytes(
            &[
                (&ED25519_PROGRAM_ID, &wrong_signer_data),
                (&ED25519_PROGRAM_ID, &malformed_data),
                (&other_program, b"target"),
            ],
            2,
        );
        let err = with_sysvar_account_info(&mut sysvar_data, |info| {
            verify_ed25519_instruction(info, &expected_pk, msg)
        })
        .expect_err("must fail");
        assert_eq!(err, Error::from(FacetError::InvalidEd25519Signer));

        // Format + Signer + Message -> Message wins regardless of ordering
        let mut sysvar_data = build_instructions_sysvar_bytes(
            &[
                (&ED25519_PROGRAM_ID, &wrong_msg_data),
                (&ED25519_PROGRAM_ID, &wrong_signer_data),
                (&ED25519_PROGRAM_ID, &malformed_data),
                (&other_program, b"target"),
            ],
            3,
        );
        let err = with_sysvar_account_info(&mut sysvar_data, |info| {
            verify_ed25519_instruction(info, &expected_pk, msg)
        })
        .expect_err("must fail");
        assert_eq!(err, Error::from(FacetError::InvalidEd25519Message));
    }
}
