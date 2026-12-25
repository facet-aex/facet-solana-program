mod helpers;

use helpers::{
    actor_version_pda, assert_custom_error, deserialize_account, escrow_pda, sha256_bytes,
    vault_pda, DepositEscrowParams, FacetErrorCode, RegisterActorVersionParams, TaskEscrow,
    TestEnv, UpdateConfigParams, INITIAL_SOL_LAMPORTS,
};
use solana_keypair::Keypair;
use solana_signer::Signer;

fn setup_env_with_actor(pricing_flags: u8, pay_per_run: u64, pay_per_result: u64, max_cap: u16) -> (TestEnv, Keypair, [u8; 32]) {
    let mut env = TestEnv::new();
    let cfg = env.default_init_params();
    env.initialize_config(&cfg).expect("initialize config");

    let creator = Keypair::new();
    env.svm
        .airdrop(&creator.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop creator SOL");

    let actor_key = sha256_bytes(b"provider-a/escrow-actor");
    let version_key = sha256_bytes(b"provider-a/escrow-actor@1.0.0");
    let params = RegisterActorVersionParams {
        actor_key,
        version_key,
        image_digest: [0x11; 32],
        commit_sha: [0x22; 20],
        manifest_hash: [0x33; 32],
        pricing_flags,
        pay_per_run_atomic: pay_per_run,
        pay_per_result_atomic: pay_per_result,
        max_items_cap: max_cap,
        egress_mode: 0,
        schema_uri: "https://staging.facet-solana.briandev.space/v1/actors/escrow/1.0.0/schema"
            .to_string(),
        expires_at: 1_900_000_000,
    };

    let registrar = env.registrar.insecure_clone();
    env.register_actor_version(&creator, &registrar, &params)
        .expect("register actor version");

    env.svm.warp_to_slot(200);
    (env, creator, version_key)
}

fn new_zero_sol_payer(env: &mut TestEnv, usdc_amount: u64) -> (Keypair, solana_pubkey::Pubkey) {
    let payer = Keypair::new();
    let funder = env.admin.insecure_clone();
    let mint = env.usdc_mint;
    let payer_ata = env.create_ata(&funder, &payer.pubkey(), &mint);
    env.mint_usdc(&payer_ata, usdc_amount);
    assert!(
        env.get_account(&payer.pubkey()).is_none(),
        "payer must start with 0 SOL"
    );
    (payer, payer_ata)
}

#[test]
fn test_deposit_escrow_pay_per_run_locks_exact_onchain_price() {
    let (mut env, creator, version_key) = setup_env_with_actor(0b11, 1_500_000, 25_000, 100);
    let (payer, payer_ata) = new_zero_sol_payer(&mut env, 5_000_000);
    let operator = env.settlement_operator.insecure_clone();

    let run_key = sha256_bytes(b"run-pay-per-run-001");
    let open_slot = 200u64;
    let params = DepositEscrowParams {
        run_key,
        open_slot,
        pricing_model: 0, // PAY_PER_RUN
        max_items_cap: 99, // ignored for PAY_PER_RUN, forced to 1
        timeout_seconds: 0, // uses default_escrow_timeout = 900
    };

    let res = env.deposit_escrow(&operator, &payer, &version_key, &params);
    assert!(res.is_ok(), "deposit_escrow failed: {res:?}");

    let (esc_pda, esc_bump) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, vlt_bump) = vault_pda(&run_key, open_slot);
    let (ver_pda, _) = actor_version_pda(&version_key);

    assert_eq!(env.get_token_balance(&vlt_pda), 1_500_000);
    assert_eq!(env.get_token_balance(&payer_ata), 3_500_000);
    assert!(
        env.get_account(&payer.pubkey()).is_none(),
        "payer SOL balance must remain 0"
    );

    let esc_acc = env.get_account(&esc_pda).expect("TaskEscrow must exist");
    let esc = deserialize_account::<TaskEscrow>(&esc_acc.data);
    assert_eq!(esc.run_key, run_key);
    assert_eq!(esc.version_key, version_key);
    assert_eq!(esc.actor_version_pda, ver_pda.to_bytes());
    assert_eq!(esc.payer, payer.pubkey().to_bytes());
    assert_eq!(esc.creator_pay_to, creator.pubkey().to_bytes());
    assert_eq!(esc.rent_recipient, operator.pubkey().to_bytes());
    assert_eq!(esc.pricing_model, 0);
    assert_eq!(esc.unit_price_atomic, 1_500_000);
    assert_eq!(esc.max_amount, 1_500_000);
    assert_eq!(esc.max_items_cap, 1);
    assert_eq!(esc.open_slot, open_slot);
    assert_eq!(esc.expires_at, esc.deposited_at + 900);
    assert_eq!(esc.bump, esc_bump);
    assert_eq!(esc.vault_bump, vlt_bump);
}

