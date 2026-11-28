//! 极简 TOML：只读取扁平 key = value（支持 [section]），足够读 node.toml。
//! 写配置时用 format! 直接生成，不依赖外部 crate。

use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub enum Value {
    Str(String),
    Bool(bool),
    Num(f64),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// 0.2.8：读 jvm_xmx_mb 等整数字段（TOML 数字统一存 f64）。
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Num(value) if *value >= 0.0 => Some(*value as u64),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Num(value) => Some(*value as i64),
            _ => None,
        }
    }
}

pub type Table = BTreeMap<String, Value>;

pub fn parse(input: &str) -> Result<Table, String> {
    let mut table = Table::new();
    let mut section = String::new();
    for (line_number, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = header.trim().to_owned();
            continue;
        }
        let (key, raw_value) = line
            .split_once('=')
            .ok_or_else(|| format!("第 {} 行缺少等号", line_number + 1))?;
        let key = key.trim();
        let full_key = if section.is_empty() {
            key.to_owned()
        } else {
            format!("{section}.{key}")
        };
        let value = raw_value.trim();
        let parsed = if let Some(text) = strip_quotes(value) {
            Value::Str(unescape(text))
        } else if value == "true" {
            Value::Bool(true)
        } else if value == "false" {
            Value::Bool(false)
        } else if let Ok(number) = value.parse::<f64>() {
            Value::Num(number)
        } else {
            return Err(format!("第 {} 行无法解析的值: {value}", line_number + 1));
        };
        table.insert(full_key, parsed);
    }
    Ok(table)
}

fn strip_quotes(value: &str) -> Option<&str> {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        Some(&value[1..value.len() - 1])
    } else {
        None
    }
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}
