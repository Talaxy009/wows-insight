//! Steam 的 `libraryfolders.vdf`（KeyValues 文本格式）解析——纯函数。
//!
//! 只取「库目录」这一件事：既支持新格式（每个库是一个对象，里面有 `path`），
//! 也支持旧格式（`"1"  "D:\\SteamLibrary"` 这种直接成对的写法）。

/// 一个 KeyValues 节点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub key: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `"key"  "value"`
    Text(String),
    /// `"key" { … }`
    Object(Vec<Node>),
}

impl Node {
    fn child(&self, key: &str) -> Option<&Node> {
        match &self.value {
            Value::Object(children) => children
                .iter()
                .find(|node| node.key.eq_ignore_ascii_case(key)),
            Value::Text(_) => None,
        }
    }

    fn text(&self) -> Option<&str> {
        match &self.value {
            Value::Text(text) => Some(text),
            Value::Object(_) => None,
        }
    }
}

/// 解析整份 vdf；顶层必须是对象。语法错误返回 `None`。
pub fn parse(text: &str) -> Option<Vec<Node>> {
    let mut tokens = Tokenizer {
        bytes: text.as_bytes(),
        index: 0,
    };
    let mut nodes = Vec::new();
    loop {
        match tokens.next_token() {
            // 顶层只能是一串 `"key" …`；出现裸的 `{` / `}` 视为语法错误。
            Ok(Some(Token::Text(key))) => {
                let node = parse_node(&mut tokens, key)?;
                nodes.push(node);
            }
            Ok(Some(Token::Open | Token::Close)) => return None,
            Ok(None) => break,
            Err(()) => return None,
        }
    }
    Some(nodes)
}

fn parse_node(tokens: &mut Tokenizer<'_>, key: String) -> Option<Node> {
    match tokens.next_token().ok()?? {
        Token::Text(value) => Some(Node {
            key,
            value: Value::Text(value),
        }),
        Token::Open => {
            let mut children = Vec::new();
            loop {
                match tokens.next_token().ok()?? {
                    Token::Close => break,
                    Token::Text(child_key) => {
                        children.push(parse_node(tokens, child_key)?);
                    }
                    Token::Open => return None,
                }
            }
            Some(Node {
                key,
                value: Value::Object(children),
            })
        }
        Token::Close => None,
    }
}

enum Token {
    Text(String),
    Open,
    Close,
}

struct Tokenizer<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Tokenizer<'_> {
    fn next_token(&mut self) -> Result<Option<Token>, ()> {
        self.skip_whitespace_and_comments();
        let Some(&byte) = self.bytes.get(self.index) else {
            return Ok(None);
        };
        match byte {
            b'{' => {
                self.index += 1;
                Ok(Some(Token::Open))
            }
            b'}' => {
                self.index += 1;
                Ok(Some(Token::Close))
            }
            b'"' => self.read_quoted().map(|text| Some(Token::Text(text))),
            _ => Err(()),
        }
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            while self.index < self.bytes.len() && self.bytes[self.index].is_ascii_whitespace() {
                self.index += 1;
            }
            if self.bytes[self.index..].starts_with(b"//") {
                while self.index < self.bytes.len() && self.bytes[self.index] != b'\n' {
                    self.index += 1;
                }
                continue;
            }
            return;
        }
    }

    fn read_quoted(&mut self) -> Result<String, ()> {
        // 跳过开头的引号。
        self.index += 1;
        // 按字节收集，最后再转成 UTF-8：路径里可能有中文，不能按字节当 char 处理。
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&byte) = self.bytes.get(self.index) else {
                return Err(()); // 没有闭合引号
            };
            self.index += 1;
            match byte {
                b'"' => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let Some(&escaped) = self.bytes.get(self.index) else {
                        return Err(());
                    };
                    self.index += 1;
                    match escaped {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        // `\"` 与 `\\` 去掉转义；其他转义原样保留。
                        b'"' | b'\\' => out.push(escaped),
                        other => {
                            out.push(b'\\');
                            out.push(other);
                        }
                    }
                }
                other => out.push(other),
            }
        }
    }
}

