use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use base64::Engine;
use serde_json::{Map, Value, json};

use crate::asc::client::AppStoreConnectClient;
use crate::asc::format::{
    count_list, encode_uri_component, flatten_resource, included_of, ok, shape_resource,
};
use crate::asc::params::Params;
use crate::asc::profile::{decode_base64, decode_profile, js_trim};
use crate::error::{Error, Result};
use crate::registry::{Args, Ctx, Registry};
use crate::schema::{Field, array, boolean, enumeration, int, object, shape, string};
use crate::tools::shared::{CREATE, DESTRUCTIVE, OVERWRITE, READ_ONLY};

const PROFILE_FIELDS: &str =
    "name,platform,profileType,profileState,uuid,createdDate,expirationDate";
const CERTIFICATE_FIELDS: &str =
    "certificateType,displayName,name,platform,serialNumber,expirationDate,activated";
const DEVICE_FIELDS: &str = "name,platform,udid,deviceClass,status,model,addedDate";

const PROFILE_TYPES: &[&str] = &[
    "IOS_APP_DEVELOPMENT",
    "IOS_APP_STORE",
    "IOS_APP_ADHOC",
    "IOS_APP_INHOUSE",
    "MAC_APP_DEVELOPMENT",
    "MAC_APP_STORE",
    "MAC_APP_DIRECT",
    "TVOS_APP_DEVELOPMENT",
    "TVOS_APP_STORE",
    "TVOS_APP_ADHOC",
    "TVOS_APP_INHOUSE",
    "MAC_CATALYST_APP_DEVELOPMENT",
    "MAC_CATALYST_APP_STORE",
    "MAC_CATALYST_APP_DIRECT",
];

const PROFILE_TYPE_GUIDE: &str = "Profile types: IOS_APP_STORE = App Store and TestFlight distribution (no devices, needs a distribution certificate) - the one to use for uploading a release build; IOS_APP_DEVELOPMENT = debug builds on registered devices from Xcode (needs device_ids and a development certificate), it cannot be uploaded to App Store Connect; IOS_APP_ADHOC = release build installed on registered devices outside the App Store (needs device_ids and a distribution certificate); IOS_APP_INHOUSE = Apple Developer Enterprise Program in-house distribution (enterprise accounts only). The MAC_APP_*, TVOS_APP_* and MAC_CATALYST_APP_* types follow the same pattern: *_DEVELOPMENT for debugging, *_STORE for the (Mac) App Store, *_ADHOC / *_INHOUSE as above, MAC_APP_DIRECT and MAC_CATALYST_APP_DIRECT for Developer ID distribution outside the Mac App Store.";

const CERTIFICATE_TYPES: &[&str] = &[
    "APPLE_PAY",
    "APPLE_PAY_MERCHANT_IDENTITY",
    "APPLE_PAY_PSP_IDENTITY",
    "APPLE_PAY_RSA",
    "DEVELOPER_ID_KEXT",
    "DEVELOPER_ID_KEXT_G2",
    "DEVELOPER_ID_APPLICATION",
    "DEVELOPER_ID_APPLICATION_G2",
    "DEVELOPMENT",
    "DISTRIBUTION",
    "IDENTITY_ACCESS",
    "IOS_DEVELOPMENT",
    "IOS_DISTRIBUTION",
    "MAC_APP_DISTRIBUTION",
    "MAC_INSTALLER_DISTRIBUTION",
    "MAC_APP_DEVELOPMENT",
    "PASS_TYPE_ID",
    "PASS_TYPE_ID_WITH_NFC",
];

const CERTIFICATE_TYPE_GUIDE: &str = "Certificate types: IOS_DEVELOPMENT and DEVELOPMENT (Apple Development) sign debug builds; IOS_DISTRIBUTION (iOS Distribution) and DISTRIBUTION (Apple Distribution, all platforms) sign App Store and Ad Hoc builds; MAC_APP_DISTRIBUTION and MAC_INSTALLER_DISTRIBUTION sign Mac App Store apps and installers; DEVELOPER_ID_APPLICATION(_G2) signs Mac apps distributed outside the Mac App Store.";

const CAPABILITY_TYPES: &[&str] = &[
    "ICLOUD",
    "IN_APP_PURCHASE",
    "GAME_CENTER",
    "PUSH_NOTIFICATIONS",
    "WALLET",
    "INTER_APP_AUDIO",
    "MAPS",
    "ASSOCIATED_DOMAINS",
    "PERSONAL_VPN",
    "APP_GROUPS",
    "HEALTHKIT",
    "HOMEKIT",
    "WIRELESS_ACCESSORY_CONFIGURATION",
    "APPLE_PAY",
    "DATA_PROTECTION",
    "SIRIKIT",
    "NETWORK_EXTENSIONS",
    "MULTIPATH",
    "HOT_SPOT",
    "NFC_TAG_READING",
    "CLASSKIT",
    "AUTOFILL_CREDENTIAL_PROVIDER",
    "ACCESS_WIFI_INFORMATION",
    "NETWORK_CUSTOM_PROTOCOL",
    "COREMEDIA_HLS_LOW_LATENCY",
    "SYSTEM_EXTENSION_INSTALL",
    "USER_MANAGEMENT",
    "APPLE_ID_AUTH",
];

