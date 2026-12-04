use rmcp::model::ContentBlock;
use serde_json::json;
use testflight_mcp::asc::format::{
    encode_uri_component, err, find_included, flatten_resource, image_result, ok, shape_resource,
    single_ref,
};
use testflight_mcp::error::Error;

fn text_of(content: &ContentBlock) -> &str {
    match content {
        ContentBlock::Text(t) => &t.text,
        _ => "",
    }
}

#[test]
fn ok_passes_strings_through_and_json_encodes_objects() {
    let res = ok(json!("hello"));
    assert_eq!(text_of(&res.content[0]), "hello");
    assert_eq!(res.is_error, None);
    assert_eq!(text_of(&ok(json!({ "a": 1 })).content[0]), r#"{"a":1}"#);
}

#[test]
fn ok_prints_integral_floats_like_javascript() {
    let value: serde_json::Value =
        serde_json::from_str(r#"{"a":1.0,"b":0.85,"c":[2.0,-3.0],"d":1e3}"#).unwrap_or_default();
    assert_eq!(
        text_of(&ok(value).content[0]),
        r#"{"a":1,"b":0.85,"c":[2,-3],"d":1000}"#
    );
}

#[test]
fn ok_keeps_the_key_order_of_the_input() {
    let value: serde_json::Value =
        serde_json::from_str(r#"{"z":1,"a":{"y":2,"b":3}}"#).unwrap_or_default();
    assert_eq!(
        text_of(&ok(value).content[0]),
        r#"{"z":1,"a":{"y":2,"b":3}}"#
    );
}

#[test]
fn err_marks_the_result_as_an_error() {
    let res = err(Error::new("boom"));
    assert_eq!(res.is_error, Some(true));
    assert!(text_of(&res.content[0]).contains("boom"));
    assert_eq!(text_of(&res.content[0]), "Error: boom");
}

#[test]
fn image_result_includes_an_optional_caption_then_the_image() {
    let res = image_result(
        "AAAA".to_string(),
        "image/png".to_string(),
        Some("cap".to_string()),
    );
    assert_eq!(res.content.len(), 2);
    assert_eq!(text_of(&res.content[0]), "cap");
    match &res.content[1] {
        ContentBlock::Image(image) => {
            assert_eq!(image.data, "AAAA");
            assert_eq!(image.mime_type, "image/png");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        image_result("AAAA".to_string(), "image/png".to_string(), None)
            .content
            .len(),
        1
    );
}

#[test]
fn single_ref_returns_a_single_ref_but_not_arrays() {
    let one = json!({ "data": { "type": "builds", "id": "1" } });
    assert_eq!(
        single_ref(Some(&one)),
        Some(&json!({ "type": "builds", "id": "1" }))
    );
    let many = json!({ "data": [{ "type": "builds", "id": "1" }] });
    assert_eq!(single_ref(Some(&many)), None);
    assert_eq!(single_ref(None), None);
}

#[test]
fn find_included_matches_by_type_and_id() {
    let included = vec![
        json!({ "type": "builds", "id": "1", "attributes": { "version": "10" } }),
        json!({ "type": "betaTesters", "id": "t1", "attributes": { "email": "a@b.c" } }),
    ];
    let found = find_included(&included, Some(&json!({ "type": "builds", "id": "1" })));
    assert_eq!(
        found.and_then(|f| f.pointer("/attributes/version")),
        Some(&json!("10"))
    );
    assert_eq!(
        find_included(&included, Some(&json!({ "type": "builds", "id": "9" }))),
        None
    );
    assert_eq!(find_included(&included, None), None);
}

#[test]
fn flatten_resource_lifts_attributes_to_the_top_level() {
    let resource = json!({ "type": "apps", "id": "1", "attributes": { "name": "X" } });
    assert_eq!(
        flatten_resource(Some(&resource)),
        json!({ "id": "1", "type": "apps", "name": "X" })
    );
    assert_eq!(flatten_resource(None), json!(null));
}

#[test]
fn shape_resource_resolves_named_relationships_from_included() {
    let resource = json!({
        "type": "betaFeedbackScreenshotSubmissions",
        "id": "f1",
        "attributes": { "comment": "looks broken" },
        "relationships": {
            "tester": { "data": { "type": "betaTesters", "id": "t1" } },
            "build": { "data": { "type": "builds", "id": "b1" } }
        }
    });
    let included = vec![
        json!({ "type": "betaTesters", "id": "t1", "attributes": { "email": "a@b.c" } }),
        json!({ "type": "builds", "id": "b1", "attributes": { "version": "42" } }),
    ];
    let shaped = shape_resource(&resource, &included, &["build", "tester"]);
    assert_eq!(
        shaped,
        json!({
            "id": "f1",
            "type": "betaFeedbackScreenshotSubmissions",
            "comment": "looks broken",
            "build": { "id": "b1", "type": "builds", "version": "42" },
            "tester": { "id": "t1", "type": "betaTesters", "email": "a@b.c" }
        })
    );
    assert_eq!(
        shaped.to_string(),
        r#"{"id":"f1","type":"betaFeedbackScreenshotSubmissions","comment":"looks broken","build":{"id":"b1","type":"builds","version":"42"},"tester":{"id":"t1","type":"betaTesters","email":"a@b.c"}}"#
    );
}

#[test]
fn encodes_uri_components_like_javascript() {
    assert_eq!(
        encode_uri_component("a b/c?d=é!'()*~-_."),
        "a%20b%2Fc%3Fd%3D%C3%A9!'()*~-_."
    );
}
