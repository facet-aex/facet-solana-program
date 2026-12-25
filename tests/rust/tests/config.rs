mod helpers;

use helpers::{
    assert_custom_error, config_pda, FacetErrorCode, TestEnv, UpdateConfigParams,
    INITIAL_SOL_LAMPORTS,
};
use solana_keypair::Keypair;
use solana_signer::Signer;

#[test]
fn test_initialize_config_succeeds_and_persists_all_fields() {
    let mut env = TestEnv::new();
    let params = env.default_init_params();

    env.initialize_config(&params)
        .expect("initialize_config should succeed");

    let (_, expected_bump) = config_pda();
    let cfg = env.get_config();
    assert_eq!(cfg.admin, env.admin.pubkey().to_bytes());
    assert_eq!(cfg.registrar, env.registrar.pubkey().to_bytes());
    assert_eq!(
        cfg.settlement_operator,
        env.settlement_operator.pubkey().to_bytes()
    );
    assert_eq!(cfg.runner_signer, env.runner_signer.pubkey().to_bytes());
    assert_eq!(cfg.treasury, env.treasury.pubkey().to_bytes());
    assert_eq!(cfg.usdc_mint, env.usdc_mint.to_bytes());
    assert_eq!(cfg.platform_fee_bps, 500);
    assert_eq!(cfg.default_escrow_timeout, 900);
    assert_eq!(cfg.min_escrow_timeout, 300);
    assert_eq!(cfg.max_escrow_timeout, 3600);
    assert_eq!(cfg.open_slot_window, 150);
    assert!(!cfg.paused);
    assert_eq!(cfg.bump, expected_bump);
}

#[test]
fn test_initialize_config_rejects_fee_above_cap() {
    let mut env = TestEnv::new();
    let mut params = env.default_init_params();
    params.platform_fee_bps = 2001;

    let res = env.initialize_config(&params);
    assert_custom_error(res, FacetErrorCode::InvalidFeeBps as u32);
}

#[test]
fn test_initialize_config_rejects_invalid_timeout_bounds() {
    let mut env = TestEnv::new();
    let mut params = env.default_init_params();
    params.min_escrow_timeout = 600;
    params.default_escrow_timeout = 500;
    params.max_escrow_timeout = 3600;

    let res = env.initialize_config(&params);
    assert_custom_error(res, FacetErrorCode::InvalidTimeoutBounds as u32);
}

#[test]
fn test_initialize_config_rejects_reinitialization() {
    let mut env = TestEnv::new();
    let params = env.default_init_params();

    env.initialize_config(&params)
        .expect("first initialize_config should succeed");

    // Advance blockhash so the second transaction is distinct.
    env.svm.expire_blockhash();

    let res = env.initialize_config(&params);
    assert!(res.is_err(), "second initialize_config must fail");
}

#[test]
fn test_update_config_allows_admin_and_rejects_non_admin() {
    let mut env = TestEnv::new();
    let params = env.default_init_params();
    env.initialize_config(&params)
        .expect("initialize_config should succeed");

    let attacker = Keypair::new();
    env.svm
        .airdrop(&attacker.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop attacker");

    let bad_update = UpdateConfigParams {
        paused: Some(true),
        ..Default::default()
    };
    let res = env.update_config(&attacker, &bad_update);
    assert_custom_error(res, FacetErrorCode::Unauthorized as u32);

    let new_runner = Keypair::new();
    let new_registrar = Keypair::new();
    let admin = env.admin.insecure_clone();

    let valid_update = UpdateConfigParams {
        paused: Some(true),
        runner_signer: Some(new_runner.pubkey().to_bytes()),
        registrar: Some(new_registrar.pubkey().to_bytes()),
        ..Default::default()
    };
    env.update_config(&admin, &valid_update)
        .expect("admin update_config should succeed");

    let cfg = env.get_config();
    assert!(cfg.paused);
    assert_eq!(cfg.runner_signer, new_runner.pubkey().to_bytes());
    assert_eq!(cfg.registrar, new_registrar.pubkey().to_bytes());

    let fee_exceeded = UpdateConfigParams {
        platform_fee_bps: Some(2001),
        ..Default::default()
    };
    let res = env.update_config(&admin, &fee_exceeded);
    assert_custom_error(res, FacetErrorCode::InvalidFeeBps as u32);
}
