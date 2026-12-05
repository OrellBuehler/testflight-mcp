use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::asc::client::AppStoreConnectClient;
use crate::asc::files::{UploadRule, error_message, md5_hex, read_bytes, resolve_upload_file};
use crate::asc::format::{
    defined, encode_uri_component, find_included, flatten_resource, many_refs, ok, stringify,
};
use crate::asc::params::Params;
use crate::error::{Error, Result};
use crate::registry::{Args, Ctx, Registry};
use crate::schema::{array, boolean, shape, string};
use crate::tools::shared::{DESTRUCTIVE, READ_ONLY};

const SCREENSHOT_FIELDS: &str = "fileName,fileSize,assetDeliveryState,sourceFileChecksum";
const MAX_SET_SIZE: usize = 10;
const MAX_FILE_BYTES: u64 = 30 * 1024 * 1024;
pub const IMAGE_EXTENSIONS: &[&str] = &[".png", ".jpg", ".jpeg"];
const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG_MAGIC: [u8; 3] = [0xff, 0xd8, 0xff];

const UPLOAD_RULE: UploadRule = UploadRule {
    tool: "upload_app_screenshots",
    what: "screenshots",
    kinds: "PNG/JPEG",
    extensions: IMAGE_EXTENSIONS,
    max_bytes: MAX_FILE_BYTES,
};

pub struct UploadOperation {
    pub method: String,
    pub url: String,
    pub length: Option<f64>,
    pub offset: Option<f64>,
    pub headers: Vec<(String, String)>,
}

pub struct ImageFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Null) => "null".to_string(),
        _ => "undefined".to_string(),
    }
}

pub fn id_of(resource: &Value) -> String {
    text_of(resource.get("id"))
}

pub fn upload_operations(attributes: Option<&Value>) -> Vec<UploadOperation> {
    let Some(Value::Array(items)) = attributes.and_then(|a| a.get("uploadOperations")) else {
        return Vec::new();
    };
    items
        .iter()
        .map(|op| {
            let mut headers: Vec<(String, String)> = Vec::new();
            if let Some(Value::Array(list)) = op.get("requestHeaders") {
                for h in list {
                    let name = text_of(h.get("name"));
                    let value = text_of(h.get("value"));
                    match headers.iter_mut().find(|(k, _)| *k == name) {
                        Some(slot) => slot.1 = value,
                        None => headers.push((name, value)),
                    }
                }
            }
            UploadOperation {
                method: op
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or("GET")
                    .to_string(),
                url: text_of(op.get("url")),
                length: op.get("length").and_then(Value::as_f64),
                offset: op.get("offset").and_then(Value::as_f64),
                headers,
            }
        })
        .collect()
}

fn clamp(position: f64, len: usize) -> usize {
    let position = if position.is_nan() {
        0.0
    } else {
        position.trunc()
    };
    let len_f = len as f64;
    if position < 0.0 {
        (len_f + position).max(0.0) as usize
    } else {
        position.min(len_f) as usize
    }
}

pub fn subarray(bytes: &[u8], offset: Option<f64>, length: Option<f64>) -> Vec<u8> {
    let start = clamp(offset.unwrap_or(0.0), bytes.len());
    let end = match (offset, length) {
        (Some(o), Some(l)) => clamp(o + l, bytes.len()),
        _ => 0,
    };
    if end > start {
        bytes[start..end].to_vec()
    } else {
        Vec::new()
    }
}

