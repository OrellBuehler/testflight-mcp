mod common;

use std::io::Write;
use std::time::Duration;

use base64::Engine;
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use testflight_mcp::asc::client::{AppStoreConnectClient, BASE_URL};
use testflight_mcp::asc::jwt::TokenProvider;
use testflight_mcp::asc::params::Params;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn fixture() -> (MockServer, AppStoreConnectClient) {
    let server = MockServer::start().await;
    let client = AppStoreConnectClient::with_base_url(
        TokenProvider::fixed("test-token"),
        format!("{}/v1", server.uri()),
    );
    (server, client)
}

async fn first_request(server: &MockServer) -> wiremock::Request {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .remove(0)
}

fn gzip(text: &str) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes()).unwrap_or_default();
    encoder.finish().unwrap_or_default()
}

#[test]
fn the_default_base_url_is_the_v1_api() {
    assert_eq!(BASE_URL, "https://api.appstoreconnect.apple.com/v1");
}

#[tokio::test]
async fn builds_the_v1_url_with_query_params_and_sends_the_bearer_token() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .and(path("/v1/apps"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    let params = Params::new()
        .set("filter[bundleId]", "com.acme.app")
        .set("limit", 10);
    client.get("/apps", &params).await.unwrap_or_default();
    let request = first_request(&server).await;
    assert_eq!(request.url.path(), "/v1/apps");
    assert_eq!(
        request.url.query(),
        Some("filter%5BbundleId%5D=com.acme.app&limit=10")
    );
    assert_eq!(
        request
            .headers
            .get("authorization")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("Bearer test-token")
    );
    assert_eq!(
        request
            .headers
            .get("accept")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("application/json")
    );
    assert!(!request.headers.contains_key("content-type"));
}

#[tokio::test]
async fn joins_array_params_with_commas_and_skips_empty_values() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    let params = Params::new()
        .set(
            "include",
            vec!["preReleaseVersion".to_string(), "app".to_string()],
        )
        .set("empty", Vec::<String>::new())
        .opt("sort", None::<String>)
        .set("spaced", "a b&c");
    client.get("/builds", &params).await.unwrap_or_default();
    let request = first_request(&server).await;
    assert_eq!(
        request.url.query(),
        Some("include=preReleaseVersion%2Capp&spaced=a+b%26c")
    );
}

#[tokio::test]
async fn setting_a_param_twice_keeps_its_first_position() {
    let params = Params::new().set("a", "1").set("b", "2").set("a", "3");
    let pairs: Vec<_> = params.iter().collect();
    assert_eq!(pairs, vec![("a", "3".to_string()), ("b", "2".to_string())]);
}

#[tokio::test]
async fn get_all_follows_links_next_and_accumulates_data_and_included() {
    let (server, client) = fixture().await;
    let next = format!("{}/v1/apps?cursor=2", server.uri());
    Mock::given(method("GET"))
        .and(path("/v1/apps"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "type": "apps", "id": "1" }],
            "included": [{ "type": "builds", "id": "b1" }],
            "links": { "next": next }
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/apps"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [{ "type": "apps", "id": "2" }] })),
        )
        .mount(&server)
        .await;
    let all = client
        .get_all_default("/apps", &Params::new())
        .await
        .unwrap_or_default();
    let ids: Vec<_> = all.data.iter().map(|d| d["id"].clone()).collect();
    assert_eq!(ids, vec![json!("1"), json!("2")]);
    assert_eq!(all.included.len(), 1);
    let requests = server.received_requests().await.unwrap_or_default();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].url.query(), Some("cursor=2"));
}

#[tokio::test]
async fn get_all_stops_at_max_pages_even_if_more_pages_exist() {
    let (server, client) = fixture().await;
    let next = format!("{}/v1/apps?c=n", server.uri());
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "type": "apps", "id": "x" }],
            "links": { "next": next }
        })))
        .mount(&server)
        .await;
    let all = client
        .get_all("/apps", &Params::new(), 3)
        .await
        .unwrap_or_default();
    assert_eq!(all.data.len(), 3);
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        3
    );
}

#[tokio::test]
async fn get_all_accepts_a_single_resource_as_data() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": { "type": "apps", "id": "1" } })),
        )
        .mount(&server)
        .await;
    let all = client
        .get_all_default("/apps/1", &Params::new())
        .await
        .unwrap_or_default();
    assert_eq!(all.data.len(), 1);
}

#[tokio::test]
async fn throws_with_status_status_text_and_body_on_non_2xx() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_string("NOT_AUTHORIZED"))
        .mount(&server)
        .await;
    let error = client
        .get("/apps", &Params::new())
        .await
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        error.as_deref(),
        Some("Error: 401 Unauthorized: NOT_AUTHORIZED")
    );
}

