use std::os::unix::fs::symlink;
use std::path::Path;

use testflight_mcp::asc::files::{
    Algorithm, UploadRule, error_message, hash_file, js_number, md5_hex, read_bytes,
    resolve_upload_file, sha256_hex,
};
use testflight_mcp::error::Error;

const IMAGES: UploadRule = UploadRule {
    tool: "upload_app_screenshots",
    what: "screenshots",
    kinds: "PNG/JPEG",
    extensions: &[".png", ".jpg", ".jpeg"],
    max_bytes: 30 * 1024 * 1024,
};

const BUILDS: UploadRule = UploadRule {
    tool: "upload_build",
    what: "builds",
    kinds: ".ipa/.pkg",
    extensions: &[".ipa", ".pkg"],
    max_bytes: 4 * 1024 * 1024 * 1024,
};

struct Dirs {
    root: tempfile::TempDir,
    dir: String,
}

fn dirs() -> Dirs {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("allowed");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.png"), b"abc").unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub").join("inner.png"), b"inner").unwrap();
    std::fs::write(root.path().join("outside.png"), b"out").unwrap();
    Dirs {
        dir: dir.to_string_lossy().into_owned(),
        root,
    }
}

async fn resolve(dirs: &Dirs, path: &str) -> Result<String, String> {
    resolve_upload_file(Some(&dirs.dir), path, &IMAGES)
        .await
        .map(|f| format!("{}|{}|{}", f.name, f.size, f.extension))
        .map_err(|e| e.to_string())
}

#[tokio::test]
async fn is_disabled_without_an_upload_dir() {
    for dir in [None, Some("")] {
        let err = resolve_upload_file(dir, "a.png", &IMAGES)
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Error: upload_app_screenshots is disabled because ASC_UPLOAD_DIR is not set. Set ASC_UPLOAD_DIR to the directory that holds the screenshots; only PNG/JPEG files inside it can be uploaded."
        );
    }
}

#[tokio::test]
async fn accepts_files_inside_the_directory() {
    let d = dirs();
    std::fs::write(Path::new(&d.dir).join("UPPER.PNG"), b"12345").unwrap();
    std::fs::write(Path::new(&d.dir).join("sp ace.jpeg"), b"1").unwrap();
    symlink(
        Path::new(&d.dir).join("a.png"),
        Path::new(&d.dir).join("inside.jpg"),
    )
    .unwrap();
    assert_eq!(resolve(&d, "a.png").await.unwrap(), "a.png|3|.png");
    assert_eq!(resolve(&d, "./a.png").await.unwrap(), "a.png|3|.png");
    assert_eq!(resolve(&d, "sub/../a.png").await.unwrap(), "a.png|3|.png");
    assert_eq!(
        resolve(&d, "sub/inner.png").await.unwrap(),
        "inner.png|5|.png"
    );
    assert_eq!(
        resolve(&d, &format!("{}/a.png", d.dir)).await.unwrap(),
        "a.png|3|.png"
    );
    assert_eq!(resolve(&d, "UPPER.PNG").await.unwrap(), "UPPER.PNG|5|.png");
    assert_eq!(
        resolve(&d, "sp ace.jpeg").await.unwrap(),
        "sp ace.jpeg|1|.jpeg"
    );
    assert_eq!(
        resolve(&d, "inside.jpg").await.unwrap(),
        "inside.jpg|3|.png"
    );
    assert_eq!(resolve(&d, "a.png/").await.unwrap(), "a.png|3|.png");
}

#[tokio::test]
async fn returns_the_real_path_of_the_file() {
    let d = dirs();
    symlink(
        Path::new(&d.dir).join("a.png"),
        Path::new(&d.dir).join("inside.jpg"),
    )
    .unwrap();
    let file = resolve_upload_file(Some(&d.dir), "inside.jpg", &IMAGES)
        .await
        .unwrap();
    assert_eq!(
        file.real,
        std::fs::canonicalize(Path::new(&d.dir).join("a.png")).unwrap()
    );
}

#[tokio::test]
async fn rejects_paths_outside_the_directory() {
    let d = dirs();
    let absolute = d.root.path().join("outside.png");
    let sneaky = format!("{}/../outside.png", d.dir);
    for path in [
        absolute.to_str().unwrap(),
        "../outside.png",
        sneaky.as_str(),
        "sub/../../outside.png",
    ] {
        assert_eq!(
            resolve(&d, path).await.unwrap_err(),
            format!("Error: {path} is outside ASC_UPLOAD_DIR")
        );
    }
}

