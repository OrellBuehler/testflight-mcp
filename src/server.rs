use std::sync::Arc;

use rmcp::ErrorData as McpError;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};

use crate::registry::{Ctx, Registry};
use crate::tools;

pub struct Server {
    ctx: Arc<Ctx>,
    registry: Registry,
}

pub fn create_server(ctx: Ctx) -> Server {
    let mut registry = Registry::new();
    tools::register_all(&mut registry, &ctx);
    Server {
        ctx: Arc::new(ctx),
        registry,
    }
}

impl Server {
    pub fn registry(&self) -> &Registry {
        &self.registry
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.server_info = Implementation::new("testflight-mcp", env!("CARGO_PKG_VERSION"));
        info.capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_tool_list_changed()
            .build();
        info
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.registry.list()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let args = request.arguments.unwrap_or_default();
        let result = self
            .registry
            .call(self.ctx.clone(), &request.name, args)
            .await;
        Ok(CallToolResponse::Complete(result))
    }
}