const CONTAINER_NOTE: &str = "The App Store Connect API has no iCloud container endpoints: it cannot list or create iCloud containers and cannot link a container (or an app group, merchant ID or Sign in with Apple group) to a bundle ID. Enabling ICLOUD here only switches the capability on; create the container and associate it with the App ID in the Apple Developer portal (Certificates, Identifiers & Profiles > Identifiers > the App ID > iCloud > Configure).";

const REGENERATE_NOTE: &str = "Changing an App ID's capabilities invalidates its existing provisioning profiles (profileState INVALID); create a new profile afterwards.";

const PLATFORMS: &[&str] = &["IOS", "MAC_OS", "UNIVERSAL"];

fn settings_schema() -> Field {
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
    .describe("Capability settings as Apple expects them, e.g. iCloud with CloudKit: [{ key: 'ICLOUD_VERSION', options: [{ key: 'XCODE_6', enabled: true }] }] (XCODE_6 is the portal's 'Include CloudKit support' option, XCODE_5 the legacy one); Data Protection: [{ key: 'DATA_PROTECTION_PERMISSION_LEVEL', options: [{ key: 'COMPLETE_PROTECTION', enabled: true }] }]. Capabilities without settings (e.g. PUSH_NOTIFICATIONS) need none.")
}

fn pick(source: &Value, keys: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    for key in keys {
        if let Some(v) = source.get(*key) {
            out.insert((*key).to_string(), v.clone());
        }
    }
    out
}

fn clean_settings(settings: &Value) -> Value {
    let items = settings.as_array().map(Vec::as_slice).unwrap_or_default();
    Value::Array(
        items
            .iter()
            .map(|item| {
                let mut out = pick(item, &["key"]);
                if let Some(Value::Array(options)) = item.get("options") {
                    let options = options
                        .iter()
                        .map(|o| Value::Object(pick(o, &["key", "enabled"])))
                        .collect();
                    out.insert("options".to_string(), Value::Array(options));
                }
                Value::Object(out)
            })
            .collect(),
    )
}

fn data_of(res: &Value) -> Value {
    flatten_resource(res.get("data"))
}

fn flat_all(items: &[Value]) -> Vec<Value> {
    items.iter().map(|d| flatten_resource(Some(d))).collect()
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| match v {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
        Some(other) => other.to_string(),
    }
}

fn without_content(flat: Value) -> Result<(Map<String, Value>, Option<Value>)> {
    match flat {
        Value::Object(mut map) => {
            let content = map.shift_remove("profileContent");
            Ok((map, content))
        }
        _ => Err(Error::named(
            "TypeError",
            "Cannot destructure property 'profileContent' of 'flattenResource(...)' as it is null.",
        )),
    }
}

fn io_message(e: &io::Error, syscall: &str, path: &str) -> Error {
    let (code, text) = match e.raw_os_error() {
        Some(2) => ("ENOENT", "no such file or directory"),
        Some(13) => ("EACCES", "permission denied"),
        Some(17) => ("EEXIST", "file already exists"),
        Some(20) => ("ENOTDIR", "not a directory"),
        Some(21) => ("EISDIR", "illegal operation on a directory"),
        Some(28) => ("ENOSPC", "no space left on device"),
        Some(30) => ("EROFS", "read-only file system"),
        _ => return Error::new(format!("{e}, {syscall} '{path}'")),
    };
    Error::new(format!("{code}: {text}, {syscall} '{path}'"))
}

fn lexical(base: &str, name: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let joined = if name.starts_with('/') {
        name.to_string()
    } else {
        format!("{base}/{name}")
    };
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

fn dirname(path: &str) -> String {
    match path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => path[..i].to_string(),
    }
}

fn basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
}

fn extname(path: &str) -> String {
    let base = basename(path);
    match base.rfind('.') {
        Some(i) if i > 0 && base != ".." => base[i..].to_string(),
        _ => String::new(),
    }
}

fn is_inside(base: &str, candidate: &str) -> bool {
    base == "/"
        || candidate == base
        || candidate
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let state = RandomState::new();
    let mut parts = Vec::new();
    for i in 0..4u8 {
        let mut hasher = state.build_hasher();
        hasher.write_u8(i);
        hasher.write_u32(std::process::id());
        parts.push(format!("{:016x}", hasher.finish()));
    }
    let all = parts.concat();
    format!(
        "{}-{}-{}-{}-{}",
        &all[0..8],
        &all[8..12],
        &all[12..16],
        &all[16..20],
        &all[20..32]
    )
}