#[test]
fn test_deposit_escrow_pay_per_result_locks_unit_price_times_cap() {
    let (mut env, _creator, version_key) = setup_env_with_actor(0b11, 1_500_000, 25_000, 100);
    let (payer, payer_ata) = new_zero_sol_payer(&mut env, 1_000_000);
    let operator = env.settlement_operator.insecure_clone();

    let run_key = sha256_bytes(b"run-pay-per-result-001");
    let open_slot = 200u64;
    let params = DepositEscrowParams {
        run_key,
        open_slot,
        pricing_model: 1, // PAY_PER_RESULT
        max_items_cap: 10,
        timeout_seconds: 600,
    };

    env.deposit_escrow(&operator, &payer, &version_key, &params)
        .expect("deposit PAY_PER_RESULT escrow");

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    assert_eq!(env.get_token_balance(&vlt_pda), 250_000);
    assert_eq!(env.get_token_balance(&payer_ata), 750_000);

    let esc = deserialize_account::<TaskEscrow>(&env.get_account(&esc_pda).unwrap().data);
    assert_eq!(esc.pricing_model, 1);
    assert_eq!(esc.unit_price_atomic, 25_000);
    assert_eq!(esc.max_items_cap, 10);
    assert_eq!(esc.max_amount, 250_000);
    assert_eq!(esc.expires_at, esc.deposited_at + 600);
}

#[test]
fn test_deposit_rejects_inactive_actor_version() {
    let (mut env, creator, version_key) = setup_env_with_actor(0b01, 500_000, 0, 0);
    let (payer, _) = new_zero_sol_payer(&mut env, 2_000_000);
    let operator = env.settlement_operator.insecure_clone();

    env.deactivate_actor_version(&creator, &version_key)
        .expect("deactivate actor version");

    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-inactive-001"),
        open_slot: 200,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &version_key, &params);
    assert_custom_error(res, FacetErrorCode::ActorVersionInactive as u32);
}

#[test]
fn test_deposit_rejects_disabled_pricing_model_or_exceeding_cap() {
    let (mut env, _creator, version_key) = setup_env_with_actor(0b01, 500_000, 0, 0);
    let (payer, _) = new_zero_sol_payer(&mut env, 2_000_000);
    let operator = env.settlement_operator.insecure_clone();

    // PAY_PER_RESULT on PAY_PER_RUN-only actor
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-disabled-model"),
        open_slot: 200,
        pricing_model: 1,
        max_items_cap: 10,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &version_key, &params);
    assert_custom_error(res, FacetErrorCode::PricingModelNotEnabled as u32);

    // Invalid pricing_model value
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-invalid-model"),
        open_slot: 200,
        pricing_model: 2,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &version_key, &params);
    assert_custom_error(res, FacetErrorCode::InvalidPricingModel as u32);

    // Register a second version with PAY_PER_RESULT enabled and max_items_cap = 20
    let actor_key = sha256_bytes(b"provider-a/escrow-actor");
    let v2 = sha256_bytes(b"provider-a/escrow-actor@2.0.0");
    let creator2 = Keypair::new();
    env.svm
        .airdrop(&creator2.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop creator2");
    let v2_actor_key = sha256_bytes(b"provider-a/escrow-actor-v2");
    let reg = RegisterActorVersionParams {
        actor_key: v2_actor_key,
        version_key: v2,
        image_digest: [0x11; 32],
        commit_sha: [0x22; 20],
        manifest_hash: [0x33; 32],
        pricing_flags: 0b10,
        pay_per_run_atomic: 0,
        pay_per_result_atomic: 10_000,
        max_items_cap: 20,
        egress_mode: 0,
        schema_uri: "https://staging.facet-solana.briandev.space/v1/actors/escrow2/1.0.0/schema"
            .to_string(),
        expires_at: 1_900_000_000,
    };
    let _ = actor_key;
    let registrar = env.registrar.insecure_clone();
    env.register_actor_version(&creator2, &registrar, &reg)
        .expect("register v2");

    // Exceeding actor_version.max_items_cap fails
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-cap-exceed"),
        open_slot: 200,
        pricing_model: 1,
        max_items_cap: 21,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &v2, &params);
    assert_custom_error(res, FacetErrorCode::InvalidMaxItemsCap as u32);

    // max_items_cap == 0 for PAY_PER_RESULT fails
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-cap-zero"),
        open_slot: 200,
        pricing_model: 1,
        max_items_cap: 0,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &v2, &params);
    assert_custom_error(res, FacetErrorCode::InvalidMaxItemsCap as u32);
}

#[test]
fn test_deposit_rejects_non_operator_fee_payer() {
    let (mut env, _creator, version_key) = setup_env_with_actor(0b01, 500_000, 0, 0);
    let (payer, _) = new_zero_sol_payer(&mut env, 2_000_000);
    let impostor = Keypair::new();
    env.svm
        .airdrop(&impostor.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop impostor");

    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-impostor"),
        open_slot: 200,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&impostor, &payer, &version_key, &params);
    assert_custom_error(res, FacetErrorCode::Unauthorized as u32);
}

