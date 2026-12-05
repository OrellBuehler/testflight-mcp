use serde_json::{Map, Number, Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq)]
pub enum Plist {
    Str(String),
    Num(f64),
    Bool(bool),
    Data(Vec<u8>),
    Array(Vec<Plist>),
    Dict(Vec<(String, Plist)>),
}

impl Plist {
    pub fn get(&self, key: &str) -> Option<&Plist> {
        match self {
            Plist::Dict(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Plist::Str(s) => Value::String(s.clone()),
            Plist::Num(n) => number(*n),
            Plist::Bool(b) => Value::Bool(*b),
            Plist::Data(bytes) => json!({ "bytes": { "type": "Buffer", "data": bytes } }),
            Plist::Array(items) => Value::Array(items.iter().map(Plist::to_json).collect()),
            Plist::Dict(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect(),
            ),
        }
    }

    fn plain(&self) -> Value {
        match self {
            Plist::Data(bytes) => json!({ "dataBytes": bytes.len() }),
            Plist::Array(items) => Value::Array(items.iter().map(Plist::plain).collect()),
            Plist::Dict(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.plain()))
                    .collect(),
            ),
            other => other.to_json(),
        }
    }
}

fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        return Value::Number(Number::from(n as i64));
    }
    Number::from_f64(n).map_or(Value::Null, Value::Number)
}

fn js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

pub fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

pub fn decode_base64(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut count = 0;
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        count += 1;
        if count == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0;
            count = 0;
        }
    }
    match count {
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        _ => {}
    }
    out
}

