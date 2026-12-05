use serde_json::{Value, json};
use testflight_mcp::schema::{
    array, boolean, enumeration, int, object, record, shape, string, unknown,
};

fn original(name: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("fixtures/original_schemas.json"))
        .unwrap_or_else(|e| panic!("{e}"));
    all[name].clone()
}

fn enum_values(schema: &Value, pointer: &str) -> Vec<String> {
    schema
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn reproduces_nullable_and_bounded_strings() {
    let schema = shape(vec![
        ("app_id", string().describe("App Store Connect app ID")),
        (
            "contact_first_name",
            string()
                .nullable()
                .describe("Review contact first name")
                .optional(),
        ),
        (
            "contact_last_name",
            string()
                .nullable()
                .describe("Review contact last name")
                .optional(),
        ),
        (
            "contact_phone",
            string()
                .nullable()
                .describe("Review contact phone number with country code, e.g. '+41 44 123 45 67'")
                .optional(),
        ),
        (
            "contact_email",
            string()
                .nullable()
                .describe("Review contact email")
                .optional(),
        ),
        (
            "demo_account_required",
            boolean()
                .describe("Whether reviewers need a demo account to sign in")
                .optional(),
        ),
        (
            "demo_account_name",
            string()
                .nullable()
                .describe("Demo account user name")
                .optional(),
        ),
        (
            "demo_account_password",
            string()
                .nullable()
                .describe("Demo account password (write-only, never returned)")
                .optional(),
        ),
        (
            "notes",
            string()
                .max(4000)
                .nullable()
                .describe("Notes for the beta reviewer")
                .optional(),
        ),
    ]);
    assert_eq!(
        Value::Object(schema),
        original("update_beta_app_review_detail")
    );
}

#[test]
fn reproduces_the_beta_app_localization_schema() {
    let schema = shape(vec![
        ("app_id", string().describe("App Store Connect app ID")),
        ("locale", string().describe("Locale, e.g. 'en-US'")),
        (
            "description",
            string()
                .max(4000)
                .nullable()
                .describe("Beta app description shown to testers (max 4000 chars)")
                .optional(),
        ),
        (
            "feedback_email",
            string()
                .nullable()
                .describe("Email address tester feedback is sent to")
                .optional(),
        ),
        (
            "marketing_url",
            string().nullable().describe("Marketing URL").optional(),
        ),
        (
            "privacy_policy_url",
            string()
                .nullable()
                .describe("Privacy policy URL")
                .optional(),
        ),
        (
            "tv_os_privacy_policy",
            string()
                .nullable()
                .describe("Privacy policy text for tvOS, where a URL cannot be opened")
                .optional(),
        ),
    ]);
    assert_eq!(Value::Object(schema), original("set_beta_app_localization"));
}

#[test]
fn reproduces_nested_object_arrays_with_enums() {
    let reference = original("enable_capability");
    let capabilities = enum_values(&reference, "/properties/capability_type/enum");
    let capabilities: Vec<&str> = capabilities.iter().map(String::as_str).collect();
    let schema = shape(vec![
        (
            "bundle_id_id",
            string().describe("Bundle ID resource id (from list_bundle_ids)"),
        ),
        (
            "capability_type",
            enumeration(&capabilities).describe("Capability to enable"),
        ),
        (
            "settings",
            array(object(vec![
                (
                    "key",
                    enumeration(&[
                        "ICLOUD_VERSION",
                        "DATA_PROTECTION_PERMISSION_LEVEL",
                        "APPLE_ID_AUTH_APP_CONSENT",
                    ]),
                ),
                (
                    "options",
                    array(object(vec![
                        (
                            "key",
                            enumeration(&[
                                "XCODE_5",
                                "XCODE_6",
                                "COMPLETE_PROTECTION",
                                "PROTECTED_UNLESS_OPEN",
                                "PROTECTED_UNTIL_FIRST_USER_AUTH",
                                "PRIMARY_APP_CONSENT",
                            ]),
                        ),
                        ("enabled", boolean().optional()),
                    ]))
                    .optional(),
                ),
            ]))
            .describe(
                reference["properties"]["settings"]["description"]
                    .as_str()
                    .unwrap_or_default(),
            )
            .optional(),
        ),
    ]);
    assert_eq!(Value::Object(schema), reference);
}

#[test]
fn reproduces_records_uuids_and_array_bounds() {
    assert_eq!(
        Value::Object(shape(vec![
            (
                "declaration_id",
                string().describe("ageRatingDeclaration ID (from get_app_info)")
            ),
            (
                "attributes",
                record().describe("Questionnaire answers to set")
            ),
        ])),
        original("update_age_rating_declaration")
    );
    assert_eq!(
        Value::Object(shape(vec![(
            "submission_id",
            string()
                .uuid()
                .describe("Notarization submission ID (from submit_for_notarization)"),
        )])),
        original("get_notarization_log")
    );
    assert_eq!(
        Value::Object(shape(vec![
            ("email", string().describe("Tester email address")),
            ("first_name", string().optional()),
            ("last_name", string().optional()),
            (
                "group_ids",
                array(string())
                    .min(1)
                    .describe("Beta group IDs to add the tester to (from list_beta_groups)"),
            ),
        ])),
        original("add_beta_tester")
    );
    assert_eq!(
        Value::Object(shape(vec![
            (
                "localization_id",
                string().describe("App Store version localization ID (from list_app_store_version_localizations)"),
            ),
            (
                "display_type",
                string().describe("Screenshot display type, e.g. APP_IPHONE_67, APP_IPHONE_65, APP_IPAD_PRO_3GEN_129, APP_WATCH_ULTRA"),
            ),
            (
                "file_paths",
                array(string())
                    .min(1)
                    .max(10)
                    .describe("Paths of the .png/.jpg/.jpeg files inside ASC_UPLOAD_DIR (absolute, or relative to it), in display order"),
            ),
            (
                "replace_existing",
                boolean()
                    .describe("Delete the set's previous screenshots once the new ones are uploaded (default: false)")
                    .optional(),
            ),
            (
                "delete_first",
                boolean()
                    .describe("Only with replace_existing, when old and new screenshots together exceed 10: delete just enough of the previous screenshots before uploading to make room. Those are lost if an upload then fails (default: false)")
                    .optional(),
            ),
        ])),
        original("upload_app_screenshots")
    );
}

#[test]
fn reproduces_string_length_bounds() {
    assert_eq!(
        Value::Object(shape(vec![
            (
                "review_id",
                string().describe("Customer review ID (from list_customer_reviews)")
            ),
            (
                "response_body",
                string()
                    .min(1)
                    .describe("The reply text, in the reviewer's language"),
            ),
        ])),
        original("reply_to_customer_review")
    );
    assert_eq!(
        Value::Object(shape(vec![
            (
                "app_info_id",
                string().describe("appInfo ID (from get_app_info)")
            ),
            (
                "locale",
                string().describe("Locale, e.g. 'en-US' or 'de-DE'")
            ),
            (
                "name",
                string()
                    .max(30)
                    .describe("App name (max 30 chars)")
                    .optional()
            ),
            (
                "subtitle",
                string()
                    .max(30)
                    .describe("Subtitle (max 30 chars)")
                    .optional()
            ),
            ("privacy_policy_url", string().optional()),
            ("privacy_choices_url", string().optional()),
        ])),
        original("update_app_info_localization")
    );
}

#[test]
fn unknown_and_number_fields_have_the_expected_shapes() {
    let schema = shape(vec![
        ("anything", unknown().optional()),
        ("n", int().optional()),
    ]);
    assert_eq!(
        schema["properties"],
        json!({ "anything": {}, "n": { "type": "integer" } })
    );
}
