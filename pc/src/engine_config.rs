//! `engine_config.xml`：录像开关检测，以及「备份后改写」。
//!
//! `tempArenaInfo.json` 依赖游戏开启录像。官方文档《如何开启、关闭录像功能或观看回放》
//! （<https://wargaming.net/support/zh_sg/products/wows/article/15038/>）说明：开关在
//! `<游戏目录>\bin\<版本号>\res\engine_config.xml` 的 `<replays>` 区块里，在 `</replays>`
//! 之前写 `<isEnabled>true</isEnabled>` 开启、写 `<isEnabled>false</isEnabled>` 关闭；
//! 不写 `<isEnabled>` 时游戏默认开启录像。策略（见 `pc/AGENTS.md`「明确不做」）：
//!
//! - 平时**只提示**，绝不改文件；
//! - 只有「游戏未运行 + 用户明确同意（`--enable-replay`）+ 先备份」三个条件都满足
//!   才改写，而且保留原文件的编码与换行风格。

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::timefmt;

/// 录像区块的元素名。
const REPLAYS_TAG: &str = "replays";
/// 录像开关元素名（只在 `<replays>` 区块里找）。
const ENABLED_TAG: &str = "isEnabled";
/// 客户端版本目录所在的目录名。
const BIN_DIR: &str = "bin";
/// 版本目录下的资源目录名。
const RES_DIR: &str = "res";
/// 录像开关所在的配置文件名。
pub const ENGINE_CONFIG_FILE: &str = "engine_config.xml";

/// 录像开关的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaySetting {
    /// `<replays>` 区块里没有 `<isEnabled>`（默认开启），或写了 `true`。
    Enabled,
    /// `<replays>` 区块里写了 `<isEnabled>false</isEnabled>`。
    Disabled,
    /// 找不到文件 / 没有 `<replays>` 区块 / 读不懂 `<isEnabled>`。
    Unknown,
}

impl ReplaySetting {
    /// 是否需要提示用户。
    pub fn needs_hint(self) -> bool {
        !matches!(self, ReplaySetting::Enabled)
    }

    /// 面向用户的一句话。
    pub fn describe(self) -> &'static str {
        match self {
            ReplaySetting::Enabled => "录像开关已开启",
            ReplaySetting::Disabled => "录像开关是关闭的",
            ReplaySetting::Unknown => {
                "读不到 bin\\<版本>\\res\\engine_config.xml 里的 <replays>/<isEnabled>，无法确认录像开关"
            }
        }
    }
}

/// 文本的编码（按 BOM 判断；没有 BOM 一律当 UTF-8）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

/// 解码后的文本 + 原编码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    pub encoding: Encoding,
}

/// 解码 `engine_config.xml` 的字节。无法解码返回 `None`。
pub fn decode_text(bytes: &[u8]) -> Option<DecodedText> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(DecodedText {
            text: std::str::from_utf8(rest).ok()?.to_string(),
            encoding: Encoding::Utf8Bom,
        });
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(DecodedText {
            text: decode_utf16(rest, u16::from_le_bytes)?,
            encoding: Encoding::Utf16Le,
        });
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(DecodedText {
            text: decode_utf16(rest, u16::from_be_bytes)?,
            encoding: Encoding::Utf16Be,
        });
    }
    Some(DecodedText {
        text: std::str::from_utf8(bytes).ok()?.to_string(),
        encoding: Encoding::Utf8,
    })
}

fn decode_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
    String::from_utf16(&units).ok()
}

/// 按原编码把文本写回字节（保留 BOM）。
fn encode_text(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => {
            let mut out = vec![0xEF, 0xBB, 0xBF];
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16Le => {
            let mut out = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        Encoding::Utf16Be => {
            let mut out = vec![0xFE, 0xFF];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
    }
}

/// 标签的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagKind {
    /// `<name>` 或 `<name attr="…">`。
    Open,
    /// `<name/>`。
    SelfClosing,
    /// `</name>`。
    Close,
}

/// 一个标签在原文里的位置（字节偏移）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tag {
    kind: TagKind,
    /// `<` 的位置。
    start: usize,
    /// 标签名的起止位置。
    name: (usize, usize),
    /// 标签的 `>` 之后的位置。
    end: usize,
}

impl Tag {
    /// 标签名是不是 `name`（区分大小写）。
    fn is_named(&self, xml: &str, name: &str) -> bool {
        &xml[self.name.0..self.name.1] == name
    }