fn decode_entities(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => code_point(entity)?,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn code_point(entity: &str) -> Result<Option<char>, String> {
    let (digits, radix) = if let Some(hex) = entity.strip_prefix("#x") {
        (hex, 16)
    } else if let Some(dec) = entity.strip_prefix('#') {
        (dec, 10)
    } else {
        return Ok(None);
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Ok(None);
    }
    let value = digits.chars().fold(0f64, |acc, c| {
        acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
    });
    if value > 1_114_111.0 {
        return Err(format!("Invalid code point {value}"));
    }
    Ok(Some(char::from_u32(value as u32).unwrap_or('\u{fffd}')))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Close,
    Empty,
    Text,
}

#[derive(Debug)]
struct Token {
    kind: Kind,
    tag: String,
    text: String,
}

fn match_tag(xml: &str, start: usize) -> Option<(Token, usize)> {
    let b = xml.as_bytes();
    let mut j = start + 1;
    let closing = b.get(j) == Some(&b'/');
    if closing {
        j += 1;
    }
    let name_start = j;
    while j < b.len() && b[j].is_ascii_alphabetic() {
        j += 1;
    }
    if j == name_start {
        return None;
    }
    let tag = xml[name_start..j].to_string();
    let (slash, end) = match b.get(j) {
        Some(b'>') => (false, j + 1),
        Some(b'/') if b.get(j + 1) == Some(&b'>') => (true, j + 2),
        Some(_) => {
            let c = xml[j..].chars().next()?;
            if !js_space(c) {
                return None;
            }
            let region = j + c.len_utf8();
            let q = region + xml[region..].find('>')?;
            (q > region && b[q - 1] == b'/', q + 1)
        }
        None => return None,
    };
    let kind = if closing {
        Kind::Close
    } else if slash {
        Kind::Empty
    } else {
        Kind::Open
    };
    Some((
        Token {
            kind,
            tag,
            text: String::new(),
        },
        end,
    ))
}

fn tokenize(xml: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < xml.len() {
        if xml.as_bytes()[i] == b'<' {
            match match_tag(xml, i) {
                Some((token, end)) => {
                    tokens.push(token);
                    i = end;
                }
                None => i += 1,
            }
        } else {
            let end = xml[i..].find('<').map_or(xml.len(), |p| i + p);
            let text = &xml[i..end];
            if !js_trim(text).is_empty() {
                tokens.push(Token {
                    kind: Kind::Text,
                    tag: String::new(),
                    text: text.to_string(),
                });
            }
            i = end;
        }
    }
    tokens
}

fn parse_int(text: &str) -> f64 {
    let t = js_trim(text);
    let digits_at = usize::from(t.starts_with(['+', '-']));
    let digits = t[digits_at..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 {
        return f64::NAN;
    }
    t[..digits_at + digits].parse().unwrap_or(f64::NAN)
}

fn parse_float(text: &str) -> f64 {
    let t = js_trim(text);
    let b = t.as_bytes();
    let mut i = usize::from(t.starts_with(['+', '-']));
    if t[i..].starts_with("Infinity") {
        return if b.first() == Some(&b'-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - int_start;
    if b.get(i) == Some(&b'.') {
        let frac_start = i + 1;
        let mut k = frac_start;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if digits > 0 || k > frac_start {
            digits += k - frac_start;
            i = k;
        }
    }
    if digits == 0 {
        return f64::NAN;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut k = i + 1;
        if matches!(b.get(k), Some(b'+' | b'-')) {
            k += 1;
        }
        let exp_start = k;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > exp_start {
            i = k;
        }
    }
    t[..i].parse().unwrap_or(f64::NAN)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek_kind(&self) -> Option<Kind> {
        self.tokens.get(self.pos).map(|t| t.kind)
    }

    fn text(&mut self, tag: &str) -> Result<String, String> {
        let mut out = String::new();
        if let Some(t) = self.tokens.get(self.pos)
            && t.kind == Kind::Text
        {
            out = t.text.clone();
            self.pos += 1;
        }
        let close = self.tokens.get(self.pos);
        self.pos += 1;
        match close {
            Some(t) if t.kind == Kind::Close && t.tag == tag => Ok(out),
            _ => Err(format!("malformed <{tag}> element")),
        }
    }

    fn value(&mut self) -> Result<Plist, String> {
        let index = self.pos;
        self.pos += 1;
        let (kind, tag) = match self.tokens.get(index) {
            Some(t) if t.kind != Kind::Close && t.kind != Kind::Text => (t.kind, t.tag.clone()),
            _ => return Err("unexpected token in property list".to_string()),
        };
        if kind == Kind::Empty {
            return match tag.as_str() {
                "true" => Ok(Plist::Bool(true)),
                "false" => Ok(Plist::Bool(false)),
                "dict" => Ok(Plist::Dict(Vec::new())),
                "array" => Ok(Plist::Array(Vec::new())),
                "string" => Ok(Plist::Str(String::new())),
                "data" => Ok(Plist::Data(Vec::new())),
                _ => Err(format!("unsupported element <{tag}/>")),
            };
        }
        match tag.as_str() {
            "dict" => {
                let mut entries: Vec<(String, Plist)> = Vec::new();
                while self.peek_kind().is_some_and(|k| k != Kind::Close) {
                    let key = &self.tokens[self.pos];
                    self.pos += 1;
                    let name = if key.kind == Kind::Empty && key.tag == "key" {
                        String::new()
                    } else if key.kind != Kind::Open || key.tag != "key" {
                        return Err("expected <key> in dict".to_string());
                    } else {
                        decode_entities(&self.text("key")?)?
                    };
                    let value = self.value()?;
                    match entries.iter_mut().find(|(k, _)| *k == name) {
                        Some(slot) => slot.1 = value,
                        None => entries.push((name, value)),
                    }
                }
                self.pos += 1;
                Ok(Plist::Dict(entries))
            }
            "array" => {
                let mut items = Vec::new();
                while self.peek_kind().is_some_and(|k| k != Kind::Close) {
                    items.push(self.value()?);
                }
                self.pos += 1;
                Ok(Plist::Array(items))
            }
            "string" | "date" => Ok(Plist::Str(decode_entities(&self.text(&tag)?)?)),
            "integer" => Ok(Plist::Num(parse_int(&self.text("integer")?))),
            "real" => Ok(Plist::Num(parse_float(&self.text("real")?))),
            "data" => {
                let text: String = self
                    .text("data")?
                    .chars()
                    .filter(|c| !js_space(*c))
                    .collect();
                Ok(Plist::Data(decode_base64(&text)))
            }
            "plist" => {
                let inner = self.value()?;
                self.pos += 1;
                Ok(inner)
            }
            _ => Err(format!("unsupported element <{tag}>")),
        }
    }
}

pub fn parse_plist(xml: &str) -> Result<Plist, String> {
    let start = xml
        .find("<plist")
        .ok_or_else(|| "not an XML property list".to_string())?;
    let mut parser = Parser {
        tokens: tokenize(&xml[start..]),
        pos: 0,
    };
    parser.value()
}

pub fn extract_profile_plist(content: &[u8]) -> Result<String, String> {
    const END: &[u8] = b"</plist>";
    let start = content.windows(5).position(|w| w == b"<?xml");
    let end = content.windows(END.len()).rposition(|w| w == END);
    match (start, end) {
        (Some(start), Some(end)) if end >= start => {
            Ok(String::from_utf8_lossy(&content[start..end + END.len()]).into_owned())
        }
        _ => Err("no property list found in the profile content".to_string()),
    }
}

struct Der<'a>(&'a [u8]);

impl<'a> Der<'a> {
    fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (len, rest) = if first < 0x80 {
            (usize::from(first), rest)
        } else {
            let count = usize::from(first & 0x7f);
            if count == 0 || count > 4 || rest.len() < count {
                return None;
            }
            let len = rest[..count]
                .iter()
                .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
            (len, &rest[count..])
        };
        if rest.len() < len {
            return None;
        }
        self.0 = &rest[len..];
        Some((tag, &rest[..len]))
    }

    fn expect(&mut self, tag: u8) -> Option<&'a [u8]> {
        match self.next()? {
            (t, content) if t == tag => Some(content),
            _ => None,
        }
    }
}

fn oid_string(bytes: &[u8]) -> String {
    let mut parts: Vec<u64> = Vec::new();
    let mut acc: u64 = 0;
    for b in bytes {
        acc = (acc << 7) | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            if parts.is_empty() {
                let first = (acc / 40).min(2);
                parts.push(first);
                parts.push(acc - first * 40);
            } else {
                parts.push(acc);
            }
            acc = 0;
        }
    }
    parts
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

fn short_name(oid: &str) -> String {
    match oid {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "serialNumber",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "street",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "title",
        "2.5.4.15" => "businessCategory",
        "2.5.4.17" => "postalCode",
        "2.5.4.42" => "GN",
        "2.5.4.43" => "initials",
        "2.5.4.46" => "dnQualifier",
        "1.2.840.113549.1.9.1" => "emailAddress",
        "0.9.2342.19200300.100.1.1" => "UID",
        "0.9.2342.19200300.100.1.25" => "DC",
        other => other,
    }
    .to_string()
}

fn name_value(tag: u8, bytes: &[u8]) -> String {
    match tag {
        0x0c | 0x13 | 0x14 | 0x16 | 0x1a | 0x12 | 0x19 => {
            String::from_utf8_lossy(bytes).into_owned()
        }
        0x1e => {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => format!(
            "#{}",
            bytes.iter().map(|b| format!("{b:02X}")).collect::<String>()
        ),
    }
}

fn escape_name_value(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let edge = (i == 0 && (*c == '#' || *c == ' ')) || (i + 1 == chars.len() && *c == ' ');
        if edge || matches!(c, ',' | '+' | '"' | '\\' | '<' | '>' | ';') {
            out.push('\\');
            out.push(*c);
        } else if (*c as u32) < 0x20 || *c as u32 == 0x7f {
            out.push_str(&format!("\\{:02X}", *c as u32));
        } else {
            out.push(*c);
        }
    }
    out
}

fn subject_text(name: &[u8]) -> Option<String> {
    let mut lines = Vec::new();
    let mut rdns = Der(name);
    while !rdns.0.is_empty() {
        let set = rdns.expect(0x31)?;
        let mut attrs = Der(set);
        let mut parts = Vec::new();
        while !attrs.0.is_empty() {
            let mut pair = Der(attrs.expect(0x30)?);
            let oid = oid_string(pair.expect(0x06)?);
            let (tag, value) = pair.next()?;
            parts.push(format!(
                "{}={}",
                short_name(&oid),
                escape_name_value(&name_value(tag, value))
            ));
        }
        lines.push(parts.join(" + "));
    }
    Some(lines.join("\n"))
}

fn asn1_time(tag: u8, bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let body = text.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if body.len() == 12 => {
            let yy: u32 = body[..2].parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &body[2..])
        }
        0x18 if body.len() == 14 => (body[..4].parse().ok()?, &body[4..]),
        _ => return None,
    };
    if !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!(
        "{year:04}-{}-{}T{}:{}:{}.000Z",
        &rest[0..2],
        &rest[2..4],
        &rest[4..6],
        &rest[6..8],
        &rest[8..10]
    ))
}