#[tokio::test]
async fn translates_a_timeout_into_a_clear_error() {
    let (server, client) = fixture().await;
    let client = client.with_timeout_ms(50);
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(1000)))
        .mount(&server)
        .await;
    let error = client
        .get("/apps", &Params::new())
        .await
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        error.as_deref(),
        Some("Error: App Store Connect request timed out after 50ms")
    );
}

#[tokio::test]
async fn reports_a_dropped_connection_like_fetch() {
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|_| std::process::abort());
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });
    let client = AppStoreConnectClient::with_base_url(
        TokenProvider::fixed("t"),
        format!("http://127.0.0.1:{port}/v1"),
    );
    let error = client
        .get("/apps", &Params::new())
        .await
        .err()
        .map(|e| e.to_string());
    assert_eq!(error.as_deref(), Some("TypeError: fetch failed"));
}

#[tokio::test]
async fn post_sends_a_json_body_with_the_right_method_and_content_type() {
    let (server, client) = fixture().await;
    Mock::given(method("POST"))
        .and(path("/v1/analyticsReportRequests"))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(
                json!({ "data": { "type": "analyticsReportRequests", "id": "r1" } }),
            ),
        )
        .mount(&server)
        .await;
    let body = json!({ "data": { "type": "analyticsReportRequests" } });
    let res = client
        .post("/analyticsReportRequests", &body)
        .await
        .unwrap_or_default();
    let request = first_request(&server).await;
    assert_eq!(request.method.to_string(), "POST");
    assert_eq!(
        request
            .headers
            .get("content-type")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("application/json")
    );
    assert_eq!(String::from_utf8_lossy(&request.body), body.to_string());
    assert_eq!(res["data"]["id"], "r1");
}

#[tokio::test]
async fn patch_sends_a_json_body_with_the_patch_method() {
    let (server, client) = fixture().await;
    Mock::given(method("PATCH"))
        .and(path("/v1/bundleIds/b1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": { "type": "bundleIds", "id": "b1" } })),
        )
        .mount(&server)
        .await;
    let body = json!({ "data": { "type": "bundleIds", "id": "b1" } });
    let res = client
        .patch("/bundleIds/b1", &body)
        .await
        .unwrap_or_default();
    let request = first_request(&server).await;
    assert_eq!(request.method.to_string(), "PATCH");
    assert_eq!(String::from_utf8_lossy(&request.body), body.to_string());
    assert_eq!(res["data"]["id"], "b1");
}

#[tokio::test]
async fn delete_sends_delete_without_a_body_or_content_type_by_default() {
    let (server, client) = fixture().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    assert!(client.delete("/profiles/p1", None).await.is_ok());
    let request = first_request(&server).await;
    assert_eq!(request.method.to_string(), "DELETE");
    assert_eq!(request.url.path(), "/v1/profiles/p1");
    assert!(request.body.is_empty());
    assert!(!request.headers.contains_key("content-type"));
}

#[tokio::test]
async fn delete_can_send_a_json_body_for_relationship_removals() {
    let (server, client) = fixture().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let body = json!({ "data": [{ "type": "betaTesters", "id": "t1" }] });
    assert!(
        client
            .delete("/betaGroups/g1/relationships/betaTesters", Some(&body))
            .await
            .is_ok()
    );
    let request = first_request(&server).await;
    assert_eq!(String::from_utf8_lossy(&request.body), body.to_string());
    assert_eq!(
        request
            .headers
            .get("content-type")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("application/json")
    );
}

#[tokio::test]
async fn post_no_content_tolerates_an_empty_204_response() {
    let (server, client) = fixture().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let body = json!({ "data": [{ "type": "builds", "id": "b1" }] });
    assert!(
        client
            .post_no_content("/betaGroups/g1/relationships/builds", &body)
            .await
            .is_ok()
    );
    let request = first_request(&server).await;
    assert_eq!(request.method.to_string(), "POST");
    assert_eq!(String::from_utf8_lossy(&request.body), body.to_string());
}

#[tokio::test]
async fn surfaces_the_error_body_when_a_delete_fails() {
    let (server, client) = fixture().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(409).set_body_string("ENTITY_ERROR"))
        .mount(&server)
        .await;
    let error = client
        .delete("/bundleIds/b1", None)
        .await
        .err()
        .map(|e| e.to_string());
    assert_eq!(error.as_deref(), Some("Error: 409 Conflict: ENTITY_ERROR"));
}

