//! mDNS 广播：`_wowsinsight._tcp.local.`。
//!
//! TXT 里只有 `proto` 与 `name`，**不放配对密钥**（密钥只显示在电脑终端里，由用户手动输入）。
//! 地址用 `enable_addr_auto` 交给 mdns-sd 跟踪，网卡变化时自动更新；因此广播里
//! 可能包含非私网地址——真连上来也会被 [`crate::net::is_private_source`] 挡成 403。

use std::collections::HashMap;

use mdns_sd::{ServiceDaemon, ServiceInfo};

use crate::PROTOCOL;

/// 服务类型（SKILL.md「配对与发现」）。
pub const SERVICE_TYPE: &str = "_wowsinsight._tcp.local.";

/// TXT 记录的内容（纯函数，方便单测「里面没有密钥」）。
pub fn txt_properties(name: &str) -> Vec<(&'static str, String)> {
    vec![("proto", PROTOCOL.to_string()), ("name", name.to_string())]
}

/// 已注册的广播。
pub struct Advertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

/// 注册广播：实例名 = 主机名，主机名 = `<name>.local.`，端口 = 实际监听端口。
pub fn advertise(name: &str, port: u16) -> Result<Advertiser, mdns_sd::Error> {
    let daemon = ServiceDaemon::new()?;
    let host_name = format!("{name}.local.");
    let properties: HashMap<String, String> = txt_properties(name)
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
    let info =
        ServiceInfo::new(SERVICE_TYPE, name, &host_name, (), port, properties)?.enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon.register(info)?;
    Ok(Advertiser { daemon, fullname })
}

impl Advertiser {
    /// 注销并关闭守护线程（退出时调用）。
    pub fn shutdown(&self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_type_matches_protocol() {
        assert_eq!(SERVICE_TYPE, "_wowsinsight._tcp.local.");
    }

    #[test]
    fn txt_has_only_proto_and_name() {
        let properties = txt_properties("My-PC");
        assert_eq!(
            properties,
            vec![("proto", "1".to_string()), ("name", "My-PC".to_string())]
        );
        // 配对密钥绝不能进 TXT。
        assert!(properties.iter().all(|(key, _)| !key.contains("token")));
        assert_eq!(properties.len(), 2);
    }
}
