//! 文件监听：`notify` 事件 + 防抖 + 兜底轮询。
//!
//! - 事件触发后防抖 [`DEBOUNCE`]（游戏写文件会连着来好几个事件）；
//! - 半截 JSON（游戏正在写）**保留上一份快照**，隔一小会儿重试几次；
//! - 文件被删除 → `arena: null`；
//! - 每 [`POLL_INTERVAL`] 兜底读一次（补漏掉的事件、目录后来才创建的情况），
//!   并回调 `on_poll`（主程序用它轮询游戏进程与区服）。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

use crate::arena::{self, ReadOutcome, ARENA_FILE_NAME};
use crate::hub::Hub;
use crate::snapshot::ArenaUpdate;
use crate::ui;

/// 事件防抖时长。
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// 兜底轮询间隔。
pub const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// 读到半截 JSON 后的重试间隔（游戏可能还在写）。
pub const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(300),
    Duration::from_millis(600),
    Duration::from_millis(1200),
];
/// 在 `replays/` 里找对局文件的最大深度（游戏更新后目录可能按版本分层）。
pub const REPLAYS_SCAN_DEPTH: usize = 3;
/// 录像目录名。
pub const REPLAYS_DIR_NAME: &str = "replays";

/// 对局文件从哪里来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaSource {
    /// `--arena-file`：固定路径。
    File(PathBuf),
    /// 游戏目录下的 `replays/`：递归找最新的 `tempArenaInfo.json`。
    Replays(PathBuf),
}

impl ArenaSource {
    /// 当前应该读的文件；`Replays` 下找不到时返回 `None`（按「没有对局」处理）。
    pub fn locate(&self) -> Option<PathBuf> {
        match self {
            ArenaSource::File(path) => Some(path.clone()),
            ArenaSource::Replays(dir) => newest_arena_file(dir, REPLAYS_SCAN_DEPTH),
        }
    }

    /// 要监听的目录与模式。目录还不存在时退到最近的已存在祖先目录
    /// （非递归，等它出现；兜底轮询也会补上）。
    pub fn watch_target(&self) -> Option<(PathBuf, RecursiveMode)> {
        match self {
            ArenaSource::File(path) => {
                let parent = path.parent().filter(|dir| !dir.as_os_str().is_empty())?;
                let dir = nearest_existing_dir(parent)?;
                Some((dir, RecursiveMode::NonRecursive))
            }
            ArenaSource::Replays(dir) => {
                if dir.is_dir() {
                    Some((dir.clone(), RecursiveMode::Recursive))
                } else {
                    let ancestor = nearest_existing_dir(dir)?;
                    Some((ancestor, RecursiveMode::NonRecursive))
                }
            }
        }
    }

    /// 面向用户的一句话。
    pub fn describe(&self) -> String {
        match self {
            ArenaSource::File(path) => format!("固定文件 {}", path.display()),
            ArenaSource::Replays(dir) => {
                format!(
                    "{}/ 下最新的 {ARENA_FILE_NAME}（递归 {REPLAYS_SCAN_DEPTH} 层）",
                    dir.display()
                )
            }
        }
    }
}

/// 往上找第一个存在的目录。
fn nearest_existing_dir(path: &Path) -> Option<PathBuf> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if candidate.is_dir() {
            return Some(candidate.to_path_buf());
        }
        current = candidate.parent();
    }
    None
}

/// 在 `dir` 下（限深）找修改时间最新的 `tempArenaInfo.json`。
pub fn newest_arena_file(dir: &Path, max_depth: usize) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize, best: &mut Option<(PathBuf, SystemTime)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            // `file_type` 不跟随符号链接：避免目录环。
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_type.is_dir() {
                if depth > 0 {
                    walk(&path, depth - 1, best);
                }
            } else if file_type.is_file() && entry.file_name().to_str() == Some(ARENA_FILE_NAME) {
                let modified = entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .unwrap_or(UNIX_EPOCH);
                if best.as_ref().is_none_or(|(_, latest)| modified > *latest) {
                    *best = Some((path, modified));
                }
            }
        }
    }

    let mut best = None;
    walk(dir, max_depth, &mut best);
    best.map(|(path, _)| path)
}

