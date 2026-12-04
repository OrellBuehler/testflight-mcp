use serde_json::{Map, Value, json};

use crate::asc::files::{
    Algorithm, UploadRule, error_message, hash_file, read_bytes, resolve_upload_file,
};
use crate::asc::format::{
    encode_uri_component, flatten_resource, included_of, ok, shape_resource, stringify,
};
use crate::asc::params::Params;
use crate::error::{Error, Result};
use crate::registry::{Ctx, Registry};
use crate::schema::{Field, enumeration, int, shape, string};
use crate::tools::screenshots::{id_of, upload_operations};
use crate::tools::shared::{CREATE, READ_ONLY};

const UPLOAD_FIELDS: &str =
    "cfBundleShortVersionString,cfBundleVersion,createdDate,state,platform,uploadedDate,build";
const BUILD_FIELDS: &str = "version,uploadedDate,processingState,expired";
const FILE_FIELDS: &str = "assetDeliveryState,assetType,fileName,fileSize,sourceFileChecksums,uti";
const PART_TIMEOUT_MS: u64 = 10 * 60 * 1000;
const UPLOAD_RULE: UploadRule = UploadRule {
    tool: "upload_build",
    what: "builds",
    kinds: ".ipa/.pkg",
    extensions: &[".ipa", ".pkg"],
    max_bytes: 4 * 1024 * 1024 * 1024,
};

fn platform() -> Field {
    enumeration(&["IOS", "MAC_OS", "TV_OS", "VISION_OS"])
}

