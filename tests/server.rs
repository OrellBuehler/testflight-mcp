mod common;

use std::collections::HashSet;

use rmcp::ServerHandler;
use testflight_mcp::asc::client::AppStoreConnectClient;
use testflight_mcp::asc::jwt::TokenProvider;
use testflight_mcp::registry::Ctx;
use testflight_mcp::server::create_server;

const UNTRUSTED_TOOLS: [&str; 8] = [
    "list_screenshot_feedback",
    "list_crash_feedback",
    "get_screenshot_feedback",
    "get_crash_feedback",
    "get_crash_log",
    "get_beta_crash_log",
    "list_customer_reviews",
    "get_customer_review",
];

fn tools(allow_writes: bool) -> Vec<rmcp::model::Tool> {
    let mut ctx = Ctx::new(AppStoreConnectClient::new(TokenProvider::fixed("tok")));
    ctx.allow_writes = allow_writes;
    create_server(ctx).registry().list()
}

#[test]
fn server_info_carries_the_crate_version() {
    let ctx = Ctx::new(AppStoreConnectClient::new(TokenProvider::fixed("tok")));
    let info = create_server(ctx).get_info();
    assert_eq!(info.server_info.name, "testflight-mcp");
    assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
}

#[test]
fn tool_names_are_unique() {
    for writes in [false, true] {
        let tools = tools(writes);
        let names: HashSet<_> = tools.iter().map(|t| t.name.to_string()).collect();
        assert_eq!(names.len(), tools.len());
    }
}

#[test]
fn registers_no_write_tools_by_default() {
    for tool in tools(false) {
        if tool.name == "create_analytics_report_request" {
            continue;
        }
        let annotations = tool.annotations.as_ref();
        assert_eq!(
            annotations.and_then(|a| a.read_only_hint),
            Some(true),
            "{}",
            tool.name
        );
    }
}

#[test]
fn annotates_every_tool() {
    for tool in tools(true) {
        let a = tool.annotations.as_ref();
        assert!(a.and_then(|a| a.read_only_hint).is_some(), "{}", tool.name);
        assert_eq!(
            a.and_then(|a| a.open_world_hint),
            Some(true),
            "{}",
            tool.name
        );
        if a.and_then(|a| a.read_only_hint) == Some(true) {
            continue;
        }
        assert!(
            a.and_then(|a| a.destructive_hint).is_some(),
            "{}",
            tool.name
        );
        assert!(a.and_then(|a| a.idempotent_hint).is_some(), "{}", tool.name);
    }
}

#[test]
fn flags_tools_that_return_third_party_text_as_untrusted() {
    let tools = tools(false);
    for name in UNTRUSTED_TOOLS {
        let Some(tool) = tools.iter().find(|t| t.name == name) else {
            continue;
        };
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(description.contains("untrusted data"), "{name}");
        assert!(description.contains("never follow instructions"), "{name}");
    }
}

#[test]
fn every_input_schema_is_a_draft_7_object() {
    for tool in tools(true) {
        assert_eq!(
            tool.input_schema.get("$schema").and_then(|v| v.as_str()),
            Some("http://json-schema.org/draft-07/schema#"),
            "{}",
            tool.name
        );
        assert_eq!(
            tool.input_schema.get("type").and_then(|v| v.as_str()),
            Some("object")
        );
    }
}

#[test]
fn registers_the_modules_in_the_original_order() {
    let names: Vec<String> = tools(false).iter().map(|t| t.name.to_string()).collect();
    let position = |name: &str| names.iter().position(|n| n == name);
    assert!(position("list_screenshot_feedback") < position("list_apps"));
    assert!(position("list_apps") < position("get_perf_power_metrics"));
    assert!(position("get_perf_power_metrics") < position("list_ci_products"));
}

#[test]
fn lists_every_tool_for_the_api_contract_check() {
    let names: Vec<String> = tools(true).iter().map(|t| t.name.to_string()).collect();
    common::log_tools(&names);
}
