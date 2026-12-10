//! 区服探测：读 `<游戏目录>/preferences.xml` 里游戏自己记下的区服。
//!
//! 真实的亚服客户端（15.11）里有两处（见 `pc/fixtures/preferences.xml`）：
//!
//! - `<net_credentials><active_server>WOWS ASIA</active_server>`：登录用的服务器；
//! - `<customization><currentRealm>asia</currentRealm>`：值正好是协议里的区服代码。
//!
//! 只有**亚服**核对过。其余区服不查表也不猜：值去掉 `WOWS ` 前缀、转小写后，只有恰好等于协议的
//! 五个代码（[`KNOWN_REALMS`]）才算数，认不出来就是 `None`，由手机端让用户手选。
//! `game_info.xml` 在真实安装里没有，不再读。
//!
//! 启动时会把两处的原始值打印出来，方便收集其他区服的真实取值。

use std::fs;
use std::path::Path;

use crate::engine_config;

/// 协议里允许的区服取值。
pub const KNOWN_REALMS: [&str; 5] = ["ru", "eu", "na", "asia", "cn"];

/// `preferences.xml` 里和区服有关的原始值（给日志用）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RealmFields {
    pub active_server: Option<String>,
    pub current_realm: Option<String>,
}

/// 取出第一个名字恰好是 `tag` 的元素的文本；`<currentRealmX>` 之类的不会误匹配。
pub fn parse_element(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut from = 0;
    while let Some(found) = xml[from..].find(&open) {
        let after = from + found + open.len();
        from = after;
        let rest = &xml[after..];
        // 标签名必须到此为止，后面只能是空白或 `>`。
        if !rest.starts_with(|c: char| c == '>' || c.is_whitespace()) {
            continue;
        }
        let gt = rest.find('>')?;
        // 自闭合（`<tag />`）没有文本。
        if rest[..gt].trim_end().ends_with('/') {
            continue;
        }
        let body = &rest[gt + 1..];
        let end = body.find(&close)?;
        let value = body[..end].trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

/// 读出两处原始值。
pub fn read_fields(xml: &str) -> RealmFields {
    RealmFields {
        active_server: parse_element(xml, "active_server"),
        current_realm: parse_element(xml, "currentRealm"),
    }
}

/// 把一个原始值认成协议里的区服代码；`WOWS ASIA` 和 `asia` 都是 `asia`，认不出来是 `None`。
pub fn realm_from_value(value: &str) -> Option<&'static str> {
    let lowered = value.trim().to_ascii_lowercase();
    let code = lowered
        .strip_prefix("wows")
        .map_or(lowered.as_str(), str::trim);
    KNOWN_REALMS.iter().copied().find(|known| *known == code)
}

/// 先看登录服务器，再看 `currentRealm`；都认不出来是 `None`。
pub fn realm_from_fields(fields: &RealmFields) -> Option<&'static str> {
    [&fields.active_server, &fields.current_realm]
        .into_iter()
        .flatten()
        .find_map(|value| realm_from_value(value))
}

fn read_preferences(game_dir: &Path) -> Option<String> {
    let bytes = fs::read(game_dir.join("preferences.xml")).ok()?;
    engine_config::decode_text(&bytes).map(|decoded| decoded.text)
}

/// 读 `<game_dir>/preferences.xml` 的原始区服字段（给日志用）；读不到是 `None`。
pub fn read_realm_fields(game_dir: &Path) -> Option<RealmFields> {
    read_preferences(game_dir).map(|xml| read_fields(&xml))
}

/// 读 `<game_dir>/preferences.xml` 并探测区服；读不到 / 认不出来都是 `None`。
pub fn detect_realm(game_dir: &Path) -> Option<String> {
    realm_from_fields(&read_realm_fields(game_dir)?).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_PREFERENCES: &str = include_str!("../fixtures/preferences.xml");

    #[test]
    fn the_real_asia_file_is_detected() {
        let fields = read_fields(REAL_PREFERENCES);
        assert_eq!(fields.active_server.as_deref(), Some("WOWS ASIA"));
        assert_eq!(fields.current_realm.as_deref(), Some("asia"));
        assert_eq!(realm_from_fields(&fields), Some("asia"));
    }

    #[test]
    fn values_are_only_accepted_when_they_equal_a_protocol_code() {
        assert_eq!(realm_from_value("WOWS ASIA"), Some("asia"));
        assert_eq!(realm_from_value("  asia "), Some("asia"));
        assert_eq!(realm_from_value("wows eu"), Some("eu"));
        assert_eq!(realm_from_value("WOWS PT"), None);
        assert_eq!(realm_from_value("WOWS ASIA2"), None);
        assert_eq!(realm_from_value("sea"), None);
        assert_eq!(realm_from_value(""), None);
    }

    #[test]
    fn login_server_wins_then_current_realm() {
        let both = RealmFields {
            active_server: Some("WOWS EU".into()),
            current_realm: Some("asia".into()),
        };
        assert_eq!(realm_from_fields(&both), Some("eu"));
        let only_realm = RealmFields {
            active_server: Some("WOWS PT".into()),
            current_realm: Some("na".into()),
        };
        assert_eq!(realm_from_fields(&only_realm), Some("na"));
        assert_eq!(realm_from_fields(&RealmFields::default()), None);
    }

    #[test]
    fn parse_element_ignores_lookalikes_and_empty_values() {
        assert_eq!(
            parse_element(
                "<a><currentRealmX>x</currentRealmX><currentRealm>\tru\t</currentRealm></a>",
                "currentRealm"
            )
            .as_deref(),
            Some("ru")
        );
        assert_eq!(parse_element("<currentRealm />", "currentRealm"), None);
        assert_eq!(
            parse_element("<currentRealm>  </currentRealm>", "currentRealm"),
            None
        );
        assert_eq!(
            parse_element("<currentRealm>unterminated", "currentRealm"),
            None
        );
        assert_eq!(parse_element("", "currentRealm"), None);
    }

    #[test]
    fn detect_realm_reads_the_file() {
        let dir = crate::testutil::tempdir("realm");
        assert_eq!(detect_realm(&dir), None);
        fs::write(dir.join("preferences.xml"), REAL_PREFERENCES).expect("写入");
        assert_eq!(detect_realm(&dir).as_deref(), Some("asia"));
        assert_eq!(
            read_realm_fields(&dir)
                .and_then(|f| f.active_server)
                .as_deref(),
            Some("WOWS ASIA")
        );
    }
}
