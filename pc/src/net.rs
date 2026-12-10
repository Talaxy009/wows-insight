//! 网络相关的纯函数：私网来源判断。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// 判断来源地址是否属于「私网来源」。
///
/// 放行的范围（与 SKILL.md「安全边界」一致）：
///
/// - IPv4：RFC 1918（`10/8`、`172.16/12`、`192.168/16`）、链路本地 `169.254/16`、
///   **回环 `127/8`**；
/// - IPv6：ULA `fc00::/7`、链路本地 `fe80::/10`、**回环 `::1`**；
/// - IPv4 映射 / 兼容形式的 IPv6 地址（`::ffff:192.168.1.5`）按其 IPv4 部分判断。
///
/// **回环为什么放行**：本机 `curl` 冒烟、CI 里的集成测试、手机端走 USB 调试
/// （`adb reverse` / `iproxy` 把端口转发到 `127.0.0.1`）都会以回环地址连过来；
/// 回环地址只有本机进程能连上，不存在「同网段路人」的风险，放行不会扩大攻击面。
/// 如果以后要收紧，只改这一个函数即可。
///
/// 刻意**不**放行 CGNAT `100.64/10`（不在协议列出的范围里）。
pub fn is_private_source(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() || is_ula_v6(v6) || is_link_local_v6(v6) {
                return true;
            }
            // `::ffff:a.b.c.d` 与 `::a.b.c.d` 形式的 IPv6 按 IPv4 判断。
            match ipv4_in_v6(v6) {
                Some(v4) => is_private_v4(v4),
                None => false,
            }
        }
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    v4.is_private() || v4.is_link_local() || v4.is_loopback()
}

/// IPv6 ULA：`fc00::/7`。
fn is_ula_v6(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

/// IPv6 链路本地：`fe80::/10`。
fn is_link_local_v6(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

/// 取出 IPv6 地址里内嵌的 IPv4（映射 `::ffff:a.b.c.d` 或兼容 `::a.b.c.d`）。
fn ipv4_in_v6(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    let segments = v6.segments();
    if segments[..5] == [0; 5] && segments[5] == 0 {
        let [a, b] = [segments[6], segments[7]];
        let v4 = Ipv4Addr::new(
            (a >> 8) as u8,
            (a & 0xff) as u8,
            (b >> 8) as u8,
            (b & 0xff) as u8,
        );
        // `::` 与 `::1` 不是内嵌 IPv4（回环已在上面单独处理）。
        if v4 == Ipv4Addr::UNSPECIFIED || v4 == Ipv4Addr::new(0, 0, 0, 1) {
            return None;
        }
        return Some(v4);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("合法 IP")
    }

    #[test]
    fn rfc1918_and_link_local_v4_are_private() {
        for text in [
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.5",
            "169.254.10.10",
        ] {
            assert!(is_private_source(ip(text)), "{text} 应放行");
        }
    }

    #[test]
    fn loopback_is_allowed_by_design() {
        // 见函数文档：回环放行是为了本机 curl / USB 调试端口转发。
        assert!(is_private_source(ip("127.0.0.1")));
        assert!(is_private_source(ip("127.1.2.3")));
        assert!(is_private_source(ip("::1")));
    }

    #[test]
    fn public_and_reserved_v4_are_rejected() {
        for text in [
            "8.8.8.8",
            "1.1.1.1",
            "172.15.0.1",
            "172.32.0.1",
            "192.169.1.1",
            "169.253.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "100.64.0.1", // CGNAT：刻意不放行
        ] {
            assert!(!is_private_source(ip(text)), "{text} 应拒绝");
        }
    }

    #[test]
    fn ipv6_ula_and_link_local() {
        for text in ["fc00::1", "fd12:3456::1", "fe80::1", "fe80::abcd:1234"] {
            assert!(is_private_source(ip(text)), "{text} 应放行");
        }
        for text in ["2001:db8::1", "fbff::1", "fec0::1", "::"] {
            assert!(!is_private_source(ip(text)), "{text} 应拒绝");
        }
    }

    #[test]
    fn ipv4_mapped_and_compatible_v6_use_v4_rules() {
        assert!(is_private_source(ip("::ffff:192.168.1.5")));
        assert!(is_private_source(ip("::ffff:127.0.0.1")));
        assert!(!is_private_source(ip("::ffff:8.8.8.8")));
        assert!(is_private_source(ip("::192.168.1.5")));
        assert!(!is_private_source(ip("::8.8.8.8")));
    }
}