fn create_new(path: &Path) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn write_temp(temp: &str, dest: &str, bytes: &[u8]) -> Result<()> {
    let mut file = create_new(Path::new(temp)).map_err(|e| io_message(&e, "open", temp))?;
    file.write_all(bytes)
        .map_err(|e| io_message(&e, "write", temp))?;
    drop(file);
    fs::rename(temp, dest).map_err(|e| io_message(&e, "rename", &format!("{temp}' -> '{dest}")))
}

fn save_profile(
    download_dir: Option<&str>,
    file_name: &str,
    bytes: &[u8],
    overwrite: bool,
) -> Result<String> {
    let Some(download_dir) = download_dir.filter(|d| !d.is_empty()) else {
        return Err(Error::new(
            "Saving to disk is disabled because ASC_DOWNLOAD_DIR is not set. Set ASC_DOWNLOAD_DIR to the directory profiles may be written to, or pass return_base64 instead.",
        ));
    };
    if file_name.contains('\0') {
        return Err(Error::new("file_name contains a NUL byte"));
    }
    if file_name.starts_with('/') {
        return Err(Error::new(format!(
            "{file_name} must be relative to ASC_DOWNLOAD_DIR"
        )));
    }
    if extname(file_name).to_lowercase() != ".mobileprovision" {
        return Err(Error::new(format!(
            "{file_name}: only .mobileprovision files can be written"
        )));
    }
    let real = |p: &str| -> Result<String> {
        fs::canonicalize(p)
            .map(|r| r.to_string_lossy().into_owned())
            .map_err(|e| io_message(&e, "realpath", p))
    };
    let base = real(download_dir)?;
    let target = lexical(&base, file_name);
    let parent = real(&dirname(&target))?;
    if !is_inside(&base, &parent) {
        return Err(Error::new(format!(
            "{file_name} is outside ASC_DOWNLOAD_DIR"
        )));
    }
    let name = basename(&target).to_string();
    let dest = if parent == "/" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    };
    if let Ok(existing) = fs::symlink_metadata(&dest) {
        if existing.file_type().is_symlink() {
            return Err(Error::new(format!("{file_name} is a symbolic link")));
        }
        if !existing.is_file() {
            return Err(Error::new(format!("{file_name} is not a regular file")));
        }
        if !overwrite {
            return Err(Error::new(format!(
                "{file_name} already exists; pass overwrite to replace it"
            )));
        }
    }
    if overwrite {
        let temp = format!("{parent}/.{name}.{}.tmp", random_token());
        let written = write_temp(&temp, &dest, bytes);
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written?;
    } else {
        let mut file = create_new(Path::new(&dest)).map_err(|e| io_message(&e, "open", &dest))?;
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            let _ = fs::remove_file(&dest);
            return Err(io_message(&e, "write", &dest));
        }
    }
    Ok(dest)
}

async fn list_flat(
    client: &AppStoreConnectClient,
    path: &str,
    params: Params,
    key: &str,
) -> Result<Value> {
    let all = client.get_all_default(path, &params).await?;
    Ok(count_list(key, flat_all(&all.data)))
}

