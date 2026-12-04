mod common;

use common::{is_error, setup, text};
use serde_json::json;
use testflight_mcp::asc::format::ok;
use testflight_mcp::error::Error;
use testflight_mcp::registry::{Ctx, Registry};
use testflight_mcp::schema::{int, shape, string};
use testflight_mcp::tools::shared::{CREATE, DESTRUCTIVE, OVERWRITE, READ_ONLY};

fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "read_thing",
        "Reads",
        shape(vec![("id", string())]),
        READ_ONLY,
        |_ctx, a| async move { Ok(ok(json!({ "id": a.req("id") }))) },
    );
    r.tool(
        "fail_thing",
        "Fails",
        shape(vec![]),
        READ_ONLY,
        |_ctx, _a| async move { Err(Error::new("boom")) },
    );
    if !ctx.allow_writes {
        return;
    }
    r.tool(
        "create_thing",
        "Creates",
        shape(vec![("n", int().optional())]),
        CREATE,
        |_ctx, a| async move { Ok(ok(json!(a.int("n").unwrap_or(7)))) },
    );
    r.tool(
        "update_thing",
        "Updates",
        shape(vec![]),
        OVERWRITE,
        |_c, _a| async move { Ok(ok(json!("u"))) },
    );
    r.tool(
        "delete_thing",
        "Deletes",
        shape(vec![]),
        DESTRUCTIVE,
        |_c, _a| async move { Ok(ok(json!("d"))) },
    );
}

#[tokio::test]
async fn write_tools_register_only_when_writes_are_allowed() {
    let off = setup(register).await;
    assert_eq!(off.registry.names(), ["read_thing", "fail_thing"]);
    let on = common::setup_with(register, |ctx| ctx.allow_writes = true).await;
    assert_eq!(
        on.registry.names(),
        [
            "read_thing",
            "fail_thing",
            "create_thing",
            "update_thing",
            "delete_thing"
        ]
    );
}

#[tokio::test]
async fn annotation_presets_serialize_like_the_original() {
    let on = common::setup_with(register, |ctx| ctx.allow_writes = true).await;
    let annotations: Vec<_> = on
        .registry
        .list()
        .iter()
        .map(|t| serde_json::to_value(&t.annotations).unwrap_or_default())
        .collect();
    assert_eq!(
        annotations[0],
        json!({ "readOnlyHint": true, "openWorldHint": true })
    );
    assert_eq!(
        annotations[2],
        json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true })
    );
    assert_eq!(
        annotations[3],
        json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": true })
    );
    assert_eq!(
        annotations[4],
        json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true })
    );
}

#[tokio::test]
async fn handler_errors_become_error_results_with_the_error_text() {
    let h = setup(register).await;
    let res = h.call("fail_thing", json!({})).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: boom");
}

#[tokio::test]
async fn unknown_tools_report_the_sdk_message() {
    let h = setup(register).await;
    let res = h.call("update_thing", json!({})).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "MCP error -32602: Tool update_thing not found");
}

#[tokio::test]
async fn arguments_are_validated_before_the_handler_runs() {
    let h = setup(register).await;
    let res = h.call("read_thing", json!({})).await;
    assert_eq!(
        text(&res),
        "MCP error -32602: Input validation error: Invalid arguments for tool read_thing: Invalid input: expected string, received undefined at id"
    );
    let res = h
        .call("read_thing", json!({ "id": "x", "unknown": 1 }))
        .await;
    assert_eq!(text(&res), r#"{"id":"x"}"#);
}