#[tokio::test]
async fn get_json_lets_extra_headers_override_accept() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ok": true })))
        .mount(&server)
        .await;
    let res = client
        .get_json(
            "/x",
            &Params::new(),
            &[(
                "Accept",
                "application/vnd.apple.xcode-metrics+json, application/json",
            )],
        )
        .await
        .unwrap_or_default();
    assert_eq!(res, json!({ "ok": true }));
    let request = first_request(&server).await;
    let accepts: Vec<_> = request.headers.get_all("accept").iter().collect();
    assert_eq!(accepts.len(), 1);
    assert_eq!(
        accepts[0].to_str().unwrap_or_default(),
        "application/vnd.apple.xcode-metrics+json, application/json"
    );
}

#[tokio::test]
async fn download_text_fetches_a_presigned_url_without_an_auth_header() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .and(path("/log"))
        .respond_with(ResponseTemplate::new(200).set_body_string("crash log body"))
        .mount(&server)
        .await;
    let text = client
        .download_text(&format!("{}/log", server.uri()))
        .await
        .unwrap_or_default();
    assert_eq!(text, "crash log body");
    assert!(
        !first_request(&server)
            .await
            .headers
            .contains_key("authorization")
    );
}

#[tokio::test]
async fn download_failures_name_the_url() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let url = format!("{}/missing", server.uri());
    let error = client
        .download_text(&url)
        .await
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        error,
        Some(format!("Error: 404 Not Found: failed to download {url}"))
    );
}

#[tokio::test]
async fn download_binary_returns_base64_plus_the_content_type() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![1u8, 2, 3, 4]),
        )
        .mount(&server)
        .await;
    let (data, mime) = client
        .download_binary(&format!("{}/shot.jpg", server.uri()))
        .await
        .unwrap_or_default();
    assert_eq!(
        data,
        base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3, 4])
    );
    assert_eq!(mime, "image/jpeg");
}

#[tokio::test]
async fn get_gzipped_report_decompresses_a_gzip_report_body_to_text() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .and(path("/v1/salesReports"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/a-gzip")
                .set_body_bytes(gzip("a,b,c\n1,2,3\n")),
        )
        .mount(&server)
        .await;
    let csv = client
        .get_gzipped_report(
            "/salesReports",
            &Params::new().set("filter[vendorNumber]", "1"),
        )
        .await
        .unwrap_or_default();
    assert_eq!(csv, "a,b,c\n1,2,3\n");
    let request = first_request(&server).await;
    assert_eq!(
        request
            .headers
            .get("accept")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("application/a-gzip, application/json")
    );
}

#[tokio::test]
async fn download_gzip_text_decompresses_a_presigned_gzip_segment_and_passes_plain_text_through() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .and(path("/seg"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(gzip("segment-data")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/plain"))
        .respond_with(ResponseTemplate::new(200).set_body_string("plain-data"))
        .mount(&server)
        .await;
    assert_eq!(
        client
            .download_gzip_text(&format!("{}/seg", server.uri()))
            .await
            .unwrap_or_default(),
        "segment-data"
    );
    assert_eq!(
        client
            .download_gzip_text(&format!("{}/plain", server.uri()))
            .await
            .unwrap_or_default(),
        "plain-data"
    );
}

#[tokio::test]
async fn upload_part_sends_the_given_headers_and_reports_failures() {
    let (server, client) = fixture().await;
    Mock::given(method("PUT"))
        .and(path("/part1"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/part2"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let headers = vec![("x-amz-meta".to_string(), "1".to_string())];
    assert!(
        client
            .upload_part(
                &format!("{}/part1", server.uri()),
                "PUT",
                &headers,
                vec![1, 2, 3],
                None
            )
            .await
            .is_ok()
    );
    let request = first_request(&server).await;
    assert_eq!(request.body, vec![1, 2, 3]);
    assert_eq!(
        request
            .headers
            .get("x-amz-meta")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("1")
    );
    assert!(!request.headers.contains_key("authorization"));
    let error = client
        .upload_part(
            &format!("{}/part2", server.uri()),
            "PUT",
            &[],
            vec![],
            Some(1000),
        )
        .await
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        error.as_deref(),
        Some("Error: 500 Internal Server Error: failed to upload part")
    );
}

#[tokio::test]
async fn paths_with_a_newer_version_replace_the_v1_prefix() {
    let (server, client) = fixture().await;
    Mock::given(method("GET"))
        .and(path("/v2/appAvailabilities/A1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": {} })))
        .mount(&server)
        .await;
    client
        .get("/v2/appAvailabilities/A1", &Params::new())
        .await
        .unwrap_or_default();
    assert_eq!(
        first_request(&server).await.url.path(),
        "/v2/appAvailabilities/A1"
    );
}