#[tokio::test]
async fn rejects_symlinks_that_escape_the_directory() {
    let d = dirs();
    symlink(
        d.root.path().join("outside.png"),
        Path::new(&d.dir).join("link.png"),
    )
    .unwrap();
    symlink(d.root.path(), Path::new(&d.dir).join("up")).unwrap();
    for path in ["link.png", "up/outside.png"] {
        assert_eq!(
            resolve(&d, path).await.unwrap_err(),
            format!("Error: {path} is outside ASC_UPLOAD_DIR")
        );
    }
}

#[tokio::test]
async fn rejects_the_directory_itself() {
    let d = dirs();
    symlink(&d.dir, Path::new(&d.dir).join("self.png")).unwrap();
    assert_eq!(
        resolve(&d, "self.png").await.unwrap_err(),
        "Error: self.png is outside ASC_UPLOAD_DIR"
    );
}

#[tokio::test]
async fn accepts_a_symlinked_upload_directory() {
    let d = dirs();
    let link = d.root.path().join("link-to-allowed");
    symlink(&d.dir, &link).unwrap();
    let file = resolve_upload_file(link.to_str(), "a.png", &IMAGES)
        .await
        .unwrap();
    assert_eq!(file.size, 3);
}

#[tokio::test]
async fn rejects_other_extensions_including_through_a_symlink() {
    let d = dirs();
    std::fs::write(Path::new(&d.dir).join("notes.txt"), b"x").unwrap();
    symlink(
        Path::new(&d.dir).join("notes.txt"),
        Path::new(&d.dir).join("notes.png"),
    )
    .unwrap();
    for path in [
        "notes.txt",
        "notes.png",
        "noext",
        ".png",
        "a.png.",
        "a.png.bak",
    ] {
        assert_eq!(
            resolve(&d, path).await.unwrap_err(),
            format!("Error: {path}: only .png, .jpg and .jpeg files can be uploaded")
        );
    }
}

#[tokio::test]
async fn lists_a_single_extension_without_and() {
    let d = dirs();
    let rule = UploadRule {
        extensions: &[".zip"],
        ..IMAGES
    };
    let err = resolve_upload_file(Some(&d.dir), "a.png", &rule)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: a.png: only .zip files can be uploaded"
    );
}

#[tokio::test]
async fn rejects_directories_and_oversized_files() {
    let d = dirs();
    std::fs::create_dir(Path::new(&d.dir).join("folder.png")).unwrap();
    let big = std::fs::File::create(Path::new(&d.dir).join("big.png")).unwrap();
    big.set_len(30 * 1024 * 1024 + 1).unwrap();
    assert_eq!(
        resolve(&d, "folder.png").await.unwrap_err(),
        "Error: folder.png is not a regular file"
    );
    assert_eq!(
        resolve(&d, "big.png").await.unwrap_err(),
        "Error: big.png is larger than 30 MB"
    );
    let exact = std::fs::File::create(Path::new(&d.dir).join("exact.png")).unwrap();
    exact.set_len(30 * 1024 * 1024).unwrap();
    assert!(resolve(&d, "exact.png").await.is_ok());
}

#[tokio::test]
async fn formats_the_size_limit_in_mb_and_gb() {
    let d = dirs();
    let huge = std::fs::File::create(Path::new(&d.dir).join("huge.png")).unwrap();
    huge.set_len(6 * 1024 * 1024 * 1024).unwrap();
    for (max_bytes, expected) in [
        (1536 * 1024, "1.5 MB"),
        (30 * 1024 * 1024, "30 MB"),
        (500 * 1024 * 1024, "500 MB"),
        (1023 * 1024 * 1024, "1023 MB"),
        (1024 * 1024 * 1024, "1 GB"),
        (4 * 1024 * 1024 * 1024, "4 GB"),
        (5 * 1024 * 1024 * 1024 + 512 * 1024 * 1024, "5.5 GB"),
    ] {
        let rule = UploadRule {
            max_bytes,
            ..IMAGES
        };
        let err = resolve_upload_file(Some(&d.dir), "huge.png", &rule)
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("Error: huge.png is larger than {expected}")
        );
    }
}

#[test]
fn formats_numbers_like_javascript() {
    assert_eq!(js_number(30.0), "30");
    assert_eq!(js_number(1.5), "1.5");
    assert_eq!(js_number(4096.0 / 1024.0), "4");
    assert_eq!(js_number(0.0), "0");
}

#[tokio::test]
async fn reports_missing_files_like_node() {
    let d = dirs();
    let base = std::fs::canonicalize(&d.dir).unwrap();
    assert_eq!(
        resolve(&d, "missing.png").await.unwrap_err(),
        format!(
            "Error: ENOENT: no such file or directory, realpath '{}/missing.png'",
            base.display()
        )
    );
    assert_eq!(
        resolve(&d, "a.png/x.png").await.unwrap_err(),
        format!(
            "Error: ENOTDIR: not a directory, realpath '{}/a.png/x.png'",
            base.display()
        )
    );
    let err = resolve_upload_file(Some("/definitely/not/here"), "a.png", &IMAGES)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: ENOENT: no such file or directory, realpath '/definitely/not/here'"
    );
}

