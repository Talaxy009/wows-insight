//! 快照状态的发布 / 订阅。
//!
//! 长轮询靠 `tokio::sync::watch` 唤醒：状态一变，所有挂起的 `/v1/arena` 请求
//! 立刻拿到新快照；没变就各自等到超时返回 204。

use std::sync::Arc;

use tokio::sync::watch;

use crate::snapshot::{ArenaUpdate, SnapshotState};

/// 共享的快照状态。
#[derive(Debug)]
pub struct Hub {
    sender: watch::Sender<SnapshotState>,
}

impl Hub {
    pub fn new() -> Arc<Self> {
        let (sender, _receiver) = watch::channel(SnapshotState::new());
        Arc::new(Self { sender })
    }

    /// 订阅状态变化（长轮询用）。
    pub fn subscribe(&self) -> watch::Receiver<SnapshotState> {
        self.sender.subscribe()
    }

    /// 当前状态的副本。
    pub fn state(&self) -> SnapshotState {
        self.sender.borrow().clone()
    }

    /// 用闭包修改状态；返回状态是否真的变了。
    ///
    /// `send_modify` 在写锁里读改写，不依赖「有没有订阅者」，也不会因为两个写者
    /// 交错而丢掉其中一个的修改。它每次都会唤醒订阅者（哪怕这次没变），所以
    /// 长轮询被唤醒后要自己比较 `rev`（见 `server::wait_for_change`）。
    pub fn update(&self, apply: impl FnOnce(&mut SnapshotState) -> bool) -> bool {
        let mut changed = false;
        self.sender.send_modify(|state| changed = apply(state));
        changed
    }

    pub fn apply_arena(&self, update: ArenaUpdate) -> bool {
        self.update(|state| state.apply_arena(update))
    }

    pub fn set_game_running(&self, running: bool) -> bool {
        self.update(|state| state.set_game_running(running))
    }

    pub fn set_realm(&self, realm: Option<String>) -> bool {
        self.update(|state| state.set_realm(realm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::ArenaPayload;
    use serde_json::value::RawValue;
    use std::time::SystemTime;

    fn payload(text: &str) -> ArenaUpdate {
        let raw = RawValue::from_string(text.to_string()).expect("合法 JSON");
        ArenaUpdate::Present(ArenaPayload::new(Arc::from(raw), SystemTime::UNIX_EPOCH))
    }

    #[tokio::test]
    async fn update_reports_whether_the_state_changed() {
        let hub = Hub::new();
        let mut receiver = hub.subscribe();
        assert_eq!(hub.state().rev(), 1);

        assert!(hub.apply_arena(payload(r#"{"a":1}"#)));
        assert_eq!(hub.state().rev(), 2);
        receiver.changed().await.expect("发送端仍在");
        assert_eq!(receiver.borrow().rev(), 2);

        // 内容没变：`rev` 不动，订阅者下次被唤醒时看到的是同一版。
        assert!(!hub.apply_arena(payload(r#"{"a":1}"#)));
        receiver.changed().await.expect("发送端仍在");
        assert_eq!(receiver.borrow().rev(), 2);

        assert!(hub.set_game_running(true));
        receiver.changed().await.expect("发送端仍在");
        assert!(receiver.borrow().game_running());
        assert!(!hub.set_game_running(true));
    }

    #[tokio::test]
    async fn state_survives_without_subscribers() {
        let hub = Hub::new();
        hub.set_realm(Some("asia".to_string()));
        assert_eq!(hub.state().realm(), Some("asia"));
        // 之后才订阅的客户端能看到最新状态。
        let receiver = hub.subscribe();
        assert_eq!(receiver.borrow().rev(), 2);
    }
}
