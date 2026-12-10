//! 快照与 `rev` 状态机（纯逻辑，不碰 IO）。
//!
//! `rev` 语义（SKILL.md「协议 v1」）：单调递增、从 1 开始；文件内容、`gameRunning`、
//! `realm` 任一变化 +1。
//!
//! 不变量：**同一个 `rev` 永远对应同一份快照字节**。因此 `arenaModifiedAt` 只在
//! 文件内容真的变了的时候才更新——文件被原样重写（内容相同）不会产生新 `rev`，
//! 也就不会带着新的修改时间发出去。

use std::sync::Arc;
use std::time::SystemTime;

use serde::ser::Serializer;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::timefmt;
use crate::PROTOCOL;

/// 一份可用的对局原文：`tempArenaInfo.json` 的内容 + 文件最后修改时间。
#[derive(Clone, Debug)]
pub struct ArenaPayload {
    raw: Arc<RawValue>,
    modified_at: SystemTime,
}

impl ArenaPayload {
    pub fn new(raw: Arc<RawValue>, modified_at: SystemTime) -> Self {
        Self { raw, modified_at }
    }

    /// `tempArenaInfo.json` 的原文（已校验是合法 JSON 对象，未重新序列化）。
    pub fn raw(&self) -> &RawValue {
        &self.raw
    }

    pub fn modified_at(&self) -> SystemTime {
        self.modified_at
    }
}

/// 一次「读文件」的结果，交给状态机。
#[derive(Clone, Debug)]
pub enum ArenaUpdate {
    /// 文件不存在 / 被删除。
    Missing,
    /// 文件内容是合法 JSON 对象。
    Present(ArenaPayload),
}

/// 当前快照状态。`rev` 从 1 开始，初始表示「没有对局、游戏没在运行、区服未知」。
#[derive(Clone, Debug)]
pub struct SnapshotState {
    rev: u64,
    arena: Option<ArenaPayload>,
    game_running: bool,
    realm: Option<String>,
}

impl Default for SnapshotState {
    fn default() -> Self {
        Self::new()
    }
}

impl SnapshotState {
    pub fn new() -> Self {
        Self {
            rev: 1,
            arena: None,
            game_running: false,
            realm: None,
        }
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn game_running(&self) -> bool {
        self.game_running
    }

    pub fn realm(&self) -> Option<&str> {
        self.realm.as_deref()
    }

    pub fn arena(&self) -> Option<&ArenaPayload> {
        self.arena.as_ref()
    }

    /// 应用一次读文件的结果。返回 `true` 表示状态变了（`rev` 已 +1）。
    ///
    /// - 内容与上一份完全相同 → 不变（保留上一份的 `arenaModifiedAt`）；
    /// - 文件从有到无 → `arena` / `arenaModifiedAt` 变 `null`，`rev` +1。
    pub fn apply_arena(&mut self, update: ArenaUpdate) -> bool {
        match update {
            ArenaUpdate::Missing => {
                if self.arena.is_none() {
                    return false;
                }
                self.arena = None;
            }
            ArenaUpdate::Present(payload) => {
                if let Some(current) = &self.arena {
                    if current.raw.get() == payload.raw.get() {
                        return false;
                    }
                }
                self.arena = Some(payload);
            }
        }
        self.bump();
        true
    }

    /// 更新 `gameRunning`。返回是否变化。
    pub fn set_game_running(&mut self, running: bool) -> bool {
        if self.game_running == running {
            return false;
        }
        self.game_running = running;
        self.bump();
        true
    }

    /// 更新 `realm`。返回是否变化。
    pub fn set_realm(&mut self, realm: Option<String>) -> bool {
        if self.realm == realm {
            return false;
        }
        self.realm = realm;
        self.bump();
        true
    }

    fn bump(&mut self) {
        self.rev += 1;
    }

    /// 转成协议里的快照 JSON 形状。
    pub fn to_wire(&self) -> SnapshotWire {
        SnapshotWire {
            protocol: PROTOCOL,
            rev: self.rev,
            game_running: self.game_running,
            realm: self.realm.clone(),
            arena_modified_at: self
                .arena
                .as_ref()
                .map(|payload| timefmt::system_time_to_rfc3339(payload.modified_at())),
            arena: self.arena.as_ref().map(|payload| Arc::clone(&payload.raw)),
        }
    }
}

/// 协议里的快照对象（字段顺序与 SKILL.md 一致）。
#[derive(Debug, Serialize)]
pub struct SnapshotWire {
    pub protocol: u32,
    pub rev: u64,
    #[serde(rename = "gameRunning")]
    pub game_running: bool,
    pub realm: Option<String>,
    #[serde(rename = "arenaModifiedAt")]
    pub arena_modified_at: Option<String>,
    #[serde(serialize_with = "serialize_raw_arena")]
    pub arena: Option<Arc<RawValue>>,
}

impl SnapshotWire {
    /// 序列化成响应体。`arena` 是原文，不会被重新格式化。
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("快照序列化不会失败")
    }
}

