use std::path::{Path, PathBuf};

use md5::Md5;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::error::{Error, Result};

pub struct UploadRule {
    pub tool: &'static str,
    pub what: &'static str,
    pub kinds: &'static str,
    pub extensions: &'static [&'static str],
    pub max_bytes: u64,
}

#[derive(Debug)]
pub struct UploadFile {
    pub real: PathBuf,
    pub name: String,
    pub size: u64,
    pub extension: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Sha256,
    Md5,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn md5_hex(bytes: &[u8]) -> String {
    hex(&Md5::digest(bytes))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn error_message(e: &Error) -> String {
    let text = e.to_string();
    if let Some((head, rest)) = text.split_once(": ")
        && head
            .split(' ')
            .next()
            .is_some_and(|name| name.ends_with("Error"))
    {
        return rest.to_string();
    }
    text
}

pub fn js_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn errno(code: i32) -> Option<(&'static str, &'static str)> {
    Some(match code {
        1 => ("EPERM", "operation not permitted"),
        2 => ("ENOENT", "no such file or directory"),
        5 => ("EIO", "i/o error"),
        6 => ("ENXIO", "no such device or address"),
        12 => ("ENOMEM", "not enough memory"),
        13 => ("EACCES", "permission denied"),
        16 => ("EBUSY", "resource busy or locked"),
        19 => ("ENODEV", "no such device"),
        20 => ("ENOTDIR", "not a directory"),
        21 => ("EISDIR", "illegal operation on a directory"),
        24 => ("EMFILE", "too many open files"),
        28 => ("ENOSPC", "no space left on device"),
        30 => ("EROFS", "read-only file system"),
        36 => ("ENAMETOOLONG", "name too long"),
        40 => ("ELOOP", "too many symbolic links encountered"),
        _ => return None,
    })
}

fn fs_error(e: &std::io::Error, syscall: &str, path: &str) -> Error {
    if let Some((code, text)) = e.raw_os_error().and_then(errno) {
        return Error::new(format!("{code}: {text}, {syscall} '{path}'"));
    }
    if e.kind() == std::io::ErrorKind::InvalidInput && path.contains('\0') {
        return Error::named(
            "TypeError [ERR_INVALID_ARG_VALUE]",
            format!(
                "The argument 'path' must be a string, Uint8Array, or URL without null bytes. Received '{}'",
                path.replace('\0', "\\x00")
            ),
        );
    }
    Error::new(e)
}

fn extname(path: &str) -> String {
    let chars: Vec<char> = path.chars().collect();
    let mut start_dot: isize = -1;
    let mut start_part: isize = 0;
    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut pre_dot_state: i8 = 0;
    for i in (0..chars.len()).rev() {
        let c = chars[i];
        let idx = i as isize;
        if c == '/' {
            if !matched_slash {
                start_part = idx + 1;
                break;
            }
            continue;
        }
        if end == -1 {
            matched_slash = false;
            end = idx + 1;
        }
        if c == '.' {
            if start_dot == -1 {
                start_dot = idx;
            } else if pre_dot_state != 1 {
                pre_dot_state = 1;
            }
        } else if start_dot != -1 {
            pre_dot_state = -1;
        }
    }
    if start_dot == -1
        || end == -1
        || pre_dot_state == 0
        || (pre_dot_state == 1 && start_dot == end - 1 && start_dot == start_part + 1)
    {
        return String::new();
    }
    chars[start_dot as usize..end as usize].iter().collect()
}

fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(i) => trimmed[i + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

fn resolve(base: &Path, path: &str) -> PathBuf {
    let joined = if path.starts_with('/') {
        path.to_string()
    } else if path.is_empty() {
        base.to_string_lossy().into_owned()
    } else {
        format!("{}/{path}", base.to_string_lossy())
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    PathBuf::from(format!("/{}", parts.join("/")))
}

fn extension_list(extensions: &[&str]) -> String {
    match extensions.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => extensions.first().copied().unwrap_or_default().to_string(),
    }
}

fn format_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1024.0 / 1024.0;
    if mb >= 1024.0 {
        format!("{} GB", js_number(mb / 1024.0))
    } else {
        format!("{} MB", js_number(mb))
    }
}

fn is_inside(base: &Path, real: &Path) -> bool {
    real.starts_with(base) && real != base
}

pub async fn resolve_upload_file(
    upload_dir: Option<&str>,
    path: &str,
    rule: &UploadRule,
) -> Result<UploadFile> {
    let Some(upload_dir) = upload_dir.filter(|d| !d.is_empty()) else {
        return Err(Error::new(format!(
            "{} is disabled because ASC_UPLOAD_DIR is not set. Set ASC_UPLOAD_DIR to the directory that holds the {}; only {} files inside it can be uploaded.",
            rule.tool, rule.what, rule.kinds
        )));
    };
    let allowed = |p: &str| {
        rule.extensions
            .contains(&extname(p).to_lowercase().as_str())
    };
    let wrong_type = || {
        Error::new(format!(
            "{path}: only {} files can be uploaded",
            extension_list(rule.extensions)
        ))
    };
    if !allowed(path) {
        return Err(wrong_type());
    }
    let base = tokio::fs::canonicalize(upload_dir)
        .await
        .map_err(|e| fs_error(&e, "realpath", upload_dir))?;
    let resolved = resolve(&base, path);
    let resolved_text = resolved.to_string_lossy().into_owned();
    let real = tokio::fs::canonicalize(&resolved)
        .await
        .map_err(|e| fs_error(&e, "realpath", &resolved_text))?;
    if !is_inside(&base, &real) {
        return Err(Error::new(format!("{path} is outside ASC_UPLOAD_DIR")));
    }
    let real_text = real.to_string_lossy().into_owned();
    if !allowed(&real_text) {
        return Err(wrong_type());
    }
    let info = tokio::fs::metadata(&real)
        .await
        .map_err(|e| fs_error(&e, "stat", &real_text))?;
    if !info.is_file() {
        return Err(Error::new(format!("{path} is not a regular file")));
    }
    if info.len() > rule.max_bytes {
        return Err(Error::new(format!(
            "{path} is larger than {}",
            format_size(rule.max_bytes)
        )));
    }
    Ok(UploadFile {
        name: basename(path),
        size: info.len(),
        extension: extname(&real_text).to_lowercase(),
        real,
    })
}

pub async fn read_bytes(path: &Path, position: u64, length: usize) -> Result<Vec<u8>> {
    let text = path.to_string_lossy().into_owned();
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| fs_error(&e, "open", &text))?;
    let remaining = file
        .metadata()
        .await
        .map(|m| m.len().saturating_sub(position))
        .unwrap_or(0);
    let wanted = (length as u64).min(remaining) as usize;
    file.seek(std::io::SeekFrom::Start(position))
        .await
        .map_err(|e| fs_error(&e, "read", &text))?;
    let mut buffer = vec![0u8; wanted];
    let mut filled = 0;
    while filled < wanted {
        let n = file
            .read(&mut buffer[filled..])
            .await
            .map_err(|e| fs_error(&e, "read", &text))?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buffer.truncate(filled);
    Ok(buffer)
}

pub async fn open_file(path: &Path) -> Result<tokio::fs::File> {
    let text = path.to_string_lossy().into_owned();
    tokio::fs::File::open(path)
        .await
        .map_err(|e| fs_error(&e, "open", &text))
}

pub async fn hash_file(path: &Path, algorithm: Algorithm) -> Result<String> {
    let text = path.to_string_lossy().into_owned();
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| fs_error(&e, "open", &text))?;
    let mut sha = Sha256::new();
    let mut md5 = Md5::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut chunk)
            .await
            .map_err(|e| fs_error(&e, "read", &text))?;
        if n == 0 {
            break;
        }
        match algorithm {
            Algorithm::Sha256 => sha.update(&chunk[..n]),
            Algorithm::Md5 => md5.update(&chunk[..n]),
        }
    }
    Ok(match algorithm {
        Algorithm::Sha256 => hex(&sha.finalize()),
        Algorithm::Md5 => hex(&md5.finalize()),
    })
}