    /// 是不是开始标签（普通或自闭合）。
    fn is_open(&self) -> bool {
        self.kind != TagKind::Close
    }
}

/// 从 `from` 起逐个取标签。注释（`<!-- … -->`）整段跳过，所以注释里的标签不算数。
fn tags(xml: &str, from: usize) -> impl Iterator<Item = Tag> + '_ {
    let mut cursor = from;
    std::iter::from_fn(move || {
        loop {
            let start = cursor + xml[cursor..].find('<')?;
            let rest = &xml[start + 1..];
            if rest.starts_with("!--") {
                // 注释：跳到 `-->` 之后；没有 `-->` 就到文件末尾。
                cursor = start + 1 + rest.find("-->").map_or(rest.len(), |end| end + 3);
                continue;
            }
            let (kind, name_start) = if rest.starts_with('/') {
                (TagKind::Close, start + 2)
            } else {
                (TagKind::Open, start + 1)
            };
            // 名字到空白、`/` 或 `>` 为止：`<isEnabledFoo>` 的名字是 `isEnabledFoo`。
            let name_len =
                xml[name_start..].find(|c: char| c == '>' || c == '/' || c.is_whitespace())?;
            let name_end = name_start + name_len;
            let close_bracket = xml[name_end..].find('>')?;
            let end = name_end + close_bracket + 1;
            let self_closing =
                kind == TagKind::Open && xml[name_end..end - 1].trim_end().ends_with('/');
            cursor = end;
            return Some(Tag {
                kind: if self_closing {
                    TagKind::SelfClosing
                } else {
                    kind
                },
                start,
                name: (name_start, name_end),
                end,
            });
        }
    })
}

/// 找名字恰好是 `name` 的第一个开始标签（自闭合也算）。
fn find_open_tag(xml: &str, name: &str) -> Option<Tag> {
    tags(xml, 0).find(|tag| tag.is_open() && tag.is_named(xml, name))
}

/// 找 `from` 之后名字恰好是 `name` 的第一个结束标签。
fn find_close_tag(xml: &str, name: &str, from: usize) -> Option<Tag> {
    tags(xml, from).find(|tag| tag.kind == TagKind::Close && tag.is_named(xml, name))
}

/// `<replays>` 区块的内容区间：`(开始标签之后, 结束标签起点)`。
///
/// 区块不存在 / 自闭合 / 缺结束标签都返回 `None`：既无从判断，也无从改写。
fn replays_section(xml: &str) -> Option<(usize, usize)> {
    let open = find_open_tag(xml, REPLAYS_TAG)?;
    if open.kind == TagKind::SelfClosing {
        return None;
    }
    let close = find_close_tag(xml, REPLAYS_TAG, open.end)?;
    Some((open.end, close.start))
}

/// `<replays>` 区块里的 `<isEnabled>`：读得出文本的给出值区间，
/// 读不出的（自闭合 / 缺结束标签）只记个数。
fn enabled_elements(xml: &str, section: (usize, usize)) -> (Vec<(usize, usize)>, usize) {
    let (body_start, body_end) = section;
    let body = &xml[body_start..body_end];
    let mut readable = Vec::new();
    let mut unreadable = 0;
    for open in tags(body, 0).filter(|tag| tag.is_open() && tag.is_named(body, ENABLED_TAG)) {
        match find_close_tag(body, ENABLED_TAG, open.end) {
            Some(close) if open.kind == TagKind::Open => {
                readable.push((body_start + open.end, body_start + close.start));
            }
            _ => unreadable += 1,
        }
    }
    (readable, unreadable)
}

/// 读布尔值；看不懂返回 `None`。
fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// 判定录像开关状态（纯函数）。
pub fn replay_setting(xml: &str) -> ReplaySetting {
    let Some(section) = replays_section(xml) else {
        return ReplaySetting::Unknown;
    };
    let (readable, unreadable) = enabled_elements(xml, section);
    let mut values = readable
        .iter()
        .map(|&(start, end)| parse_bool(&xml[start..end]));
    let Some(first) = values.next() else {
        // 标签在、但读不出文本（自闭合 / 缺结束标签）：不能当成默认开启。
        return if unreadable > 0 {
            ReplaySetting::Unknown
        } else {
            ReplaySetting::Enabled
        };
    };
    if !values.all(|value| value == first) {
        // 多个 `<isEnabled>` 取值不一致：不知道哪个生效。
        return ReplaySetting::Unknown;
    }
    match first {
        Some(true) => ReplaySetting::Enabled,
        Some(false) => ReplaySetting::Disabled,
        None => ReplaySetting::Unknown,
    }
}

