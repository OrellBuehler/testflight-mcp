use std::collections::HashMap;

use testflight_mcp::config::Config;

fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |name| map.get(name).cloned()
}

const REQUIRED: [(&str, &str); 3] = [
    ("ASC_KEY_ID", "KEY123"),
    ("ASC_ISSUER_ID", "ISSUER-1"),
    ("ASC_PRIVATE_KEY_PATH", "/tmp/AuthKey.p8"),
];

fn with(extra: &[(&str, &str)]) -> Result<Config, &'static str> {
    let mut vars = REQUIRED.to_vec();
    vars.extend_from_slice(extra);
    Config::from_lookup(lookup(&vars))
}

#[test]
fn reads_the_app_store_connect_credentials() {
    let config = Config::from_lookup(lookup(&[
        ("ASC_KEY_ID", "KEY123"),
        ("ASC_ISSUER_ID", "ISSUER-1"),
        (
            "ASC_PRIVATE_KEY",
            "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----",
        ),
        ("ASC_VENDOR_NUMBER", "80001234"),
    ]))
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(config.key_id, "KEY123");
    assert_eq!(config.issuer_id, "ISSUER-1");
    assert_eq!(config.vendor_number.as_deref(), Some("80001234"));
    assert!(config.private_key.is_some());
}

#[test]
fn accepts_a_private_key_path_instead_of_an_inline_key() {
    let config = Config::from_lookup(lookup(&[
        ("ASC_KEY_ID", "KEY123"),
        ("ASC_ISSUER_ID", "ISSUER-1"),
        ("ASC_PRIVATE_KEY", ""),
        ("ASC_PRIVATE_KEY_PATH", "/tmp/AuthKey.p8"),
    ]))
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(config.private_key, None);
    assert_eq!(config.private_key_path.as_deref(), Some("/tmp/AuthKey.p8"));
    assert_eq!(config.vendor_number, None);
    assert!(!config.allow_writes);
    assert_eq!(config.upload_dir, None);
    assert_eq!(config.download_dir, None);
}

#[test]
fn enables_writes_only_for_true_or_1() {
    for (value, expected) in [
        ("true", true),
        ("TRUE", true),
        ("1", true),
        (" 1 ", true),
        ("", false),
        ("0", false),
        ("false", false),
        ("yes", false),
    ] {
        let config = with(&[("ASC_ALLOW_WRITES", value)]).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(config.allow_writes, expected, "{value:?}");
    }
}

#[test]
fn reads_and_trims_the_upload_and_download_dirs() {
    let config = with(&[
        ("ASC_UPLOAD_DIR", " /srv/screenshots "),
        ("ASC_DOWNLOAD_DIR", " /srv/profiles "),
    ])
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(config.upload_dir.as_deref(), Some("/srv/screenshots"));
    assert_eq!(config.download_dir.as_deref(), Some("/srv/profiles"));
    let config = with(&[("ASC_DOWNLOAD_DIR", "  ")]).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(config.download_dir, None);
}

#[test]
fn trims_the_key_id_and_issuer() {
    let config = Config::from_lookup(lookup(&[
        ("ASC_KEY_ID", "  KEY123\n"),
        ("ASC_ISSUER_ID", " ISSUER-1 "),
        ("ASC_PRIVATE_KEY_PATH", " /tmp/AuthKey.p8 "),
    ]))
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(config.key_id, "KEY123");
    assert_eq!(config.issuer_id, "ISSUER-1");
    assert_eq!(config.private_key_path.as_deref(), Some("/tmp/AuthKey.p8"));
}

const MISSING: &str = "ASC_KEY_ID, ASC_ISSUER_ID and one of ASC_PRIVATE_KEY / ASC_PRIVATE_KEY_PATH are required. Create an App Store Connect API key under Users and Access > Integrations > App Store Connect API.";

#[test]
fn fails_when_required_env_vars_are_missing() {
    assert_eq!(Config::from_lookup(lookup(&[])).err(), Some(MISSING));
    assert_eq!(
        Config::from_lookup(lookup(&[
            ("ASC_KEY_ID", ""),
            ("ASC_ISSUER_ID", ""),
            ("ASC_PRIVATE_KEY", ""),
            ("ASC_PRIVATE_KEY_PATH", ""),
        ]))
        .err(),
        Some(MISSING)
    );
}

#[test]
fn fails_when_a_private_key_is_missing_even_if_key_id_and_issuer_are_present() {
    let result = Config::from_lookup(lookup(&[
        ("ASC_KEY_ID", "KEY123"),
        ("ASC_ISSUER_ID", "ISSUER-1"),
        ("ASC_PRIVATE_KEY", ""),
        ("ASC_PRIVATE_KEY_PATH", ""),
    ]));
    assert_eq!(result.err(), Some(MISSING));
}

#[test]
fn fails_when_key_id_or_issuer_is_blank() {
    for (key, issuer) in [("  ", "I"), ("K", "")] {
        let result = Config::from_lookup(lookup(&[
            ("ASC_KEY_ID", key),
            ("ASC_ISSUER_ID", issuer),
            ("ASC_PRIVATE_KEY_PATH", "/tmp/k.p8"),
        ]));
        assert_eq!(result.err(), Some(MISSING));
    }
}
