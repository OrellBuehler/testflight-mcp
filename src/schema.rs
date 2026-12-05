use serde_json::{Map, Value, json};

#[derive(Debug, Clone)]
pub struct Field {
    schema: Map<String, Value>,
    required: bool,
}

fn base(kind: &str) -> Field {
    let mut schema = Map::new();
    schema.insert("type".to_string(), json!(kind));
    Field {
        schema,
        required: true,
    }
}

pub fn string() -> Field {
    base("string")
}

pub fn number() -> Field {
    base("number")
}

pub fn int() -> Field {
    base("integer")
}

pub fn boolean() -> Field {
    base("boolean")
}

pub fn enumeration(values: &[&str]) -> Field {
    let mut field = base("string");
    field.schema.insert("enum".to_string(), json!(values));
    field
}

pub fn array(item: Field) -> Field {
    let mut field = base("array");
    field
        .schema
        .insert("items".to_string(), Value::Object(item.schema));
    field
}

pub fn object(properties: Vec<(&str, Field)>) -> Field {
    let mut field = base("object");
    let (props, required) = split(properties);
    field
        .schema
        .insert("properties".to_string(), Value::Object(props));
    if !required.is_empty() {
        field.schema.insert("required".to_string(), json!(required));
    }
    field
}

pub fn record() -> Field {
    let mut field = base("object");
    field
        .schema
        .insert("propertyNames".to_string(), json!({ "type": "string" }));
    field
        .schema
        .insert("additionalProperties".to_string(), json!({}));
    field
}

pub fn unknown() -> Field {
    Field {
        schema: Map::new(),
        required: false,
    }
}

fn split(properties: Vec<(&str, Field)>) -> (Map<String, Value>, Vec<String>) {
    let mut props = Map::new();
    let mut required = Vec::new();
    for (name, field) in properties {
        if field.required {
            required.push(name.to_string());
        }
        props.insert(name.to_string(), Value::Object(field.schema));
    }
    (props, required)
}

impl Field {
    pub fn describe(mut self, text: &str) -> Self {
        self.schema.insert("description".to_string(), json!(text));
        self
    }

    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn nullable(mut self) -> Self {
        let description = self.schema.remove("description");
        let only_type = self.schema.len() == 1 && self.schema.contains_key("type");
        let mut out = Map::new();
        if let Some(description) = description {
            out.insert("description".to_string(), description);
        }
        if only_type {
            let kind = self.schema.remove("type").unwrap_or(Value::Null);
            out.insert("type".to_string(), json!([kind, "null"]));
        } else {
            out.insert(
                "anyOf".to_string(),
                json!([Value::Object(self.schema), { "type": "null" }]),
            );
        }
        self.schema = out;
        self
    }

    fn kind(&self) -> &str {
        self.schema
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn min(mut self, n: u64) -> Self {
        let key = match self.kind() {
            "string" => "minLength",
            "array" => "minItems",
            _ => "minimum",
        };
        self.schema.insert(key.to_string(), json!(n));
        self
    }

    pub fn max(mut self, n: u64) -> Self {
        let key = match self.kind() {
            "string" => "maxLength",
            "array" => "maxItems",
            _ => "maximum",
        };
        self.schema.insert(key.to_string(), json!(n));
        self
    }

    pub fn uuid(mut self) -> Self {
        self.schema.insert("format".to_string(), json!("uuid"));
        self.schema.insert(
            "pattern".to_string(),
            json!(
                "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
            ),
        );
        self
    }

    pub fn into_value(self) -> Value {
        Value::Object(self.schema)
    }
}

pub fn shape(properties: Vec<(&str, Field)>) -> Map<String, Value> {
    let mut root = Map::new();
    root.insert(
        "$schema".to_string(),
        json!("http://json-schema.org/draft-07/schema#"),
    );
    root.insert("type".to_string(), json!("object"));
    let (props, required) = split(properties);
    root.insert("properties".to_string(), Value::Object(props));
    if !required.is_empty() {
        root.insert("required".to_string(), json!(required));
    }
    root
}

fn received(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn as_integer(value: &Value) -> Option<f64> {
    value.as_f64().filter(|f| f.fract() == 0.0)
}

fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if lower == "00000000-0000-0000-0000-000000000000"
        || lower == "ffffffff-ffff-ffff-ffff-ffffffffffff"
    {
        return true;
    }
    for (i, b) in bytes.iter().enumerate() {
        let ok = match i {
            8 | 13 | 18 | 23 => *b == b'-',
            14 => (b'1'..=b'8').contains(b),
            19 => matches!(b.to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_hexdigit(),
        };
        if !ok {
            return false;
        }
    }
    true
}

fn at(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!(" at {path}")
    }
}

fn check(schema: &Value, value: Option<&Value>, path: &str, issues: &mut Vec<String>) {
    let Some(schema) = schema.as_object() else {
        return;
    };
    if let Some(Value::Array(branches)) = schema.get("anyOf") {
        if matches!(value, Some(Value::Null)) {
            return;
        }
        if let Some(inner) = branches.first() {
            check(inner, value, path, issues);
        }
        return;
    }
    let (kind, nullable) = match schema.get("type") {
        Some(Value::String(kind)) => (kind.as_str(), false),
        Some(Value::Array(kinds)) => (
            kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|k| *k != "null")
                .unwrap_or("null"),
            true,
        ),
        _ => return,
    };
    if nullable && matches!(value, Some(Value::Null)) {
        return;
    }
    let location = at(path);
    if let Some(Value::Array(options)) = schema.get("enum") {
        let listed: Vec<String> = options.iter().map(Value::to_string).collect();
        if !options.iter().any(|o| Some(o) == value) {
            issues.push(format!(
                "Invalid option: expected one of {}{location}",
                listed.join("|")
            ));
        }
        return;
    }
    let is_record = schema.contains_key("propertyNames");
    let expected = match kind {
        "integer" => "number",
        "object" if is_record => "record",
        other => other,
    };
    let type_ok = matches!(
        (kind, value),
        ("string", Some(Value::String(_)))
            | ("number" | "integer", Some(Value::Number(_)))
            | ("boolean", Some(Value::Bool(_)))
            | ("array", Some(Value::Array(_)))
            | ("object", Some(Value::Object(_)))
    );

