use std::time::{Duration, SystemTime, UNIX_EPOCH};

use testflight_mcp::asc::sigv4::{AwsCredentials, SignInput, encode_s3_key, sign_request};

const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn credentials() -> AwsCredentials {
    AwsCredentials {
        access_key_id: "AKIAIOSFODNN7EXAMPLE".to_string(),
        secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_string(),
        session_token: None,
    }
}

fn at(secs: u64) -> Option<SystemTime> {
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

fn docs_date() -> Option<SystemTime> {
    at(1369353600)
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

#[test]
fn matches_the_aws_documentation_example_for_get_object() {
    let headers = sign_request(&SignInput {
        method: "GET",
        url: "https://examplebucket.s3.amazonaws.com/test.txt",
        headers: vec![("Range".to_string(), "bytes=0-9".to_string())],
        payload_hash: EMPTY,
        credentials: credentials(),
        region: "us-east-1",
        service: None,
        date: docs_date(),
    })
    .unwrap();
    assert_eq!(
        header(&headers, "Authorization"),
        Some(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        )
    );
    assert_eq!(header(&headers, "x-amz-date"), Some("20130524T000000Z"));
    assert_eq!(header(&headers, "host"), None);
}

#[test]
fn matches_the_aws_documentation_example_for_put_object() {
    let url = format!(
        "https://examplebucket.s3.amazonaws.com/{}",
        encode_s3_key("test$file.text")
    );
    let headers = sign_request(&SignInput {
        method: "PUT",
        url: &url,
        headers: vec![
            (
                "Date".to_string(),
                "Fri, 24 May 2013 00:00:00 GMT".to_string(),
            ),
            (
                "x-amz-storage-class".to_string(),
                "REDUCED_REDUNDANCY".to_string(),
            ),
        ],
        payload_hash: "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072",
        credentials: credentials(),
        region: "us-east-1",
        service: None,
        date: docs_date(),
    })
    .unwrap();
    assert!(
        header(&headers, "Authorization")
            .unwrap()
            .contains("Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd")
    );
}

#[test]
fn matches_the_aws_documentation_example_for_a_query_string() {
    let headers = sign_request(&SignInput {
        method: "GET",
        url: "https://examplebucket.s3.amazonaws.com/?max-keys=2&prefix=J",
        headers: vec![],
        payload_hash: EMPTY,
        credentials: credentials(),
        region: "us-east-1",
        service: None,
        date: docs_date(),
    })
    .unwrap();
    assert!(
        header(&headers, "Authorization")
            .unwrap()
            .contains("Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7")
    );
}

#[test]
fn signs_the_session_token_when_there_is_one() {
    let mut creds = credentials();
    creds.session_token = Some("tok".to_string());
    let headers = sign_request(&SignInput {
        method: "PUT",
        url: "https://bucket.s3.us-west-2.amazonaws.com/key",
        headers: vec![],
        payload_hash: EMPTY,
        credentials: creds,
        region: "us-west-2",
        service: None,
        date: docs_date(),
    })
    .unwrap();
    assert_eq!(header(&headers, "x-amz-security-token"), Some("tok"));
    assert!(
        header(&headers, "Authorization")
            .unwrap()
            .contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token")
    );
}

#[test]
fn keeps_slashes_and_escapes_the_rest_of_an_object_key() {
    assert_eq!(
        encode_s3_key("prod/Acme App (1).zip"),
        "prod/Acme%20App%20%281%29.zip"
    );
}

#[test]
fn matches_the_node_implementation_for_a_notary_style_request() {
    let url = format!(
        "https://notary-bucket.s3.us-west-2.amazonaws.com/{}?b=2&a=x y&a=!",
        encode_s3_key("prod/AB12/App 1.0 (é)!.zip")
    );
    let headers = sign_request(&SignInput {
        method: "PUT",
        url: &url,
        headers: vec![("X-Custom".to_string(), "  a   b c  ".to_string())],
        payload_hash: "abc",
        credentials: AwsCredentials {
            access_key_id: "ASIAEXAMPLE".to_string(),
            secret_access_key: "secretkey".to_string(),
            session_token: Some("sessiontoken".to_string()),
        },
        region: "us-west-2",
        service: None,
        date: at(1772600767),
    })
    .unwrap();
    let names: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        names,
        [
            "X-Custom",
            "x-amz-content-sha256",
            "x-amz-date",
            "x-amz-security-token",
            "Authorization"
        ]
    );
    assert_eq!(header(&headers, "x-amz-date"), Some("20260304T050607Z"));
    assert_eq!(
        header(&headers, "Authorization"),
        Some(
            "AWS4-HMAC-SHA256 Credential=ASIAEXAMPLE/20260304/us-west-2/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token;x-custom, Signature=163d5a81975745b6206479e44f1c64154dc720da243cd8b25da3e822eaaf279c"
        )
    );
}

#[test]
fn matches_the_node_implementation_for_a_custom_service_and_port() {
    let headers = sign_request(&SignInput {
        method: "GET",
        url: "http://127.0.0.1:8080/a/b",
        headers: vec![],
        payload_hash: "h",
        credentials: AwsCredentials {
            access_key_id: "K".to_string(),
            secret_access_key: "S".to_string(),
            session_token: None,
        },
        region: "eu-1",
        service: Some("execute-api"),
        date: at(946684799),
    })
    .unwrap();
    assert_eq!(
        header(&headers, "Authorization"),
        Some(
            "AWS4-HMAC-SHA256 Credential=K/19991231/eu-1/execute-api/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=860fee8744ff5bede93a62d70955c1af1c7d86c5a4bb9705c5d5b72cf55f15ed"
        )
    );
}

#[test]
fn escapes_the_characters_encode_uri_component_leaves_alone() {
    assert_eq!(
        encode_s3_key("prod/Acme App (1)!'*~é/ü.zip"),
        "prod/Acme%20App%20%281%29%21%27%2A~%C3%A9/%C3%BC.zip"
    );
}

#[test]
fn rejects_an_invalid_url_like_the_url_constructor() {
    let err = sign_request(&SignInput {
        method: "GET",
        url: "https://a b.com/",
        headers: vec![],
        payload_hash: "h",
        credentials: credentials(),
        region: "r",
        service: None,
        date: None,
    })
    .unwrap_err();
    assert_eq!(err.to_string(), "TypeError: Invalid URL");
}