fn limit_of(a: &Args) -> i64 {
    a.int("limit").unwrap_or(100)
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "list_devices",
        "List registered devices (name, platform, UDID, class, model, status). Filter by platform or status.",
        shape(vec![
            (
                "platform",
                enumeration(PLATFORMS)
                    .optional()
                    .describe("Filter by device platform"),
            ),
            (
                "status",
                enumeration(&["ENABLED", "DISABLED"])
                    .optional()
                    .describe("Filter by device status"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max devices (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[devices]", DEVICE_FIELDS)
                .set("limit", limit_of(&a))
                .when("filter[platform]", a.str("platform"))
                .when("filter[status]", a.str("status"));
            Ok(ok(list_flat(&ctx.client, "/devices", params, "devices").await?))
        },
    );

    r.tool(
        "list_certificates",
        format!("List signing certificates (id, certificateType, name, platform, serial number, expiry, activated). Filter by certificate type. The id is what create_profile takes in certificate_ids; a certificate whose type is IOS_DEVELOPMENT or DEVELOPMENT cannot sign an App Store build. {CERTIFICATE_TYPE_GUIDE}"),
        shape(vec![
            (
                "certificate_type",
                enumeration(CERTIFICATE_TYPES)
                    .optional()
                    .describe("Filter by type, e.g. 'IOS_DISTRIBUTION', 'IOS_DEVELOPMENT', 'DISTRIBUTION'"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max certificates (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[certificates]", CERTIFICATE_FIELDS)
                .set("limit", limit_of(&a))
                .when("filter[certificateType]", a.str("certificate_type"));
            Ok(ok(
                list_flat(&ctx.client, "/certificates", params, "certificates").await?
            ))
        },
    );

    r.tool(
        "list_profiles",
        format!("List provisioning profiles (id, name, platform, profileType, state, UUID, expiry) with their bundle ID. Filter by profile state or type. Use get_profile for one profile's certificates, devices and entitlements. {PROFILE_TYPE_GUIDE}"),
        shape(vec![
            (
                "profile_state",
                enumeration(&["ACTIVE", "INVALID"])
                    .optional()
                    .describe("Filter by profile state"),
            ),
            (
                "profile_type",
                enumeration(PROFILE_TYPES)
                    .optional()
                    .describe("Filter by profile type"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max profiles (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[profiles]", PROFILE_FIELDS)
                .set("fields[bundleIds]", "identifier,name,platform")
                .set("include", "bundleId")
                .set("limit", limit_of(&a))
                .when("filter[profileState]", a.str("profile_state"))
                .when("filter[profileType]", a.str("profile_type"));
            let all = ctx.client.get_all_default("/profiles", &params).await?;
            let profiles = all
                .data
                .iter()
                .map(|d| shape_resource(d, &all.included, &["bundleId"]))
                .collect();
            Ok(ok(count_list("profiles", profiles)))
        },
    );

    r.tool(
        "list_bundle_ids",
        "List registered bundle IDs / App IDs (id, identifier, name, platform, seed ID). Filter by identifier or platform. The id field (not the reverse-DNS identifier) is what get_bundle_id, enable_capability and create_profile take. Apple may match the identifier filter loosely, so check the identifier of each result.",
        shape(vec![
            (
                "identifier",
                string()
                    .optional()
                    .describe("Filter by bundle identifier, e.g. 'com.acme.app'"),
            ),
            (
                "platform",
                enumeration(PLATFORMS)
                    .optional()
                    .describe("Filter by bundle platform"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max bundle IDs (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[bundleIds]", "identifier,name,platform,seedId")
                .set("limit", limit_of(&a))
                .when("filter[identifier]", a.str("identifier"))
                .when("filter[platform]", a.str("platform"));
            Ok(ok(
                list_flat(&ctx.client, "/bundleIds", params, "bundleIds").await?
            ))
        },
    );

    r.tool(
        "get_bundle_id",
        "Get one bundle ID (App ID) with its enabled capabilities (type and settings, e.g. iCloud / push notifications) and its provisioning profiles (id, type, state, expiry). Pass either bundle_id_id (the id from list_bundle_ids) or the reverse-DNS identifier. Capability ids returned here are what update_capability and disable_capability take. iCloud containers are not visible through the API: whether a container is linked to the App ID can only be checked in the developer portal, or from the entitlements inside a profile (get_profile).",
        shape(vec![
            (
                "bundle_id_id",
                string()
                    .optional()
                    .describe("Bundle ID resource id (from list_bundle_ids)"),
            ),
            (
                "identifier",
                string()
                    .optional()
                    .describe("Exact bundle identifier, e.g. 'com.acme.app' (alternative to bundle_id_id)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let bundle_id_id = a.truthy("bundle_id_id");
            let identifier = a.truthy("identifier");
            if bundle_id_id.is_none() && identifier.is_none() {
                return Ok(crate::asc::format::err("Pass either bundle_id_id or identifier."));
            }
            let bundle_id = if let Some(id) = bundle_id_id {
                let params = Params::new().set("fields[bundleIds]", "identifier,name,platform,seedId");
                let res = ctx
                    .client
                    .get(&format!("/bundleIds/{}", encode_uri_component(id)), &params)
                    .await?;
                data_of(&res)
            } else {
                let identifier = identifier.unwrap_or_default();
                let params = Params::new()
                    .set("filter[identifier]", identifier)
                    .set("fields[bundleIds]", "identifier,name,platform,seedId")
                    .set("limit", 200);
                let all = ctx.client.get_all_default("/bundleIds", &params).await?;
                let found = all
                    .data
                    .iter()
                    .find(|d| d.pointer("/attributes/identifier").and_then(Value::as_str) == Some(identifier));
                match found {
                    Some(d) => flatten_resource(Some(d)),
                    None => {
                        return Ok(crate::asc::format::err(format!(
                            "No bundle ID with identifier {identifier} found."
                        )));
                    }
                }
            };
            let id = encode_uri_component(
                bundle_id
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("undefined"),
            );
            let capability_params =
                Params::new().set("fields[bundleIdCapabilities]", "capabilityType,settings");
            let profile_params = Params::new()
                .set("fields[profiles]", PROFILE_FIELDS)
                .set("limit", 200);
            let capability_path = format!("/bundleIds/{id}/bundleIdCapabilities");
            let profile_path = format!("/bundleIds/{id}/profiles");
            let capabilities = ctx
                .client
                .get_all_default(&capability_path, &capability_params)
                .await;
            let profiles = ctx
                .client
                .get_all_default(&profile_path, &profile_params)
                .await;
            let (capabilities, profiles) = (capabilities?, profiles?);
            Ok(ok(json!({
                "bundleId": bundle_id,
                "capabilities": flat_all(&capabilities.data),
                "profiles": flat_all(&profiles.data),
            })))
        },
    );

    r.tool(
        "get_certificate",
        "Get one signing certificate (type, name, platform, serial number, expiry, activated). With include_content the base64 DER certificate (.cer) is returned too, e.g. to build a .p12 together with the private key of the CSR it was created from. Certificate ids come from list_certificates.",
        shape(vec![
            (
                "certificate_id",
                string().describe("Certificate id (from list_certificates)"),
            ),
            (
                "include_content",
                boolean()
                    .optional()
                    .describe("Also return certificateContent (base64 DER). Default false."),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let fields = if a.bool("include_content") == Some(true) {
                format!("{CERTIFICATE_FIELDS},certificateContent")
            } else {
                CERTIFICATE_FIELDS.to_string()
            };
            let path = format!(
                "/certificates/{}",
                encode_uri_component(a.req("certificate_id"))
            );
            let res = ctx
                .client
                .get(&path, &Params::new().set("fields[certificates]", fields))
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "get_profile",
        "Inspect one provisioning profile: type (profileType), state, expiry, bundle ID, the certificates and devices it contains, and the decoded contents of the profile itself (entitlements such as aps-environment, get-task-allow and the iCloud container / service entitlements, team, app identifier, inferred type, certificate serial numbers). Use it to catch a wrong profile type (a development profile has get-task-allow true and a device list; an App Store profile has neither) or a missing iCloud container (no com.apple.developer.icloud-container-identifiers entitlement). The profile content is a CMS-signed property list; it is decoded without verifying the signature, so treat the decoded part as a convenience view of what Apple returned. Profile ids come from list_profiles or get_bundle_id.",
        shape(vec![(
            "profile_id",
            string().describe("Profile id (from list_profiles)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let id = encode_uri_component(a.req("profile_id"));
            let profile_params = Params::new()
                .set("fields[profiles]", format!("{PROFILE_FIELDS},profileContent"))
                .set("fields[bundleIds]", "identifier,name,platform")
                .set("include", "bundleId");
            let device_params = Params::new()
                .set("fields[devices]", DEVICE_FIELDS)
                .set("limit", 200);
            let certificate_params = Params::new()
                .set("fields[certificates]", CERTIFICATE_FIELDS)
                .set("limit", 200);
            let profile_path = format!("/profiles/{id}");
            let device_path = format!("/profiles/{id}/devices");
            let certificate_path = format!("/profiles/{id}/certificates");
            let profile = ctx.client.get(&profile_path, &profile_params).await;
            let devices = ctx
                .client
                .get_all_default(&device_path, &device_params)
                .await;
            let certificates = ctx
                .client
                .get_all_default(&certificate_path, &certificate_params)
                .await;
            let (profile, devices, certificates) = (profile?, devices?, certificates?);
            let resource = match profile.get("data") {
                Some(Value::Object(map)) => map.clone(),
                Some(Value::Null) => {
                    return Err(Error::named(
                        "TypeError",
                        "Cannot read properties of null (reading 'attributes')",
                    ));
                }
                _ => {
                    return Err(Error::named(
                        "TypeError",
                        "Cannot read properties of undefined (reading 'attributes')",
                    ));
                }
            };
            let mut attributes = match resource.get("attributes") {
                Some(Value::Object(map)) => map.clone(),
                _ => Map::new(),
            };
            let content = attributes.shift_remove("profileContent");
            let mut stripped = resource;
            stripped.insert("attributes".to_string(), Value::Object(attributes));
            let shaped = shape_resource(&Value::Object(stripped), included_of(&profile), &["bundleId"]);
            let (decoded, decode_error) = match decode_profile(&js_string(content.as_ref())) {
                Ok(v) => (v, None),
                Err(message) => (Value::Null, Some(message)),
            };
            let mut out = Map::new();
            out.insert("profile".to_string(), shaped);
            out.insert(
                "certificates".to_string(),
                Value::Array(flat_all(&certificates.data)),
            );
            out.insert(
                "devices".to_string(),
                json!({ "count": devices.data.len(), "items": flat_all(&devices.data) }),
            );
            out.insert("decoded".to_string(), decoded);
            if let Some(message) = decode_error.filter(|m| !m.is_empty()) {
                out.insert("decodeError".to_string(), Value::String(message));
            }
            Ok(ok(Value::Object(out)))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "register_bundle_id",
        "Writes. Register a new bundle ID (App ID) in the developer account. The identifier is permanent (only the name can be changed later). Returns the new id, which enable_capability and create_profile take. Registering a bundle ID does not create the app record in App Store Connect; the API cannot do that, create the app in the App Store Connect web UI.",
        shape(vec![
            (
                "identifier",
                string().describe("Reverse-DNS identifier, e.g. 'com.acme.app' (a trailing '.*' makes a wildcard)"),
            ),
            ("name", string().describe("Display name in the developer portal")),
            (
                "platform",
                enumeration(PLATFORMS).describe(
                    "IOS for iOS/iPadOS/tvOS/watchOS/visionOS apps, MAC_OS for macOS, UNIVERSAL for both",
                ),
            ),
            (
                "seed_id",
                string()
                    .optional()
                    .describe("App ID prefix (team ID); defaults to the team's"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let mut attributes = Map::new();
            attributes.insert("identifier".to_string(), json!(a.req("identifier")));
            attributes.insert("name".to_string(), json!(a.req("name")));
            attributes.insert("platform".to_string(), json!(a.req("platform")));
            if let Some(seed) = a.str("seed_id") {
                attributes.insert("seedId".to_string(), json!(seed));
            }
            let res = ctx
                .client
                .post(
                    "/bundleIds",
                    &json!({ "data": { "type": "bundleIds", "attributes": attributes } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "update_bundle_id",
        "Writes. Rename a bundle ID (the display name only; the identifier cannot be changed). bundle_id_id comes from list_bundle_ids.",
        shape(vec![
            (
                "bundle_id_id",
                string().describe("Bundle ID resource id (from list_bundle_ids)"),
            ),
            ("name", string().describe("New display name")),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let id = a.req("bundle_id_id");
            let res = ctx
                .client
                .patch(
                    &format!("/bundleIds/{}", encode_uri_component(id)),
                    &json!({ "data": { "type": "bundleIds", "id": id, "attributes": { "name": a.req("name") } } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "delete_bundle_id",
        "Writes, destructive and permanent. Delete a bundle ID (App ID). Its capabilities and settings are lost and its provisioning profiles become unusable. Apple only allows this for bundle IDs used for development: it fails for a bundle ID that is used by an app in App Store Connect. bundle_id_id comes from list_bundle_ids.",
        shape(vec![(
            "bundle_id_id",
            string().describe("Bundle ID resource id (from list_bundle_ids)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("bundle_id_id");
            ctx.client
                .delete(&format!("/bundleIds/{}", encode_uri_component(id)), None)
                .await?;
            Ok(ok(json!({ "deleted": id })))
        },
    );

    r.tool(
        "enable_capability",
        format!("Writes. Enable a capability (App ID service) on a bundle ID, e.g. PUSH_NOTIFICATIONS, ICLOUD (with CloudKit via settings), ASSOCIATED_DOMAINS, APP_GROUPS, IN_APP_PURCHASE, HEALTHKIT. bundle_id_id comes from list_bundle_ids / register_bundle_id; the capability type is one of the enum values. Some capabilities take settings (see the settings parameter). {CONTAINER_NOTE} {REGENERATE_NOTE} Returns the capability resource; its id is what update_capability and disable_capability take."),
        shape(vec![
            (
                "bundle_id_id",
                string().describe("Bundle ID resource id (from list_bundle_ids)"),
            ),
            (
                "capability_type",
                enumeration(CAPABILITY_TYPES).describe("Capability to enable"),
            ),
            ("settings", settings_schema().optional()),
        ]),
        CREATE,
        |ctx, a| async move {
            let mut attributes = Map::new();
            attributes.insert(
                "capabilityType".to_string(),
                json!(a.req("capability_type")),
            );
            if let Some(settings) = a.value("settings") {
                attributes.insert("settings".to_string(), clean_settings(settings));
            }
            let res = ctx
                .client
                .post(
                    "/bundleIdCapabilities",
                    &json!({ "data": {
                        "type": "bundleIdCapabilities",
                        "attributes": attributes,
                        "relationships": { "bundleId": { "data": { "type": "bundleIds", "id": a.req("bundle_id_id") } } },
                    } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "update_capability",
        format!("Writes. Replace the settings of a capability that is already enabled on a bundle ID (e.g. switch iCloud between its CloudKit options, or change the Data Protection level). capability_id comes from get_bundle_id. {CONTAINER_NOTE} {REGENERATE_NOTE}"),
        shape(vec![
            (
                "capability_id",
                string().describe("Capability id (from get_bundle_id)"),
            ),
            ("settings", settings_schema()),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let id = a.req("capability_id");
            let settings = a.value("settings").map_or(json!([]), clean_settings);
            let res = ctx
                .client
                .patch(
                    &format!("/bundleIdCapabilities/{}", encode_uri_component(id)),
                    &json!({ "data": { "type": "bundleIdCapabilities", "id": id, "attributes": { "settings": settings } } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "disable_capability",
        format!("Writes, destructive. Disable a capability on a bundle ID. The capability and its settings are removed from the App ID (for iCloud this also drops the container association made in the portal, which the API cannot restore). {REGENERATE_NOTE} capability_id comes from get_bundle_id."),
        shape(vec![(
            "capability_id",
            string().describe("Capability id (from get_bundle_id)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("capability_id");
            ctx.client
                .delete(
                    &format!("/bundleIdCapabilities/{}", encode_uri_component(id)),
                    None,
                )
                .await?;
            Ok(ok(json!({ "deleted": id })))
        },
    );

    r.tool(
        "create_certificate",
        format!("Writes. Create a signing certificate from a certificate signing request (PEM). Generate the key and CSR yourself, e.g. 'openssl req -new -newkey rsa:2048 -nodes -keyout dist.key -out dist.csr -subj \"/CN=Distribution\"'; keep the private key, Apple never sees it. Returns the certificate including its base64 DER content (certificateContent, a .cer) and id (for create_profile). Apple limits how many active certificates of a type may exist, so this can fail until an old one is revoked in the developer portal (revocation is deliberately not offered here). {CERTIFICATE_TYPE_GUIDE}"),
        shape(vec![
            (
                "certificate_type",
                enumeration(CERTIFICATE_TYPES).describe("Type of certificate to create"),
            ),
            (
                "csr_content",
                string().describe("PEM text of the certificate signing request"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let res = ctx
                .client
                .post(
                    "/certificates",
                    &json!({ "data": {
                        "type": "certificates",
                        "attributes": {
                            "certificateType": a.req("certificate_type"),
                            "csrContent": js_trim(a.req("csr_content")),
                        },
                    } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "create_profile",
        format!("Writes. Create a provisioning profile for a bundle ID and certificates. Choosing the wrong profile_type is the classic mistake (a Development profile cannot be used to ship a build); for an App Store / TestFlight release use IOS_APP_STORE with a distribution certificate (IOS_DISTRIBUTION or DISTRIBUTION from list_certificates) and no devices. {PROFILE_TYPE_GUIDE} bundle_id_id comes from list_bundle_ids, certificate_ids from list_certificates, device_ids from list_devices. Enable the needed capabilities (and link the iCloud container in the portal) BEFORE creating the profile, because its entitlements are fixed at creation. Returns the profile without its content; verify it with get_profile and export it with download_profile."),
        shape(vec![
            ("name", string().describe("Profile name")),
            (
                "profile_type",
                enumeration(PROFILE_TYPES).describe("Profile type (see the tool description)"),
            ),
            (
                "bundle_id_id",
                string().describe("Bundle ID resource id (from list_bundle_ids)"),
            ),
            (
                "certificate_ids",
                array(string())
                    .min(1)
                    .describe("Certificate ids (from list_certificates); must match the profile type"),
            ),
            (
                "device_ids",
                array(string())
                    .optional()
                    .describe("Device ids (from list_devices); required for *_DEVELOPMENT and *_ADHOC types"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let profile_type = a.req("profile_type");
            let needs_devices =
                profile_type.ends_with("_APP_DEVELOPMENT") || profile_type.ends_with("_APP_ADHOC");
            let device_ids = a.strings("device_ids");
            if needs_devices && device_ids.is_empty() {
                return Ok(crate::asc::format::err(format!(
                    "{profile_type} profiles need device_ids (see list_devices)."
                )));
            }
            if !needs_devices && !device_ids.is_empty() {
                return Ok(crate::asc::format::err(format!(
                    "{profile_type} profiles do not contain devices; omit device_ids."
                )));
            }
            let refs = |kind: &str, ids: Vec<String>| -> Value {
                json!({ "data": ids.into_iter().map(|id| json!({ "type": kind, "id": id })).collect::<Vec<_>>() })
            };
            let mut relationships = Map::new();
            relationships.insert(
                "bundleId".to_string(),
                json!({ "data": { "type": "bundleIds", "id": a.req("bundle_id_id") } }),
            );
            relationships.insert(
                "certificates".to_string(),
                refs("certificates", a.strings("certificate_ids")),
            );
            if needs_devices {
                relationships.insert("devices".to_string(), refs("devices", device_ids));
            }
            let res = ctx
                .client
                .post(
                    "/profiles",
                    &json!({ "data": {
                        "type": "profiles",
                        "attributes": { "name": a.req("name"), "profileType": profile_type },
                        "relationships": relationships,
                    } }),
                )
                .await?;
            Ok(ok(Value::Object(without_content(data_of(&res))?.0)))
        },
    );

    r.tool(
        "delete_profile",
        "Writes, destructive and permanent. Delete a provisioning profile; it cannot be restored (create a new one instead). Profile ids come from list_profiles.",
        shape(vec![(
            "profile_id",
            string().describe("Profile id (from list_profiles)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("profile_id");
            ctx.client
                .delete(&format!("/profiles/{}", encode_uri_component(id)), None)
                .await?;
            Ok(ok(json!({ "deleted": id })))
        },
    );

    r.tool(
        "download_profile",
        "Writes to the local disk. Export a provisioning profile as a .mobileprovision file and/or as base64. With file_name the file is written inside the directory set in ASC_DOWNLOAD_DIR (relative path, must end in .mobileprovision, the target directory must already exist, symbolic links are never followed and an existing file is only replaced with overwrite). With return_base64 the content is returned in the result instead, without touching the disk. At least one of the two is required. Install on a Mac by copying the file to ~/Library/MobileDevice/Provisioning Profiles/<uuid>.mobileprovision. Profile ids come from list_profiles.",
        shape(vec![
            ("profile_id", string().describe("Profile id (from list_profiles)")),
            (
                "file_name",
                string()
                    .optional()
                    .describe("File to write inside ASC_DOWNLOAD_DIR, e.g. 'MyApp_AppStore.mobileprovision'"),
            ),
            (
                "overwrite",
                boolean()
                    .optional()
                    .describe("Replace an existing file (default false)"),
            ),
            (
                "return_base64",
                boolean()
                    .optional()
                    .describe("Return the content base64-encoded"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let file_name = a.truthy("file_name");
            let return_base64 = a.bool("return_base64") == Some(true);
            if file_name.is_none() && !return_base64 {
                return Ok(crate::asc::format::err(
                    "Pass file_name to write a file and/or return_base64 to get the content.",
                ));
            }
            let params = Params::new().set("fields[profiles]", "name,profileType,uuid,profileContent");
            let res = ctx
                .client
                .get(
                    &format!("/profiles/{}", encode_uri_component(a.req("profile_id"))),
                    &params,
                )
                .await?;
            let (mut info_map, content) = without_content(data_of(&res))?;
            let bytes = decode_base64(&js_string(content.as_ref()));
            if bytes.is_empty() || bytes[0] != 0x30 {
                return Ok(crate::asc::format::err(
                    "Apple returned no usable profile content (is the profile INVALID?).",
                ));
            }
            let saved_to = match file_name {
                Some(name) => Some(save_profile(
                    ctx.download_dir.as_deref(),
                    name,
                    &bytes,
                    a.bool("overwrite") == Some(true),
                )?),
                None => None,
            };
            info_map.insert("bytes".to_string(), json!(bytes.len()));
            if let Some(saved) = saved_to.filter(|s| !s.is_empty()) {
                info_map.insert("savedTo".to_string(), json!(saved));
            }
            if return_base64 {
                info_map.insert(
                    "contentBase64".to_string(),
                    json!(base64::engine::general_purpose::STANDARD.encode(&bytes)),
                );
            }
            Ok(ok(Value::Object(info_map)))
        },
    );

    r.tool(
        "register_device",
        "Writes. Register a device by UDID so it can be added to development and ad hoc profiles. Registered devices count toward the annual device limit, and a device cannot be deleted later, only disabled (update_device). Returns the device id used by create_profile.",
        shape(vec![
            ("name", string().describe("Device name")),
            ("udid", string().describe("Device UDID")),
            (
                "platform",
                enumeration(PLATFORMS)
                    .describe("Device platform (IOS also covers iPadOS, tvOS, watchOS, visionOS)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let res = ctx
                .client
                .post(
                    "/devices",
                    &json!({ "data": {
                        "type": "devices",
                        "attributes": { "name": a.req("name"), "udid": a.req("udid"), "platform": a.req("platform") },
                    } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );

    r.tool(
        "update_device",
        "Writes. Rename a device and/or enable or disable it. A disabled device still counts toward the annual device limit. Device ids come from list_devices.",
        shape(vec![
            ("device_id", string().describe("Device id (from list_devices)")),
            ("name", string().optional().describe("New device name")),
            (
                "status",
                enumeration(&["ENABLED", "DISABLED"])
                    .optional()
                    .describe("New status"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let mut attributes = Map::new();
            if let Some(name) = a.str("name") {
                attributes.insert("name".to_string(), json!(name));
            }
            if let Some(status) = a.str("status") {
                attributes.insert("status".to_string(), json!(status));
            }
            if attributes.is_empty() {
                return Ok(crate::asc::format::err("Pass name and/or status."));
            }
            let id = a.req("device_id");
            let res = ctx
                .client
                .patch(
                    &format!("/devices/{}", encode_uri_component(id)),
                    &json!({ "data": { "type": "devices", "id": id, "attributes": attributes } }),
                )
                .await?;
            Ok(ok(data_of(&res)))
        },
    );
}