/// 改写的失败原因。
#[derive(Debug, PartialEq, Eq)]
pub enum EngineConfigError {
    /// 找不到 `</replays>`，不知道该往哪儿改。
    NoReplaysSection,
    /// `<replays>` 里已有 `<isEnabled>`，但读不出它的内容（自闭合 / 缺结束标签）。
    /// 硬改会让文件里出现两个同名元素，所以不动它。
    ReplayElementUnreadable,
    /// `<replays>` 里有多个 `<isEnabled>`：不知道哪个生效，改一个可能没用。
    MultipleReplayElements,
    /// 文件内容不是文本 / 读不了。
    Io(String),
}

impl std::fmt::Display for EngineConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineConfigError::NoReplaysSection => write!(
                formatter,
                "{ENGINE_CONFIG_FILE} 里没有 </{REPLAYS_TAG}>，不知道往哪儿改，请按官方文档手动开启录像"
            ),
            EngineConfigError::ReplayElementUnreadable => write!(
                formatter,
                "{ENGINE_CONFIG_FILE} 的 <{REPLAYS_TAG}> 里的 <{ENABLED_TAG}> 读不出内容（可能是自闭合标签），请按官方文档手动开启录像"
            ),
            EngineConfigError::MultipleReplayElements => write!(
                formatter,
                "{ENGINE_CONFIG_FILE} 的 <{REPLAYS_TAG}> 里有多个 <{ENABLED_TAG}>，不知道哪个生效，请只保留一个"
            ),
            EngineConfigError::Io(message) => write!(formatter, "{message}"),
        }
    }
}

/// 生成「开启录像」后的 XML 文本（纯函数）。
///
/// - `<replays>` 里没有 `<isEnabled>`（默认就是开的）或已经是 `true` → 原样返回，不产生无谓的改写；
/// - `<isEnabled>` 存在但不是 `true` → 只把它的值换成 `true`（元素里的空白原样保留），其他内容逐字保留；
/// - 没有 `</replays>`、`<isEnabled>` 读不出内容或有多个 → 不改，返回错误。
pub fn enable_replay_xml(xml: &str) -> Result<String, EngineConfigError> {
    let section = replays_section(xml).ok_or(EngineConfigError::NoReplaysSection)?;
    let (readable, unreadable) = enabled_elements(xml, section);
    if readable.len() + unreadable > 1 {
        return Err(EngineConfigError::MultipleReplayElements);
    }
    let Some(&(value_start, value_end)) = readable.first() else {
        return if unreadable > 0 {
            Err(EngineConfigError::ReplayElementUnreadable)
        } else {
            Ok(xml.to_string())
        };
    };
    let value = &xml[value_start..value_end];
    if parse_bool(value) == Some(true) {
        return Ok(xml.to_string());
    }
    // 只换去掉首尾空白后的值本身，元素里的缩进原样保留。
    let core_start = value_start + (value.len() - value.trim_start().len());
    let core_end = value_end - (value.len() - value.trim_end().len());
    let mut out = String::with_capacity(xml.len() + 4);
    out.push_str(&xml[..core_start]);
    out.push_str("true");
    out.push_str(&xml[core_end..]);
    Ok(out)
}

/// 备份文件名：`engine_config.xml.20261207T000000Z.bak`。
pub fn backup_file_name(now: SystemTime) -> String {
    format!(
        "{ENGINE_CONFIG_FILE}.{}.bak",
        timefmt::format_unix_secs_compact(timefmt::unix_secs(now))
    )
}

/// 找游戏当前使用的 `engine_config.xml`：`<game_dir>/bin/<版本号>/res/engine_config.xml`。
///
/// `bin` 下可能留着旧版本的目录，所以取**版本号最大**的那个（版本号是递增的构建号）；
/// 目录名不是数字时退化为取 `engine_config.xml` 最后修改时间最新的。
pub fn find_engine_config(game_dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(BuildRank, PathBuf)> = None;
    for entry in fs::read_dir(game_dir.join(BIN_DIR)).ok()?.flatten() {
        let path = entry.path().join(RES_DIR).join(ENGINE_CONFIG_FILE);
        if !path.is_file() {
            continue;
        }
        let rank = build_rank(&entry.file_name(), &path);
        if best.as_ref().is_none_or(|(best_rank, _)| rank > *best_rank) {
            best = Some((rank, path));
        }
    }
    best.map(|(_, path)| path)
}

