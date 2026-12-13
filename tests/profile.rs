mod profile_fixture;

use profile_fixture::{
    FIXTURE_CERTIFICATE_SERIAL, ProfileOptions, build_profile, profile_xml, wrap_cms,
};
use serde_json::{Value, json};
use testflight_mcp::asc::profile::{Plist, decode_profile, extract_profile_plist, parse_plist};

fn options() -> ProfileOptions {
    ProfileOptions::default()
}

fn contains(value: &Value, expected: &Value) -> bool {
    match (value, expected) {
        (Value::Object(a), Value::Object(e)) => e
            .iter()
            .all(|(k, v)| a.get(k).is_some_and(|actual| contains(actual, v))),
        _ => value == expected,
    }
}

fn assert_contains(value: &Value, expected: Value) {
    assert!(
        contains(value, &expected),
        "{value} does not contain {expected}"
    );
}

fn to_json(xml: &str) -> Value {
    parse_plist(xml).unwrap_or(Plist::Bool(false)).to_json()
}

#[test]
fn extracts_the_embedded_plist_from_cms_wrapped_bytes() {
    let xml = profile_xml(&options());
    assert_eq!(extract_profile_plist(&wrap_cms(&xml)), Ok(xml));
}

#[test]
fn rejects_content_without_a_property_list() {
    let err = extract_profile_plist(&[0x30, 0x03, 1, 2, 3]).unwrap_err();
    assert!(err.contains("no property list"));
    assert!(decode_profile("").unwrap_err().contains("empty"));
}

#[test]
fn decodes_metadata_entitlements_and_certificates() {
    let decoded = decode_profile(&build_profile(&options())).unwrap();
    assert_contains(
        &decoded,
        json!({
            "name": "Acme App Store",
            "uuid": "00000000-0000-0000-0000-000000000001",
            "appIdName": "Acme & Co App",
            "teamName": "Example Team",
            "teamIdentifier": ["TEAM000000"],
            "platform": ["iOS"],
            "creationDate": "2026-01-01T00:00:00Z",
            "expirationDate": "2027-01-01T00:00:00Z",
            "provisionedDevices": null
        }),
    );
    assert_contains(
        &decoded["entitlements"],
        json!({
            "application-identifier": "TEAM000000.com.acme.app",
            "aps-environment": "production",
            "get-task-allow": false,
            "keychain-access-groups": [],
            "com.apple.developer.icloud-container-identifiers": ["iCloud.com.acme.app"]
        }),
    );
    let certificates = decoded["developerCertificates"].as_array().unwrap();
    assert_eq!(certificates.len(), 1);
    assert_contains(
        &certificates[0],
        json!({
            "serialNumber": FIXTURE_CERTIFICATE_SERIAL,
            "commonName": "Test Distribution: Example (TEAM000000)",
            "validTo": "2036-11-18T16:15:07.000Z",
            "sha1": "404E3103BB87A9F1EB04C267A4B1CC78FF50FF73",
            "sha256": "D471B2EA25FF03114DE63DA4EAB98C65FE91B8A49EBF6D959C9AECB89E6CE506"
        }),
    );
    let sha1 = certificates[0]["sha1"].as_str().unwrap();
    assert!(
        sha1.len() == 40
            && sha1
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
    );
    let sha256 = certificates[0]["sha256"].as_str().unwrap();
    assert!(
        sha256.len() == 64
            && sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
    );
}

