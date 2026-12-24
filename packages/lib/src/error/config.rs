use std::{error, fmt};
use thiserror::Error;

/// 读取、解析或保存 TOML 配置时的错误。
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum ConfigError {
    /// 文件或网络 IO 操作失败。
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    /// 配置内容无效，诊断不包含原文。
    #[error("TOML 解析错误: {0}")]
    TomlDe(#[source] ConfigParseError),
    /// 无法将配置写为 TOML。
    #[error("TOML 序列化错误: {0}")]
    TomlSer(#[source] Box<dyn error::Error + Send + Sync>),
    /// 候选配置路径均不存在。
    #[error("配置文件未找到")]
    NotFound,
    /// 另一进程持有配置锁。
    #[error("配置正在被另一个进程更新")]
    Busy,
    /// 配置自读取后发生变化。
    #[error("配置已被其他操作修改，放弃写回")]
    Changed,
}

/// 脱敏的 TOML 错误位置。解析器的原始诊断可能包含整份配置，不能加入错误链。
#[derive(Debug)]
#[non_exhaustive]
pub struct ConfigParseError {
    /// 从 1 开始的行号。
    pub line: Option<usize>,
    /// 从 1 开始的字符列号。
    pub column: Option<usize>,
}

impl fmt::Display for ConfigParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, "第 {line} 行第 {column} 列，")?;
        }
        f.write_str("请检查配置语法、必填字段和字段类型")
    }
}
impl error::Error for ConfigParseError {}

impl ConfigError {
    pub(crate) fn parse(text: &str, error: toml::de::Error) -> Self {
        let Some(prefix) = error.span().and_then(|span| text.get(..span.start)) else {
            return Self::TomlDe(ConfigParseError {
                line: None,
                column: None,
            });
        };
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        Self::TomlDe(ConfigParseError {
            line: Some(line),
            column: Some(column),
        })
    }
}