/// 版本目录的排序键：数字目录名按数值比较（并且排在非数字目录前面），
/// 否则按 `engine_config.xml` 的修改时间。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BuildRank {
    numeric: bool,
    number: u64,
    modified: Option<SystemTime>,
}

/// 版本目录的排序键（纯逻辑，文件不存在时修改时间取 `None`）。
fn build_rank(dir_name: &OsStr, config: &Path) -> BuildRank {
    let number = dir_name.to_str().and_then(|name| name.parse::<u64>().ok());
    BuildRank {
        numeric: number.is_some(),
        number: number.unwrap_or_default(),
        modified: fs::metadata(config)
            .and_then(|metadata| metadata.modified())
            .ok(),
    }
}

/// 读游戏目录下的 `engine_config.xml` 并判断录像开关；文件找不到 / 读不懂返回 `Unknown`。
pub fn check_replay_setting(game_dir: &Path) -> ReplaySetting {
    let Some(path) = find_engine_config(game_dir) else {
        return ReplaySetting::Unknown;
    };
    let Ok(bytes) = fs::read(path) else {
        return ReplaySetting::Unknown;
    };
    match decode_text(&bytes) {
        Some(decoded) => replay_setting(&decoded.text),
        None => ReplaySetting::Unknown,
    }
}

/// 改写的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum EnableOutcome {
    /// 本来就是开着的，什么都没改。
    AlreadyEnabled,
    /// 改写完成；`backup` 是备份文件路径。
    Changed { backup: PathBuf },
}

/// 开启录像：先备份，再改写。**调用方必须先确认游戏没在运行、用户已明确同意。**
pub fn enable_replay_file(
    path: &Path,
    now: SystemTime,
) -> Result<EnableOutcome, EngineConfigError> {
    let bytes = fs::read(path)
        .map_err(|err| EngineConfigError::Io(format!("读取 {} 失败：{err}", path.display())))?;
    let decoded = decode_text(&bytes).ok_or_else(|| {
        EngineConfigError::Io(format!(
            "{} 不是可识别的文本（UTF-8 / UTF-16）",
            path.display()
        ))
    })?;
    if replay_setting(&decoded.text) == ReplaySetting::Enabled {
        return Ok(EnableOutcome::AlreadyEnabled);
    }
    let updated = enable_replay_xml(&decoded.text)?;
    let backup = path.with_file_name(backup_file_name(now));
    fs::copy(path, &backup)
        .map_err(|err| EngineConfigError::Io(format!("备份到 {} 失败：{err}", backup.display())))?;
    write_atomically(path, &encode_text(&updated, decoded.encoding))
        .map_err(|err| EngineConfigError::Io(format!("写回 {} 失败：{err}", path.display())))?;
    Ok(EnableOutcome::Changed { backup })
}