struct Certificate {
    serial: String,
    common_name: Option<String>,
    valid_to: String,
}

fn parse_certificate(der: &[u8]) -> Option<Certificate> {
    let mut top = Der(der);
    let mut cert = Der(top.expect(0x30)?);
    let mut tbs = Der(cert.expect(0x30)?);
    cert.expect(0x30)?;
    cert.expect(0x03)?;
    let mut first = Der(tbs.0);
    if first.next()?.0 == 0xa0 {
        tbs.next()?;
    }
    let serial_bytes = tbs.expect(0x02)?;
    tbs.expect(0x30)?;
    tbs.expect(0x30)?;
    let mut validity = Der(tbs.expect(0x30)?);
    validity.next()?;
    let (time_tag, time) = validity.next()?;
    let valid_to = asn1_time(time_tag, time)?;
    let subject = subject_text(tbs.expect(0x30)?)?;
    let trimmed: &[u8] = {
        let skip = serial_bytes.iter().take_while(|b| **b == 0).count();
        &serial_bytes[skip..]
    };
    let serial = if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.iter().map(|b| format!("{b:02X}")).collect()
    };
    let common_name = subject.find("CN=").map(|at| {
        let rest = &subject[at + 3..];
        rest.split('\n').next().unwrap_or_default().to_string()
    });
    Some(Certificate {
        serial,
        common_name: common_name.filter(|c| !c.is_empty()),
        valid_to,
    })
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn certificate_info(der: &[u8]) -> Value {
    let sha256 = hex_upper(&Sha256::digest(der));
    let Some(cert) = parse_certificate(der) else {
        return json!({ "sha256": sha256 });
    };
    let mut out = Map::new();
    out.insert("sha1".to_string(), json!(hex_upper(&Sha1::digest(der))));
    out.insert("sha256".to_string(), json!(sha256));
    out.insert("serialNumber".to_string(), json!(cert.serial));
    if let Some(cn) = cert.common_name {
        out.insert("commonName".to_string(), json!(cn));
    }
    out.insert("validTo".to_string(), json!(cert.valid_to));
    Value::Object(out)
}