fn serialize_raw_arena<S>(value: &Option<Arc<RawValue>>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match value {
        Some(raw) => raw.serialize(serializer),
        None => serializer.serialize_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn payload(text: &str, mtime_secs: u64) -> ArenaPayload {
        let raw = RawValue::from_string(text.to_string()).expect("测试样本是合法 JSON");
        ArenaPayload::new(
            Arc::from(raw),
            SystemTime::UNIX_EPOCH + Duration::from_secs(mtime_secs),
        )
    }

    #[test]
    fn initial_state_is_rev_1_and_empty() {
        let state = SnapshotState::new();
        assert_eq!(state.rev(), 1);
        assert!(!state.game_running());
        assert_eq!(state.realm(), None);
        assert!(state.arena().is_none());

        let json = state.to_wire().to_json();
        assert_eq!(
            json,
            r#"{"protocol":1,"rev":1,"gameRunning":false,"realm":null,"arenaModifiedAt":null,"arena":null}"#
        );
    }

    #[test]
    fn first_arena_bumps_rev_and_sets_modified_at() {
        let mut state = SnapshotState::new();
        assert!(state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 1_796_601_600))));
        assert_eq!(state.rev(), 2);
        let json = state.to_wire().to_json();
        assert_eq!(
            json,
            r#"{"protocol":1,"rev":2,"gameRunning":false,"realm":null,"arenaModifiedAt":"2026-12-07T00:00:00Z","arena":{"a":1}}"#
        );
    }

    #[test]
    fn identical_content_keeps_rev_and_previous_mtime() {
        let mut state = SnapshotState::new();
        state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 100)));
        let rev = state.rev();
        // 内容相同、mtime 不同：不算变化。
        assert!(!state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 200))));
        assert_eq!(state.rev(), rev);
        // 保留第一次读到的那份 mtime（100 秒）。
        assert_eq!(
            state.to_wire().arena_modified_at.as_deref(),
            Some("1970-01-01T00:01:40Z")
        );
    }

    #[test]
    fn content_change_bumps_rev() {
        let mut state = SnapshotState::new();
        state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 100)));
        assert!(state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":2}"#, 200))));
        assert_eq!(state.rev(), 3);
    }

    #[test]
    fn deletion_clears_arena_and_bumps_rev() {
        let mut state = SnapshotState::new();
        state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 100)));
        assert!(state.apply_arena(ArenaUpdate::Missing));
        assert_eq!(state.rev(), 3);
        let wire = state.to_wire();
        assert!(wire.arena.is_none());
        assert!(wire.arena_modified_at.is_none());
        // 再删一次（本来就为空）不算变化。
        assert!(!state.apply_arena(ArenaUpdate::Missing));
        assert_eq!(state.rev(), 3);
    }

    #[test]
    fn missing_then_same_content_still_counts_as_change() {
        let mut state = SnapshotState::new();
        state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 100)));
        state.apply_arena(ArenaUpdate::Missing);
        assert!(state.apply_arena(ArenaUpdate::Present(payload(r#"{"a":1}"#, 300))));
        assert_eq!(state.rev(), 4);
    }

    #[test]
    fn game_running_and_realm_changes_bump_rev() {
        let mut state = SnapshotState::new();
        assert!(state.set_game_running(true));
        assert_eq!(state.rev(), 2);
        assert!(!state.set_game_running(true));
        assert_eq!(state.rev(), 2);
        assert!(state.set_realm(Some("asia".to_string())));
        assert_eq!(state.rev(), 3);
        assert!(!state.set_realm(Some("asia".to_string())));
        assert!(state.set_realm(None));
        assert_eq!(state.rev(), 4);
    }

    #[test]
    fn arena_is_forwarded_verbatim() {
        // 缩进、键顺序、未知字段、超过 u64 的整数、重复键都必须原样保留。
        let text = "{\n  \"z\": 1,\n  \"a\": [1, 2,  {\"b\": null}],\n  \"big\": 18446744073709551616,\n  \"dup\": 1,\n  \"dup\": 2,\n  \"unicode\": \"\\u6c34\\u8868\"\n}";
        let mut state = SnapshotState::new();
        state.apply_arena(ArenaUpdate::Present(payload(text, 0)));
        let json = state.to_wire().to_json();
        assert!(json.contains(text), "arena 必须是原文：{json}");
        // 其余字段仍然是紧凑 JSON。
        assert!(json.starts_with(r#"{"protocol":1,"rev":2,"gameRunning":false,"realm":null,"arenaModifiedAt":"1970-01-01T00:00:00Z","arena":"#));
    }

    #[test]
    fn snapshot_field_order_matches_protocol() {
        let mut state = SnapshotState::new();
        state.set_game_running(true);
        state.set_realm(Some("eu".to_string()));
        state.apply_arena(ArenaUpdate::Present(payload(r#"{"x":true}"#, 0)));
        let json = state.to_wire().to_json();
        let positions: Vec<usize> = [
            "\"protocol\"",
            "\"rev\"",
            "\"gameRunning\"",
            "\"realm\"",
            "\"arenaModifiedAt\"",
            "\"arena\"",
        ]
        .iter()
        .map(|key| {
            json.find(key)
                .unwrap_or_else(|| panic!("缺少字段 {key}：{json}"))
        })
        .collect();
        let mut sorted = positions.clone();
        sorted.sort_unstable();
        assert_eq!(positions, sorted, "字段顺序应与协议一致：{json}");
    }
}