#[test]
fn infers_the_profile_type_from_devices_and_get_task_allow() {
    let inferred = |o: ProfileOptions| {
        decode_profile(&build_profile(&o)).unwrap()["inferredType"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(inferred(options()).starts_with("app-store"));
    assert_eq!(
        inferred(ProfileOptions {
            devices: Some(vec!["U1"]),
            task_allow: true,
            ..options()
        }),
        "development"
    );
    assert_eq!(
        inferred(ProfileOptions {
            devices: Some(vec!["U1", "U2"]),
            ..options()
        }),
        "ad-hoc"
    );
    assert!(
        inferred(ProfileOptions {
            all_devices: true,
            ..options()
        })
        .starts_with("enterprise")
    );
    let decoded = decode_profile(&build_profile(&ProfileOptions {
        devices: Some(vec!["U1", "U2"]),
        ..options()
    }))
    .unwrap();
    assert_eq!(
        decoded["provisionedDevices"],
        json!({ "count": 2, "udids": ["U1", "U2"] })
    );
}

#[test]
fn shows_a_missing_icloud_container_as_an_absent_entitlement() {
    let decoded = decode_profile(&build_profile(&ProfileOptions {
        no_icloud: true,
        ..options()
    }))
    .unwrap();
    assert!(
        decoded["entitlements"]
            .get("com.apple.developer.icloud-container-identifiers")
            .is_none()
    );
}

#[test]
fn keeps_a_fingerprint_for_certificates_it_cannot_parse() {
    let decoded = decode_profile(&build_profile(&ProfileOptions {
        certificates: Some(vec!["AAECAw=="]),
        ..options()
    }))
    .unwrap();
    assert_eq!(
        decoded["developerCertificates"],
        json!([{ "sha256": "054EDEC1D0211F624FED0CBCA9D4F9400B0E491C43742AF2C5B0ABEBF0C990D8" }])
    );
}

#[test]
fn parses_scalars_entities_nesting_and_empty_elements() {
    let value = to_json(
        r#"<?xml version="1.0"?><plist version="1.0"><dict>
      <key>a&amp;b</key><string>x &lt;y&gt; &#65;&#x42;</string>
      <key>n</key><integer>-3</integer>
      <key>r</key><real>1.5</real>
      <key>t</key><true/><key>f</key><false/>
      <key>e</key><string></string><key>d</key><dict/><key>l</key><array/>
      <key>nested</key><dict><key>k</key><array><integer>1</integer><string>two</string></array></dict>
    </dict></plist>"#,
    );
    assert_eq!(
        value,
        json!({
            "a&b": "x <y> AB",
            "n": -3,
            "r": 1.5,
            "t": true,
            "f": false,
            "e": "",
            "d": {},
            "l": [],
            "nested": { "k": [1, "two"] }
        })
    );
}

#[test]
fn rejects_malformed_input() {
    assert!(parse_plist("<dict></dict>").is_err());
    assert!(
        parse_plist("<plist><dict><string>x</string></dict></plist>")
            .unwrap_err()
            .contains("key")
    );
    assert!(
        parse_plist("<plist><bogus>1</bogus></plist>")
            .unwrap_err()
            .contains("unsupported")
    );
}

#[test]
fn decodes_base64_like_node() {
    use testflight_mcp::asc::profile::decode_base64;
    assert_eq!(decode_base64("AAEC AwQ="), [0, 1, 2, 3, 4]);
    assert_eq!(decode_base64("AAECAwQ"), [0, 1, 2, 3, 4]);
    assert_eq!(decode_base64("-_-_"), decode_base64("+/+/"));
    assert_eq!(decode_base64("QQ==QQ=="), b"A");
    assert!(decode_base64("!!!").is_empty());
}

#[test]
fn reports_invalid_code_points_and_stray_markup() {
    assert_eq!(
        parse_plist("<plist><dict><key>a</key><string>&#1114112;</string></dict></plist>"),
        Err("Invalid code point 1114112".to_string())
    );
    assert_eq!(
        parse_plist("<plist><dict><!-- c --><key>a</key><string>b</string></dict></plist>"),
        Err("expected <key> in dict".to_string())
    );
    assert_eq!(
        parse_plist("<plist><dict><key>a</key><integer/></dict></plist>"),
        Err("unsupported element <integer/>".to_string())
    );
}

#[test]
fn keeps_numbers_like_javascript() {
    let value = to_json(
        "<plist><dict><key>a</key><integer>12abc</integer><key>b</key><real>1e3</real><key>c</key><integer>x</integer></dict></plist>",
    );
    assert_eq!(value, json!({ "a": 12, "b": 1000, "c": null }));
}
