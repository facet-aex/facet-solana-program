mod helpers;

use helpers::{
    assert_custom_error, deserialize_account, escrow_pda, parse_refund_event, sha256_bytes,
    vault_pda, DepositEscrowParams, FacetErrorCode, RegisterActorVersionParams, TaskEscrow,
    TestEnv, UpdateConfigParams, INITIAL_SOL_LAMPORTS,
};
use solana_clock::Clock;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;

fn setup_env_with_actor() -> (TestEnv, Keypair, [u8; 32]) {
    let mut env = TestEnv::new();
    let cfg = env.default_init_params();
    env.initialize_config(&cfg).expect("initialize config");

    let creator = Keypair::new();
    env.svm
        .airdrop(&creator.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop creator SOL");

    let actor_key = sha256_bytes(b"provider-a/refund-actor");
    let version_key = sha256_bytes(b"provider-a/refund-actor@1.0.0");
    let params = RegisterActorVersionParams {
        actor_key,
        version_key,
        image_digest: [0x11; 32],
        commit_sha: [0x22; 20],
        manifest_hash: [0x33; 32],
        pricing_flags: 0b11,
        pay_per_run_atomic: 2_500,
        pay_per_result_atomic: 1_000,
        max_items_cap: 100,
        egress_mode: 0,
        schema_uri: "https://staging.facet-solana.briandev.space/v1/actors/refund/1.0.0/schema"
            .to_string(),
        expires_at: 1_900_000_000,
    };
    let registrar = env.registrar.insecure_clone();
    env.register_actor_version(&creator, &registrar, &params)
        .expect("register actor version");

    env.svm.warp_to_slot(200);
    (env, creator, version_key)
}

fn new_payer_with_usdc(env: &mut TestEnv, amount: u64) -> (Keypair, Pubkey) {
    let payer = Keypair::new();
    let funder = env.admin.insecure_clone();
    let mint = env.usdc_mint;
    let payer_ata = env.create_ata(&funder, &payer.pubkey(), &mint);
    env.mint_usdc(&payer_ata, amount);
    (payer, payer_ata)
}

fn read_escrow(env: &TestEnv, esc_pda: &Pubkey) -> TaskEscrow {
    let acc = env.get_account(esc_pda).expect("TaskEscrow must exist");
    deserialize_account::<TaskEscrow>(&acc.data)
}

#[test]
fn test_operator_can_refund_immediately_before_expiry() {
    let (mut env, _creator, version_key) = setup_env_with_actor();
    let (payer, payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();

    let op_before_deposit = env.get_account(&operator.pubkey()).unwrap().lamports;

    let run_key = sha256_bytes(b"refund-op-before-expiry");
    let open_slot = 200u64;
    let deposit_meta = env
        .deposit_escrow(
            &operator,
            &payer,
            &version_key,
            &DepositEscrowParams {
                run_key,
                open_slot,
                pricing_model: 1, // PAY_PER_RESULT
                max_items_cap: 5,
                timeout_seconds: 900,
            },
        )
        .expect("deposit escrow");
    assert_eq!(env.get_token_balance(&payer_ata), 5_000);

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    let esc = read_escrow(&env, &esc_pda);

    // Pause protocol to confirm refunds remain live even while paused.
    let admin = env.admin.insecure_clone();
    env.update_config(
        &admin,
        &UpdateConfigParams {
            paused: Some(true),
            ..Default::default()
        },
    )
    .expect("pause protocol");

    let refund_meta = env
        .refund_escrow(&operator, &operator, &esc_pda, &vlt_pda, &esc, &operator.pubkey())
        .expect("operator refund pre-expiry");

    let op_after_refund = env.get_account(&operator.pubkey()).unwrap().lamports;

    assert_eq!(env.get_token_balance(&payer_ata), 10_000);
    assert!(env.get_account(&esc_pda).is_none(), "task_escrow must be closed");
    assert!(env.get_account(&vlt_pda).is_none(), "escrow_vault must be closed");

    let expected_total_delta = (deposit_meta.fee as i128) + (refund_meta.fee as i128);
    let actual_total_delta = (op_before_deposit as i128) - (op_after_refund as i128);
    assert_eq!(
        actual_total_delta, expected_total_delta,
        "operator must reclaim 100% of rent on pre-expiry refund"
    );

    let ev = parse_refund_event(&refund_meta).expect("TaskEscrowRefunded event emitted");
    assert_eq!(ev.run_key, run_key);
    assert_eq!(ev.version_key, version_key);
    assert_eq!(ev.caller, operator.pubkey().to_bytes());
    assert_eq!(ev.refund_amount, 5_000);
    assert!(!ev.expired);
}

#[test]
fn test_non_operator_cannot_refund_before_expiry() {
    let (mut env, _creator, version_key) = setup_env_with_actor();
    let (payer, _payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();

    env.svm
        .airdrop(&payer.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop payer SOL");
    let stranger = Keypair::new();
    env.svm
        .airdrop(&stranger.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop stranger SOL");

    let run_key = sha256_bytes(b"refund-non-op-before-expiry");
    let open_slot = 200u64;
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot,
            pricing_model: 0, // PAY_PER_RUN
            max_items_cap: 1,
            timeout_seconds: 900,
        },
    )
    .expect("deposit escrow");

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    let esc = read_escrow(&env, &esc_pda);

    let res_payer = env.refund_escrow(&payer, &payer, &esc_pda, &vlt_pda, &esc, &operator.pubkey());
    assert_custom_error(res_payer, FacetErrorCode::EscrowNotExpired as u32);

    let res_stranger =
        env.refund_escrow(&stranger, &stranger, &esc_pda, &vlt_pda, &esc, &operator.pubkey());
    assert_custom_error(res_stranger, FacetErrorCode::EscrowNotExpired as u32);
}

#[test]
fn test_anyone_can_permissionlessly_refund_at_or_after_expiry() {
    let (mut env, _creator, version_key) = setup_env_with_actor();
    let (payer, payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();
    let stranger = Keypair::new();
    env.svm
        .airdrop(&stranger.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop stranger SOL");

    let run_key = sha256_bytes(b"refund-permissionless-expired");
    let open_slot = 200u64;
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot,
            pricing_model: 1,
            max_items_cap: 4,
            timeout_seconds: 300,
        },
    )
    .expect("deposit escrow");
    assert_eq!(env.get_token_balance(&payer_ata), 6_000);

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    let esc = read_escrow(&env, &esc_pda);
    let rent_total =
        env.get_account(&esc_pda).unwrap().lamports + env.get_account(&vlt_pda).unwrap().lamports;

    // Advance clock to exactly expires_at.
    let mut clock = env.svm.get_sysvar::<Clock>();
    clock.unix_timestamp = esc.expires_at;
    env.svm.set_sysvar(&clock);

    let op_before_refund = env.get_account(&operator.pubkey()).unwrap().lamports;
    let stranger_before_refund = env.get_account(&stranger.pubkey()).unwrap().lamports;

    let refund_meta = env
        .refund_escrow(&stranger, &stranger, &esc_pda, &vlt_pda, &esc, &operator.pubkey())
        .expect("stranger permissionless refund at expiry");

    let op_after_refund = env.get_account(&operator.pubkey()).unwrap().lamports;
    let stranger_after_refund = env.get_account(&stranger.pubkey()).unwrap().lamports;

    assert_eq!(env.get_token_balance(&payer_ata), 10_000);
    assert!(env.get_account(&esc_pda).is_none(), "task_escrow must be closed");
    assert!(env.get_account(&vlt_pda).is_none(), "escrow_vault must be closed");

    // 100% of rent lamports returned strictly to settlement_operator, NOT caller.
    assert_eq!(op_after_refund - op_before_refund, rent_total);
    assert_eq!(stranger_before_refund - stranger_after_refund, refund_meta.fee);

    let ev = parse_refund_event(&refund_meta).expect("TaskEscrowRefunded event emitted");
    assert_eq!(ev.run_key, run_key);
    assert_eq!(ev.version_key, version_key);
    assert_eq!(ev.caller, stranger.pubkey().to_bytes());
    assert_eq!(ev.refund_amount, 4_000);
    assert!(ev.expired);
    assert_eq!(ev.refunded_at, esc.expires_at);
}

#[test]
fn test_refund_rejects_wrong_rent_recipient() {
    let (mut env, _creator, version_key) = setup_env_with_actor();
    let (payer, _payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();
    let stranger = Keypair::new();
    env.svm
        .airdrop(&stranger.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop stranger SOL");

    let run_key = sha256_bytes(b"refund-wrong-rent-recipient");
    let open_slot = 200u64;
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot,
            pricing_model: 0,
            max_items_cap: 1,
            timeout_seconds: 300,
        },
    )
    .expect("deposit escrow");

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    let esc = read_escrow(&env, &esc_pda);

    let mut clock = env.svm.get_sysvar::<Clock>();
    clock.unix_timestamp = esc.expires_at + 10;
    env.svm.set_sysvar(&clock);

    let res = env.refund_escrow(&stranger, &stranger, &esc_pda, &vlt_pda, &esc, &stranger.pubkey());
    assert_custom_error(res, FacetErrorCode::InvalidRentRecipient as u32);
}