fn shape_file(file: &Value) -> Value {
    let mut out = match flatten_resource(Some(file)) {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    out.shift_remove("uploadOperations");
    Value::Object(out)
}

fn format_of(extension: &str) -> (&'static str, &'static [u8], &'static str) {
    match extension {
        ".ipa" => ("com.apple.ipa", b"PK\x03\x04", "an .ipa (zip) archive"),
        _ => ("com.apple.pkg", b"xar!", "a .pkg installer"),
    }
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "list_build_uploads",
        "List the build uploads of an app, newest first: every binary that was sent to App Store Connect (through this server, Xcode or Transporter) with its version, build number, platform and upload state (AWAITING_UPLOAD, PROCESSING, FAILED, COMPLETE) including Apple's errors and warnings, plus the resulting build once processing finished. Use it to find out why an upload never showed up in list_builds.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID (from list_apps)")),
            ("platform", platform().optional().describe("Filter by platform")),
            (
                "state",
                enumeration(&["AWAITING_UPLOAD", "PROCESSING", "FAILED", "COMPLETE"])
                    .optional()
                    .describe("Filter by upload state"),
            ),
            (
                "version",
                string()
                    .optional()
                    .describe("Filter by version (CFBundleShortVersionString)"),
            ),
            (
                "build_number",
                string()
                    .optional()
                    .describe("Filter by build number (CFBundleVersion)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max uploads (default: 20)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("include", "build")
                .set("fields[buildUploads]", UPLOAD_FIELDS)
                .set("fields[builds]", BUILD_FIELDS)
                .set("sort", "-uploadedDate")
                .set("limit", a.int("limit").unwrap_or(20))
                .when("filter[platform]", a.str("platform"))
                .when("filter[state]", a.str("state"))
                .when("filter[cfBundleShortVersionString]", a.str("version"))
                .when("filter[cfBundleVersion]", a.str("build_number"));
            let path = format!("/apps/{}/buildUploads", encode_uri_component(a.req("app_id")));
            let res = ctx.client.get(&path, &params).await?;
            let included = included_of(&res);
            let uploads: Vec<Value> = res
                .get("data")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|d| shape_resource(d, included, &["build"]))
                        .collect()
                })
                .unwrap_or_default();
            Ok(ok(json!({ "count": uploads.len(), "uploads": uploads })))
        },
    );

    r.tool(
        "get_build_upload",
        "Get one build upload by ID: its state with Apple's errors, warnings and infos, the uploaded files with their delivery state, and the resulting build once processing finished. Poll this after upload_build until the state is COMPLETE or FAILED.",
        shape(vec![(
            "upload_id",
            string().describe("Build upload ID (from upload_build or list_build_uploads)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let id = encode_uri_component(a.req("upload_id"));
            let upload_params = Params::new()
                .set("include", "build")
                .set("fields[buildUploads]", UPLOAD_FIELDS)
                .set("fields[builds]", BUILD_FIELDS);
            let file_params = Params::new().set("fields[buildUploadFiles]", FILE_FIELDS);
            let upload_path = format!("/buildUploads/{id}");
            let files_path = format!("/buildUploads/{id}/buildUploadFiles");
            let (upload, files) = tokio::join!(
                ctx.client.get(&upload_path, &upload_params),
                ctx.client.get_all_default(&files_path, &file_params)
            );
            let (upload, files) = (upload?, files?);
            let data = upload.get("data").cloned().unwrap_or(Value::Null);
            let mut out = match shape_resource(&data, included_of(&upload), &["build"]) {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            out.insert(
                "files".to_string(),
                Value::Array(files.data.iter().map(shape_file).collect()),
            );
            Ok(ok(Value::Object(out)))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "upload_build",
        "Writes. Upload a signed .ipa (iOS, tvOS, visionOS) or .pkg (macOS) to App Store Connect without Xcode or Transporter. The file must be inside the directory set in ASC_UPLOAD_DIR (max 4 GB) and be exported for App Store distribution. version and build_number must match CFBundleShortVersionString and CFBundleVersion in the binary's Info.plist, and the build number must be new for that version. If the transfer fails the upload record is deleted again. The call returns once the file is delivered; Apple then processes it asynchronously, so poll get_build_upload until the state is COMPLETE or FAILED and then find the build with list_builds. App ids come from list_apps.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID (from list_apps)")),
            (
                "file_path",
                string().describe(
                    "Path of the .ipa/.pkg inside ASC_UPLOAD_DIR (absolute, or relative to it)",
                ),
            ),
            (
                "version",
                string().describe("CFBundleShortVersionString of the binary, e.g. '1.2.0'"),
            ),
            (
                "build_number",
                string().describe("CFBundleVersion of the binary, e.g. '42'"),
            ),
            ("platform", platform().describe("Platform of the binary")),
        ]),
        CREATE,
        |ctx, a| async move {
            let client = &ctx.client;
            let file_path = a.req("file_path");
            let file = resolve_upload_file(ctx.upload_dir.as_deref(), file_path, &UPLOAD_RULE).await?;
            let (uti, magic, label) = format_of(&file.extension);
            let head = read_bytes(&file.real, 0, magic.len()).await?;
            if head != magic {
                return Err(Error::new(format!("{file_path} is not {label}")));
            }
            let checksum = hash_file(&file.real, Algorithm::Md5).await?;

            let created = client
                .post(
                    "/buildUploads",
                    &json!({
                        "data": {
                            "type": "buildUploads",
                            "attributes": {
                                "cfBundleShortVersionString": a.req("version"),
                                "cfBundleVersion": a.req("build_number"),
                                "platform": a.req("platform"),
                            },
                            "relationships": { "app": { "data": { "type": "apps", "id": a.req("app_id") } } }
                        }
                    }),
                )
                .await?;
            let created_data = created.get("data").cloned().unwrap_or(Value::Null);
            let upload_id = created_data.get("id").cloned().unwrap_or(Value::Null);
            let upload_path = format!("/buildUploads/{}", encode_uri_component(&id_of(&created_data)));
            let attempt: Result<Value> = async {
                let reservation = client
                    .post(
                        "/buildUploadFiles",
                        &json!({
                            "data": {
                                "type": "buildUploadFiles",
                                "attributes": {
                                    "assetType": "ASSET",
                                    "fileName": file.name,
                                    "fileSize": file.size,
                                    "uti": uti,
                                },
                                "relationships": {
                                    "buildUpload": { "data": { "type": "buildUploads", "id": upload_id } }
                                }
                            }
                        }),
                    )
                    .await?;
                let reserved = reservation.get("data").cloned().unwrap_or(Value::Null);
                let operations = upload_operations(reserved.get("attributes"));
                if operations.is_empty() {
                    return Err(Error::new(
                        "App Store Connect returned no upload operations for the file",
                    ));
                }
                for op in operations {
                    let length = op.length.unwrap_or(0.0) as usize;
                    let part = read_bytes(&file.real, op.offset.unwrap_or(0.0) as u64, length).await?;
                    if part.len() != length {
                        return Err(Error::new(format!(
                            "{file_path} changed while it was being uploaded"
                        )));
                    }
                    client
                        .upload_part(&op.url, &op.method, &op.headers, part, Some(PART_TIMEOUT_MS))
                        .await?;
                }
                let committed = client
                    .patch(
                        &format!("/buildUploadFiles/{}", encode_uri_component(&id_of(&reserved))),
                        &json!({
                            "data": {
                                "type": "buildUploadFiles",
                                "id": reserved.get("id").cloned().unwrap_or(Value::Null),
                                "attributes": {
                                    "uploaded": true,
                                    "sourceFileChecksums": { "file": { "hash": checksum, "algorithm": "MD5" } }
                                }
                            }
                        }),
                    )
                    .await?;
                let delivered = shape_file(&committed.get("data").cloned().unwrap_or(Value::Null));
                let delivery = delivered.get("assetDeliveryState");
                if delivery.and_then(|d| d.get("state")).and_then(Value::as_str) == Some("FAILED") {
                    return Err(Error::new(format!(
                        "App Store Connect rejected the file: {}",
                        stringify(delivery.cloned().unwrap_or(Value::Null))
                    )));
                }
                let upload = client
                    .get(&upload_path, &Params::new().set("fields[buildUploads]", UPLOAD_FIELDS))
                    .await?;
                let mut out = match flatten_resource(upload.get("data")) {
                    Value::Object(map) => map,
                    _ => Map::new(),
                };
                out.insert("file".to_string(), delivered);
                Ok(Value::Object(out))
            }
            .await;
            match attempt {
                Ok(out) => Ok(ok(out)),
                Err(e) => {
                    let removed = client.delete(&upload_path, None).await.is_ok();
                    let tail = if removed {
                        format!("The upload record {} was deleted.", id_of(&created_data))
                    } else {
                        format!("The upload record {} could not be deleted.", id_of(&created_data))
                    };
                    Err(Error::new(format!("Upload failed: {}. {tail}", error_message(&e))))
                }
            }
        },
    );
}