#[tokio::test]
async fn reports_symlink_loops_like_node() {
    let d = dirs();
    symlink(
        Path::new(&d.dir).join("loop.png"),
        Path::new(&d.dir).join("loop.png"),
    )
    .unwrap();
    let base = std::fs::canonicalize(&d.dir).unwrap();
    assert_eq!(
        resolve(&d, "loop.png").await.unwrap_err(),
        format!(
            "Error: ELOOP: too many symbolic links encountered, realpath '{}/loop.png'",
            base.display()
        )
    );
}

#[tokio::test]
async fn rejects_null_bytes_like_node() {
    let d = dirs();
    let base = std::fs::canonicalize(&d.dir).unwrap();
    assert_eq!(
        resolve(&d, "a\0.png").await.unwrap_err(),
        format!(
            "TypeError [ERR_INVALID_ARG_VALUE]: The argument 'path' must be a string, Uint8Array, or URL without null bytes. Received '{}/a\\x00.png'",
            base.display()
        )
    );
}

#[tokio::test]
async fn reads_a_range_of_bytes() {
    let d = dirs();
    let path = Path::new(&d.dir).join("range.bin");
    std::fs::write(&path, b"0123456789").unwrap();
    assert_eq!(read_bytes(&path, 0, 4).await.unwrap(), b"0123");
    assert_eq!(read_bytes(&path, 8, 6).await.unwrap(), b"89");
    assert_eq!(read_bytes(&path, 3, 3).await.unwrap(), b"345");
    assert_eq!(read_bytes(&path, 10, 4).await.unwrap(), b"");
    assert_eq!(read_bytes(&path, 50, 4).await.unwrap(), b"");
    assert_eq!(read_bytes(&path, 0, 0).await.unwrap(), b"");
    assert_eq!(
        read_bytes(&path, 0, usize::MAX).await.unwrap(),
        b"0123456789"
    );
}

#[tokio::test]
async fn read_bytes_reports_a_missing_file() {
    let err = read_bytes(Path::new("/definitely/not/here.bin"), 0, 4)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: ENOENT: no such file or directory, open '/definitely/not/here.bin'"
    );
}

#[tokio::test]
async fn hashes_files_in_hex() {
    let d = dirs();
    let path = Path::new(&d.dir).join("abc.bin");
    std::fs::write(&path, b"abc").unwrap();
    assert_eq!(
        hash_file(&path, Algorithm::Sha256).await.unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hash_file(&path, Algorithm::Md5).await.unwrap(),
        "900150983cd24fb0d6963f7d28e17f72"
    );
    let empty = Path::new(&d.dir).join("empty.bin");
    std::fs::write(&empty, b"").unwrap();
    assert_eq!(
        hash_file(&empty, Algorithm::Md5).await.unwrap(),
        "d41d8cd98f00b204e9800998ecf8427e"
    );
}

#[tokio::test]
async fn hashes_files_larger_than_the_read_chunk() {
    let d = dirs();
    let path = Path::new(&d.dir).join("large.bin");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &data).unwrap();
    assert_eq!(
        hash_file(&path, Algorithm::Sha256).await.unwrap(),
        sha256_hex(&data)
    );
    assert_eq!(
        hash_file(&path, Algorithm::Md5).await.unwrap(),
        md5_hex(&data)
    );
}

#[test]
fn strips_the_error_name_from_a_message() {
    assert_eq!(error_message(&Error::new("boom: here")), "boom: here");
    assert_eq!(
        error_message(&Error::named("TypeError", "fetch failed")),
        "fetch failed"
    );
    assert_eq!(
        error_message(&Error::named("TimeoutError", "aborted")),
        "aborted"
    );
    assert_eq!(
        error_message(&Error::named("TypeError [ERR_X]", "bad: thing")),
        "bad: thing"
    );
    assert_eq!(
        error_message(&Error::plain("no prefix: here")),
        "no prefix: here"
    );
}

#[tokio::test]
async fn names_the_tool_and_extensions_of_the_rule() {
    let d = dirs();
    let err = resolve_upload_file(Some(&d.dir), "a.png", &BUILDS)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: a.png: only .ipa and .pkg files can be uploaded"
    );
    let err = resolve_upload_file(None, "a.ipa", &BUILDS)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: upload_build is disabled because ASC_UPLOAD_DIR is not set. Set ASC_UPLOAD_DIR to the directory that holds the builds; only .ipa/.pkg files inside it can be uploaded."
    );
}
