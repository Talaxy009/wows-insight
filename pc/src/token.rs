//! 配对密钥：4 位数字，常量时间比较，解析 `Authorization: Bearer …`。
//!
//! 密钥就是手机端要手动输入的东西，所以位数很少——只有 `0000`–`9999` 一万种。
//! 代价是同网段的人可以穷举，所以 [`crate::ratelimit`] 对失败次数限速。

/// 配对密钥的位数。
const KEY_DIGITS: usize = 4;
/// 密钥空间大小（`10^KEY_DIGITS`）。
const KEY_SPACE: u32 = 10_000;
/// 能均匀映射到密钥空间的随机数上限（不超过 `u32::MAX` 的最大 `KEY_SPACE` 倍数）。
///
/// 只接受小于它的随机数再取模，这样每个密钥出现的概率严格相等。
const UNBIASED_LIMIT: u32 = u32::MAX - (u32::MAX % KEY_SPACE);

/// 生成一个新的配对密钥（4 位数字，`0000`–`9999`，等概率）。
pub fn generate_token() -> Result<String, getrandom::Error> {
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes)?;
        if let Some(key) = key_from_u32(u32::from_le_bytes(bytes)) {
            return Ok(key);
        }
    }
}

/// 随机数 → 密钥；落在 [`UNBIASED_LIMIT`] 之外的返回 `None`（调用方重新取数）。
fn key_from_u32(value: u32) -> Option<String> {
    (value < UNBIASED_LIMIT).then(|| format!("{:0width$}", value % KEY_SPACE, width = KEY_DIGITS))
}

/// 校验密钥是否形如本程序生成的密钥（恰好 4 个 ASCII 数字）。
///
/// 只用于判断「配置文件里的密钥是否需要重新生成」，不参与请求鉴权。
/// 旧版本的 32 位十六进制令牌在这里被判为无效，程序会重新生成 4 位密钥。
pub fn looks_like_token(value: &str) -> bool {
    value.len() == KEY_DIGITS && value.bytes().all(|byte| byte.is_ascii_digit())
}

/// 常量时间比较两个字节串。
///
/// 内容比较不提前返回，避免用耗时区分「前几位对了」。长度不同会返回 `false`
/// （长度本身会泄漏，但密钥是定长的，客户端也不会探测长度）。
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    // 长度不同直接让 diff 非零；用 usize 累积，避免高字节差异被截断成 0。
    let mut diff: usize = left.len() ^ right.len();
    let len = left.len().max(right.len());
    for index in 0..len {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        diff |= usize::from(a ^ b);
    }
    diff == 0
}

/// 校验客户端带来的密钥。
pub fn token_matches(expected: &str, provided: &str) -> bool {
    constant_time_eq(expected.as_bytes(), provided.as_bytes())
}

/// 从 `Authorization` 头的值里取出 Bearer 密钥。
///
/// scheme 大小写不敏感；密钥为空时返回 `None`。
pub fn parse_bearer(header_value: &str) -> Option<&str> {
    let (scheme, rest) = header_value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_are_four_digits() {
        // 两个密钥有万分之一的概率相同，所以不比较单次结果；64 个全部相同的概率可以忽略。
        let keys: Vec<String> = (0..64)
            .map(|_| generate_token().expect("系统随机源可用"))
            .collect();
        assert!(keys.iter().all(|key| looks_like_token(key)), "{keys:?}");
        assert!(keys.iter().any(|key| key != &keys[0]), "不应每次都相同");
    }

    #[test]
    fn key_from_random_number_is_padded_and_unbiased() {
        assert_eq!(key_from_u32(0).as_deref(), Some("0000"));
        assert_eq!(key_from_u32(7).as_deref(), Some("0007"));
        assert_eq!(key_from_u32(482).as_deref(), Some("0482"));
        assert_eq!(key_from_u32(9_999).as_deref(), Some("9999"));
        assert_eq!(key_from_u32(12_345).as_deref(), Some("2345"));
        // 超出均匀区间的随机数被丢弃，而不是取模后多出一次机会。
        assert_eq!(key_from_u32(UNBIASED_LIMIT), None);
        assert_eq!(key_from_u32(u32::MAX), None);
        assert_eq!(UNBIASED_LIMIT % KEY_SPACE, 0);
    }

    #[test]
    fn looks_like_token_rejects_wrong_shapes() {
        assert!(looks_like_token("0482"));
        assert!(looks_like_token("0000"));
        assert!(!looks_like_token(""));
        assert!(!looks_like_token("482"));
        assert!(!looks_like_token("04821"));
        assert!(!looks_like_token("048a"));
        assert!(!looks_like_token(" 482"));
        // 旧版本的 128 位令牌不再有效。
        assert!(!looks_like_token("0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn constant_time_eq_basic() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"token", b"token"));
        assert!(!constant_time_eq(b"token", b"tokeN"));
        assert!(!constant_time_eq(b"token", b"tokem"));
        assert!(!constant_time_eq(b"token", b"token "));
        assert!(!constant_time_eq(b"token", b""));
    }

    #[test]
    fn constant_time_eq_detects_length_difference_in_high_bytes() {
        // 长度差只落在高位时也不能误判为相等（曾经的截断 bug）。
        let long = vec![0u8; 256];
        assert!(!constant_time_eq(&long, b""));
        assert!(!constant_time_eq(b"", &long));
        assert!(constant_time_eq(&long, &vec![0u8; 256]));
    }

    #[test]
    fn token_matches_uses_constant_time_compare() {
        assert!(token_matches("0482", "0482"));
        assert!(!token_matches("0482", "0483"));
        assert!(!token_matches("0482", "482"));
        assert!(!token_matches("0482", "04821"));
    }

    #[test]
    fn parse_bearer_accepts_case_insensitive_scheme() {
        assert_eq!(parse_bearer("Bearer abc"), Some("abc"));
        assert_eq!(parse_bearer("bearer abc"), Some("abc"));
        assert_eq!(parse_bearer("BEARER  abc "), Some("abc"));
    }

    #[test]
    fn parse_bearer_rejects_other_schemes_and_empty() {
        assert_eq!(parse_bearer("Basic abc"), None);
        assert_eq!(parse_bearer("Bearer"), None);
        assert_eq!(parse_bearer("Bearer "), None);
        assert_eq!(parse_bearer(""), None);
        assert_eq!(parse_bearer("abc"), None);
    }
}
