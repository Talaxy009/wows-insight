//! 失败限速。
//!
//! 配对密钥只有 4 位数字（一万种），如果对错误密钥的请求不做限制，同网段的人可以
//! 在几分钟内把它试出来。这里按滑动窗口记失败次数：每个来源 60 秒内最多
//! [`SOURCE_FAILURE_LIMIT`] 次，所有来源合计最多 [`TOTAL_FAILURE_LIMIT`] 次。
//!
//! 超限的请求直接 429，**不**再计入失败次数——否则被限速的客户端每重试一次都会
//! 把自己的封禁时间往后推，永远解不开。

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// 单个来源在窗口内允许的失败次数。
pub const SOURCE_FAILURE_LIMIT: usize = 5;
/// 所有来源合计在窗口内允许的失败次数。
pub const TOTAL_FAILURE_LIMIT: usize = 20;
/// 滑动窗口的长度。
pub const FAILURE_WINDOW: Duration = Duration::from_secs(60);

/// 记完一次失败后，窗口内还剩多少条记录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureCounts {
    /// 这个来源在窗口内的失败次数（含刚记下的这一次）。
    pub source: usize,
    /// 所有来源合计的失败次数（含刚记下的这一次）。
    pub total: usize,
}

/// 按来源统计失败次数的滑动窗口。
#[derive(Debug, Default)]
pub struct FailureLimiter {
    sources: HashMap<IpAddr, VecDeque<Instant>>,
    total: VecDeque<Instant>,
}

impl FailureLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 这个来源现在是否已被限速；`Some(还要等几秒)` 表示应当拒绝。
    ///
    /// 只读不写：被拒绝的请求不会延长封禁。
    pub fn check(&mut self, source: IpAddr, now: Instant) -> Option<u64> {
        self.prune(now);
        let source_wait = self
            .sources
            .get(&source)
            .filter(|failures| failures.len() >= SOURCE_FAILURE_LIMIT)
            .and_then(|failures| wait_seconds(failures.front(), now));
        let total_wait = (self.total.len() >= TOTAL_FAILURE_LIMIT)
            .then(|| self.total.front())
            .and_then(|oldest| wait_seconds(oldest, now));
        source_wait.into_iter().chain(total_wait).max()
    }

    /// 记一次失败，返回窗口内的计数（给终端提示用）。
    pub fn record_failure(&mut self, source: IpAddr, now: Instant) -> FailureCounts {
        self.prune(now);
        let failures = self.sources.entry(source).or_default();
        failures.push_back(now);
        self.total.push_back(now);
        FailureCounts {
            source: failures.len(),
            total: self.total.len(),
        }
    }

    /// 丢掉已经滑出窗口的记录（顺带清掉没有记录的来源，内存不会无限增长）。
    fn prune(&mut self, now: Instant) {
        let expired = |stamp: &Instant| now.saturating_duration_since(*stamp) >= FAILURE_WINDOW;
        self.total.retain(|stamp| !expired(stamp));
        self.sources.retain(|_, failures| {
            failures.retain(|stamp| !expired(stamp));
            !failures.is_empty()
        });
    }
}

