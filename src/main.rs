use rmcp::ServiceExt;
use rmcp::transport::stdio;
use testflight_mcp::config::Config;
use testflight_mcp::registry::Ctx;
use testflight_mcp::server::create_server;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    };
    let server = create_server(Ctx::from_config(&config));
    let running = match server.serve(stdio()).await {
        Ok(running) => running,
        Err(e) => {
            eprintln!("Failed to start testflight-mcp: {e}");
            std::process::exit(1);
        }
    };
    let _ = running.waiting().await;
}
