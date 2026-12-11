//! `--demo`：把内嵌的样本循环写进临时目录，用来在没有 Windows / 游戏的机器上
//! 验证整条链路（文件监听 → `rev` → 长轮询 → 手机端）。
//!
//! 样本用 `include_str!` 内嵌，单文件 exe 自带，不需要 `pc/fixtures/` 在场。
//! 三个都是真实的亚服文件（昵称是真人的，能查到战绩），见 `pc/fixtures/README.md`。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::arena::ARENA_FILE_NAME;
use crate::hub::Hub;

/// 内嵌的样本。
pub struct Fixture {
    pub name: &'static str,
    pub body: &'static str,
}

/// 依次轮播的样本（随机战 → 排位 → 联合作战）。
pub const FIXTURES: [Fixture; 3] = [
    Fixture {
        name: "real-asia-random.json",
        body: include_str!("../fixtures/real-asia-random.json"),
    },
    Fixture {
        name: "real-asia-ranked.json",
        body: include_str!("../fixtures/real-asia-ranked.json"),
    },
    Fixture {
        name: "real-asia-coop.json",
        body: include_str!("../fixtures/real-asia-coop.json"),
    },
];

/// 每个步骤的时长。
pub const SLOT: Duration = Duration::from_secs(20);
/// 写入样本后多久模拟「对局结束」（`gameRunning` 变 `false`）。
pub const GAME_STOPS_AFTER: Duration = Duration::from_secs(10);

/// 演示循环里的一步。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 写入第 n 个样本。
    Write(usize),
    /// 删除对局文件（`arena: null`，模拟「没有对局」）。
    Clear,
}

/// 一个完整循环的步数：3 个样本 + 1 次「没有对局」。
pub const CYCLE_LEN: usize = FIXTURES.len() + 1;

/// 第 `index` 步做什么（纯函数）。
pub fn step_at(index: usize) -> Step {
    match index % CYCLE_LEN {
        slot if slot < FIXTURES.len() => Step::Write(slot),
        _ => Step::Clear,
    }
}

/// 把某一步落到磁盘上。
pub fn apply_step(dir: &Path, step: Step) -> io::Result<()> {
    let path = dir.join(ARENA_FILE_NAME);
    match step {
        Step::Write(index) => fs::write(path, FIXTURES[index].body),
        Step::Clear => match fs::remove_file(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    }
}

/// demo 用的临时目录（按进程号区分）。
pub fn demo_dir() -> io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("wows-insight-bridge-demo-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// 退出时清掉临时目录（失败也无妨）。
pub fn cleanup_demo_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

/// 演示循环：一直跑到进程结束。
pub async fn run(dir: PathBuf, hub: Arc<Hub>) {
    let mut index = 0usize;
    loop {
        let step = step_at(index);
        match step {
            Step::Write(fixture) => {
                println!(
                    "[demo] 写入 {}（gameRunning = true，{} 秒后模拟对局结束）",
                    FIXTURES[fixture].name,
                    GAME_STOPS_AFTER.as_secs()
                );
            }
            Step::Clear => {
                println!("[demo] 删除 {ARENA_FILE_NAME}（arena = null，模拟没有对局）");
            }
        }
        if let Err(err) = apply_step(&dir, step) {
            crate::ui::error(format!("[demo] 写入失败：{err}"));
        }
        // 写入样本时游戏「在运行」，`GAME_STOPS_AFTER` 之后模拟对局结束。
        let in_battle = matches!(step, Step::Write(_));
        hub.set_game_running(in_battle);

        tokio::time::sleep(GAME_STOPS_AFTER).await;
        if in_battle {
            println!("[demo] 对局结束（gameRunning = false）");
            hub.set_game_running(false);
        }
        tokio::time::sleep(SLOT - GAME_STOPS_AFTER).await;
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_are_embedded_and_non_empty() {
        assert_eq!(FIXTURES.len(), 3);
        for fixture in &FIXTURES {
            assert!(!fixture.body.is_empty(), "{} 应内嵌内容", fixture.name);
            // 内嵌的是合法 JSON 对象。
            assert!(serde_json::from_str::<serde_json::Value>(fixture.body)
                .expect("合法 JSON")
                .is_object());
        }
        assert_eq!(FIXTURES[0].name, "real-asia-random.json");
        assert_eq!(FIXTURES[1].name, "real-asia-ranked.json");
        assert!(FIXTURES[1].body.contains("ranked"));
        assert_eq!(FIXTURES[2].name, "real-asia-coop.json");
        assert!(FIXTURES[2].body.contains("cooperative"));
    }

    #[test]
    fn cycle_covers_every_fixture_then_clears() {
        let steps: Vec<Step> = (0..CYCLE_LEN).map(step_at).collect();
        assert_eq!(
            steps,
            vec![Step::Write(0), Step::Write(1), Step::Write(2), Step::Clear]
        );
        // 下一个循环从头再来。
        assert_eq!(step_at(CYCLE_LEN), Step::Write(0));
        assert_eq!(step_at(CYCLE_LEN + 3), Step::Clear);
    }

    #[test]
    fn apply_step_writes_and_clears() {
        let dir = crate::testutil::tempdir("demo");
        let path = dir.join(ARENA_FILE_NAME);

        apply_step(&dir, Step::Write(0)).expect("写入");
        assert_eq!(fs::read_to_string(&path).expect("可读"), FIXTURES[0].body);

        apply_step(&dir, Step::Clear).expect("删除");
        assert!(!path.exists());
        // 再删一次不算错。
        apply_step(&dir, Step::Clear).expect("幂等");
    }
}
