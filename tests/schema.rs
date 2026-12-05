use serde_json::{Map, Value, json};
use testflight_mcp::schema::{
    array, boolean, enumeration, int, number, object, record, shape, string, unknown, validate,
};

fn args(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

#[test]
fn emits_the_zod_shape_for_a_tool_input() {
    let schema = shape(vec![
        ("app_id", string().describe("App Store Connect app ID")),
        ("version", string().describe("Filter").optional()),
        ("state", enumeration(&["A", "B"]).optional()),
        ("limit", int().min(1).max(200).optional()),
        ("ratio", number().optional()),
        ("flag", boolean().optional()),
        ("ids", array(string()).min(1).max(10)),
    ]);
    assert_eq!(
        Value::Object(schema),
        json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": {
                "app_id": { "type": "string", "description": "App Store Connect app ID" },
                "version": { "type": "string", "description": "Filter" },
                "state": { "type": "string", "enum": ["A", "B"] },
                "limit": { "type": "integer", "minimum": 1, "maximum": 200 },
                "ratio": { "type": "number" },
                "flag": { "type": "boolean" },
                "ids": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 10 }
            },
            "required": ["app_id", "ids"]
        })
    );
}

#[test]
fn nullable_uses_a_type_array_or_any_of_like_zod() {
    let schema = shape(vec![
        ("plain", string().nullable().describe("d").optional()),
        ("bounded", string().max(4000).nullable().optional()),
    ]);
    assert_eq!(
        schema["properties"],
        json!({
            "plain": { "type": ["string", "null"], "description": "d" },
            "bounded": { "anyOf": [{ "type": "string", "maxLength": 4000 }, { "type": "null" }] }
        })
    );
}

#[test]
fn records_and_nested_objects_match_zod() {
    let schema = shape(vec![
        ("attributes", record().describe("Answers")),
        (
            "settings",
            array(object(vec![
                ("key", string()),
                ("enabled", boolean().optional()),
            ]))
            .optional(),
        ),
        ("anything", unknown().optional()),
    ]);
    assert_eq!(
        schema["properties"]["attributes"],
        json!({ "type": "object", "propertyNames": { "type": "string" }, "additionalProperties": {}, "description": "Answers" })
    );
    assert_eq!(
        schema["properties"]["settings"],
        json!({
            "type": "array",
            "items": { "type": "object", "properties": { "key": { "type": "string" }, "enabled": { "type": "boolean" } }, "required": ["key"] }
        })
    );
    assert_eq!(schema["properties"]["anything"], json!({}));
}

#[test]
fn validation_reports_the_zod_messages_in_schema_order() {
    let schema = shape(vec![
        ("app_id", string()),
        ("state", enumeration(&["PROCESSING", "FAILED"]).optional()),
        ("limit", int().min(1).max(200).optional()),
    ]);
    assert_eq!(
        validate(&schema, &args(json!({ "state": "BAD", "limit": 0 }))),
        [
            "Invalid input: expected string, received undefined at app_id",
            "Invalid option: expected one of \"PROCESSING\"|\"FAILED\" at state",
            "Too small: expected number to be >=1 at limit"
        ]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "app_id": 5, "limit": 201 }))),
        [
            "Invalid input: expected string, received number at app_id",
            "Too big: expected number to be <=200 at limit"
        ]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "app_id": "a", "limit": 1.5 }))),
        ["Invalid input: expected int, received number at limit"]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "app_id": "a", "limit": "x" }))),
        ["Invalid input: expected number, received string at limit"]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "app_id": "a", "limit": null }))),
        ["Invalid input: expected number, received null at limit"]
    );
    assert!(
        validate(
            &schema,
            &args(json!({ "app_id": "a", "limit": 2.0, "extra": 1 }))
        )
        .is_empty()
    );
}

#[test]
fn validation_covers_strings_arrays_nullables_and_uuids() {
    let schema = shape(vec![
        ("name", string().min(1).max(3).optional()),
        ("ids", array(string()).min(1).optional()),
        ("notes", string().max(2).nullable().optional()),
        ("phone", string().nullable().optional()),
        ("id", string().uuid().optional()),
        ("attributes", record().optional()),
    ]);
    assert_eq!(
        validate(&schema, &args(json!({ "name": "" }))),
        ["Too small: expected string to have >=1 characters at name"]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "name": "abcd" }))),
        ["Too big: expected string to have <=3 characters at name"]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "ids": [] }))),
        ["Too small: expected array to have >=1 items at ids"]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "ids": ["a", 1] }))),
        ["Invalid input: expected string, received number at ids[1]"]
    );
    assert!(validate(&schema, &args(json!({ "notes": null, "phone": null }))).is_empty());
    assert_eq!(
        validate(&schema, &args(json!({ "notes": "abc", "phone": 5 }))),
        [
            "Too big: expected string to have <=2 characters at notes",
            "Invalid input: expected string, received number at phone"
        ]
    );
    assert_eq!(
        validate(&schema, &args(json!({ "id": "abc" }))),
        ["Invalid UUID at id"]
    );
    assert!(
        validate(
            &schema,
            &args(json!({ "id": "123e4567-e89b-42d3-a456-426614174000" }))
        )
        .is_empty()
    );
    assert_eq!(
        validate(&schema, &args(json!({ "attributes": [] }))),
        ["Invalid input: expected record, received array at attributes"]
    );
}

#[test]
fn validation_paths_nested_objects_like_zod() {
    let schema = shape(vec![(
        "settings",
        array(object(vec![
            ("key", enumeration(&["ICLOUD_VERSION"])),
            (
                "options",
                array(object(vec![("enabled", boolean().optional())])).optional(),
            ),
        ]))
        .optional(),
    )]);
    assert_eq!(
        validate(
            &schema,
            &args(json!({ "settings": [{ "key": "Z", "options": [{ "enabled": "no" }] }] }))
        ),
        [
            "Invalid option: expected one of \"ICLOUD_VERSION\" at settings[0].key",
            "Invalid input: expected boolean, received string at settings[0].options[0].enabled"
        ]
    );
}
