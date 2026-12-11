#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::{Map, Value, json};
use testflight_mcp::asc::client::AppStoreConnectClient;
use testflight_mcp::asc::jwt::TokenProvider;
use testflight_mcp::registry::{Ctx, Registry};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub struct Harness {
    pub server: MockServer,
    pub ctx: Arc<Ctx>,
    pub registry: Registry,
}

pub async fn setup(register: fn(&mut Registry, &Ctx)) -> Harness {
    setup_with(register, |_| {}).await
}

pub async fn setup_with(
    register: fn(&mut Registry, &Ctx),
    configure: impl FnOnce(&mut Ctx),
) -> Harness {
    let server = MockServer::start().await;
    let client = AppStoreConnectClient::with_base_url(
        TokenProvider::fixed("tok"),
        format!("{}/v1", server.uri()),
    );
    let mut ctx = Ctx::new(client);
    configure(&mut ctx);
    let mut registry = Registry::new();
    register(&mut registry, &ctx);
    Harness {
        server,
        ctx: Arc::new(ctx),
        registry,
    }
}

impl Harness {
    pub async fn call(&self, name: &str, args: Value) -> CallToolResult {
        let args: Map<String, Value> = match args {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        let Some(log) = std::env::var_os("TESTFLIGHT_ENDPOINT_LOG") else {
            return self.registry.call(self.ctx.clone(), name, args).await;
        };
        let before = self.requests().await.len();
        let result = self.registry.call(self.ctx.clone(), name, args).await;
        let mut lines = String::new();
        for r in &self.requests().await[before..] {
            lines += &format!("{name}\t{}\t{}\t{}\n", r.method, r.path, r.raw_query);
        }
        append(&log, &lines);
        result
    }

    pub async fn mock_get(&self, route: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    pub async fn mock_get_once(&self, route: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .up_to_n_times(1)
            .mount(&self.server)
            .await;
    }

    pub async fn mock_status(&self, route: &str, status: u16, body: &str) {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&self.server)
            .await;
    }

    pub async fn requests(&self) -> Vec<Request> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|r| Request {
                method: r.method.to_string(),
                path: r.url.path().to_string(),
                query: r
                    .url
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect(),
                raw_query: r.url.query().unwrap_or_default().to_string(),
                headers: r
                    .headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string()))
                    .collect(),
                body: String::from_utf8_lossy(&r.body).into_owned(),
            })
            .collect()
    }
}

#[derive(Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub raw_query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Request {
    pub fn param(&self, key: &str) -> Option<&str> {
        self.query.get(key).map(String::as_str)
    }

    pub fn has(&self, key: &str) -> bool {
        self.query.contains_key(key)
    }
}

pub fn text(result: &CallToolResult) -> String {
    match result.content.first() {
        Some(ContentBlock::Text(t)) => t.text.clone(),
        _ => String::new(),
    }
}

pub fn payload(result: &CallToolResult) -> Value {
    serde_json::from_str(&text(result)).unwrap_or(Value::Null)
}

pub fn is_error(result: &CallToolResult) -> bool {
    result.is_error == Some(true)
}

pub fn app_resource(id: &str, name: &str) -> Value {
    json!({ "type": "apps", "id": id, "attributes": { "name": name } })
}

fn append(log: &std::ffi::OsStr, lines: &str) {
    use std::io::Write;
    if let Some(dir) = std::path::Path::new(log).parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
}

pub fn log_tools(names: &[String]) {
    if let Some(log) = std::env::var_os("TESTFLIGHT_ENDPOINT_LOG") {
        let lines: String = names.iter().map(|n| format!("{n}\t\t\t\n")).collect();
        append(&log, &lines);
    }
}
