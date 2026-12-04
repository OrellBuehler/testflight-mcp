use serde_json::{Map, Value, json};

use crate::asc::client::AppStoreConnectClient;
use crate::asc::files::{UploadRule, error_message};
use crate::asc::format::{
    count_list, defined, encode_uri_component, find_included, flatten_resource, ok, single_ref,
    stringify,
};
use crate::asc::params::Params;
use crate::error::{Error, Result};
use crate::registry::{Ctx, Registry};
use crate::schema::{array, boolean, enumeration, shape, string};
use crate::tools::screenshots::{
    IMAGE_EXTENSIONS, id_of, load_images, subarray, upload_operations,
};
use crate::tools::shared::{DESTRUCTIVE, READ_ONLY};

const PLACEMENT_FIELDS: &str =
    "mediaType,placementType,placementGroup,createdDate,lastModifiedDate,state,stateDetails,image";
const IMAGE_FIELDS: &str = "category,fileName,fileSize,referenceName,specId,state,stateDetails";
const PLACEMENT_TYPES: [&str; 10] = [
    "APP_SCREENSHOT",
    "IMESSAGE_APP_SCREENSHOT",
    "APP_PREVIEW",
    "PRODUCT_PAGE_HEADER_ASSET",
    "APP_STORE_SEARCH_RESULTS_ASSET",
    "SEARCH_RESULTS_ADS_ASSET",
    "TODAY_TAB_ADS_ASSET",
    "EVENT_CARD_ASSET",
    "EVENT_DETAILS_PAGE_ASSET",
    "RETENTION_MESSAGE_ASSET",
];
const UPLOAD_PLACEMENT_TYPES: [&str; 2] = [
    "PRODUCT_PAGE_HEADER_ASSET",
    "APP_STORE_SEARCH_RESULTS_ASSET",
];
const UPLOAD_RULE: UploadRule = UploadRule {
    tool: "upload_app_store_asset",
    what: "images",
    kinds: "PNG/JPEG",
    extensions: IMAGE_EXTENSIONS,
    max_bytes: 500 * 1024 * 1024,
};

async fn list_placements(
    client: &AppStoreConnectClient,
    localization_id: &str,
    placement_type: Option<&str>,
    placement_group: Option<&str>,
) -> Result<Vec<Value>> {
    let params = Params::new()
        .set("include", "image")
        .set("fields[appAssetLibraryPlacements]", PLACEMENT_FIELDS)
        .set("fields[appAssetLibraryImages]", IMAGE_FIELDS)
        .set("limit", 200)
        .when("filter[placementType]", placement_type)
        .when("filter[placementGroup]", placement_group);
    let path = format!(
        "/appStoreVersionLocalizations/{}/placements",
        encode_uri_component(localization_id)
    );
    let all = client.get_all_default(&path, &params).await?;
    Ok(all
        .data
        .iter()
        .map(|placement| {
            let rel = placement.get("relationships").and_then(|r| r.get("image"));
            let image = flatten_resource(find_included(&all.included, single_ref(rel)));
            let mut out = match flatten_resource(Some(placement)) {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            out.insert("image".to_string(), image);
            Value::Object(out)
        })
        .collect())
}

async fn delete_placements(
    client: &AppStoreConnectClient,
    ids: &[String],
) -> (Vec<String>, Vec<String>) {
    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    for id in ids {
        let path = format!("/appAssetLibraryPlacements/{}", encode_uri_component(id));
        match client.delete(&path, None).await {
            Ok(()) => deleted.push(id.clone()),
            Err(_) => failed.push(id.clone()),
        }
    }
    (deleted, failed)
}

struct Place<'a> {
    client: &'a AppStoreConnectClient,
    placement_type: &'a str,
    placement_group: Option<&'a str>,
    image_id: &'a Value,
    localization_id: &'a str,
}