    if !type_ok {
        issues.push(format!(
            "Invalid input: expected {expected}, received {}{location}",
            received(value)
        ));
        return;
    }
    let Some(value) = value else { return };
    match value {
        Value::String(text) => {
            let length = text.encode_utf16().count() as u64;
            if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
                && length < min
            {
                issues.push(format!(
                    "Too small: expected string to have >={min} characters{location}"
                ));
            }
            if let Some(max) = schema.get("maxLength").and_then(Value::as_u64)
                && length > max
            {
                issues.push(format!(
                    "Too big: expected string to have <={max} characters{location}"
                ));
            }
            if schema.get("format").and_then(Value::as_str) == Some("uuid") && !is_uuid(text) {
                issues.push(format!("Invalid UUID{location}"));
            }
        }
        Value::Number(n) => {
            if kind == "integer" && as_integer(value).is_none() {
                issues.push(format!(
                    "Invalid input: expected int, received number{location}"
                ));
                return;
            }
            let number = n.as_f64().unwrap_or_default();
            if let Some(min) = schema.get("minimum").and_then(Value::as_f64)
                && number < min
            {
                issues.push(format!(
                    "Too small: expected number to be >={min}{location}"
                ));
            }
            if let Some(max) = schema.get("maximum").and_then(Value::as_f64)
                && number > max
            {
                issues.push(format!("Too big: expected number to be <={max}{location}"));
            }
        }
        Value::Array(items) => {
            let length = items.len() as u64;
            if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
                && length < min
            {
                issues.push(format!(
                    "Too small: expected array to have >={min} items{location}"
                ));
            }
            if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
                && length > max
            {
                issues.push(format!(
                    "Too big: expected array to have <={max} items{location}"
                ));
            }
            if let Some(item) = schema.get("items") {
                for (i, entry) in items.iter().enumerate() {
                    check(item, Some(entry), &format!("{path}[{i}]"), issues);
                }
            }
        }
        Value::Object(map) => {
            if let Some(Value::Object(props)) = schema.get("properties") {
                let required: Vec<&str> = schema
                    .get("required")
                    .and_then(Value::as_array)
                    .map(|r| r.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                for (name, prop) in props {
                    let child = map.get(name);
                    if child.is_none() && !required.contains(&name.as_str()) {
                        continue;
                    }
                    let child_path = if path.is_empty() {
                        name.clone()
                    } else {
                        format!("{path}.{name}")
                    };
                    check(prop, child, &child_path, issues);
                }
            }
        }
        _ => {}
    }
}

pub fn validate(schema: &Map<String, Value>, args: &Map<String, Value>) -> Vec<String> {
    let mut issues = Vec::new();
    let root = Value::Object(schema.clone());
    check(&root, Some(&Value::Object(args.clone())), "", &mut issues);
    issues
}