async fn list_sets(client: &AppStoreConnectClient, localization_id: &str) -> Result<Vec<Value>> {
    let path = format!(
        "/appStoreVersionLocalizations/{}/appScreenshotSets",
        encode_uri_component(localization_id)
    );
    let params = Params::new()
        .set("include", "appScreenshots")
        .set("fields[appScreenshots]", SCREENSHOT_FIELDS)
        .set("limit", 50);
    let all = client.get_all_default(&path, &params).await?;
    Ok(all
        .data
        .iter()
        .map(|set| {
            let shots: Vec<Value> = many_refs(
                set.get("relationships")
                    .and_then(|r| r.get("appScreenshots")),
            )
            .into_iter()
            .filter_map(|r| find_included(&all.included, Some(r)))
            .map(|s| flatten_resource(Some(s)))
            .collect();
            let mut out = match flatten_resource(Some(set)) {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            out.insert("screenshots".to_string(), Value::Array(shots));
            Value::Object(out)
        })
        .collect())
}

pub async fn load_images(
    upload_dir: Option<&str>,
    paths: &[String],
    rule: &UploadRule,
) -> Result<Vec<ImageFile>> {
    let mut files = Vec::new();
    for path in paths {
        let file = resolve_upload_file(upload_dir, path, rule).await?;
        let bytes = read_bytes(&file.real, 0, usize::MAX).await?;
        if bytes.len() as u64 > rule.max_bytes {
            return Err(Error::new(format!(
                "{path} is larger than {} MB",
                crate::asc::files::js_number(rule.max_bytes as f64 / 1024.0 / 1024.0)
            )));
        }
        if !bytes.starts_with(&PNG_MAGIC) && !bytes.starts_with(&JPEG_MAGIC) {
            return Err(Error::new(format!("{path} is not a PNG or JPEG image")));
        }
        files.push(ImageFile {
            name: file.name,
            bytes,
        });
    }
    Ok(files)
}

async fn delete_screenshots(
    client: &AppStoreConnectClient,
    ids: &[String],
) -> (Vec<String>, Vec<String>) {
    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    for id in ids {
        match client
            .delete(
                &format!("/appScreenshots/{}", encode_uri_component(id)),
                None,
            )
            .await
        {
            Ok(()) => deleted.push(id.clone()),
            Err(_) => failed.push(id.clone()),
        }
    }
    (deleted, failed)
}

async fn upload_files(
    client: &AppStoreConnectClient,
    files: &[ImageFile],
    set_id: &str,
    reserved: &mut Vec<String>,
    uploaded: &mut Vec<Value>,
) -> Result<()> {
    for ImageFile { name, bytes } in files {
        let reservation = client
            .post(
                "/appScreenshots",
                &json!({
                    "data": {
                        "type": "appScreenshots",
                        "attributes": { "fileName": name, "fileSize": bytes.len() },
                        "relationships": {
                            "appScreenshotSet": { "data": { "type": "appScreenshotSets", "id": set_id } }
                        }
                    }
                }),
            )
            .await?;
        let shot = reservation.get("data").cloned().unwrap_or(Value::Null);
        let shot_id = shot.get("id").cloned().unwrap_or(Value::Null);
        reserved.push(id_of(&shot));
        for op in upload_operations(shot.get("attributes")) {
            client
                .upload_part(
                    &op.url,
                    &op.method,
                    &op.headers,
                    subarray(bytes, op.offset, op.length),
                    None,
                )
                .await?;
        }
        let committed = client
            .patch(
                &format!("/appScreenshots/{}", encode_uri_component(&id_of(&shot))),
                &json!({
                    "data": {
                        "type": "appScreenshots",
                        "id": shot_id,
                        "attributes": { "uploaded": true, "sourceFileChecksum": md5_hex(bytes) }
                    }
                }),
            )
            .await?;
        let result = flatten_resource(committed.get("data"));
        let delivery = result.get("assetDeliveryState");
        if delivery
            .and_then(|d| d.get("state"))
            .and_then(Value::as_str)
            == Some("FAILED")
        {
            return Err(Error::new(format!(
                "App Store Connect rejected {name}: {}",
                stringify(delivery.cloned().unwrap_or(Value::Null))
            )));
        }
        uploaded.push(defined(vec![
            ("id", Some(shot_id)),
            ("fileName", result.get("fileName").cloned()),
            ("assetDeliveryState", delivery.cloned()),
        ]));
    }
    Ok(())
}

async fn upload_screenshots(ctx: Arc<Ctx>, a: Args) -> Result<rmcp::model::CallToolResult> {
    let client = &ctx.client;
    let localization_id = a.req("localization_id");
    let display_type = a.req("display_type");
    let file_paths = a.strings("file_paths");
    let replace_existing = a.bool("replace_existing").unwrap_or(false);
    let delete_first = a.bool("delete_first").unwrap_or(false);
    let files = load_images(ctx.upload_dir.as_deref(), &file_paths, &UPLOAD_RULE).await?;
    let sets = list_sets(client, localization_id).await?;
    let mut set: Option<Value> = sets
        .into_iter()
        .find(|s| s.get("screenshotDisplayType").and_then(Value::as_str) == Some(display_type));
    let previous: Vec<String> = set
        .as_ref()
        .and_then(|s| s.get("screenshots"))
        .and_then(Value::as_array)
        .map(|shots| shots.iter().map(id_of).collect())
        .unwrap_or_default();
    let overflow = previous.len() as i64 + files.len() as i64 - MAX_SET_SIZE as i64;
    if overflow > 0 && !replace_existing {
        return Err(Error::new(format!(
            "The {display_type} set already has {} screenshots; adding {} would exceed {MAX_SET_SIZE}. Use replace_existing.",
            previous.len(),
            files.len()
        )));
    }
    if overflow > 0 && !delete_first {
        return Err(Error::new(format!(
            "The {display_type} set has {} screenshots and holds at most {MAX_SET_SIZE}, so {} new ones cannot be uploaded before the previous ones are deleted. Nothing was changed. Pass delete_first: true to delete {overflow} of the previous screenshots before uploading; those are lost if an upload then fails.",
            previous.len(),
            files.len()
        )));
    }
    if set.is_none() {
        let created = client
            .post(
                "/appScreenshotSets",
                &json!({
                    "data": {
                        "type": "appScreenshotSets",
                        "attributes": { "screenshotDisplayType": display_type },
                        "relationships": {
                            "appStoreVersionLocalization": {
                                "data": { "type": "appStoreVersionLocalizations", "id": localization_id }
                            }
                        }
                    }
                }),
            )
            .await?;
        let mut map = match flatten_resource(created.get("data")) {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        map.insert("screenshots".to_string(), json!([]));
        set = Some(Value::Object(map));
    }
    let set_id = set
        .as_ref()
        .map(|s| text_of(s.get("id")))
        .unwrap_or_default();

    let mut deleted: Vec<String> = Vec::new();
    if overflow > 0 {
        let start = previous.len().saturating_sub(overflow as usize);
        let (done, failed) = delete_screenshots(client, &previous[start..]).await;
        deleted.extend(done);
        if !failed.is_empty() {
            return Err(Error::new(format!(
                "Could not delete previous screenshots {} to make room; nothing was uploaded. Deleted: {}.",
                failed.join(", "),
                if deleted.is_empty() {
                    "none".to_string()
                } else {
                    deleted.join(", ")
                }
            )));
        }
    }

    let mut uploaded: Vec<Value> = Vec::new();
    let mut reserved: Vec<String> = Vec::new();
    if let Err(e) = upload_files(client, &files, &set_id, &mut reserved, &mut uploaded).await {
        let (removed, failed) = delete_screenshots(client, &reserved).await;
        let mut message = format!(
            "Upload failed: {}. Removed {} partial upload(s)",
            error_message(&e),
            removed.len()
        );
        if !failed.is_empty() {
            message.push_str(&format!("; could not remove {}", failed.join(", ")));
        }
        if deleted.is_empty() {
            message.push_str(". The previous screenshots were left intact.");
        } else {
            message.push_str(&format!(
                ". Previous screenshots {} were already deleted (delete_first); the others were left intact.",
                deleted.join(", ")
            ));
        }
        return Err(Error::new(message));
    }

    if replace_existing {
        let rest: Vec<String> = previous
            .iter()
            .filter(|id| !deleted.contains(id))
            .cloned()
            .collect();
        let (done, failed) = delete_screenshots(client, &rest).await;
        deleted.extend(done);
        if !failed.is_empty() {
            return Err(Error::new(format!(
                "Uploaded {} but could not delete previous screenshots {}; they are still in the set.",
                uploaded.iter().map(id_of).collect::<Vec<_>>().join(", "),
                failed.join(", ")
            )));
        }
    }
    Ok(ok(json!({
        "screenshotSetId": set_id,
        "displayType": display_type,
        "uploaded": uploaded,
        "deleted": deleted,
    })))
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "list_app_screenshot_sets",
        "List the App Store screenshot sets of an App Store version localization: one set per display type (e.g. APP_IPHONE_65, APP_IPAD_PRO_3GEN_129, APP_WATCH_ULTRA) with its screenshots in display order, including each screenshot's file name and assetDeliveryState (processing state).",
        shape(vec![(
            "localization_id",
            string().describe(
                "App Store version localization ID (from list_app_store_version_localizations)",
            ),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let sets = list_sets(&ctx.client, a.req("localization_id")).await?;
            Ok(ok(json!({ "count": sets.len(), "sets": sets })))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "upload_app_screenshots",
        "Writes. Upload local PNG/JPEG files as App Store screenshots to one display type of an App Store version localization, in the given order. Files must be inside the directory set in ASC_UPLOAD_DIR (max 30 MB each). Creates the screenshot set if it does not exist. Without replace_existing the files are appended (a set holds at most 10). With replace_existing the new files are uploaded first and the set's previous screenshots are deleted only after every upload succeeded; if an upload fails, the partial uploads are removed and the previous screenshots stay. When old and new together exceed 10 the call fails without changing anything unless delete_first is set. Returns each uploaded screenshot with its assetDeliveryState and the IDs of deleted screenshots; Apple processes uploads asynchronously, so check again with list_app_screenshot_sets.",
        shape(vec![
            (
                "localization_id",
                string().describe(
                    "App Store version localization ID (from list_app_store_version_localizations)",
                ),
            ),
            (
                "display_type",
                string().describe(
                    "Screenshot display type, e.g. APP_IPHONE_67, APP_IPHONE_65, APP_IPAD_PRO_3GEN_129, APP_WATCH_ULTRA",
                ),
            ),
            (
                "file_paths",
                array(string())
                    .min(1)
                    .max(MAX_SET_SIZE as u64)
                    .describe(
                        "Paths of the .png/.jpg/.jpeg files inside ASC_UPLOAD_DIR (absolute, or relative to it), in display order",
                    ),
            ),
            (
                "replace_existing",
                boolean().optional().describe(
                    "Delete the set's previous screenshots once the new ones are uploaded (default: false)",
                ),
            ),
            (
                "delete_first",
                boolean().optional().describe(
                    "Only with replace_existing, when old and new screenshots together exceed 10: delete just enough of the previous screenshots before uploading to make room. Those are lost if an upload then fails (default: false)",
                ),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move { upload_screenshots(ctx, a).await },
    );
}