/// 从 `libraryfolders.vdf` 的内容里取出所有库目录（保持文件里的顺序，去重）。
///
/// 找不到 `libraryfolders` 键时返回空列表（不是错误：格式变了就当没有）。
pub fn library_paths(vdf: &str) -> Vec<String> {
    let Some(nodes) = parse(vdf) else {
        return Vec::new();
    };
    let Some(folders) = nodes
        .iter()
        .find(|node| node.key.eq_ignore_ascii_case("libraryfolders"))
    else {
        return Vec::new();
    };
    let Value::Object(entries) = &folders.value else {
        return Vec::new();
    };

    let mut paths = Vec::new();
    for entry in entries {
        let path = match &entry.value {
            // 新格式：`"0" { "path" "C:\\…" }`
            Value::Object(_) => entry.child("path").and_then(Node::text),
            // 旧格式：`"1" "D:\\SteamLibrary"`；键必须是数字，
            // 否则会把 `TimeNextStatsReport` 之类的统计项当成库目录。
            Value::Text(text)
                if !entry.key.is_empty() && entry.key.bytes().all(|b| b.is_ascii_digit()) =>
            {
                Some(text.as_str())
            }
            Value::Text(_) => None,
        };
        if let Some(path) = path {
            let path = path.trim();
            if !path.is_empty() && !paths.iter().any(|existing| existing == path) {
                paths.push(path.to_string());
            }
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW_FORMAT: &str = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"contentid"		"1234567890"
		"totalsize"		"0"
		"update_clean_bytes_tally"		"12345"
		"time_last_update_verified"		"1700000000"
		"apps"
		{
			"3591340"		"123456"
			"236390"		"654321"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"label"		"games"
		"apps"
		{
		}
	}
}
"#;

    const OLD_FORMAT: &str = r#"
"LibraryFolders"
{
	"TimeNextStatsReport"		"1700000000"
	"ContentStatsID"		"-1234567890"
	"1"		"D:\\SteamLibrary"
	"2"		"E:\\Games\\Steam"
}
"#;

    #[test]
    fn parses_new_format() {
        assert_eq!(
            library_paths(NEW_FORMAT),
            vec![
                "C:\\Program Files (x86)\\Steam".to_string(),
                "D:\\SteamLibrary".to_string()
            ]
        );
    }

    #[test]
    fn parses_old_format_and_is_case_insensitive() {
        assert_eq!(
            library_paths(OLD_FORMAT),
            vec![
                "D:\\SteamLibrary".to_string(),
                "E:\\Games\\Steam".to_string()
            ]
        );
    }

    #[test]
    fn handles_comments_and_escapes() {
        let vdf = r#"
// 顶部注释
"libraryfolders"
{
	"0"
	{
		"path"		"D:\\Games\\\"quoted\""   // 行尾注释
	}
}
"#;
        assert_eq!(
            library_paths(vdf),
            vec!["D:\\Games\\\"quoted\"".to_string()]
        );
    }

    #[test]
    fn deduplicates_and_skips_empty_paths() {
        let vdf = r#"
"libraryfolders"
{
	"0" { "path" "D:\\A" }
	"1" { "path" "D:\\A" }
	"2" { "path" "" }
	"3" { "path" "  D:\\B  " }
}
"#;
        assert_eq!(
            library_paths(vdf),
            vec!["D:\\A".to_string(), "D:\\B".to_string()]
        );
    }

    #[test]
    fn missing_or_broken_input_yields_nothing() {
        assert!(library_paths("").is_empty());
        assert!(library_paths(r#""other" { "path" "D:\\A" }"#).is_empty());
        assert!(library_paths(r#""libraryfolders" "not an object""#).is_empty());
        // 引号没闭合
        assert!(library_paths(r#""libraryfolders" { "0" { "path" "D:\A }"#).is_empty());
    }

    #[test]
    fn keeps_non_ascii_paths() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\游戏\\\\Steam\"\n\t}\n}\n";
        assert_eq!(library_paths(vdf), vec!["D:\\游戏\\Steam".to_string()]);
    }

    #[test]
    fn parses_nested_tree() {
        let nodes = parse(NEW_FORMAT).expect("合法 vdf");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].key, "libraryfolders");
        let Value::Object(entries) = &nodes[0].value else {
            panic!("顶层应是对象");
        };
        assert_eq!(entries.len(), 2);
        let apps = entries[0].child("apps").expect("有 apps");
        assert!(matches!(apps.value, Value::Object(_)));
    }
}
