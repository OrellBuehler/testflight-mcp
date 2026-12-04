mod common;
mod profile_fixture;

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use common::{Harness, Request, is_error, payload, setup, setup_with, text};
use profile_fixture::{ProfileOptions, build_profile};
use serde_json::{Value, json};
use tempfile::TempDir;
use testflight_mcp::tools::provisioning;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const READ_TOOLS: [&str; 7] = [
    "list_devices",
    "list_certificates",
    "list_profiles",
    "list_bundle_ids",
    "get_bundle_id",
    "get_certificate",
    "get_profile",
];

const WRITE_TOOLS: [&str; 12] = [
    "register_bundle_id",
    "update_bundle_id",
    "delete_bundle_id",
    "enable_capability",
    "update_capability",
    "disable_capability",
    "create_certificate",
    "create_profile",
    "delete_profile",
    "download_profile",
    "register_device",
    "update_device",
];

async fn read_only() -> Harness {
    setup(provisioning::register).await
}

async fn writes(download_dir: Option<&Path>) -> Harness {
    let dir = download_dir.map(|d| d.to_string_lossy().into_owned());
    setup_with(provisioning::register, move |ctx| {
        ctx.allow_writes = true;
        ctx.download_dir = dir;
    })
    .await
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    let template = if status == 204 {
        ResponseTemplate::new(204)
    } else {
        ResponseTemplate::new(status).set_body_json(body)
    };
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(template)
        .mount(&h.server)
        .await;
}

async fn mock_text(h: &Harness, verb: &str, route: &str, status: u16, body: &str) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&h.server)
        .await;
}

fn body_of(request: &Request) -> Value {
    serde_json::from_str(&request.body).unwrap_or(Value::Null)
}

fn profile_response(content: &str) -> Value {
    json!({
        "data": {
            "type": "profiles",
            "id": "PR1",
            "attributes": {
                "name": "Acme App Store",
                "profileType": "IOS_APP_STORE",
                "uuid": "00000000-0000-0000-0000-000000000001",
                "profileContent": content
            }
        }
    })
}

fn empty() -> ProfileOptions {
    ProfileOptions::default()
}

