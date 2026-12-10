//! 主机名与本机候选私网地址。
//!
//! 主机名会出现在三个地方：mDNS 实例名、终端里的主机名、`/v1/hello` 的 `name`。
//! 三处必须一致（手机端按名字核对），所以统一用 [`sanitize_host_label`] 处理过的
//! ASCII 标签。

use std::net::IpAddr;

use if_addrs::{IfOperStatus, Interface};

use crate::net;

/// 主机名清洗失败时的兜底名字。
pub const FALLBACK_HOST_LABEL: &str = "wows-insight-pc";

/// DNS 标签长度上限（字节）。
const MAX_LABEL_BYTES: usize = 63;

/// 把主机名清洗成可以直接当 mDNS 实例名 / 配对名用的 ASCII 标签（纯函数）。
///
/// - 去掉首尾空白与结尾的 `.local`；
/// - 非 `A-Za-z0-9-_.` 的字符换成 `-`（中文主机名会被整体替换）；
/// - 连续 `-` 合并，去掉首尾的 `-` 与 `.`；
/// - 截断到 63 字节；结果为空时用 [`FALLBACK_HOST_LABEL`]。
pub fn sanitize_host_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_domain = trimmed
        .strip_suffix(".local")
        .or_else(|| trimmed.strip_suffix(".LOCAL"))
        .or_else(|| trimmed.strip_suffix(".Local"))
        .unwrap_or(trimmed);

    let mut out = String::with_capacity(without_domain.len());
    for character in without_domain.chars() {
        let keep = character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.');
        let replacement = if keep { character } else { '-' };
        if replacement == '-' && out.ends_with('-') {
            continue;
        }
        out.push(replacement);
    }

    let mut label: String = out.trim_matches(|c| c == '-' || c == '.').to_string();
    if label.len() > MAX_LABEL_BYTES {
        label.truncate(MAX_LABEL_BYTES);
        label = label.trim_matches(|c| c == '-' || c == '.').to_string();
    }
    if label.is_empty() {
        FALLBACK_HOST_LABEL.to_string()
    } else {
        label
    }
}

/// 当前主机名（已清洗）。
pub fn host_label() -> String {
    // `gethostname` 1.x 直接返回 `OsString`（拿不到时是空串）。
    sanitize_host_label(&gethostname::gethostname().to_string_lossy())
}

/// 一个候选监听地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCandidate {
    pub ip: IpAddr,
    /// 网卡名（仅用于打印，协议里不出现）。
    pub interface: String,
}

/// 列出本机所有「私网、非回环」的地址（多网卡全部列出）。
///
/// 顺序稳定：IPv4 在前、IPv6 在后，族内按数值。
pub fn local_candidates() -> Vec<HostCandidate> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    collect_candidates(&interfaces)
}

/// 从网卡列表里挑出候选地址（纯函数，方便单测）。
pub fn collect_candidates(interfaces: &[Interface]) -> Vec<HostCandidate> {
    let mut candidates: Vec<HostCandidate> = Vec::new();
    for interface in interfaces {
        let ip = interface.addr.ip();
        if ip.is_loopback() || !net::is_private_source(ip) {
            continue;
        }
        // 已停用的网卡（Windows 上能拿到 Down / NotPresent）直接跳过；
        // Unix 上只有 Up / Unknown，Unknown 一律保留。
        if matches!(
            interface.oper_status,
            IfOperStatus::Down | IfOperStatus::NotPresent | IfOperStatus::LowerLayerDown
        ) {
            continue;
        }
        if candidates.iter().any(|existing| existing.ip == ip) {
            continue;
        }
        candidates.push(HostCandidate {
            ip,
            interface: interface.name.clone(),
        });
    }
    candidates.sort_by_key(|candidate| match candidate.ip {
        IpAddr::V4(v4) => (0u8, u128::from(u32::from(v4))),
        IpAddr::V6(v6) => (1u8, u128::from(v6)),
    });
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_ordinary_hostnames() {
        assert_eq!(sanitize_host_label("DESKTOP-ABC123"), "DESKTOP-ABC123");
        assert_eq!(sanitize_host_label("Tao-MacBook.local"), "Tao-MacBook");
        assert_eq!(sanitize_host_label("  spaced  "), "spaced");
        assert_eq!(sanitize_host_label("my_pc.home"), "my_pc.home");
    }

    #[test]
    fn replaces_and_collapses_invalid_characters() {
        assert_eq!(sanitize_host_label("My PC"), "My-PC");
        assert_eq!(sanitize_host_label("a   b"), "a-b");
        assert_eq!(sanitize_host_label("a---b"), "a-b");
        assert_eq!(sanitize_host_label("-leading"), "leading");
        assert_eq!(sanitize_host_label("trailing-"), "trailing");
        assert_eq!(sanitize_host_label("..dots.."), "dots");
    }

    #[test]
    fn non_ascii_falls_back() {
        assert_eq!(sanitize_host_label("我的电脑"), FALLBACK_HOST_LABEL);
        assert_eq!(sanitize_host_label(""), FALLBACK_HOST_LABEL);
        assert_eq!(sanitize_host_label("   "), FALLBACK_HOST_LABEL);
        assert_eq!(sanitize_host_label("---"), FALLBACK_HOST_LABEL);
    }

    #[test]
    fn truncates_to_dns_label_length() {
        let long = "a".repeat(100);
        assert_eq!(sanitize_host_label(&long).len(), MAX_LABEL_BYTES);
        let long_dashes = format!("{}-tail", "b".repeat(100));
        let label = sanitize_host_label(&long_dashes);
        assert!(label.len() <= MAX_LABEL_BYTES);
        assert!(!label.ends_with('-'));
    }

    #[test]
    fn host_label_is_usable_as_dns_label() {
        let label = host_label();
        assert!(!label.is_empty());
        assert!(label.len() <= MAX_LABEL_BYTES);
        assert!(label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
    }

    #[test]
    fn local_candidates_are_private_and_not_loopback() {
        for candidate in local_candidates() {
            assert!(!candidate.ip.is_loopback());
            assert!(net::is_private_source(candidate.ip));
        }
    }
}
