mod helpers;

use helpers::{
    actor_pda, actor_version_pda, assert_custom_error, associated_token_address, deserialize_account,
    sha256_bytes, ActorAccount, ActorVersionAccount, FacetErrorCode, RegisterActorVersionParams,
    TestEnv, INITIAL_SOL_LAMPORTS, TOKEN_PROGRAM_ID,
};
use solana_keypair::Keypair;
use solana_signer::Signer;

fn setup_env() -> TestEnv {
    let mut env = TestEnv::new();
    let params = env.default_init_params();
    env.initialize_config(&params).expect("initialize config");
    env
}

fn new_funded_creator(env: &mut TestEnv) -> Keypair {
    let creator = Keypair::new();
    env.svm
        .airdrop(&creator.pubkey(), INITIAL_SOL_LAMPORTS)
        .expect("airdrop creator SOL");
    creator
}

fn sample_params(actor_key: [u8; 32], version_key: [u8; 32], expires_at: i64) -> RegisterActorVersionParams {
    RegisterActorVersionParams {
        actor_key,
        version_key,
        image_digest: [0x55; 32],
        commit_sha: [0x66; 20],
        manifest_hash: [0x77; 32],
        pricing_flags: 0b0000_0011, // PAY_PER_RUN | PAY_PER_RESULT
        pay_per_run_atomic: 1_500_000,
        pay_per_result_atomic: 25_000,
        max_items_cap: 250,
        egress_mode: 1, // PUBLIC_HTTP
        schema_uri: "https://staging.facet-solana.briandev.space/v1/actors/demo/1.0.0/schema"
            .to_string(),
        expires_at,
    }
}

#[test]
fn test_register_first_version_initializes_actor_version_and_creator_usdc_ata() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let creator_ata = associated_token_address(&creator.pubkey(), &env.usdc_mint);
    assert!(
        env.get_account(&creator_ata).is_none(),
        "brand-new creator must start without USDC ATA"
    );

    let actor_key = sha256_bytes(b"provider-a/demo-actor");
    let version_key = sha256_bytes(b"provider-a/demo-actor@1.0.0");
    let params = sample_params(actor_key, version_key, 1_900_000_000);
    let registrar = env.registrar.insecure_clone();

    let res = env.register_actor_version(&creator, &registrar, &params);
    assert!(res.is_ok(), "register first version failed: {res:?}");

    let (act_pda, _) = actor_pda(&actor_key);
    let actor_acc = env.get_account(&act_pda).expect("ActorAccount must exist");
    let actor = deserialize_account::<ActorAccount>(&actor_acc.data);
    assert_eq!(actor.actor_key, actor_key);
    assert_eq!(actor.creator, creator.pubkey().to_bytes());
    assert_eq!(actor.latest_version_key, version_key);
    assert_eq!(actor.version_count, 1);
    assert_eq!(actor.status, 0);

    let (ver_pda, _) = actor_version_pda(&version_key);
    let ver_acc = env
        .get_account(&ver_pda)
        .expect("ActorVersionAccount must exist");
    let ver = deserialize_account::<ActorVersionAccount>(&ver_acc.data);
    assert_eq!(ver.version_key, version_key);
    assert_eq!(ver.actor_pda, act_pda.to_bytes());
    assert_eq!(ver.creator_pay_to, creator.pubkey().to_bytes());
    assert_eq!(ver.image_digest, params.image_digest);
    assert_eq!(ver.commit_sha, params.commit_sha);
    assert_eq!(ver.manifest_hash, params.manifest_hash);
    assert_eq!(ver.pricing_flags, params.pricing_flags);
    assert_eq!(ver.pay_per_run_atomic, params.pay_per_run_atomic);
    assert_eq!(ver.pay_per_result_atomic, params.pay_per_result_atomic);
    assert_eq!(ver.max_items_cap, params.max_items_cap);
    assert_eq!(ver.egress_mode, params.egress_mode);
    assert!(ver.active);
    assert_eq!(ver.schema_uri, params.schema_uri);

    let ata_acc = env
        .get_account(&creator_ata)
        .expect("creator USDC ATA must be auto-created");
    assert_eq!(ata_acc.owner, TOKEN_PROGRAM_ID);
    assert_eq!(&ata_acc.data[0..32], &env.usdc_mint.to_bytes());
    assert_eq!(&ata_acc.data[32..64], &creator.pubkey().to_bytes());
}