#[tokio::test]
async fn list_devices_filters_by_platform_and_status() {
    let h = read_only().await;
    h.mock_get("/v1/devices", json!({ "data": [] })).await;
    h.call(
        "list_devices",
        json!({ "platform": "IOS", "status": "ENABLED" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/devices");
    assert_eq!(requests[0].param("filter[platform]"), Some("IOS"));
    assert_eq!(requests[0].param("filter[status]"), Some("ENABLED"));
}

#[tokio::test]
async fn list_certificates_filters_by_certificate_type() {
    let h = read_only().await;
    h.mock_get("/v1/certificates", json!({ "data": [] })).await;
    h.call(
        "list_certificates",
        json!({ "certificate_type": "IOS_DISTRIBUTION" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/certificates");
    assert_eq!(
        requests[0].param("filter[certificateType]"),
        Some("IOS_DISTRIBUTION")
    );
}

#[tokio::test]
async fn list_profiles_includes_and_resolves_the_bundle_id() {
    let h = read_only().await;
    h.mock_get(
        "/v1/profiles",
        json!({
            "data": [{
                "type": "profiles",
                "id": "pr1",
                "attributes": { "name": "Acme Dist" },
                "relationships": { "bundleId": { "data": { "type": "bundleIds", "id": "bid1" } } }
            }],
            "included": [{ "type": "bundleIds", "id": "bid1", "attributes": { "identifier": "com.acme.app" } }]
        }),
    )
    .await;
    let res = h.call("list_profiles", json!({})).await;
    assert_eq!(h.requests().await[0].param("include"), Some("bundleId"));
    assert_eq!(
        payload(&res)["profiles"][0]["bundleId"]["identifier"],
        "com.acme.app"
    );
}

#[tokio::test]
async fn list_bundle_ids_filters_by_identifier() {
    let h = read_only().await;
    h.mock_get("/v1/bundleIds", json!({ "data": [] })).await;
    h.call("list_bundle_ids", json!({ "identifier": "com.acme.app" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/bundleIds");
    assert_eq!(
        requests[0].param("filter[identifier]"),
        Some("com.acme.app")
    );
}

#[tokio::test]
async fn list_profiles_filters_by_profile_type() {
    let h = read_only().await;
    h.mock_get("/v1/profiles", json!({ "data": [] })).await;
    h.call("list_profiles", json!({ "profile_type": "IOS_APP_STORE" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].param("filter[profileType]"),
        Some("IOS_APP_STORE")
    );
    assert!(
        !requests[0]
            .param("fields[profiles]")
            .unwrap_or_default()
            .contains("profileContent")
    );
}

#[tokio::test]
async fn list_certificates_asks_for_the_type_and_activation_state() {
    let h = read_only().await;
    h.mock_get("/v1/certificates", json!({ "data": [] })).await;
    h.call("list_certificates", json!({})).await;
    let requests = h.requests().await;
    let fields = requests[0]
        .param("fields[certificates]")
        .unwrap_or_default();
    assert!(fields.contains("certificateType"));
    assert!(fields.contains("activated"));
    assert!(!fields.contains("certificateContent"));
}

#[tokio::test]
async fn registers_only_read_tools_unless_writes_are_allowed() {
    assert_eq!(read_only().await.registry.names(), READ_TOOLS);
    let all = writes(None).await.registry.names();
    assert_eq!(all[..7], READ_TOOLS);
    assert_eq!(all[7..], WRITE_TOOLS);
}

#[tokio::test]
async fn get_bundle_id_looks_up_an_exact_identifier_and_lists_capabilities_and_profiles() {
    let h = read_only().await;
    h.mock_get(
        "/v1/bundleIds",
        json!({ "data": [
            { "type": "bundleIds", "id": "B2", "attributes": { "identifier": "com.acme.app.extension" } },
            { "type": "bundleIds", "id": "B1", "attributes": { "identifier": "com.acme.app" } }
        ] }),
    )
    .await;
    h.mock_get(
        "/v1/bundleIds/B1/bundleIdCapabilities",
        json!({ "data": [{ "type": "bundleIdCapabilities", "id": "B1_ICLOUD", "attributes": { "capabilityType": "ICLOUD" } }] }),
    )
    .await;
    h.mock_get(
        "/v1/bundleIds/B1/profiles",
        json!({ "data": [{ "type": "profiles", "id": "PR1", "attributes": { "profileType": "IOS_APP_STORE" } }] }),
    )
    .await;
    let res = h
        .call("get_bundle_id", json!({ "identifier": "com.acme.app" }))
        .await;
    let out = payload(&res);
    assert_eq!(out["bundleId"]["id"], "B1");
    assert_eq!(out["capabilities"][0]["capabilityType"], "ICLOUD");
    assert_eq!(out["profiles"][0]["profileType"], "IOS_APP_STORE");
    let paths: Vec<String> = h.requests().await.into_iter().map(|r| r.path).collect();
    assert!(paths.contains(&"/v1/bundleIds/B1/bundleIdCapabilities".to_string()));
    assert!(paths.contains(&"/v1/bundleIds/B1/profiles".to_string()));
}

#[tokio::test]
async fn get_bundle_id_reports_an_unknown_identifier_and_requires_an_argument() {
    let h = read_only().await;
    h.mock_get("/v1/bundleIds", json!({ "data": [] })).await;
    let missing = h
        .call("get_bundle_id", json!({ "identifier": "com.acme.none" }))
        .await;
    assert!(is_error(&missing));
    assert_eq!(
        text(&missing),
        "No bundle ID with identifier com.acme.none found."
    );
    let none = h.call("get_bundle_id", json!({})).await;
    assert!(is_error(&none));
    assert_eq!(text(&none), "Pass either bundle_id_id or identifier.");
}

#[tokio::test]
async fn get_bundle_id_by_id_fetches_the_bundle_id_directly() {
    let h = read_only().await;
    h.mock_get(
        "/v1/bundleIds/B1",
        json!({ "data": { "type": "bundleIds", "id": "B1", "attributes": { "identifier": "com.acme.app" } } }),
    )
    .await;
    h.mock_get(
        "/v1/bundleIds/B1/bundleIdCapabilities",
        json!({ "data": [] }),
    )
    .await;
    h.mock_get("/v1/bundleIds/B1/profiles", json!({ "data": [] }))
        .await;
    let res = h
        .call("get_bundle_id", json!({ "bundle_id_id": "B1" }))
        .await;
    assert_eq!(payload(&res)["bundleId"]["identifier"], "com.acme.app");
}

#[tokio::test]
async fn get_certificate_only_requests_the_content_when_asked() {
    let h = read_only().await;
    h.mock_get(
        "/v1/certificates/C1",
        json!({ "data": { "type": "certificates", "id": "C1", "attributes": {} } }),
    )
    .await;
    h.call("get_certificate", json!({ "certificate_id": "C1" }))
        .await;
    h.call(
        "get_certificate",
        json!({ "certificate_id": "C1", "include_content": true }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/certificates/C1");
    assert!(
        !requests[0]
            .param("fields[certificates]")
            .unwrap_or_default()
            .contains("certificateContent")
    );
    assert!(
        requests[1]
            .param("fields[certificates]")
            .unwrap_or_default()
            .contains("certificateContent")
    );
}

#[tokio::test]
async fn get_profile_combines_metadata_certificates_devices_and_the_decoded_entitlements() {
    let h = read_only().await;
    let content = build_profile(&ProfileOptions {
        devices: Some(vec!["00000000-0000000000000001"]),
        task_allow: true,
        ..empty()
    });
    h.mock_get(
        "/v1/profiles/PR1",
        json!({
            "data": {
                "type": "profiles",
                "id": "PR1",
                "attributes": { "name": "Acme Dev", "profileType": "IOS_APP_DEVELOPMENT", "profileContent": content },
                "relationships": { "bundleId": { "data": { "type": "bundleIds", "id": "B1" } } }
            },
            "included": [{ "type": "bundleIds", "id": "B1", "attributes": { "identifier": "com.acme.app" } }]
        }),
    )
    .await;
    h.mock_get(
        "/v1/profiles/PR1/devices",
        json!({ "data": [{ "type": "devices", "id": "D1", "attributes": { "name": "Test Phone" } }] }),
    )
    .await;
    h.mock_get(
        "/v1/profiles/PR1/certificates",
        json!({ "data": [{ "type": "certificates", "id": "C1", "attributes": { "certificateType": "IOS_DEVELOPMENT" } }] }),
    )
    .await;
    let res = h.call("get_profile", json!({ "profile_id": "PR1" })).await;
    let out = payload(&res);
    assert_eq!(out["profile"]["profileType"], "IOS_APP_DEVELOPMENT");
    assert!(out["profile"].get("profileContent").is_none());
    assert_eq!(out["profile"]["bundleId"]["identifier"], "com.acme.app");
    assert_eq!(out["certificates"][0]["certificateType"], "IOS_DEVELOPMENT");
    assert_eq!(out["devices"]["count"], 1);
    assert_eq!(out["decoded"]["inferredType"], "development");
    assert_eq!(out["decoded"]["entitlements"]["get-task-allow"], true);
    assert_eq!(
        out["decoded"]["entitlements"]["com.apple.developer.icloud-container-identifiers"],
        json!(["iCloud.com.acme.app"])
    );
    assert!(!text(&res).contains(&content));
}

#[tokio::test]
async fn get_profile_still_returns_the_api_data_when_the_content_cannot_be_decoded() {
    let h = read_only().await;
    let junk = base64::engine::general_purpose::STANDARD.encode("not a profile");
    h.mock_get("/v1/profiles/PR1", profile_response(&junk))
        .await;
    h.mock_get("/v1/profiles/PR1/devices", json!({ "data": [] }))
        .await;
    h.mock_get("/v1/profiles/PR1/certificates", json!({ "data": [] }))
        .await;
    let res = h.call("get_profile", json!({ "profile_id": "PR1" })).await;
    let out = payload(&res);
    assert_eq!(out["profile"]["name"], "Acme App Store");
    assert!(out["decoded"].is_null());
    assert!(
        out["decodeError"]
            .as_str()
            .unwrap_or_default()
            .contains("no property list")
    );
}

#[tokio::test]
async fn register_bundle_id_posts_the_identifier_name_and_platform() {
    let h = writes(None).await;
    mock(
        &h,
        "POST",
        "/v1/bundleIds",
        200,
        json!({ "data": { "type": "bundleIds", "id": "B1", "attributes": {} } }),
    )
    .await;
    h.call(
        "register_bundle_id",
        json!({ "identifier": "com.acme.app", "name": "Acme", "platform": "IOS" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/bundleIds");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "bundleIds", "attributes": { "identifier": "com.acme.app", "name": "Acme", "platform": "IOS" } } })
    );
}

#[tokio::test]
async fn update_bundle_id_renames_and_delete_bundle_id_deletes() {
    let h = writes(None).await;
    mock(
        &h,
        "PATCH",
        "/v1/bundleIds/B1",
        200,
        json!({ "data": { "type": "bundleIds", "id": "B1", "attributes": {} } }),
    )
    .await;
    mock(&h, "DELETE", "/v1/bundleIds/B1", 204, Value::Null).await;
    h.call(
        "update_bundle_id",
        json!({ "bundle_id_id": "B1", "name": "New" }),
    )
    .await;
    let res = h
        .call("delete_bundle_id", json!({ "bundle_id_id": "B1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/v1/bundleIds/B1");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "bundleIds", "id": "B1", "attributes": { "name": "New" } } })
    );
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/v1/bundleIds/B1");
    assert_eq!(payload(&res), json!({ "deleted": "B1" }));
}

#[tokio::test]
async fn enable_capability_posts_the_type_settings_and_bundle_id_relationship() {
    let h = writes(None).await;
    mock(
        &h,
        "POST",
        "/v1/bundleIdCapabilities",
        200,
        json!({ "data": { "type": "bundleIdCapabilities", "id": "B1_ICLOUD", "attributes": {} } }),
    )
    .await;
    let settings =
        json!([{ "key": "ICLOUD_VERSION", "options": [{ "key": "XCODE_6", "enabled": true }] }]);
    h.call(
        "enable_capability",
        json!({ "bundle_id_id": "B1", "capability_type": "ICLOUD", "settings": settings }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/bundleIdCapabilities");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": {
            "type": "bundleIdCapabilities",
            "attributes": { "capabilityType": "ICLOUD", "settings": settings },
            "relationships": { "bundleId": { "data": { "type": "bundleIds", "id": "B1" } } }
        } })
    );
}

#[tokio::test]
async fn enable_capability_omits_settings_when_none_are_given() {
    let h = writes(None).await;
    mock(
        &h,
        "POST",
        "/v1/bundleIdCapabilities",
        200,
        json!({ "data": { "type": "bundleIdCapabilities", "id": "x", "attributes": {} } }),
    )
    .await;
    h.call(
        "enable_capability",
        json!({ "bundle_id_id": "B1", "capability_type": "PUSH_NOTIFICATIONS" }),
    )
    .await;
    assert_eq!(
        body_of(&h.requests().await[0])["data"]["attributes"],
        json!({ "capabilityType": "PUSH_NOTIFICATIONS" })
    );
}

#[tokio::test]
async fn enable_and_update_capability_drop_unknown_setting_keys() {
    let h = writes(None).await;
    mock(
        &h,
        "POST",
        "/v1/bundleIdCapabilities",
        200,
        json!({ "data": { "type": "bundleIdCapabilities", "id": "x", "attributes": {} } }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/bundleIdCapabilities/C1",
        200,
        json!({ "data": { "type": "bundleIdCapabilities", "id": "C1", "attributes": {} } }),
    )
    .await;
    let dirty = json!([{ "options": [{ "enabled": false, "key": "XCODE_6", "extra": 1 }], "key": "ICLOUD_VERSION", "other": "x" }]);
    let clean =
        json!([{ "key": "ICLOUD_VERSION", "options": [{ "key": "XCODE_6", "enabled": false }] }]);
    h.call(
        "enable_capability",
        json!({ "bundle_id_id": "B1", "capability_type": "ICLOUD", "settings": dirty }),
    )
    .await;
    h.call(
        "update_capability",
        json!({ "capability_id": "C1", "settings": dirty }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(
        body_of(&requests[0])["data"]["attributes"]["settings"],
        clean
    );
    assert_eq!(
        body_of(&requests[1])["data"]["attributes"]["settings"],
        clean
    );
}

#[tokio::test]
async fn update_capability_patches_the_settings_and_disable_capability_deletes() {
    let h = writes(None).await;
    mock(
        &h,
        "PATCH",
        "/v1/bundleIdCapabilities/B1_DATA_PROTECTION",
        200,
        json!({ "data": { "type": "bundleIdCapabilities", "id": "c", "attributes": {} } }),
    )
    .await;
    mock(
        &h,
        "DELETE",
        "/v1/bundleIdCapabilities/B1_ICLOUD",
        204,
        Value::Null,
    )
    .await;
    let settings = json!([{ "key": "DATA_PROTECTION_PERMISSION_LEVEL", "options": [{ "key": "COMPLETE_PROTECTION", "enabled": true }] }]);
    h.call(
        "update_capability",
        json!({ "capability_id": "B1_DATA_PROTECTION", "settings": settings }),
    )
    .await;
    h.call(
        "disable_capability",
        json!({ "capability_id": "B1_ICLOUD" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(
        requests[0].path,
        "/v1/bundleIdCapabilities/B1_DATA_PROTECTION"
    );
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "bundleIdCapabilities", "id": "B1_DATA_PROTECTION", "attributes": { "settings": settings } } })
    );
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/v1/bundleIdCapabilities/B1_ICLOUD");
}

#[tokio::test]
async fn create_certificate_posts_the_trimmed_csr_and_certificate_type() {
    let h = writes(None).await;
    mock(&h, "POST", "/v1/certificates", 200, json!({ "data": { "type": "certificates", "id": "C1", "attributes": { "certificateContent": "AAAA" } } })).await;
    let res = h
        .call(
            "create_certificate",
            json!({
                "certificate_type": "IOS_DISTRIBUTION",
                "csr_content": "-----BEGIN CERTIFICATE REQUEST-----\nabc\n-----END CERTIFICATE REQUEST-----\n"
            }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/certificates");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "certificates", "attributes": {
            "certificateType": "IOS_DISTRIBUTION",
            "csrContent": "-----BEGIN CERTIFICATE REQUEST-----\nabc\n-----END CERTIFICATE REQUEST-----"
        } } })
    );
    assert_eq!(payload(&res)["certificateContent"], "AAAA");
}

#[tokio::test]
async fn create_profile_builds_an_app_store_profile_without_devices() {
    let h = writes(None).await;
    mock(
        &h,
        "POST",
        "/v1/profiles",
        200,
        profile_response("SECRETCONTENT"),
    )
    .await;
    let res = h
        .call(
            "create_profile",
            json!({
                "name": "Acme App Store",
                "profile_type": "IOS_APP_STORE",
                "bundle_id_id": "B1",
                "certificate_ids": ["C1"]
            }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/profiles");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": {
            "type": "profiles",
            "attributes": { "name": "Acme App Store", "profileType": "IOS_APP_STORE" },
            "relationships": {
                "bundleId": { "data": { "type": "bundleIds", "id": "B1" } },
                "certificates": { "data": [{ "type": "certificates", "id": "C1" }] }
            }
        } })
    );
    assert!(!text(&res).contains("SECRETCONTENT"));
    assert_eq!(payload(&res)["profileType"], "IOS_APP_STORE");
}

#[tokio::test]
async fn create_profile_includes_devices_for_development_and_ad_hoc_profiles() {
    let h = writes(None).await;
    mock(&h, "POST", "/v1/profiles", 200, profile_response("x")).await;
    for profile_type in ["IOS_APP_DEVELOPMENT", "IOS_APP_ADHOC", "TVOS_APP_ADHOC"] {
        h.call(
            "create_profile",
            json!({
                "name": "n",
                "profile_type": profile_type,
                "bundle_id_id": "B1",
                "certificate_ids": ["C1"],
                "device_ids": ["D1", "D2"]
            }),
        )
        .await;
    }
    let requests = h.requests().await;
    assert_eq!(requests.len(), 3);
    for request in requests {
        assert_eq!(
            body_of(&request)["data"]["relationships"]["devices"]["data"],
            json!([{ "type": "devices", "id": "D1" }, { "type": "devices", "id": "D2" }])
        );
    }
}

#[tokio::test]
async fn create_profile_rejects_a_missing_or_misplaced_device_list_before_calling_apple() {
    let h = writes(None).await;
    let base = |profile_type: &str, devices: Option<Value>| {
        let mut args = json!({
            "name": "n",
            "profile_type": profile_type,
            "bundle_id_id": "B1",
            "certificate_ids": ["C1"]
        });
        if let Some(devices) = devices {
            args["device_ids"] = devices;
        }
        args
    };
    let first = h
        .call("create_profile", base("IOS_APP_DEVELOPMENT", None))
        .await;
    assert!(is_error(&first));
    assert_eq!(
        text(&first),
        "IOS_APP_DEVELOPMENT profiles need device_ids (see list_devices)."
    );
    let second = h
        .call("create_profile", base("IOS_APP_ADHOC", Some(json!([]))))
        .await;
    assert!(is_error(&second));
    let third = h
        .call("create_profile", base("IOS_APP_STORE", Some(json!(["D1"]))))
        .await;
    assert!(is_error(&third));
    assert_eq!(
        text(&third),
        "IOS_APP_STORE profiles do not contain devices; omit device_ids."
    );
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn delete_profile_deletes_by_id() {
    let h = writes(None).await;
    mock(&h, "DELETE", "/v1/profiles/PR1", 204, Value::Null).await;
    h.call("delete_profile", json!({ "profile_id": "PR1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/v1/profiles/PR1");
}

#[tokio::test]
async fn register_device_and_update_device_send_the_documented_attributes() {
    let h = writes(None).await;
    mock(
        &h,
        "POST",
        "/v1/devices",
        200,
        json!({ "data": { "type": "devices", "id": "D1", "attributes": {} } }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/devices/D1",
        200,
        json!({ "data": { "type": "devices", "id": "D1", "attributes": {} } }),
    )
    .await;
    h.call(
        "register_device",
        json!({ "name": "Test Phone", "udid": "0000-TEST", "platform": "IOS" }),
    )
    .await;
    h.call(
        "update_device",
        json!({ "device_id": "D1", "status": "DISABLED" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/devices");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "devices", "attributes": { "name": "Test Phone", "udid": "0000-TEST", "platform": "IOS" } } })
    );
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(requests[1].path, "/v1/devices/D1");
    assert_eq!(
        body_of(&requests[1]),
        json!({ "data": { "type": "devices", "id": "D1", "attributes": { "status": "DISABLED" } } })
    );
    let none = h.call("update_device", json!({ "device_id": "D1" })).await;
    assert!(is_error(&none));
    assert_eq!(text(&none), "Pass name and/or status.");
    assert_eq!(h.requests().await.len(), 2);
}

#[tokio::test]
async fn reports_apple_errors() {
    let h = writes(None).await;
    mock_text(&h, "POST", "/v1/bundleIds", 409, "ENTITY_ERROR").await;
    let res = h
        .call(
            "register_bundle_id",
            json!({ "identifier": "com.acme.app", "name": "Acme", "platform": "IOS" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("409 Conflict: ENTITY_ERROR"));
}

struct Downloads {
    root: TempDir,
    dir: PathBuf,
    profile: String,
    bytes: Vec<u8>,
}

impl Downloads {
    fn new() -> Self {
        let root = TempDir::new().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("allowed");
        fs::create_dir(&dir).unwrap_or_else(|e| panic!("{e}"));
        let profile = build_profile(&empty());
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&profile)
            .unwrap_or_default();
        Downloads {
            root,
            dir,
            profile,
            bytes,
        }
    }

    async fn harness(&self) -> Harness {
        let h = writes(Some(&self.dir)).await;
        h.mock_get("/v1/profiles/PR1", profile_response(&self.profile))
            .await;
        h
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

fn args(extra: Value) -> Value {
    let mut base = json!({ "profile_id": "PR1" });
    if let (Some(target), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    base
}

#[tokio::test]
async fn download_profile_requires_a_destination() {
    let d = Downloads::new();
    let h = d.harness().await;
    let res = h.call("download_profile", args(json!({}))).await;
    assert!(is_error(&res));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn download_profile_requests_the_profile_content() {
    let d = Downloads::new();
    let h = d.harness().await;
    h.call("download_profile", args(json!({ "return_base64": true })))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/profiles/PR1");
    assert!(
        requests[0]
            .param("fields[profiles]")
            .unwrap_or_default()
            .contains("profileContent")
    );
}

#[tokio::test]
async fn download_profile_returns_base64_without_touching_the_disk() {
    let d = Downloads::new();
    let h = writes(None).await;
    h.mock_get("/v1/profiles/PR1", profile_response(&d.profile))
        .await;
    let res = h
        .call("download_profile", args(json!({ "return_base64": true })))
        .await;
    let out = payload(&res);
    assert_eq!(out["contentBase64"], d.profile);
    assert_eq!(out["bytes"], d.bytes.len());
    assert!(out.get("savedTo").is_none());
    assert!(d.files().is_empty());
}

#[tokio::test]
async fn download_profile_writes_the_file_inside_the_download_directory() {
    let d = Downloads::new();
    let h = d.harness().await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision" })),
        )
        .await;
    let out = payload(&res);
    assert_eq!(
        fs::read(d.dir.join("acme.mobileprovision")).unwrap_or_default(),
        d.bytes
    );
    assert!(
        out["savedTo"]
            .as_str()
            .unwrap_or_default()
            .ends_with("acme.mobileprovision")
    );
    assert!(out.get("contentBase64").is_none());
    assert_eq!(d.files(), ["acme.mobileprovision"]);
}

#[tokio::test]
async fn download_profile_writes_into_an_existing_subdirectory() {
    let d = Downloads::new();
    fs::create_dir(d.dir.join("sub")).unwrap_or_else(|e| panic!("{e}"));
    let h = d.harness().await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "sub/acme.mobileprovision" })),
        )
        .await;
    assert!(!is_error(&res));
    assert!(d.dir.join("sub/acme.mobileprovision").exists());
}

#[tokio::test]
async fn download_profile_is_disabled_without_the_download_directory() {
    let d = Downloads::new();
    let h = writes(None).await;
    h.mock_get("/v1/profiles/PR1", profile_response(&d.profile))
        .await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision" })),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("ASC_DOWNLOAD_DIR"));
}

#[tokio::test]
async fn download_profile_rejects_traversal_absolute_paths_and_other_extensions() {
    let d = Downloads::new();
    let h = d.harness().await;
    let outside = d.root.path().join("evil.mobileprovision");
    let outside_name = outside.to_string_lossy().into_owned();
    for file_name in [
        "../evil.mobileprovision",
        "sub/../../evil.mobileprovision",
        outside_name.as_str(),
        "acme.txt",
        "acme",
        ".mobileprovision",
        "acme.mobileprovision\u{0}.txt",
    ] {
        let res = h
            .call("download_profile", args(json!({ "file_name": file_name })))
            .await;
        assert!(is_error(&res), "{file_name}");
    }
    assert!(!outside.exists());
    assert!(d.files().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn download_profile_rejects_a_symlinked_directory_that_points_outside() {
    let d = Downloads::new();
    let outside_dir = d.root.path().join("outside");
    fs::create_dir(&outside_dir).unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink(&outside_dir, d.dir.join("link")).unwrap_or_else(|e| panic!("{e}"));
    let h = d.harness().await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "link/acme.mobileprovision" })),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("outside ASC_DOWNLOAD_DIR"));
    assert_eq!(
        fs::read_dir(&outside_dir).map(|r| r.count()).unwrap_or(1),
        0
    );
}

#[cfg(unix)]
#[tokio::test]
async fn download_profile_never_follows_a_symlinked_target_file() {
    let d = Downloads::new();
    let victim = d.root.path().join("victim.txt");
    fs::write(&victim, "keep").unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink(&victim, d.dir.join("acme.mobileprovision"))
        .unwrap_or_else(|e| panic!("{e}"));
    let h = d.harness().await;
    for overwrite in [false, true] {
        let res = h
            .call(
                "download_profile",
                args(json!({ "file_name": "acme.mobileprovision", "overwrite": overwrite })),
            )
            .await;
        assert!(is_error(&res));
        assert!(text(&res).contains("is a symbolic link"));
    }
    assert_eq!(fs::read_to_string(&victim).unwrap_or_default(), "keep");
}

#[cfg(unix)]
#[tokio::test]
async fn download_profile_refuses_a_dangling_symlink_target() {
    let d = Downloads::new();
    let missing = d.root.path().join("does-not-exist");
    std::os::unix::fs::symlink(&missing, d.dir.join("acme.mobileprovision"))
        .unwrap_or_else(|e| panic!("{e}"));
    let h = d.harness().await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision" })),
        )
        .await;
    assert!(is_error(&res));
    assert!(!missing.exists());
}

#[tokio::test]
async fn download_profile_keeps_an_existing_file_unless_overwrite_is_set() {
    let d = Downloads::new();
    fs::write(d.dir.join("acme.mobileprovision"), "old").unwrap_or_else(|e| panic!("{e}"));
    let h = d.harness().await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision" })),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Error: acme.mobileprovision already exists; pass overwrite to replace it"
    );
    assert_eq!(
        fs::read_to_string(d.dir.join("acme.mobileprovision")).unwrap_or_default(),
        "old"
    );
    let again = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision", "overwrite": true })),
        )
        .await;
    assert!(!is_error(&again));
    assert_eq!(
        fs::read(d.dir.join("acme.mobileprovision")).unwrap_or_default(),
        d.bytes
    );
    assert_eq!(d.files(), ["acme.mobileprovision"]);
}

#[tokio::test]
async fn download_profile_does_not_write_anything_when_apple_returns_no_usable_content() {
    let d = Downloads::new();
    let h = writes(Some(&d.dir)).await;
    h.mock_get("/v1/profiles/PR1", profile_response("")).await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision" })),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Apple returned no usable profile content (is the profile INVALID?)."
    );
    assert!(d.files().is_empty());
}

#[tokio::test]
async fn download_profile_reports_a_missing_download_directory_like_node() {
    let d = Downloads::new();
    let missing = d.root.path().join("nope");
    let h = writes(Some(&missing)).await;
    h.mock_get("/v1/profiles/PR1", profile_response(&d.profile))
        .await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "acme.mobileprovision" })),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        format!(
            "Error: ENOENT: no such file or directory, realpath '{}'",
            missing.display()
        )
    );
}

#[tokio::test]
async fn download_profile_leaves_no_temporary_file_when_the_target_directory_is_a_file() {
    let d = Downloads::new();
    fs::write(d.dir.join("plain.txt"), "x").unwrap_or_else(|e| panic!("{e}"));
    let h = d.harness().await;
    let res = h
        .call(
            "download_profile",
            args(json!({ "file_name": "plain.txt/x.mobileprovision", "overwrite": true })),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).starts_with("Error: ENOTDIR: not a directory, open '"));
    assert_eq!(d.files(), ["plain.txt"]);
}
