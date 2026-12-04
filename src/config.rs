use crate::asc::client::AppStoreConnectClient;
use crate::asc::jwt::{AscAuth, create_token_provider};

pub const BASE_URL_OVERRIDE_ENV: &str = "TESTFLIGHT_MCP_BASE_URL";

const MISSING: &str = "ASC_KEY_ID, ASC_ISSUER_ID and one of ASC_PRIVATE_KEY / ASC_PRIVATE_KEY_PATH are required. Create an App Store Connect API key under Users and Access > Integrations > App Store Connect API.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub key_id: String,
    pub issuer_id: String,
    pub private_key: Option<String>,
    pub private_key_path: Option<String>,
    pub vendor_number: Option<String>,
    pub allow_writes: bool,
    pub upload_dir: Option<String>,
    pub download_dir: Option<String>,
}

fn trimmed(get: &impl Fn(&str) -> Option<String>, name: &str) -> String {
    get(name).unwrap_or_default().trim().to_string()
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

impl Config {
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, &'static str> {
        let key_id = trimmed(&get, "ASC_KEY_ID");
        let issuer_id = trimmed(&get, "ASC_ISSUER_ID");
        let private_key = get("ASC_PRIVATE_KEY").filter(|k| !k.is_empty());
        let private_key_path = non_empty(trimmed(&get, "ASC_PRIVATE_KEY_PATH"));
        let vendor_number = non_empty(trimmed(&get, "ASC_VENDOR_NUMBER"));
        let writes = trimmed(&get, "ASC_ALLOW_WRITES");
        let allow_writes = writes == "1" || writes.eq_ignore_ascii_case("true");
        let upload_dir = non_empty(trimmed(&get, "ASC_UPLOAD_DIR"));
        let download_dir = non_empty(trimmed(&get, "ASC_DOWNLOAD_DIR"));
        if key_id.is_empty()
            || issuer_id.is_empty()
            || (private_key.is_none() && private_key_path.is_none())
        {
            return Err(MISSING);
        }
        Ok(Config {
            key_id,
            issuer_id,
            private_key,
            private_key_path,
            vendor_number,
            allow_writes,
            upload_dir,
            download_dir,
        })
    }

    pub fn from_env() -> Result<Config, &'static str> {
        Config::from_lookup(|name| std::env::var(name).ok())
    }

    pub fn client(&self) -> AppStoreConnectClient {
        let provider = create_token_provider(AscAuth {
            key_id: self.key_id.clone(),
            issuer_id: self.issuer_id.clone(),
            private_key: self.private_key.clone(),
            private_key_path: self.private_key_path.clone(),
        });
        match std::env::var(BASE_URL_OVERRIDE_ENV) {
            Ok(url) if !url.is_empty() => AppStoreConnectClient::with_base_url(provider, url),
            _ => AppStoreConnectClient::new(provider),
        }
    }
}