#[test]
fn test_register_second_version_reuses_existing_ata_and_increments_version_count() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let registrar = env.registrar.insecure_clone();

    let actor_key = sha256_bytes(b"provider-a/multi-ver");
    let v1 = sha256_bytes(b"provider-a/multi-ver@1.0.0");
    let v2 = sha256_bytes(b"provider-a/multi-ver@1.1.0");

    let params1 = sample_params(actor_key, v1, 1_900_000_000);
    env.register_actor_version(&creator, &registrar, &params1)
        .expect("register v1");

    let mut params2 = sample_params(actor_key, v2, 1_900_000_000);
    params2.pay_per_run_atomic = 2_000_000;
    params2.schema_uri =
        "https://staging.facet-solana.briandev.space/v1/actors/demo/1.1.0/schema".to_string();
    env.register_actor_version(&creator, &registrar, &params2)
        .expect("register v2 must reuse existing ATA");

    let (act_pda, _) = actor_pda(&actor_key);
    let actor = deserialize_account::<ActorAccount>(&env.get_account(&act_pda).unwrap().data);
    assert_eq!(actor.version_count, 2);
    assert_eq!(actor.latest_version_key, v2);

    let (ver2_pda, _) = actor_version_pda(&v2);
    let ver2 =
        deserialize_account::<ActorVersionAccount>(&env.get_account(&ver2_pda).unwrap().data);
    assert_eq!(ver2.version_key, v2);
    assert_eq!(ver2.pay_per_run_atomic, 2_000_000);
}

#[test]
fn test_register_rejects_different_creator_for_existing_actor() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let attacker = new_funded_creator(&mut env);
    let registrar = env.registrar.insecure_clone();

    let actor_key = sha256_bytes(b"provider-a/owned-actor");
    let v1 = sha256_bytes(b"provider-a/owned-actor@1.0.0");
    let v2 = sha256_bytes(b"provider-a/owned-actor@2.0.0");

    env.register_actor_version(
        &creator,
        &registrar,
        &sample_params(actor_key, v1, 1_900_000_000),
    )
    .expect("creator registers v1");

    let res = env.register_actor_version(
        &attacker,
        &registrar,
        &sample_params(actor_key, v2, 1_900_000_000),
    );
    assert_custom_error(res, FacetErrorCode::ActorOwnerMismatch as u32);
}

#[test]
fn test_register_rejects_expired_attestation_and_wrong_registrar() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let registrar = env.registrar.insecure_clone();
    let fake_registrar = Keypair::new();

    let actor_key = sha256_bytes(b"provider-a/expiry-check");
    let v1 = sha256_bytes(b"provider-a/expiry-check@1.0.0");

    // Default LiteSVM clock unix_timestamp is 0, so negative expires_at is expired.
    let expired_params = sample_params(actor_key, v1, -10);
    let res = env.register_actor_version(&creator, &registrar, &expired_params);
    assert_custom_error(res, FacetErrorCode::AttestationExpired as u32);

    // Non-registrar signer must fail with InvalidEd25519Signer.
    let valid_params = sample_params(actor_key, v1, 1_900_000_000);
    let res = env.register_actor_version(&creator, &fake_registrar, &valid_params);
    assert_custom_error(res, FacetErrorCode::InvalidEd25519Signer as u32);
}

#[test]
fn test_register_rejects_duplicate_version_key_and_invalid_pricing() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let registrar = env.registrar.insecure_clone();

    let actor_key = sha256_bytes(b"provider-a/validation-actor");
    let v1 = sha256_bytes(b"provider-a/validation-actor@1.0.0");
    let params = sample_params(actor_key, v1, 1_900_000_000);

    env.register_actor_version(&creator, &registrar, &params)
        .expect("initial registration succeeds");

    // Duplicate version_key fails (already in use).
    let dup = env.register_actor_version(&creator, &registrar, &params);
    assert!(dup.is_err(), "duplicate version_key must fail");

    // pricing_flags == 0
    let mut p = sample_params(actor_key, sha256_bytes(b"val@0"), 1_900_000_000);
    p.pricing_flags = 0;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidPricingFlags as u32,
    );

    // unknown pricing_flags bit
    let mut p = sample_params(actor_key, sha256_bytes(b"val@unknown"), 1_900_000_000);
    p.pricing_flags = 0b0000_0100;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidPricingFlags as u32,
    );

    // bit 0 set with pay_per_run_atomic == 0
    let mut p = sample_params(actor_key, sha256_bytes(b"val@ppr0"), 1_900_000_000);
    p.pricing_flags = 0b01;
    p.pay_per_run_atomic = 0;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidPrice as u32,
    );

    // bit 1 set with pay_per_result_atomic == 0
    let mut p = sample_params(actor_key, sha256_bytes(b"val@ppres0"), 1_900_000_000);
    p.pricing_flags = 0b10;
    p.pay_per_result_atomic = 0;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidPrice as u32,
    );

    // bit 1 set with max_items_cap == 0
    let mut p = sample_params(actor_key, sha256_bytes(b"val@cap0"), 1_900_000_000);
    p.pricing_flags = 0b10;
    p.max_items_cap = 0;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidMaxItemsCap as u32,
    );

    // bit 1 set with max_items_cap > 1000
    let mut p = sample_params(actor_key, sha256_bytes(b"val@cap1001"), 1_900_000_000);
    p.pricing_flags = 0b10;
    p.max_items_cap = 1001;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidMaxItemsCap as u32,
    );

    // schema_uri.len() > 160
    let mut p = sample_params(actor_key, sha256_bytes(b"val@uri161"), 1_900_000_000);
    p.schema_uri = "a".repeat(161);
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidSchemaUri as u32,
    );

    // egress_mode > 1
    let mut p = sample_params(actor_key, sha256_bytes(b"val@egress2"), 1_900_000_000);
    p.egress_mode = 2;
    assert_custom_error(
        env.register_actor_version(&creator, &registrar, &p),
        FacetErrorCode::InvalidEgressMode as u32,
    );
}

