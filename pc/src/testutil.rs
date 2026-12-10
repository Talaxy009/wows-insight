//! 测试用的小工具（不引入 `tempfile` 等 dev 依赖）。

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 本次进程内唯一的临时目录，析构时自动删除。
///
/// 可以当 `&Path` 用（`Deref`）：`dir.join("x")`、`&*dir`、`dir.to_path_buf()`。
pub struct TempDir {
    path: PathBuf,
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 建一个本次进程内唯一的临时目录（已清空）。
pub fn tempdir(prefix: &str) -> TempDir {
    let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "wows-insight-bridge-{prefix}-{}-{serial}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("创建临时目录");
    TempDir { path }
}
