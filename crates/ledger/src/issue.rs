use rust_i18n::t;
use std::fmt;

/// 一条校验问题：出问题的位置和原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    path: String,
    message: String,
}

impl Issue {
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }

    /// 问题所在的路径，例如 `snapshots[2026-11-30].positions[3]`。
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            formatter.write_str(&self.message)
        } else {
            formatter.write_str(&t!("labelled", label = self.path, text = self.message))
        }
    }
}

/// 账本不合法。收集了全部问题，而不是遇到第一个就停下。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    issues: Vec<Issue>,
}

impl ValidationError {
    pub(crate) fn new(issues: Vec<Issue>) -> Self {
        debug_assert!(!issues.is_empty());
        Self { issues }
    }

    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}",
            t!("issue.count", count = self.issues.len())
        )?;
        for issue in &self.issues {
            write!(formatter, "\n  {issue}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationError {}