/// 这个事件值不值得触发一次重读（纯函数）。
///
/// 只认对局文件本身、对局目录本身，以及平台要求重扫的事件——`replays/` 里
/// 不断写入的 `.wowsreplay` 不会触发重读。
pub fn event_is_relevant(event: &Event, file_name: &str) -> bool {
    if event.need_rescan() {
        return true;
    }
    event.paths.iter().any(|path| {
        let name = path.file_name().and_then(|name| name.to_str());
        name == Some(file_name) || name == Some(REPLAYS_DIR_NAME)
    })
}

/// 兜底轮询时的回调（主程序用它轮询游戏进程与区服）。
pub type PollCallback = Box<dyn FnMut(&Arc<Hub>) + Send>;

/// 监听器配置。
pub struct WatcherOptions {
    pub source: ArenaSource,
    pub poll_interval: Duration,
    /// 每次兜底轮询后调用（游戏进程 / 区服探测）。
    pub on_poll: Option<PollCallback>,
}

impl WatcherOptions {
    pub fn new(source: ArenaSource) -> Self {
        Self {
            source,
            poll_interval: POLL_INTERVAL,
            on_poll: None,
        }
    }
}

/// 运行中的监听器。丢弃即停止（任务被 abort，watcher 随之释放）。
pub struct WatcherHandle {
    task: JoinHandle<()>,
}

impl WatcherHandle {
    pub fn stop(&self) {
        self.task.abort();
    }
}

/// 启动监听（立即读一次当前状态，然后进入事件 + 轮询循环）。
pub fn start(hub: Arc<Hub>, mut options: WatcherOptions) -> notify::Result<WatcherHandle> {
    let (event_sender, mut event_receiver) = mpsc::unbounded_channel::<Event>();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        if let Ok(event) = result {
            // 通道满不了（unbounded）；接收端没了说明任务已停，忽略即可。
            let _ = event_sender.send(event);
        }
    })?;

    let Some((initial_dir, initial_mode)) = options.source.watch_target() else {
        return Err(notify::Error::generic(&format!(
            "找不到可监听的目录：{}",
            options.source.describe()
        )));
    };
    watcher.watch(&initial_dir, initial_mode)?;

    let task = tokio::spawn(async move {
        let mut watched = Some((initial_dir, initial_mode));
        let mut on_poll = options.on_poll.take();

        reload(&options.source, &hub).await;

        let mut ticker = tokio::time::interval(options.poll_interval);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // `interval` 的第一次 tick 立即返回，跳过它（启动时已经读过一次）。
        ticker.tick().await;

        let mut deadline: Option<Instant> = None;
        loop {
            tokio::select! {
                Some(event) = event_receiver.recv() => {
                    if event_is_relevant(&event, ARENA_FILE_NAME) {
                        deadline = Some(Instant::now() + DEBOUNCE);
                    }
                }
                _ = sleep_until_deadline(deadline) => {
                    deadline = None;
                    reload(&options.source, &hub).await;
                }
                _ = ticker.tick() => {
                    rewatch(&mut watcher, &mut watched, &options.source);
                    reload(&options.source, &hub).await;
                    if let Some(mut callback) = on_poll.take() {
                        // 进程枚举与区服探测同样是阻塞调用，回调拿去线程池跑完再收回来。
                        let hub = Arc::clone(&hub);
                        if let Ok(callback) = tokio::task::spawn_blocking(move || {
                            callback(&hub);
                            callback
                        })
                        .await
                        {
                            on_poll = Some(callback);
                        }
                    }
                }
            }
        }
    });

    Ok(WatcherHandle { task })
}

async fn sleep_until_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(when) => tokio::time::sleep_until(when).await,
        None => std::future::pending().await,
    }
}

/// 监听目标变了（例如 `replays/` 后来才创建）就换过去。
fn rewatch(
    watcher: &mut RecommendedWatcher,
    watched: &mut Option<(PathBuf, RecursiveMode)>,
    source: &ArenaSource,
) {
    let Some((dir, mode)) = source.watch_target() else {
        return;
    };
    if watched.as_ref() == Some(&(dir.clone(), mode)) {
        return;
    }
    if let Some((old_dir, _)) = watched.take() {
        let _ = watcher.unwatch(&old_dir);
    }
    match watcher.watch(&dir, mode) {
        Ok(()) => {
            ui::debug_line(format!("改为监听 {}", dir.display()));
            *watched = Some((dir, mode));
        }
        Err(err) => ui::debug_line(format!("监听 {} 失败：{err}", dir.display())),
    }
}