#[test]
fn test_deposit_rejects_stale_or_future_open_slot() {
    let (mut env, _creator, version_key) = setup_env_with_actor(0b01, 500_000, 0, 0);
    let (payer, _) = new_zero_sol_payer(&mut env, 5_000_000);
    let operator = env.settlement_operator.insecure_clone();

    env.svm.warp_to_slot(200);

    // Future open_slot (> current_slot)
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-future-slot"),
        open_slot: 201,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &version_key, &params);
    assert_custom_error(res, FacetErrorCode::OpenSlotExpired as u32);

    // Stale open_slot (current_slot - open_slot = 151 > open_slot_window = 150)
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-stale-slot"),
        open_slot: 49,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    let res = env.deposit_escrow(&operator, &payer, &version_key, &params);
    assert_custom_error(res, FacetErrorCode::OpenSlotExpired as u32);

    // Exact boundary (current_slot - open_slot = 150 == open_slot_window) succeeds
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-boundary-slot"),
        open_slot: 50,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    env.deposit_escrow(&operator, &payer, &version_key, &params)
        .expect("boundary open_slot must succeed");
}

#[test]
fn test_deposit_rejects_invalid_timeout_and_paused_protocol() {
    let (mut env, _creator, version_key) = setup_env_with_actor(0b01, 500_000, 0, 0);
    let (payer, _) = new_zero_sol_payer(&mut env, 2_000_000);
    let operator = env.settlement_operator.insecure_clone();

    // timeout < 300
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-timeout-low"),
        open_slot: 200,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 60,
    };
    assert_custom_error(
        env.deposit_escrow(&operator, &payer, &version_key, &params),
        FacetErrorCode::InvalidTimeout as u32,
    );

    // timeout > 3600
    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-timeout-high"),
        open_slot: 200,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 7200,
    };
    assert_custom_error(
        env.deposit_escrow(&operator, &payer, &version_key, &params),
        FacetErrorCode::InvalidTimeout as u32,
    );

    // Pause protocol
    let admin = env.admin.insecure_clone();
    env.update_config(
        &admin,
        &UpdateConfigParams {
            paused: Some(true),
            ..Default::default()
        },
    )
    .expect("pause protocol");

    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-paused"),
        open_slot: 200,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };
    assert_custom_error(
        env.deposit_escrow(&operator, &payer, &version_key, &params),
        FacetErrorCode::ProtocolPaused as u32,
    );
}

#[test]
fn test_deposit_rejects_non_canonical_payer_token_account() {
    let (mut env, _creator, version_key) = setup_env_with_actor(0b01, 500_000, 0, 0);
    let payer = Keypair::new();
    let operator = env.settlement_operator.insecure_clone();
    let funder = env.admin.insecure_clone();
    let mint = env.usdc_mint;

    // Create a standalone (non-ATA) SPL token account owned by payer for usdc_mint
    let non_ata_kp = Keypair::new();
    let non_ata = non_ata_kp.pubkey();
    assert_ne!(
        non_ata,
        helpers::associated_token_address(&payer.pubkey(), &mint),
        "test account must not be the canonical ATA"
    );

    let token_acc_len: usize = 165; // SPL Token Account::LEN
    let lamports = env.svm.minimum_balance_for_rent_exemption(token_acc_len);
    let create_ix = solana_system_interface::instruction::create_account(
        &funder.pubkey(),
        &non_ata,
        lamports,
        token_acc_len as u64,
        &helpers::TOKEN_PROGRAM_ID,
    );
    // SPL Token InitializeAccount3 (tag = 18): owner(32)
    let mut init_data = Vec::with_capacity(33);
    init_data.push(18);
    init_data.extend_from_slice(&payer.pubkey().to_bytes());
    let init_ix = solana_instruction::Instruction {
        program_id: helpers::TOKEN_PROGRAM_ID,
        accounts: vec![
            solana_instruction::AccountMeta::new(non_ata, false),
            solana_instruction::AccountMeta::new_readonly(mint, false),
        ],
        data: init_data,
    };
    let blockhash = env.svm.latest_blockhash();
    let msg = solana_message::Message::new(&[create_ix, init_ix], Some(&funder.pubkey()));
    let tx = solana_transaction::Transaction::new(&[&funder, &non_ata_kp], msg, blockhash);
    env.svm
        .send_transaction(tx)
        .expect("create non-ATA SPL token account");

    env.mint_usdc(&non_ata, 2_000_000);

    let params = DepositEscrowParams {
        run_key: sha256_bytes(b"run-non-ata-payer"),
        open_slot: 200,
        pricing_model: 0,
        max_items_cap: 1,
        timeout_seconds: 0,
    };

    let mut ix = env.build_deposit_escrow_ix(
        &operator.pubkey(),
        &payer.pubkey(),
        &version_key,
        &mint,
        &params,
    );
    // Slot 5 is payer_usdc_ata
    ix.accounts[5] = solana_instruction::AccountMeta::new(non_ata, false);

    let blockhash = env.svm.latest_blockhash();
    let msg = solana_message::Message::new(&[ix], Some(&operator.pubkey()));
    let tx = solana_transaction::Transaction::new(&[&operator, &payer], msg, blockhash);
    let res = env.svm.send_transaction(tx);
    assert_custom_error(res, FacetErrorCode::InvalidPayerAta as u32);
}
