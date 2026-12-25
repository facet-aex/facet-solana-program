mod helpers;

use helpers::{
    assert_custom_error, build_ed25519_ix, build_settle_escrow_ix_full, deserialize_account,
    encode_usage_proof, escrow_pda, parse_run_receipt_event, program_id, sha256_bytes, vault_pda,
    DepositEscrowParams, FacetErrorCode, RegisterActorVersionParams, TaskEscrow, TestEnv,
    INITIAL_SOL_LAMPORTS,
};
use solana_clock::Clock;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::Transaction;

fn setup_actor_on_env(
    env: &mut TestEnv,
    creator: &Keypair,
    pricing_flags: u8,
    pay_per_run: u64,
    pay_per_result: u64,
    max_cap: u16,
    label: &[u8],
) -> [u8; 32] {
    let actor_key = sha256_bytes(label);
    let version_key = sha256_bytes(&[label, b"@1.0.0"].concat());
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
        schema_uri: "https://staging.facet-solana.briandev.space/v1/actors/settle/1.0.0/schema"
            .to_string(),
        expires_at: 1_900_000_000,
    };
    let registrar = env.registrar.insecure_clone();
    env.register_actor_version(creator, &registrar, &params)
        .expect("register actor version");
    version_key
}

fn setup_env_with_actor(
    pricing_flags: u8,
    pay_per_run: u64,
    pay_per_result: u64,
    max_cap: u16,
) -> (TestEnv, Keypair, Pubkey, [u8; 32]) {
    let mut env = TestEnv::new();
    let cfg = env.default_init_params();
    env.initialize_config(&cfg).expect("initialize config");

    let creator = Keypair::new();
    env.svm
        .airdrop(&creator.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop creator SOL");

    let mint = env.usdc_mint;
    let funder = env.admin.insecure_clone();
    let treasury_pk = env.treasury.pubkey();
    let treasury_ata = env.create_ata(&funder, &treasury_pk, &mint);

    let version_key = setup_actor_on_env(
        &mut env,
        &creator,
        pricing_flags,
        pay_per_run,
        pay_per_result,
        max_cap,
        b"provider-a/settle-actor",
    );
    env.svm.warp_to_slot(200);
    (env, creator, treasury_ata, version_key)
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
fn test_settle_pay_per_run_splits_95_5_and_reclaims_100pct_rent() {
    let (mut env, creator, treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let creator_ata = helpers::associated_token_address(&creator.pubkey(), &env.usdc_mint);
    let (payer, _payer_ata) = new_payer_with_usdc(&mut env, 1000);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    let op_before_deposit = env.get_account(&operator.pubkey()).unwrap().lamports;

    let run_key = sha256_bytes(b"settle-run-001");
    let open_slot = 200u64;
    let deposit_meta = env
        .deposit_escrow(
            &operator,
            &payer,
            &version_key,
            &DepositEscrowParams {
                run_key,
                open_slot,
                pricing_model: 0, // PAY_PER_RUN
                max_items_cap: 1,
                timeout_seconds: 0,
            },
        )
        .expect("deposit escrow");
    let op_after_deposit = env.get_account(&operator.pubkey()).unwrap().lamports;

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    let esc = read_escrow(&env, &esc_pda);

    let input_hash = sha256_bytes(b"input-001");
    let output_hash = sha256_bytes(b"output-001");

    let settle_meta = env
        .settle_escrow(
            &operator,
            &operator,
            &runner,
            &esc_pda,
            &vlt_pda,
            &esc,
            &input_hash,
            &output_hash,
            1,
        )
        .expect("settle escrow");
    let op_after_settle = env.get_account(&operator.pubkey()).unwrap().lamports;

    assert_eq!(env.get_token_balance(&creator_ata), 950);
    assert_eq!(env.get_token_balance(&treasury_ata), 50);
    assert!(env.get_account(&esc_pda).is_none(), "task_escrow must be closed");
    assert!(env.get_account(&vlt_pda).is_none(), "escrow_vault must be closed");

    // 100% of rent restored to settlement_operator: total delta equals -(deposit_fee + settle_fee).
    let expected_total_delta = (deposit_meta.fee as i128) + (settle_meta.fee as i128);
    let actual_total_delta = (op_before_deposit as i128) - (op_after_settle as i128);
    assert_eq!(
        actual_total_delta, expected_total_delta,
        "operator must reclaim 100% of rent (before={op_before_deposit}, after_dep={op_after_deposit}, after_set={op_after_settle}, dep_fee={}, set_fee={})",
        deposit_meta.fee, settle_meta.fee
    );

    let event = parse_run_receipt_event(&settle_meta).expect("RunReceiptLogged event emitted");
    assert_eq!(event.run_key, run_key);
    assert_eq!(event.version_key, version_key);
    assert_eq!(event.payer, payer.pubkey().to_bytes());
    assert_eq!(event.creator_pay_to, creator.pubkey().to_bytes());
    assert_eq!(event.input_hash, input_hash);
    assert_eq!(event.output_hash, output_hash);
    assert_eq!(event.item_count, 1);
    assert_eq!(event.actual_amount, 1000);
    assert_eq!(event.creator_amount, 950);
    assert_eq!(event.platform_fee, 50);
    assert_eq!(event.refund_amount, 0);
    assert!(!event.refund_swept);
}

#[test]
fn test_settle_pay_per_result_partial_refunds_payer_and_allows_creator_settler() {
    let (mut env, creator, treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let creator_ata = helpers::associated_token_address(&creator.pubkey(), &env.usdc_mint);
    let (payer, payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    let run_key = sha256_bytes(b"settle-ppr-partial");
    let open_slot = 200u64;
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot,
            pricing_model: 1, // PAY_PER_RESULT
            max_items_cap: 10,
            timeout_seconds: 0,
        },
    )
    .expect("deposit escrow");

    let (esc_pda, _) = escrow_pda(&run_key, open_slot);
    let (vlt_pda, _) = vault_pda(&run_key, open_slot);
    let esc = read_escrow(&env, &esc_pda);
    let rent_total =
        env.get_account(&esc_pda).unwrap().lamports + env.get_account(&vlt_pda).unwrap().lamports;
    let op_before_settle = env.get_account(&operator.pubkey()).unwrap().lamports;

    // Creator (not operator!) calls settle_escrow and pays tx fee.
    let settle_meta = env
        .settle_escrow(
            &creator,
            &creator,
            &runner,
            &esc_pda,
            &vlt_pda,
            &esc,
            &sha256_bytes(b"in"),
            &sha256_bytes(b"out"),
            3,
        )
        .expect("creator settle escrow");

    assert_eq!(env.get_token_balance(&creator_ata), 2850);
    assert_eq!(env.get_token_balance(&treasury_ata), 150);
    assert_eq!(env.get_token_balance(&payer_ata), 7000);
    assert!(env.get_account(&esc_pda).is_none());
    assert!(env.get_account(&vlt_pda).is_none());

    // Rent goes strictly back to settlement_operator even though creator settled.
    let op_after_settle = env.get_account(&operator.pubkey()).unwrap().lamports;
    assert_eq!(op_after_settle - op_before_settle, rent_total);

    let event = parse_run_receipt_event(&settle_meta).expect("RunReceiptLogged event");
    assert_eq!(event.actual_amount, 3000);
    assert_eq!(event.creator_amount, 2850);
    assert_eq!(event.platform_fee, 150);
    assert_eq!(event.refund_amount, 7000);
    assert!(!event.refund_swept);
}

#[test]
fn test_settle_zero_items_and_over_cap_items() {
    let (mut env, creator, treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let creator_ata = helpers::associated_token_address(&creator.pubkey(), &env.usdc_mint);
    let (payer, payer_ata) = new_payer_with_usdc(&mut env, 20_000);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    // (a) item_count = 0 -> skips 0-value transfers, refunds 100% (10_000) to payer.
    let run_zero = sha256_bytes(b"settle-zero-items");
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key: run_zero,
            open_slot: 200,
            pricing_model: 1,
            max_items_cap: 10,
            timeout_seconds: 0,
        },
    )
    .expect("deposit zero");
    let (esc_zero, _) = escrow_pda(&run_zero, 200);
    let (vlt_zero, _) = vault_pda(&run_zero, 200);
    let esc = read_escrow(&env, &esc_zero);

    let meta_zero = env
        .settle_escrow(
            &operator,
            &operator,
            &runner,
            &esc_zero,
            &vlt_zero,
            &esc,
            &sha256_bytes(b"in-0"),
            &sha256_bytes(b"out-0"),
            0,
        )
        .expect("settle zero items");

    assert_eq!(env.get_token_balance(&creator_ata), 0);
    assert_eq!(env.get_token_balance(&treasury_ata), 0);
    assert_eq!(env.get_token_balance(&payer_ata), 20_000);
    assert!(env.get_account(&esc_zero).is_none());
    assert!(env.get_account(&vlt_zero).is_none());
    let ev0 = parse_run_receipt_event(&meta_zero).expect("event 0");
    assert_eq!(ev0.actual_amount, 0);
    assert_eq!(ev0.refund_amount, 10_000);

    // (b) item_count = u64::MAX -> capped at max_amount (10_000), no overflow, refund = 0.
    let run_max = sha256_bytes(b"settle-max-items");
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key: run_max,
            open_slot: 200,
            pricing_model: 1,
            max_items_cap: 10,
            timeout_seconds: 0,
        },
    )
    .expect("deposit max");
    let (esc_max, _) = escrow_pda(&run_max, 200);
    let (vlt_max, _) = vault_pda(&run_max, 200);
    let esc = read_escrow(&env, &esc_max);

    let meta_max = env
        .settle_escrow(
            &operator,
            &operator,
            &runner,
            &esc_max,
            &vlt_max,
            &esc,
            &sha256_bytes(b"in-max"),
            &sha256_bytes(b"out-max"),
            u64::MAX,
        )
        .expect("settle u64::MAX items");

    assert_eq!(env.get_token_balance(&creator_ata), 9500);
    assert_eq!(env.get_token_balance(&treasury_ata), 500);
    assert_eq!(env.get_token_balance(&payer_ata), 10_000);
    assert!(env.get_account(&esc_max).is_none());
    assert!(env.get_account(&vlt_max).is_none());
    let ev_max = parse_run_receipt_event(&meta_max).expect("event max");
    assert_eq!(ev_max.item_count, u64::MAX);
    assert_eq!(ev_max.actual_amount, 10_000);
    assert_eq!(ev_max.creator_amount, 9500);
    assert_eq!(ev_max.platform_fee, 500);
    assert_eq!(ev_max.refund_amount, 0);
}

