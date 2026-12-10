//! 读 `tempArenaInfo.json`：原文 + 最后修改时间。
//!
//! PC 端**不解析对局内容**，只做三件事：
//!
//! 1. 判断文件在不在；
//! 2. 判断内容是不是一份完整的合法 JSON 对象（游戏正在写文件时的半截 JSON
//!    会被判为非法，调用方保留上一份快照）；
//! 3. 把**原文**（不重新序列化）连同修改时间交出去。

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use serde_json::value::RawValue;

use crate::snapshot::ArenaPayload;

/// 对局文件名（游戏写出的固定名字）。
pub const ARENA_FILE_NAME: &str = "tempArenaInfo.json";

/// 读取上限。真实文件只有几 KB；超过上限按「非法」处理，避免把一个巨大的文件
/// 读进内存再发给手机。
pub const MAX_ARENA_BYTES: u64 = 4 * 1024 * 1024;

/// 一次读取的结果。
#[derive(Debug)]
pub enum ReadOutcome {
    /// 文件不存在（还没打过对局，或被游戏删除）。
    Missing,
    /// 内容不可用：半截 JSON、不是 JSON 对象、不是 UTF-8、太大、读不了。
    /// 调用方应当**保留上一份快照**并等下一次事件 / 轮询。
    Invalid(String),
    /// 成功读到一份原文。
    Loaded(ArenaPayload),
}

/// 读磁盘上的对局文件。
pub fn read_arena_file(path: &Path) -> ReadOutcome {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return ReadOutcome::Missing,
        Err(err) => return ReadOutcome::Invalid(format!("读取元数据失败：{err}")),
    };
    if metadata.is_dir() {
        return ReadOutcome::Invalid("路径是目录".to_string());
    }
    if metadata.len() > MAX_ARENA_BYTES {
        return ReadOutcome::Invalid(format!(
            "文件过大（{} 字节，上限 {MAX_ARENA_BYTES}）",
            metadata.len()
        ));
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return ReadOutcome::Missing,
        Err(err) => return ReadOutcome::Invalid(format!("读取失败：{err}")),
    };
    let modified_at = metadata.modified().unwrap_or_else(|_| SystemTime::now());
    parse_arena_bytes(&bytes, modified_at)
}

/// 把文件内容解析成「原文 + 修改时间」。
fn parse_arena_bytes(bytes: &[u8], modified_at: SystemTime) -> ReadOutcome {
    let text = match std::str::from_utf8(strip_utf8_bom(bytes)) {
        Ok(text) => text,
        Err(err) => return ReadOutcome::Invalid(format!("不是 UTF-8：{err}")),
    };
    // RawValue 保留输入的原始文本（缩进、键顺序、未知字段、超过 u64 的整数都不动）。
    let raw = match RawValue::from_string(text.to_string()) {
        Ok(raw) => raw,
        Err(err) => return ReadOutcome::Invalid(format!("不是合法 JSON：{err}")),
    };
    // tempArenaInfo.json 一定是个对象；合法但不是对象的 JSON 不转发。
    if !raw.get().trim_start().starts_with('{') {
        return ReadOutcome::Invalid("JSON 顶层不是对象".to_string());
    }
    ReadOutcome::Loaded(ArenaPayload::new(Arc::from(raw), modified_at))
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn loaded(bytes: &[u8]) -> ArenaPayload {
        match parse_arena_bytes(bytes, UNIX_EPOCH) {
            ReadOutcome::Loaded(payload) => payload,
            other => panic!("应当读到原文：{other:?}"),
        }
    }

    #[test]
    fn valid_object_is_kept_verbatim() {
        let text = "{\n  \"vehicles\": [\n    {\"id\": 5012345678, \"shipId\": 4292818736}\n  ],\n  \"big\": 18446744073709551616\n}\n";
        let payload = loaded(text.as_bytes());
        assert_eq!(payload.raw().get(), text.trim_end());
        assert!(payload.raw().get().contains("18446744073709551616"));
    }

    #[test]
    fn utf8_bom_is_stripped_but_content_kept() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{"a": 1}"#);
        assert_eq!(loaded(&bytes).raw().get(), r#"{"a": 1}"#);
    }

    #[test]
    fn half_written_json_is_invalid() {
        for text in [
            "",
            "{",
            r#"{"vehicles": ["#,
            r#"{"a": 1"#,
            r#"{"a": 1}}"#, // 多余内容
            "not json",
        ] {
            assert!(
                matches!(
                    parse_arena_bytes(text.as_bytes(), UNIX_EPOCH),
                    ReadOutcome::Invalid(_)
                ),
                "{text:?} 应判为非法"
            );
        }
    }

    #[test]
    fn valid_json_but_not_an_object_is_invalid() {
        for text in ["[]", "1", "\"text\"", "null", "true"] {
            assert!(
                matches!(
                    parse_arena_bytes(text.as_bytes(), UNIX_EPOCH),
                    ReadOutcome::Invalid(_)
                ),
                "{text:?} 不是对象，不转发"
            );
        }
    }

    #[test]
    fn invalid_utf8_is_invalid() {
        assert!(matches!(
            parse_arena_bytes(&[0x7B, 0xFF, 0x7D], UNIX_EPOCH),
            ReadOutcome::Invalid(_)
        ));
    }

    #[test]
    fn read_missing_file_is_missing() {
        let dir = crate::testutil::tempdir("arena");
        let path = dir.join(ARENA_FILE_NAME);
        assert!(matches!(read_arena_file(&path), ReadOutcome::Missing));
    }

    #[test]
    fn read_existing_file_uses_real_mtime() {
        let dir = crate::testutil::tempdir("arena");
        let path = dir.join(ARENA_FILE_NAME);
        fs::write(&path, br#"{"a": 1}"#).expect("写入");
        match read_arena_file(&path) {
            ReadOutcome::Loaded(payload) => {
                assert_eq!(payload.raw().get(), r#"{"a": 1}"#);
                let now = SystemTime::now();
                assert!(payload.modified_at() <= now + Duration::from_secs(2));
            }
            other => panic!("应当读到原文：{other:?}"),
        }
    }

    #[test]
    fn read_directory_is_invalid() {
        let dir = crate::testutil::tempdir("arena");
        assert!(matches!(read_arena_file(&dir), ReadOutcome::Invalid(_)));
    }
}
