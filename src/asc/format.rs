use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::{Map, Number, Value, json};

use crate::error::Error;

const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub fn encode_uri_component(value: &str) -> String {
    utf8_percent_encode(value, URI_COMPONENT).to_string()
}

fn js_numbers(value: &mut Value) {
    match value {
        Value::Number(n) => {
            if n.is_f64()
                && let Some(f) = n.as_f64()
                && f.fract() == 0.0
                && f.abs() < 9_007_199_254_740_992.0
            {
                *n = Number::from(f as i64);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(js_numbers),
        Value::Object(map) => map.values_mut().for_each(js_numbers),
        _ => {}
    }
}

pub fn stringify(mut data: Value) -> String {
    js_numbers(&mut data);
    data.to_string()
}

fn result(content: Vec<ContentBlock>, is_error: bool) -> CallToolResult {
    let mut result = CallToolResult::default();
    result.content = content;
    result.is_error = is_error.then_some(true);
    result
}

pub fn ok(data: Value) -> CallToolResult {
    let text = match data {
        Value::String(text) => text,
        other => stringify(other),
    };
    result(vec![ContentBlock::text(text)], false)
}

pub fn err(message: impl std::fmt::Display) -> CallToolResult {
    result(vec![ContentBlock::text(message.to_string())], true)
}

pub fn err_from(e: &Error) -> CallToolResult {
    err(e)
}

pub fn image_result(base64: String, mime_type: String, caption: Option<String>) -> CallToolResult {
    let mut content = Vec::new();
    if let Some(caption) = caption.filter(|c| !c.is_empty()) {
        content.push(ContentBlock::text(caption));
    }
    content.push(ContentBlock::image(base64, mime_type));
    result(content, false)
}

pub fn single_ref(rel: Option<&Value>) -> Option<&Value> {
    match rel.and_then(|r| r.get("data")) {
        Some(data) if data.is_object() => Some(data),
        _ => None,
    }
}

pub fn many_refs(rel: Option<&Value>) -> Vec<&Value> {
    match rel.and_then(|r| r.get("data")) {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(data) if data.is_object() => vec![data],
        _ => Vec::new(),
    }
}

pub fn find_included<'a>(included: &'a [Value], reference: Option<&Value>) -> Option<&'a Value> {
    let reference = reference?;
    included
        .iter()
        .find(|r| r.get("type") == reference.get("type") && r.get("id") == reference.get("id"))
}

fn id_type(resource: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for key in ["id", "type"] {
        if let Some(v) = resource.get(key).filter(|v| !v.is_null()) {
            out.insert(key.to_string(), v.clone());
        }
    }
    if let Some(Value::Object(attributes)) = resource.get("attributes") {
        for (k, v) in attributes {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

pub fn flatten_resource(resource: Option<&Value>) -> Value {
    match resource {
        Some(r) if !r.is_null() => Value::Object(id_type(r)),
        _ => Value::Null,
    }
}

pub fn shape_resource(resource: &Value, included: &[Value], relationships: &[&str]) -> Value {
    let mut out = id_type(resource);
    for name in relationships {
        let rel = resource.get("relationships").and_then(|r| r.get(*name));
        let found = find_included(included, single_ref(rel));
        out.insert((*name).to_string(), flatten_resource(found));
    }
    Value::Object(out)
}

pub fn included_of(response: &Value) -> &[Value] {
    match response.get("included") {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

pub fn defined(values: Vec<(&str, Option<Value>)>) -> Value {
    let mut out = Map::new();
    for (key, value) in values {
        if let Some(v) = value {
            out.insert(key.to_string(), v);
        }
    }
    Value::Object(out)
}

pub fn count_list(key: &str, items: Vec<Value>) -> Value {
    json!({ "count": items.len(), key: items })
}