#[test]
fn test_settle_provider_runs_own_actor_duplicate_mutable_atas() {
    let (mut env, creator, treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let creator_ata = helpers::associated_token_address(&creator.pubkey(), &env.usdc_mint);
    env.mint_usdc(&creator_ata, 10_000);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    // Case A: payer == creator_pay_to
    let run_a = sha256_bytes(b"settle-self-payer-creator");
    env.deposit_escrow(
        &operator,
        &creator,
        &version_key,
        &DepositEscrowParams {
            run_key: run_a,
            open_slot: 200,
            pricing_model: 1,
            max_items_cap: 10,
            timeout_seconds: 0,
        },
    )
    .expect("deposit self");
    let (esc_a, _) = escrow_pda(&run_a, 200);
    let (vlt_a, _) = vault_pda(&run_a, 200);
    let esc = read_escrow(&env, &esc_a);

    env.settle_escrow(
        &operator,
        &operator,
        &runner,
        &esc_a,
        &vlt_a,
        &esc,
        &sha256_bytes(b"in-self"),
        &sha256_bytes(b"out-self"),
        4,
    )
    .expect("settle payer == creator_pay_to must succeed without duplicate mutable error");

    // Paid 10_000, creator received 3800 (95% of 4000), payer refunded 6000 => net -200 fee to treasury
    assert_eq!(env.get_token_balance(&creator_ata), 9800);
    assert_eq!(env.get_token_balance(&treasury_ata), 200);

    // Case B: creator_pay_to == treasury
    let treasury_kp = env.treasury.insecure_clone();
    let v_treasury = setup_actor_on_env(
        &mut env,
        &treasury_kp,
        0b11,
        1000,
        1000,
        100,
        b"treasury/self-actor",
    );
    let (payer_b, payer_b_ata) = new_payer_with_usdc(&mut env, 10_000);
    let run_b = sha256_bytes(b"settle-creator-is-treasury");
    env.deposit_escrow(
        &operator,
        &payer_b,
        &v_treasury,
        &DepositEscrowParams {
            run_key: run_b,
            open_slot: 200,
            pricing_model: 1,
            max_items_cap: 10,
            timeout_seconds: 0,
        },
    )
    .expect("deposit treasury actor");
    let (esc_b, _) = escrow_pda(&run_b, 200);
    let (vlt_b, _) = vault_pda(&run_b, 200);
    let esc_b_state = read_escrow(&env, &esc_b);

    env.settle_escrow(
        &operator,
        &operator,
        &runner,
        &esc_b,
        &vlt_b,
        &esc_b_state,
        &sha256_bytes(b"in-tr"),
        &sha256_bytes(b"out-tr"),
        4,
    )
    .expect("settle creator_pay_to == treasury must succeed");

    // Treasury gets both 3800 creator share + 200 fee = 4000 added to previous 200 = 4200
    assert_eq!(env.get_token_balance(&treasury_ata), 4200);
    assert_eq!(env.get_token_balance(&payer_b_ata), 6000);
}

#[test]
fn test_settle_closed_or_frozen_payer_ata_sweeps_refund_to_treasury() {
    // Subcase A: Closed payer ATA
    let (mut env, creator, treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let creator_ata = helpers::associated_token_address(&creator.pubkey(), &env.usdc_mint);
    let (payer, payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    let run_closed = sha256_bytes(b"settle-closed-payer-ata");
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key: run_closed,
            open_slot: 200,
            pricing_model: 1,
            max_items_cap: 10,
            timeout_seconds: 0,
        },
    )
    .expect("deposit full balance");
    assert_eq!(env.get_token_balance(&payer_ata), 0);

    // Payer immediately closes their empty ATA before settlement
    let admin = env.admin.insecure_clone();
    env.close_token_account(&admin, &payer_ata, &admin.pubkey(), &payer);
    assert!(env.get_account(&payer_ata).is_none());

    let (esc_c, _) = escrow_pda(&run_closed, 200);
    let (vlt_c, _) = vault_pda(&run_closed, 200);
    let esc = read_escrow(&env, &esc_c);

    let meta_c = env
        .settle_escrow(
            &operator,
            &operator,
            &runner,
            &esc_c,
            &vlt_c,
            &esc,
            &sha256_bytes(b"in-closed"),
            &sha256_bytes(b"out-closed"),
            3,
        )
        .expect("settle with closed payer ATA must sweep refund to treasury");

    assert_eq!(env.get_token_balance(&creator_ata), 2850);
    assert_eq!(env.get_token_balance(&treasury_ata), 150 + 7000);
    assert!(env.get_account(&esc_c).is_none());
    assert!(env.get_account(&vlt_c).is_none());
    let ev_c = parse_run_receipt_event(&meta_c).expect("event closed");
    assert_eq!(ev_c.refund_amount, 7000);
    assert!(ev_c.refund_swept);

    // Subcase B: Frozen payer ATA (mint with freeze authority)
    let mut env_f = TestEnv::new_with_freeze_authority();
    let cfg = env_f.default_init_params();
    env_f.initialize_config(&cfg).expect("init config");
    let creator_f = Keypair::new();
    env_f
        .svm
        .airdrop(&creator_f.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop creator_f");
    let mint_f = env_f.usdc_mint;
    let funder_f = env_f.admin.insecure_clone();
    let treasury_f_pk = env_f.treasury.pubkey();
    let treasury_f_ata = env_f.create_ata(&funder_f, &treasury_f_pk, &mint_f);
    let ver_f = setup_actor_on_env(
        &mut env_f,
        &creator_f,
        0b11,
        1000,
        1000,
        100,
        b"provider-f/frozen-actor",
    );
    let creator_f_ata = helpers::associated_token_address(&creator_f.pubkey(), &mint_f);
    env_f.svm.warp_to_slot(200);

    let (payer_f, payer_f_ata) = new_payer_with_usdc(&mut env_f, 10_000);
    let op_f = env_f.settlement_operator.insecure_clone();
    let runner_f = env_f.runner_signer.insecure_clone();
    let run_f = sha256_bytes(b"settle-frozen-payer-ata");
    env_f
        .deposit_escrow(
            &op_f,
            &payer_f,
            &ver_f,
            &DepositEscrowParams {
                run_key: run_f,
                open_slot: 200,
                pricing_model: 1,
                max_items_cap: 10,
                timeout_seconds: 0,
            },
        )
        .expect("deposit frozen");

    // Freeze payer ATA after deposit
    env_f.freeze_token_account(&payer_f_ata);

    let (esc_f, _) = escrow_pda(&run_f, 200);
    let (vlt_f, _) = vault_pda(&run_f, 200);
    let esc_f_state = read_escrow(&env_f, &esc_f);

    let meta_f = env_f
        .settle_escrow(
            &op_f,
            &op_f,
            &runner_f,
            &esc_f,
            &vlt_f,
            &esc_f_state,
            &sha256_bytes(b"in-frozen"),
            &sha256_bytes(b"out-frozen"),
            3,
        )
        .expect("settle with frozen payer ATA must sweep refund to treasury");

    assert_eq!(env_f.get_token_balance(&creator_f_ata), 2850);
    assert_eq!(env_f.get_token_balance(&treasury_f_ata), 150 + 7000);
    assert!(env_f.get_account(&esc_f).is_none());
    assert!(env_f.get_account(&vlt_f).is_none());
    let ev_f = parse_run_receipt_event(&meta_f).expect("event frozen");
    assert_eq!(ev_f.refund_amount, 7000);
    assert!(ev_f.refund_swept);
}

#[test]
fn test_settle_sweeps_unsolicited_vault_dust_to_treasury() {
    let (mut env, creator, treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let creator_ata = helpers::associated_token_address(&creator.pubkey(), &env.usdc_mint);
    let (payer, _payer_ata) = new_payer_with_usdc(&mut env, 1000);
    let (attacker, attacker_ata) = new_payer_with_usdc(&mut env, 123);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    let run_key = sha256_bytes(b"settle-dust-dos");
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot: 200,
            pricing_model: 0,
            max_items_cap: 1,
            timeout_seconds: 0,
        },
    )
    .expect("deposit escrow");

    let (esc_pda, _) = escrow_pda(&run_key, 200);
    let (vlt_pda, _) = vault_pda(&run_key, 200);
    let esc = read_escrow(&env, &esc_pda);

    // Attacker sends 123 atomic USDC directly to escrow_vault attempting NonNativeHasBalance DoS.
    env.transfer_usdc(&operator, &attacker_ata, &vlt_pda, &attacker, 123);
    assert_eq!(env.get_token_balance(&vlt_pda), 1123);

    env.settle_escrow(
        &operator,
        &operator,
        &runner,
        &esc_pda,
        &vlt_pda,
        &esc,
        &sha256_bytes(b"in-dust"),
        &sha256_bytes(b"out-dust"),
        1,
    )
    .expect("settle must sweep unsolicited dust to treasury and close vault");

    assert_eq!(env.get_token_balance(&creator_ata), 950);
    assert_eq!(env.get_token_balance(&treasury_ata), 50 + 123);
    assert!(env.get_account(&esc_pda).is_none());
    assert!(env.get_account(&vlt_pda).is_none());
}

#[test]
fn test_settle_rejects_expired_escrow_and_replayed_usage_proof() {
    let (mut env, _creator, _treasury_ata, version_key) =
        setup_env_with_actor(0b11, 1000, 1000, 100);
    let (payer, _payer_ata) = new_payer_with_usdc(&mut env, 10_000);
    let operator = env.settlement_operator.insecure_clone();
    let runner = env.runner_signer.insecure_clone();

    let run_key = sha256_bytes(b"settle-replay-run");
    let slot1 = 200u64;
    let slot2 = 201u64;

    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot: slot1,
            pricing_model: 0,
            max_items_cap: 1,
            timeout_seconds: 300,
        },
    )
    .expect("deposit #1");
    env.svm.warp_to_slot(slot2);
    env.deposit_escrow(
        &operator,
        &payer,
        &version_key,
        &DepositEscrowParams {
            run_key,
            open_slot: slot2,
            pricing_model: 0,
            max_items_cap: 1,
            timeout_seconds: 300,
        },
    )
    .expect("deposit #2");

    let (esc1_pda, _) = escrow_pda(&run_key, slot1);
    let (esc2_pda, _) = escrow_pda(&run_key, slot2);
    let (vlt2_pda, _) = vault_pda(&run_key, slot2);
    let esc1 = read_escrow(&env, &esc1_pda);
    let esc2 = read_escrow(&env, &esc2_pda);

    let input_hash = sha256_bytes(b"in-replay");
    let output_hash = sha256_bytes(b"out-replay");

    // (a) Unauthorized settler fails with FacetError::Unauthorized
    let impostor = Keypair::new();
    env.svm
        .airdrop(&impostor.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop impostor");
    let res_unauth = env.settle_escrow(
        &impostor,
        &impostor,
        &runner,
        &esc2_pda,
        &vlt2_pda,
        &esc2,
        &input_hash,
        &output_hash,
        1,
    );
    assert_custom_error(res_unauth, FacetErrorCode::Unauthorized as u32);

    // (b) Replaying Escrow #1's valid Ed25519 signature onto Escrow #2 fails with InvalidEd25519Message
    let msg1 = encode_usage_proof(
        &program_id(),
        &esc1_pda,
        &esc1.run_key,
        &esc1.version_key,
        &Pubkey::new_from_array(esc1.payer),
        esc1.deposited_at,
        &input_hash,
        &output_hash,
        1,
    );
    let sig1: [u8; 64] = runner.sign_message(&msg1).into();
    let ed_ix1 = build_ed25519_ix(&runner.pubkey().to_bytes(), &sig1, &msg1);
    let settle_ix2 = build_settle_escrow_ix_full(
        &operator.pubkey(),
        &esc2_pda,
        &vlt2_pda,
        &env.usdc_mint,
        &Pubkey::new_from_array(esc2.creator_pay_to),
        &env.treasury.pubkey(),
        &Pubkey::new_from_array(esc2.payer),
        &Pubkey::new_from_array(esc2.rent_recipient),
        &input_hash,
        &output_hash,
        1,
    );
    let bh = env.svm.latest_blockhash();
    let tx = Transaction::new(
        &[&operator],
        Message::new(&[ed_ix1, settle_ix2], Some(&operator.pubkey())),
        bh,
    );
    assert_custom_error(
        env.svm.send_transaction(tx),
        FacetErrorCode::InvalidEd25519Message as u32,
    );

    // (c) Advancing clock to expires_at causes EscrowExpired
    let mut clock = env.svm.get_sysvar::<Clock>();
    clock.unix_timestamp = esc2.expires_at;
    env.svm.set_sysvar(&clock);
    let res_exp = env.settle_escrow(
        &operator,
        &operator,
        &runner,
        &esc2_pda,
        &vlt2_pda,
        &esc2,
        &input_hash,
        &output_hash,
        1,
    );
    assert_custom_error(res_exp, FacetErrorCode::EscrowExpired as u32);
}