/// 读一次对局文件并应用到状态机；半截 JSON 重试几次后放弃（保留上一份快照）。
async fn reload(source: &ArenaSource, hub: &Arc<Hub>) {
    let mut attempt = 0usize;
    loop {
        // 目录遍历、读文件、杀毒软件扫描都可能阻塞，不能占着服务长轮询的线程。
        let located = source.clone();
        let outcome = tokio::task::spawn_blocking(move || match located.locate() {
            Some(path) => arena::read_arena_file(&path),
            None => ReadOutcome::Missing,
        })
        .await
        .unwrap_or_else(|err| ReadOutcome::Invalid(format!("读取任务异常：{err}")));
        match outcome {
            ReadOutcome::Loaded(payload) => {
                hub.apply_arena(ArenaUpdate::Present(payload));
                return;
            }
            ReadOutcome::Missing => {
                hub.apply_arena(ArenaUpdate::Missing);
                return;
            }
            ReadOutcome::Invalid(reason) => {
                if attempt >= RETRY_DELAYS.len() {
                    // 开局时游戏正在写文件，这条会经常出现；只在 --debug 时打印。
                    ui::debug_line(format!("对局文件暂时不可用（{reason}），保留上一份快照"));
                    return;
                }
                tokio::time::sleep(RETRY_DELAYS[attempt]).await;
                attempt += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{DataChange, ModifyKind};
    use notify::EventKind;

    fn event_with(paths: &[&str], kind: EventKind) -> Event {
        let mut event = Event::new(kind);
        event.paths = paths.iter().map(PathBuf::from).collect();
        event
    }

    #[test]
    fn relevant_events_are_the_arena_file_and_replays_dir() {
        let arena = event_with(
            &["/games/replays/tempArenaInfo.json"],
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
        );
        assert!(event_is_relevant(&arena, ARENA_FILE_NAME));

        let replay = event_with(
            &["/games/replays/2026-12-07_00-10-00.wowsreplay"],
            EventKind::Create(notify::event::CreateKind::File),
        );
        assert!(!event_is_relevant(&replay, ARENA_FILE_NAME));

        let dir = event_with(
            &["/games/replays"],
            EventKind::Create(notify::event::CreateKind::Folder),
        );
        assert!(event_is_relevant(&dir, ARENA_FILE_NAME));

        let other = event_with(&["/games/bin/WorldOfWarships64.exe"], EventKind::Any);
        assert!(!event_is_relevant(&other, ARENA_FILE_NAME));
    }

    #[test]
    fn newest_arena_file_wins_across_version_dirs() {
        let dir = crate::testutil::tempdir("watcher");
        let old_dir = dir.join("0.11.0");
        let new_dir = dir.join("0.12.5");
        fs::create_dir_all(&old_dir).expect("建目录");
        fs::create_dir_all(&new_dir).expect("建目录");
        let old_file = old_dir.join(ARENA_FILE_NAME);
        let new_file = new_dir.join(ARENA_FILE_NAME);
        fs::write(&old_file, r#"{"v":1}"#).expect("写入");
        // 让新文件明显更新。
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&new_file, r#"{"v":2}"#).expect("写入");
        fs::write(dir.join("other.json"), "{}").expect("写入");

        let found = newest_arena_file(&dir, REPLAYS_SCAN_DEPTH).expect("应找到");
        assert_eq!(found, new_file);
    }

    #[test]
    fn newest_arena_file_respects_depth_and_missing_dirs() {
        let dir = crate::testutil::tempdir("watcher");
        let deep = dir.join("a").join("b").join("c").join("d");
        fs::create_dir_all(&deep).expect("建目录");
        fs::write(deep.join(ARENA_FILE_NAME), "{}").expect("写入");

        assert!(
            newest_arena_file(&dir, REPLAYS_SCAN_DEPTH).is_none(),
            "第 4 层超出深度"
        );
        assert!(newest_arena_file(&dir, 4).is_some());
        assert!(newest_arena_file(&dir.join("missing"), 3).is_none());
    }

    #[test]
    fn source_locate_and_watch_target() {
        let dir = crate::testutil::tempdir("watcher");
        let file = dir.join(ARENA_FILE_NAME);
        fs::write(&file, "{}").expect("写入");

        let fixed = ArenaSource::File(file.clone());
        assert_eq!(fixed.locate(), Some(file.clone()));
        assert_eq!(
            fixed.watch_target(),
            Some((dir.to_path_buf(), RecursiveMode::NonRecursive))
        );

        let replays = ArenaSource::Replays(dir.join(REPLAYS_DIR_NAME));
        assert_eq!(replays.locate(), None, "replays 还不存在");
        assert_eq!(
            replays.watch_target(),
            Some((dir.to_path_buf(), RecursiveMode::NonRecursive)),
            "退到已存在的祖先目录"
        );

        fs::create_dir_all(dir.join(REPLAYS_DIR_NAME)).expect("建目录");
        assert_eq!(
            replays.watch_target(),
            Some((
                dir.to_path_buf().join(REPLAYS_DIR_NAME),
                RecursiveMode::Recursive
            ))
        );
    }

    #[test]
    fn watch_target_of_missing_path_falls_back_to_ancestor() {
        let dir = crate::testutil::tempdir("watcher");
        let source = ArenaSource::File(dir.join("nope").join("deeper").join(ARENA_FILE_NAME));
        assert_eq!(
            source.watch_target(),
            Some((dir.to_path_buf(), RecursiveMode::NonRecursive))
        );
    }

    #[test]
    fn nearest_existing_dir_walks_up() {
        let dir = crate::testutil::tempdir("watcher");
        let deep = dir.join("a").join("b");
        assert_eq!(nearest_existing_dir(&deep), Some(dir.to_path_buf()));
        assert!(nearest_existing_dir(Path::new("/")).is_some());
    }

    #[test]
    fn describe_mentions_the_file_name() {
        let source = ArenaSource::Replays(PathBuf::from("/games/replays"));
        assert!(source.describe().contains(ARENA_FILE_NAME));
        let fixed = ArenaSource::File(PathBuf::from("/tmp/a.json"));
        assert!(fixed.describe().contains("/tmp/a.json"));
    }

    #[tokio::test]
    async fn watcher_picks_up_writes_and_deletes() {
        let dir = crate::testutil::tempdir("watcher-live");
        let file = dir.join(ARENA_FILE_NAME);
        let hub = Hub::new();
        let mut options = WatcherOptions::new(ArenaSource::File(file.clone()));
        options.poll_interval = Duration::from_millis(200);
        let handle = start(Arc::clone(&hub), options).expect("启动监听");

        // 启动时没有文件：arena 为 null，rev 不变（初始就是 1）。
        assert_eq!(hub.state().rev(), 1);
        assert!(hub.state().arena().is_none());

        fs::write(&file, r#"{"vehicles":[]}"#).expect("写入");
        wait_for_rev(&hub, 2).await;
        assert!(hub.state().arena().is_some());

        fs::remove_file(&file).expect("删除");
        wait_for_rev(&hub, 3).await;
        assert!(hub.state().arena().is_none());

        handle.stop();
    }

    #[tokio::test]
    async fn watcher_keeps_previous_snapshot_on_half_written_json() {
        let dir = crate::testutil::tempdir("watcher-live");
        let file = dir.join(ARENA_FILE_NAME);
        fs::write(&file, r#"{"vehicles":[1]}"#).expect("写入");
        let hub = Hub::new();
        let mut options = WatcherOptions::new(ArenaSource::File(file.clone()));
        options.poll_interval = Duration::from_millis(200);
        let handle = start(Arc::clone(&hub), options).expect("启动监听");
        wait_for_rev(&hub, 2).await;

        // 半截 JSON：保留上一份快照，不产生新 rev。
        fs::write(&file, r#"{"vehicles":["#).expect("写入");
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(hub.state().rev(), 2, "半截 JSON 不应产生新 rev");
        assert!(hub.state().arena().is_some());

        // 写完整后恢复。
        fs::write(&file, r#"{"vehicles":[1,2]}"#).expect("写入");
        wait_for_rev(&hub, 3).await;

        handle.stop();
    }

    async fn wait_for_rev(hub: &Arc<Hub>, expected: u64) {
        for _ in 0..100 {
            if hub.state().rev() >= expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("等待 rev >= {expected} 超时（当前 {}）", hub.state().rev());
    }
}