/// 先写临时文件再改名，避免写到一半被游戏读到半截文件。
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("xml.wowsinsight-tmp");
    fs::write(&temporary, bytes)?;
    match fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temporary);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WITH_TRUE: &str = "<root>\n\t<graphics>\n\t</graphics>\n\t<replays>\n\t\t<isEnabled>\ttrue\t</isEnabled>\n\t</replays>\n</root>\n";
    const WITH_FALSE: &str = "<root>\n\t<graphics>\n\t</graphics>\n\t<replays>\n\t\t<isEnabled>\tfalse\t</isEnabled>\n\t</replays>\n</root>\n";
    const WITHOUT: &str =
        "<root>\n\t<graphics>\n\t</graphics>\n\t<replays>\n\t</replays>\n</root>\n";

    /// 把内容包进 `<replays>` 区块。
    fn replays(body: &str) -> String {
        format!("<replays>{body}</replays>")
    }

    /// 建 `<game_dir>/bin/<build>/res/engine_config.xml`。
    fn write_engine_config(game_dir: &Path, build: &str, xml: &str) -> PathBuf {
        let dir = game_dir.join(BIN_DIR).join(build).join(RES_DIR);
        fs::create_dir_all(&dir).expect("建目录");
        let path = dir.join(ENGINE_CONFIG_FILE);
        fs::write(&path, xml).expect("写入");
        path
    }

    #[test]
    fn detects_states() {
        assert_eq!(replay_setting(WITH_TRUE), ReplaySetting::Enabled);
        assert_eq!(replay_setting(WITH_FALSE), ReplaySetting::Disabled);
        // 官方文档：默认开启录像，不写 <isEnabled> 就是开的。
        assert_eq!(replay_setting(WITHOUT), ReplaySetting::Enabled);
        assert_eq!(
            replay_setting(&replays("<isEnabled>maybe</isEnabled>")),
            ReplaySetting::Unknown
        );
        assert_eq!(
            replay_setting(&replays("<isEnabled/>")),
            ReplaySetting::Unknown
        );
        assert_eq!(
            replay_setting(&replays("<isEnabled>")),
            ReplaySetting::Unknown
        );
        // 没有 <replays> 区块 / 自闭合 / 缺结束标签：读不懂。
        assert_eq!(replay_setting("<root></root>"), ReplaySetting::Unknown);
        assert_eq!(replay_setting("<replays/>"), ReplaySetting::Unknown);
        assert_eq!(replay_setting("<replays>"), ReplaySetting::Unknown);
        // 多个 <isEnabled>：取值一致时按一致的值，不一致时读不懂。
        assert_eq!(
            replay_setting(&replays(
                "<isEnabled>false</isEnabled><isEnabled>false</isEnabled>"
            )),
            ReplaySetting::Disabled
        );
        assert_eq!(
            replay_setting(&replays(
                "<isEnabled>false</isEnabled><isEnabled>true</isEnabled>"
            )),
            ReplaySetting::Unknown
        );

        assert!(!ReplaySetting::Enabled.needs_hint());
        assert!(ReplaySetting::Disabled.needs_hint());
        assert!(ReplaySetting::Unknown.needs_hint());
    }

    #[test]
    fn only_counts_is_enabled_inside_replays() {
        // 别的区块里的 <isEnabled> 不算。
        let other_false = "<root>\n\t<voice>\n\t\t<isEnabled>false</isEnabled>\n\t</voice>\n\t<replays>\n\t\t<isEnabled>true</isEnabled>\n\t</replays>\n</root>";
        assert_eq!(replay_setting(other_false), ReplaySetting::Enabled);
        let other_false_default = "<root>\n\t<voice>\n\t\t<isEnabled>false</isEnabled>\n\t</voice>\n\t<replays>\n\t</replays>\n</root>";
        assert_eq!(replay_setting(other_false_default), ReplaySetting::Enabled);
    }

    #[test]
    fn lookalike_tags_do_not_count() {
        // 名字只是以目标开头：`<replaysFoo>` / `<isEnabledFoo>` 都不算。
        assert_eq!(
            replay_setting(
                "<replaysFoo><isEnabled>false</isEnabled></replaysFoo><replays></replays>"
            ),
            ReplaySetting::Enabled
        );
        assert_eq!(
            replay_setting(&replays("<isEnabledFoo>false</isEnabledFoo>")),
            ReplaySetting::Enabled
        );
        // 前面的同前缀元素不能挡住后面真正的开关。
        assert_eq!(
            replay_setting(&replays(
                "<isEnabledFoo>x</isEnabledFoo><isEnabled>false</isEnabled>"
            )),
            ReplaySetting::Disabled
        );
    }

    #[test]
    fn comments_are_ignored() {
        assert_eq!(
            replay_setting(
                "<!-- <replays><isEnabled>false</isEnabled></replays> --><replays></replays>"
            ),
            ReplaySetting::Enabled
        );
        assert_eq!(
            replay_setting(&replays(
                "<!-- <isEnabled>false</isEnabled> --><isEnabled>true</isEnabled>"
            )),
            ReplaySetting::Enabled
        );
        assert_eq!(
            replay_setting(&replays(
                "<isEnabled>false</isEnabled><!-- <isEnabled>true</isEnabled> -->"
            )),
            ReplaySetting::Disabled
        );
        // 注释里的 </replays> 不能截断区块。
        assert_eq!(
            replay_setting(&replays("<!-- </replays> --><isEnabled>false</isEnabled>")),
            ReplaySetting::Disabled
        );
    }

    #[test]
    fn reads_boolean_spellings() {
        assert_eq!(
            replay_setting(&replays("<isEnabled>1</isEnabled>")),
            ReplaySetting::Enabled
        );
        assert_eq!(
            replay_setting(&replays("<isEnabled> TRUE </isEnabled>")),
            ReplaySetting::Enabled
        );
        assert_eq!(
            replay_setting(&replays("<isEnabled>0</isEnabled>")),
            ReplaySetting::Disabled
        );
        assert_eq!(
            replay_setting(&replays("<isEnabled>No</isEnabled>")),
            ReplaySetting::Disabled
        );
        assert_eq!(
            replay_setting(&replays("<isEnabled></isEnabled>")),
            ReplaySetting::Unknown
        );
    }

    #[test]
    fn enable_flips_existing_element_only() {
        let updated = enable_replay_xml(WITH_FALSE).expect("可改写");
        assert_eq!(replay_setting(&updated), ReplaySetting::Enabled);
        // 只动这个元素的值，其他内容原样保留。
        assert_eq!(updated, WITH_TRUE);
    }

    #[test]
    fn enable_is_idempotent_when_already_on() {
        assert_eq!(enable_replay_xml(WITH_TRUE).expect("无需改写"), WITH_TRUE);
        // 没写 <isEnabled> 时默认就是开的，同样不需要改。
        assert_eq!(enable_replay_xml(WITHOUT).expect("无需改写"), WITHOUT);
    }

    #[test]
    fn enable_refuses_unreadable_ambiguous_or_missing_section() {
        assert_eq!(
            enable_replay_xml(&replays("<isEnabled/>")),
            Err(EngineConfigError::ReplayElementUnreadable)
        );
        assert_eq!(
            enable_replay_xml(&replays(
                "<isEnabled>false</isEnabled><isEnabled>false</isEnabled>"
            )),
            Err(EngineConfigError::MultipleReplayElements)
        );
        assert_eq!(
            enable_replay_xml("<root></root>"),
            Err(EngineConfigError::NoReplaysSection)
        );
        assert_eq!(
            enable_replay_xml("<replays/>"),
            Err(EngineConfigError::NoReplaysSection)
        );
    }

    #[test]
    fn enable_keeps_everything_else_byte_for_byte() {
        let xml = "<root>\r\n\t<voice>\r\n\t\t<isEnabled>false</isEnabled>\r\n\t</voice>\r\n\t<replays>\r\n\t\t<isEnabled>\tfalse\t</isEnabled>\r\n\t</replays>\r\n</root>\r\n";
        let updated = enable_replay_xml(xml).expect("可改写");
        assert_eq!(
            updated,
            xml.replace(
                "<isEnabled>\tfalse\t</isEnabled>\r\n\t</replays>",
                "<isEnabled>\ttrue\t</isEnabled>\r\n\t</replays>"
            )
        );
        assert!(!updated.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn decode_and_encode_round_trip_for_every_encoding() {
        let text =
            "<root>\n\t<replays>\n\t\t<isEnabled>\ttrue\t</isEnabled>\n\t</replays>\n</root>\n";
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            let bytes = encode_text(text, encoding);
            let decoded = decode_text(&bytes).expect("可解码");
            assert_eq!(decoded.text, text, "{encoding:?}");
            assert_eq!(decoded.encoding, encoding, "{encoding:?}");
            assert_eq!(encode_text(&decoded.text, decoded.encoding), bytes);
        }
    }

    #[test]
    fn decode_rejects_garbage() {
        assert_eq!(decode_text(&[0xFF, 0xFE, 0x41]), None); // UTF-16 半个字符
        assert_eq!(decode_text(&[0xC3, 0x28]), None); // 非法 UTF-8
        assert_eq!(decode_text(&[0xFF, 0xFE, 0x00, 0xD8]), None); // 孤立高代理项 U+D800
    }

    #[test]
    fn backup_name_uses_utc_timestamp() {
        let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_796_601_600);
        assert_eq!(
            backup_file_name(now),
            "engine_config.xml.20261207T000000Z.bak"
        );
    }

    #[test]
    fn find_engine_config_prefers_largest_build_number() {
        let dir = crate::testutil::tempdir("engine-config");
        write_engine_config(&dir, "100", WITH_FALSE);
        let newest = write_engine_config(&dir, "200", WITH_TRUE);
        // 没有 res/engine_config.xml 的版本目录不算。
        fs::create_dir_all(dir.join(BIN_DIR).join("300")).expect("建目录");
        // bin 下的普通文件也不算。
        fs::write(dir.join(BIN_DIR).join("400"), "x").expect("写入");
        // 非数字目录名排在数字目录后面，哪怕修改时间更新。
        let nightly = write_engine_config(&dir, "nightly", WITH_FALSE);
        touch(&nightly, 3_000);

        assert_eq!(find_engine_config(&dir), Some(newest));
        assert_eq!(check_replay_setting(&dir), ReplaySetting::Enabled);
    }

    #[test]
    fn find_engine_config_falls_back_to_mtime_for_non_numeric_build_dirs() {
        let dir = crate::testutil::tempdir("engine-config");
        let alpha = write_engine_config(&dir, "alpha", WITH_FALSE);
        let beta = write_engine_config(&dir, "beta", WITH_TRUE);
        touch(&alpha, 1_000);
        touch(&beta, 2_000);
        assert_eq!(find_engine_config(&dir), Some(beta));
        assert_eq!(check_replay_setting(&dir), ReplaySetting::Enabled);

        touch(&alpha, 3_000);
        assert_eq!(find_engine_config(&dir), Some(alpha));
        assert_eq!(check_replay_setting(&dir), ReplaySetting::Disabled);
    }

    /// 把文件的修改时间设成 Unix 纪元后 `secs` 秒。
    fn touch(path: &Path, secs: u64) {
        let file = fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("可打开");
        file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .expect("可设置修改时间");
    }

    #[test]
    fn check_replay_setting_without_bin_is_unknown() {
        let dir = crate::testutil::tempdir("engine-config");
        assert_eq!(find_engine_config(&dir), None);
        assert_eq!(check_replay_setting(&dir), ReplaySetting::Unknown);
    }

    #[test]
    fn enable_file_backs_up_then_rewrites() {
        let dir = crate::testutil::tempdir("engine-config");
        let path = write_engine_config(&dir, "8177345", WITH_FALSE);
        let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_796_601_600);

        let outcome = enable_replay_file(&path, now).expect("改写成功");
        let EnableOutcome::Changed { backup } = outcome else {
            panic!("应当改写");
        };
        assert_eq!(
            backup,
            path.with_file_name("engine_config.xml.20261207T000000Z.bak")
        );
        assert_eq!(fs::read_to_string(&backup).expect("备份可读"), WITH_FALSE);
        assert_eq!(check_replay_setting(&dir), ReplaySetting::Enabled);
        // 临时文件不能留下。
        assert!(!path.with_extension("xml.wowsinsight-tmp").exists());

        // 再跑一次：已经是开的，不改也不备份。
        assert_eq!(
            enable_replay_file(&path, now).expect("幂等"),
            EnableOutcome::AlreadyEnabled
        );
    }

    #[test]
    fn enable_file_preserves_utf16_encoding() {
        let dir = crate::testutil::tempdir("engine-config");
        let path = write_engine_config(&dir, "1", "");
        fs::write(&path, encode_text(WITHOUT, Encoding::Utf16Le)).expect("写入");
        let now = SystemTime::UNIX_EPOCH;

        enable_replay_file(&path, now).expect("改写成功");
        let bytes = fs::read(&path).expect("可读");
        assert_eq!(bytes[..2], [0xFF, 0xFE], "BOM 必须保留");
        let decoded = decode_text(&bytes).expect("可解码");
        assert_eq!(decoded.encoding, Encoding::Utf16Le);
        assert_eq!(replay_setting(&decoded.text), ReplaySetting::Enabled);
    }

    #[test]
    fn enable_file_refuses_without_replays_section() {
        let dir = crate::testutil::tempdir("engine-config");
        let path = write_engine_config(&dir, "1", "<root></root>");
        assert_eq!(
            enable_replay_file(&path, SystemTime::UNIX_EPOCH),
            Err(EngineConfigError::NoReplaysSection)
        );
        assert_eq!(fs::read_to_string(&path).expect("可读"), "<root></root>");
    }

    #[test]
    fn enable_file_reports_missing_file() {
        let dir = crate::testutil::tempdir("engine-config");
        let err = enable_replay_file(&dir.join(ENGINE_CONFIG_FILE), SystemTime::UNIX_EPOCH)
            .expect_err("文件不存在");
        assert!(matches!(err, EngineConfigError::Io(_)));
    }
}
