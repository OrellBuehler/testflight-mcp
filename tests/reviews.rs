mod common;

use common::{is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::reviews;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

async fn writes() -> common::Harness {
    setup_with(reviews::register, |ctx| ctx.allow_writes = true).await
}

async fn mock(h: &common::Harness, verb: &str, route: &str, status: u16, body: Value) {
    let template = if body.is_null() {
        ResponseTemplate::new(status)
    } else {
        ResponseTemplate::new(status).set_body_json(body)
    };
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(template)
        .mount(&h.server)
        .await;
}

#[tokio::test]
async fn registers_nothing_unless_writes_are_allowed() {
    assert!(setup(reviews::register).await.registry.names().is_empty());
    assert_eq!(
        writes().await.registry.names(),
        [
            "reply_to_customer_review",
            "delete_customer_review_response"
        ]
    );
}

#[tokio::test]
async fn reply_to_customer_review_posts_the_response_for_the_review() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/customerReviewResponses",
        201,
        json!({ "data": { "type": "customerReviewResponses", "id": "r1", "attributes": { "responseBody": "Thanks!", "state": "PENDING_PUBLISH" } } }),
    )
    .await;
    let res = h
        .call(
            "reply_to_customer_review",
            json!({ "review_id": "rev1", "response_body": "Thanks!" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/customerReviewResponses");
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "data": {
                "type": "customerReviewResponses",
                "attributes": { "responseBody": "Thanks!" },
                "relationships": { "review": { "data": { "type": "customerReviews", "id": "rev1" } } }
            }
        })
    );
    assert_eq!(
        payload(&res),
        json!({ "id": "r1", "type": "customerReviewResponses", "responseBody": "Thanks!", "state": "PENDING_PUBLISH" })
    );
}

#[tokio::test]
async fn delete_customer_review_response_deletes_the_response() {
    let h = writes().await;
    mock(
        &h,
        "DELETE",
        "/v1/customerReviewResponses/r1",
        204,
        Value::Null,
    )
    .await;
    let res = h
        .call(
            "delete_customer_review_response",
            json!({ "response_id": "r1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/v1/customerReviewResponses/r1");
    assert_eq!(payload(&res), json!({ "deleted": "r1" }));
}

#[tokio::test]
async fn delete_customer_review_response_encodes_the_id() {
    let h = writes().await;
    mock(
        &h,
        "DELETE",
        "/v1/customerReviewResponses/a%20b%2Fc",
        204,
        Value::Null,
    )
    .await;
    let res = h
        .call(
            "delete_customer_review_response",
            json!({ "response_id": "a b/c" }),
        )
        .await;
    assert!(!is_error(&res));
    assert_eq!(text(&res), r#"{"deleted":"a b/c"}"#);
}

#[tokio::test]
async fn reports_apple_errors() {
    let h = writes().await;
    Mock::given(method("POST"))
        .and(path("/v1/customerReviewResponses"))
        .respond_with(ResponseTemplate::new(409).set_body_string("ENTITY_ERROR"))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "reply_to_customer_review",
            json!({ "review_id": "x", "response_body": "y" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 409 Conflict: ENTITY_ERROR");
}

#[tokio::test]
async fn rejects_an_empty_reply_before_any_request() {
    let h = writes().await;
    let res = h
        .call(
            "reply_to_customer_review",
            json!({ "review_id": "x", "response_body": "" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "MCP error -32602: Input validation error: Invalid arguments for tool reply_to_customer_review: Too small: expected string to have >=1 characters at response_body"
    );
    assert!(h.requests().await.is_empty());
}