/// 最早那条记录滑出窗口还要几秒（向上取整，至少 1 秒）。
fn wait_seconds(oldest: Option<&Instant>, now: Instant) -> Option<u64> {
    let remaining = FAILURE_WINDOW.saturating_sub(now.saturating_duration_since(*oldest?));
    let seconds = u64::try_from(remaining.as_millis().div_ceil(1_000)).unwrap_or(u64::MAX);
    Some(seconds.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("合法 IP")
    }

    /// 连续失败 `times` 次，每次间隔 1 秒；返回最后一次的时间点。
    fn fail(limiter: &mut FailureLimiter, source: IpAddr, start: Instant, times: u64) -> Instant {
        let mut now = start;
        for _ in 0..times {
            assert_eq!(limiter.check(source, now), None, "达到上限之前都应放行");
            limiter.record_failure(source, now);
            now += Duration::from_secs(1);
        }
        now
    }

    #[test]
    fn a_source_is_limited_after_five_failures() {
        let start = Instant::now();
        let mut limiter = FailureLimiter::new();
        let now = fail(&mut limiter, ip("192.168.1.5"), start, 5);

        // 失败发生在 start + 0..=4s；最早那次（start）滑出窗口后这个来源就解封。
        assert_eq!(limiter.check(ip("192.168.1.5"), now), Some(55));
        assert_eq!(
            limiter.check(ip("192.168.1.5"), start + Duration::from_secs(59)),
            Some(1)
        );
        assert_eq!(
            limiter.check(ip("192.168.1.5"), start + Duration::from_secs(60)),
            None
        );
    }

    #[test]
    fn every_source_has_its_own_budget() {
        let start = Instant::now();
        let mut limiter = FailureLimiter::new();
        let now = fail(&mut limiter, ip("192.168.1.5"), start, 5);

        assert!(limiter.check(ip("192.168.1.6"), now).is_none());
        assert!(limiter.check(ip("192.168.1.5"), now).is_some());
    }

    #[test]
    fn the_window_slides() {
        let start = Instant::now();
        let mut limiter = FailureLimiter::new();
        let now = fail(&mut limiter, ip("192.168.1.5"), start, 5);
        assert!(limiter.check(ip("192.168.1.5"), now).is_some());

        // 最早那次失败（start）滑出窗口后，又可以试了。
        let later = start + FAILURE_WINDOW;
        assert_eq!(limiter.check(ip("192.168.1.5"), later), None);
    }

    #[test]
    fn the_total_limit_covers_many_sources() {
        let start = Instant::now();
        let mut limiter = FailureLimiter::new();
        let mut now = start;
        for last_octet in 1..=4 {
            now = fail(
                &mut limiter,
                ip(&format!("192.168.1.{last_octet}")),
                now,
                SOURCE_FAILURE_LIMIT as u64,
            );
        }
        // 合计 20 次（start + 0..=19s）：第 5 个来源一次都没失败过，也被拒绝。
        assert_eq!(limiter.check(ip("192.168.1.99"), now), Some(40));
    }

    #[test]
    fn rejected_requests_do_not_extend_the_lockout() {
        let start = Instant::now();
        let mut limiter = FailureLimiter::new();
        let now = fail(&mut limiter, ip("192.168.1.5"), start, 5);

        let first = limiter.check(ip("192.168.1.5"), now);
        let second = limiter.check(ip("192.168.1.5"), now + Duration::from_secs(30));
        assert_eq!(first, Some(55));
        assert_eq!(second, Some(25));
    }

    #[test]
    fn counts_include_the_newest_failure() {
        let now = Instant::now();
        let mut limiter = FailureLimiter::new();
        assert_eq!(
            limiter.record_failure(ip("10.0.0.1"), now),
            FailureCounts {
                source: 1,
                total: 1
            }
        );
        assert_eq!(
            limiter.record_failure(ip("10.0.0.2"), now),
            FailureCounts {
                source: 1,
                total: 2
            }
        );
        assert_eq!(
            limiter.record_failure(ip("10.0.0.1"), now),
            FailureCounts {
                source: 2,
                total: 3
            }
        );
    }

    #[test]
    fn old_records_are_forgotten() {
        let start = Instant::now();
        let mut limiter = FailureLimiter::new();
        fail(&mut limiter, ip("192.168.1.5"), start, 5);
        assert!(limiter
            .check(ip("192.168.1.5"), start + Duration::from_secs(4))
            .is_some());

        // 全部滑出窗口之后，这个来源不再占内存。
        let later = start + FAILURE_WINDOW + Duration::from_secs(10);
        assert_eq!(limiter.check(ip("192.168.1.5"), later), None);
        assert!(limiter.sources.is_empty());
        assert!(limiter.total.is_empty());
    }
}
