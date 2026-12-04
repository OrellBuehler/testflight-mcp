use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rmcp::model::{CallToolResult, Tool, ToolAnnotations};
use serde_json::{Map, Value};

use crate::asc::client::AppStoreConnectClient;
use crate::asc::format::err;
use crate::config::Config;
use crate::error::Result;
use crate::schema::validate;

pub struct Ctx {
    pub client: AppStoreConnectClient,
    pub vendor_number: Option<String>,
    pub allow_writes: bool,
    pub upload_dir: Option<String>,
    pub download_dir: Option<String>,
}

impl Ctx {
    pub fn new(client: AppStoreConnectClient) -> Self {
        Ctx {
            client,
            vendor_number: None,
            allow_writes: false,
            upload_dir: None,
            download_dir: None,
        }
    }

    pub fn from_config(config: &Config) -> Self {
        Ctx {
            client: config.client(),
            vendor_number: config.vendor_number.clone(),
            allow_writes: config.allow_writes,
            upload_dir: config.upload_dir.clone(),
            download_dir: config.download_dir.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Annotations {
    ReadOnly,
    Create,
    Overwrite,
    Destructive,
}

impl Annotations {
    fn to_rmcp(self) -> ToolAnnotations {
        let mut a = ToolAnnotations::default();
        a.open_world_hint = Some(true);
        match self {
            Annotations::ReadOnly => a.read_only_hint = Some(true),
            Annotations::Create => {
                a.read_only_hint = Some(false);
                a.destructive_hint = Some(false);
                a.idempotent_hint = Some(false);
            }
            Annotations::Overwrite => {
                a.read_only_hint = Some(false);
                a.destructive_hint = Some(true);
                a.idempotent_hint = Some(true);
            }
            Annotations::Destructive => {
                a.read_only_hint = Some(false);
                a.destructive_hint = Some(true);
                a.idempotent_hint = Some(false);
            }
        }
        a
    }
}

#[derive(Debug, Clone, Default)]
pub struct Args(pub Map<String, Value>);

impl Args {
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    pub fn string(&self, key: &str) -> Option<String> {
        self.str(key).map(str::to_string)
    }

    pub fn truthy(&self, key: &str) -> Option<&str> {
        self.str(key).filter(|s| !s.is_empty())
    }

    pub fn req(&self, key: &str) -> &str {
        self.str(key).unwrap_or_default()
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        let v = self.0.get(key)?;
        v.as_i64()
            .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.0.get(key).and_then(Value::as_bool)
    }

    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.0.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
}

type Handler = Arc<
    dyn Fn(Arc<Ctx>, Args) -> Pin<Box<dyn Future<Output = Result<CallToolResult>> + Send>>
        + Send
        + Sync,
>;

struct ToolDef {
    name: &'static str,
    description: String,
    schema: Map<String, Value>,
    annotations: Annotations,
    handler: Handler,
}

#[derive(Default)]
pub struct Registry {
    tools: Vec<ToolDef>,
}

impl Registry {
    pub fn new() -> Self {
        Registry::default()
    }

    pub fn tool<F, Fut>(
        &mut self,
        name: &'static str,
        description: impl Into<String>,
        schema: Map<String, Value>,
        annotations: Annotations,
        handler: F,
    ) where
        F: Fn(Arc<Ctx>, Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<CallToolResult>> + Send + 'static,
    {
        self.tools.push(ToolDef {
            name,
            description: description.into(),
            schema,
            annotations,
            handler: Arc::new(move |ctx, args| Box::pin(handler(ctx, args))),
        });
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.tools.iter().map(|t| t.name).collect()
    }

    pub fn list(&self) -> Vec<Tool> {
        self.tools
            .iter()
            .map(|t| {
                let mut tool = Tool::new(t.name, t.description.clone(), Arc::new(t.schema.clone()));
                tool.annotations = Some(t.annotations.to_rmcp());
                tool
            })
            .collect()
    }

    pub async fn call(
        &self,
        ctx: Arc<Ctx>,
        name: &str,
        args: Map<String, Value>,
    ) -> CallToolResult {
        let Some(tool) = self.tools.iter().find(|t| t.name == name) else {
            return err(format!("MCP error -32602: Tool {name} not found"));
        };
        let issues = validate(&tool.schema, &args);
        if !issues.is_empty() {
            return err(format!(
                "MCP error -32602: Input validation error: Invalid arguments for tool {name}: {}",
                issues.join("\n")
            ));
        }
        match (tool.handler)(ctx, Args(args)).await {
            Ok(result) => result,
            Err(e) => err(e),
        }
    }
}