fn infer_type(task_allow: bool, has_devices: bool, all_devices: bool) -> &'static str {
    if all_devices {
        "enterprise (in-house, all devices)"
    } else if has_devices {
        if task_allow { "development" } else { "ad-hoc" }
    } else {
        "app-store (or macOS direct distribution)"
    }
}

pub fn decode_profile(base64_content: &str) -> Result<Value, String> {
    let content = decode_base64(base64_content);
    if content.is_empty() {
        return Err("profile content is empty".to_string());
    }
    let root = parse_plist(&extract_profile_plist(&content)?)?;
    if !matches!(root, Plist::Dict(_)) {
        return Err("profile property list is not a dictionary".to_string());
    }
    let (task_allow, entitlements) = match root.get("Entitlements") {
        Some(dict @ Plist::Dict(_)) => (
            dict.get("get-task-allow") == Some(&Plist::Bool(true)),
            dict.plain(),
        ),
        Some(data @ Plist::Data(_)) => (false, data.plain()),
        _ => (false, json!({})),
    };
    let devices = match root.get("ProvisionedDevices") {
        Some(Plist::Array(items)) => Some(items),
        _ => None,
    };
    let certificates: Vec<Value> = match root.get("DeveloperCertificates") {
        Some(Plist::Array(items)) => items
            .iter()
            .filter_map(|c| match c {
                Plist::Data(bytes) => Some(certificate_info(bytes)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut out = Map::new();
    for (key, field) in [
        ("name", "Name"),
        ("uuid", "UUID"),
        ("appIdName", "AppIDName"),
        ("teamName", "TeamName"),
        ("teamIdentifier", "TeamIdentifier"),
        ("applicationIdentifierPrefix", "ApplicationIdentifierPrefix"),
        ("platform", "Platform"),
        ("creationDate", "CreationDate"),
        ("expirationDate", "ExpirationDate"),
    ] {
        if let Some(v) = root.get(field) {
            out.insert(key.to_string(), v.to_json());
        }
    }
    out.insert(
        "inferredType".to_string(),
        json!(infer_type(
            task_allow,
            devices.is_some(),
            root.get("ProvisionsAllDevices") == Some(&Plist::Bool(true))
        )),
    );
    out.insert(
        "provisionedDevices".to_string(),
        match devices {
            Some(items) => json!({
                "count": items.len(),
                "udids": items.iter().map(Plist::to_json).collect::<Vec<_>>(),
            }),
            None => Value::Null,
        },
    );
    out.insert(
        "developerCertificates".to_string(),
        Value::Array(certificates),
    );
    out.insert("entitlements".to_string(), entitlements);
    Ok(Value::Object(out))
}