impl Place<'_> {
    async fn run(&self) -> Result<Value> {
        let mut attributes = Map::new();
        attributes.insert("placementType".to_string(), json!(self.placement_type));
        if let Some(group) = self.placement_group {
            attributes.insert("placementGroup".to_string(), json!(group));
        }
        let res = self
            .client
            .post(
                "/appAssetLibraryPlacements",
                &json!({
                    "data": {
                        "type": "appAssetLibraryPlacements",
                        "attributes": attributes,
                        "relationships": {
                            "image": { "data": { "type": "appAssetLibraryImages", "id": self.image_id } },
                            "appStoreVersionLocalization": {
                                "data": { "type": "appStoreVersionLocalizations", "id": self.localization_id }
                            }
                        }
                    }
                }),
            )
            .await?;
        Ok(res.get("data").cloned().unwrap_or(Value::Null))
    }
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "list_app_store_asset_placements",
        "List the asset library placements of an App Store version localization: the images placed on the product page, such as the product page header (PRODUCT_PAGE_HEADER_ASSET) and the search results asset (APP_STORE_SEARCH_RESULTS_ASSET) from the 'Header and Search Results' tab, each with its state and the library image behind it. Optionally filter by placement type.",
        shape(vec![
            (
                "localization_id",
                string().describe(
                    "App Store version localization ID (from list_app_store_version_localizations)",
                ),
            ),
            (
                "placement_type",
                enumeration(&PLACEMENT_TYPES)
                    .optional()
                    .describe("Only this placement type"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let placements = list_placements(
                &ctx.client,
                a.req("localization_id"),
                a.truthy("placement_type"),
                None,
            )
            .await?;
            Ok(ok(count_list("placements", placements)))
        },
    );

    r.tool(
        "get_app_asset_library_specs",
        "Get Apple's reference data for the App Store asset library: per placement type the accepted asset categories and placement groups, and the image specs (pixel dimensions, aspect ratio, file extensions, max file size, whether alpha is allowed). Use it to check what a header or search results image must look like, and which placement_group to pass, before upload_app_store_asset. Defaults to the product page header and search results asset.",
        shape(vec![(
            "placement_types",
            array(enumeration(&PLACEMENT_TYPES))
                .optional()
                .describe(
                    "Placement types to look up (default: PRODUCT_PAGE_HEADER_ASSET and APP_STORE_SEARCH_RESULTS_ASSET)",
                ),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let types: Vec<String> = if a.has("placement_types") {
                a.strings("placement_types")
            } else {
                UPLOAD_PLACEMENT_TYPES.iter().map(|t| t.to_string()).collect()
            };
            let params = Params::new()
                .set("filter[placementTypes]", types.join(","))
                .set(
                    "fields[appAssetLibraryRefData]",
                    "placementTypes,imageSpecs,placementProfileGroups",
                );
            let all = ctx
                .client
                .get_all_default("/appAssetLibraryRefData", &params)
                .await?;
            Ok(ok(json!({
                "placementTypes": types,
                "referenceData": all.data.iter().map(|d| flatten_resource(Some(d))).collect::<Vec<_>>(),
            })))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "upload_app_store_asset",
        "Writes. Upload a local PNG/JPEG file as the product page header (PRODUCT_PAGE_HEADER_ASSET) or the search results asset (APP_STORE_SEARCH_RESULTS_ASSET) of an App Store version localization, the two images of the 'Header and Search Results' tab. The file must be inside the directory set in ASC_UPLOAD_DIR (max 500 MB). It is added to the app's asset library and then placed on the localization. If the localization already has an asset of that type the call fails without changing anything unless replace_existing is set; then the new image is uploaded and placed first and the previous placement is removed afterwards (when Apple only accepts one placement at a time, the previous one is removed right before the new one is placed). Removed placements keep their image in the asset library. Required dimensions and placement groups are in get_app_asset_library_specs. Apple processes uploads asynchronously, so check the state with list_app_store_asset_placements. Nothing is submitted for review.",
        shape(vec![
            (
                "app_id",
                string().describe("App Store Connect app ID (owner of the asset library)"),
            ),
            (
                "localization_id",
                string().describe(
                    "App Store version localization ID (from list_app_store_version_localizations)",
                ),
            ),
            (
                "placement_type",
                enumeration(&UPLOAD_PLACEMENT_TYPES).describe("Which asset to set"),
            ),
            (
                "file_path",
                string().describe(
                    "Path of the .png/.jpg/.jpeg file inside ASC_UPLOAD_DIR (absolute, or relative to it)",
                ),
            ),
            (
                "placement_group",
                string().optional().describe(
                    "Placement group from get_app_asset_library_specs; the header and search results assets use DEFAULT_PROFILE",
                ),
            ),
            (
                "reference_name",
                string()
                    .optional()
                    .describe("Name of the image in the asset library"),
            ),
            (
                "replace_existing",
                boolean().optional().describe(
                    "Remove the previous placement of this type once the new one is placed (default: false)",
                ),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let client = &ctx.client;
            let app_id = a.req("app_id");
            let localization_id = a.req("localization_id");
            let placement_type = a.req("placement_type");
            let placement_group = a.truthy("placement_group");
            let replace_existing = a.bool("replace_existing").unwrap_or(false);
            let files = load_images(
                ctx.upload_dir.as_deref(),
                &[a.req("file_path").to_string()],
                &UPLOAD_RULE,
            )
            .await?;
            let Some(crate::tools::screenshots::ImageFile { name, bytes }) = files.into_iter().next()
            else {
                return Err(Error::new("no file"));
            };
            let existing = list_placements(
                client,
                localization_id,
                Some(placement_type),
                placement_group,
            )
            .await?;
            let previous: Vec<String> = existing.iter().map(id_of).collect();
            if !previous.is_empty() && !replace_existing {
                return Err(Error::new(format!(
                    "The localization already has a {placement_type} placement ({}). Nothing was changed. Pass replace_existing: true to replace it.",
                    previous.join(", ")
                )));
            }
            let library = client
                .get(
                    &format!("/apps/{}/assetLibrary", encode_uri_component(app_id)),
                    &Params::new(),
                )
                .await?;
            let library_id = library
                .pointer("/data/id")
                .cloned()
                .unwrap_or(Value::Null);

            let mut attributes = Map::new();
            attributes.insert("category".to_string(), json!("CREATIVE_ASSETS"));
            attributes.insert("fileName".to_string(), json!(name));
            attributes.insert("fileSize".to_string(), json!(bytes.len()));
            if let Some(reference) = a.truthy("reference_name") {
                attributes.insert("referenceName".to_string(), json!(reference));
            }
            let reservation = client
                .post(
                    "/appAssetLibraryImages",
                    &json!({
                        "data": {
                            "type": "appAssetLibraryImages",
                            "attributes": attributes,
                            "relationships": {
                                "assetLibrary": { "data": { "type": "appAssetLibraries", "id": library_id } }
                            }
                        }
                    }),
                )
                .await?;
            let image = reservation.get("data").cloned().unwrap_or(Value::Null);
            let image_id = image.get("id").cloned().unwrap_or(Value::Null);
            let image_path = format!(
                "/appAssetLibraryImages/{}",
                encode_uri_component(&id_of(&image))
            );
            let place = Place {
                client,
                placement_type,
                placement_group,
                image_id: &image_id,
                localization_id,
            };

            let mut deleted: Vec<String> = Vec::new();
            let attempt: Result<(Value, Value)> = async {
                for op in upload_operations(image.get("attributes")) {
                    client
                        .upload_part(
                            &op.url,
                            &op.method,
                            &op.headers,
                            subarray(&bytes, op.offset, op.length),
                            None,
                        )
                        .await?;
                }
                let patched = client
                    .patch(
                        &image_path,
                        &json!({
                            "data": {
                                "type": "appAssetLibraryImages",
                                "id": image_id,
                                "attributes": { "uploaded": true }
                            }
                        }),
                    )
                    .await?;
                let committed = flatten_resource(patched.get("data"));
                if committed.get("state").and_then(Value::as_str) == Some("FAILED") {
                    return Err(Error::new(format!(
                        "App Store Connect rejected {name}: {}",
                        stringify(
                            committed
                                .get("stateDetails")
                                .filter(|v| !v.is_null())
                                .cloned()
                                .unwrap_or_else(|| json!([]))
                        )
                    )));
                }
                let placement = match place.run().await {
                    Ok(placement) => placement,
                    Err(first) => {
                        if previous.is_empty() {
                            return Err(first);
                        }
                        let (done, failed) = delete_placements(client, &previous).await;
                        deleted.extend(done);
                        if !failed.is_empty() {
                            return Err(Error::new(format!(
                                "{}. Could not remove previous placements {} to make room",
                                error_message(&first),
                                failed.join(", ")
                            )));
                        }
                        place.run().await?
                    }
                };
                Ok((committed, placement))
            }
            .await;
            let (committed, placement) = match attempt {
                Ok(done) => done,
                Err(e) => {
                    let cleaned = client.delete(&image_path, None).await.is_ok();
                    let mut message = format!("Upload failed: {}. ", error_message(&e));
                    if cleaned {
                        message.push_str("The new image was removed from the asset library");
                    } else {
                        message.push_str(&format!(
                            "Could not remove the new image {} from the asset library",
                            id_of(&image)
                        ));
                    }
                    if deleted.is_empty() {
                        message.push_str(". The previous placement was left intact.");
                    } else {
                        message.push_str(&format!(
                            ". Previous placements {} were already removed; their images are still in the asset library.",
                            deleted.join(", ")
                        ));
                    }
                    return Err(Error::new(message));
                }
            };

            let rest: Vec<String> = previous
                .iter()
                .filter(|id| !deleted.contains(id))
                .cloned()
                .collect();
            let (done, failed) = delete_placements(client, &rest).await;
            deleted.extend(done);
            if !failed.is_empty() {
                return Err(Error::new(format!(
                    "Placed {} but could not remove previous placements {}; they are still on the localization.",
                    id_of(&placement),
                    failed.join(", ")
                )));
            }
            Ok(ok(json!({
                "placement": flatten_resource(Some(&placement)),
                "image": defined(vec![
                    ("id", Some(image_id.clone())),
                    ("fileName", committed.get("fileName").cloned()),
                    ("specId", committed.get("specId").cloned()),
                    ("state", committed.get("state").cloned()),
                    ("stateDetails", committed.get("stateDetails").cloned()),
                ]),
                "deleted": deleted,
            })))
        },
    );

    r.tool(
        "delete_app_store_asset_placement",
        "Writes, destructive. Remove an asset library placement from its App Store version localization, for example the product page header or the search results asset. The image stays in the app's asset library. Placement ids come from list_app_store_asset_placements.",
        shape(vec![(
            "placement_id",
            string().describe("Placement ID (from list_app_store_asset_placements)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("placement_id");
            ctx.client
                .delete(
                    &format!("/appAssetLibraryPlacements/{}", encode_uri_component(id)),
                    None,
                )
                .await?;
            Ok(ok(json!({ "deleted": true, "placementId": id })))
        },
    );
}