#[test]
fn test_actor_version_memcmp_byte_offsets() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let registrar = env.registrar.insecure_clone();

    let actor_key = sha256_bytes(b"provider-a/memcmp-actor");
    let version_key = sha256_bytes(b"provider-a/memcmp-actor@1.0.0");
    let params = sample_params(actor_key, version_key, 1_900_000_000);

    env.register_actor_version(&creator, &registrar, &params)
        .expect("register actor version");

    let (act_pda, _) = actor_pda(&actor_key);
    let (ver_pda, _) = actor_version_pda(&version_key);
    let data = env.get_account(&ver_pda).unwrap().data;

    assert_eq!(&data[8..40], &version_key);
    assert_eq!(&data[40..72], &act_pda.to_bytes());
    assert_eq!(&data[72..104], &creator.pubkey().to_bytes());
    assert_eq!(&data[104..136], &params.image_digest);
    assert_eq!(&data[136..156], &params.commit_sha);
    assert_eq!(&data[156..188], &params.manifest_hash);
    assert_eq!(data[188], params.pricing_flags);
    assert_eq!(&data[189..197], &params.pay_per_run_atomic.to_le_bytes());
    assert_eq!(&data[197..205], &params.pay_per_result_atomic.to_le_bytes());
    assert_eq!(&data[205..207], &params.max_items_cap.to_le_bytes());
    assert_eq!(data[207], params.egress_mode);
    assert_eq!(data[208], 1); // active == true
}

#[test]
fn test_deactivate_actor_version_permissions() {
    let mut env = setup_env();
    let creator = new_funded_creator(&mut env);
    let random_caller = new_funded_creator(&mut env);
    let registrar = env.registrar.insecure_clone();
    let admin = env.admin.insecure_clone();

    let actor_key = sha256_bytes(b"provider-a/deact-actor");
    let v1 = sha256_bytes(b"provider-a/deact-actor@1.0.0");
    let v2 = sha256_bytes(b"provider-a/deact-actor@2.0.0");
    let v3 = sha256_bytes(b"provider-a/deact-actor@3.0.0");

    for vk in [v1, v2, v3] {
        env.register_actor_version(&creator, &registrar, &sample_params(actor_key, vk, 1_900_000_000))
            .expect("register version");
    }

    // Random caller rejected.
    let res = env.deactivate_actor_version(&random_caller, &v1);
    assert_custom_error(res, FacetErrorCode::Unauthorized as u32);

    // Creator can deactivate v1.
    env.deactivate_actor_version(&creator, &v1)
        .expect("creator deactivates v1");
    let v1_data = env.get_account(&actor_version_pda(&v1).0).unwrap().data;
    assert_eq!(v1_data[208], 0);

    // Admin can deactivate v2.
    env.deactivate_actor_version(&admin, &v2)
        .expect("admin deactivates v2");
    let v2_data = env.get_account(&actor_version_pda(&v2).0).unwrap().data;
    assert_eq!(v2_data[208], 0);

    // Registrar can deactivate v3.
    env.deactivate_actor_version(&registrar, &v3)
        .expect("registrar deactivates v3");
    let v3_data = env.get_account(&actor_version_pda(&v3).0).unwrap().data;
    assert_eq!(v3_data[208], 0);
}
