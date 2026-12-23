use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ai::process_runner::{ProcessRunError, ProcessRunErrorCode, ProcessRunOutput};

pub const DEFAULT_CLI_OUTPUT_FORMAT: &str = "text";
const PROMPT_PLACEHOLDER: &str = "{prompt}";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CliTemplateError {
    #[error("command template produced an empty command")]
    EmptyCommand,
    #[error("unterminated quote in command template")]
    UnterminatedQuote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliInvocation {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CliProviderErrorCode {
    MissingCli,
    AuthFailed,
    ExecutionFailed,
    TimedOut,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CliProviderError {
    pub code: CliProviderErrorCode,
    pub message: String,
    pub exit_code: Option<i32>,
}

impl CliProviderError {
    pub fn missing_cli(message: impl Into<String>) -> Self {
        Self {
            code: CliProviderErrorCode::MissingCli,
            message: message.into(),
            exit_code: None,
        }
    }

    pub fn auth_failed(message: impl Into<String>, exit_code: Option<i32>) -> Self {
        Self {
            code: CliProviderErrorCode::AuthFailed,
            message: message.into(),
            exit_code,
        }
    }

    pub fn execution_failed(message: impl Into<String>, exit_code: Option<i32>) -> Self {
        Self {
            code: CliProviderErrorCode::ExecutionFailed,
            message: message.into(),
            exit_code,
        }
    }

    pub fn timed_out(message: impl Into<String>) -> Self {
        Self {
            code: CliProviderErrorCode::TimedOut,
            message: message.into(),
            exit_code: None,
        }
    }
}

pub fn map_cli_process_error(
    provider_label: &str,
    executable_name: &str,
    error: ProcessRunError,
) -> CliProviderError {
    match error.code {
        ProcessRunErrorCode::SpawnFailed => CliProviderError::missing_cli(format!(
            "未找到 {provider_label} CLI，请先安装 {executable_name} 并确认 PATH 可用"
        )),
        ProcessRunErrorCode::TimedOut => {
            CliProviderError::timed_out(format!("{provider_label} CLI 调用超时：{}", error.message))
        }
        ProcessRunErrorCode::IoFailed => CliProviderError::execution_failed(
            format!("{provider_label} CLI 进程读取失败：{}", error.message),
            None,
        ),
        ProcessRunErrorCode::Cancelled => {
            CliProviderError::execution_failed(format!("{provider_label} CLI 调用已取消"), None)
        }
    }
}

pub fn classify_cli_failure(
    provider_label: &str,
    output: ProcessRunOutput,
    prefix: &str,
) -> CliProviderError {
    let combined = format!("{}\n{}", output.stdout, output.stderr);
    if looks_like_auth_failure(&combined) {
        CliProviderError::auth_failed(
            format!("{provider_label} CLI 鉴权失败，请先登录 {provider_label} CLI 或确认凭据可用"),
            output.exit_code,
        )
    } else {
        let exit_label = output
            .exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "unknown".into());
        let details = combined.trim();
        let message = if details.is_empty() {
            format!("{prefix}，退出码 {exit_label}")
        } else {
            format!("{prefix}，退出码 {exit_label}：{details}")
        };
        CliProviderError::execution_failed(message, output.exit_code)
    }
}

pub fn render_command_template(
    template: &str,
    workspace: &str,
    prompt: &str,
    max_turns: u32,
    output_format: &str,
) -> String {
    let mut rendered = String::with_capacity(template.len() + prompt.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        rendered.push_str(&rest[..start]);
        rest = &rest[start..];
        let max_turns = max_turns.to_string();
        let (placeholder, value) = [
            ("{workspace}", workspace),
            (PROMPT_PLACEHOLDER, prompt),
            ("{max_turns}", max_turns.as_str()),
            ("{output_format}", output_format),
        ]
        .into_iter()
        .find(|(placeholder, _)| rest.starts_with(placeholder))
        .unwrap_or(("{", "{"));
        rendered.push_str(value);
        rest = &rest[placeholder.len()..];
    }
    rendered.push_str(rest);
    rendered
}

/// 先切分模板再逐个参数替换占位符，提示词里的引号和换行不会改变参数边界。
pub fn build_cli_invocation(
    template: &str,
    workspace: &str,
    prompt: &str,
    max_turns: u32,
    output_format: &str,
) -> Result<CliInvocation, CliTemplateError> {
    let mut parts = split_command_line(template)?
        .into_iter()
        .map(|part| render_command_template(&part, workspace, prompt, max_turns, output_format));
    let program = parts.next().ok_or(CliTemplateError::EmptyCommand)?;
    Ok(CliInvocation {
        program,
        args: parts.collect(),
        stdin: (!template.contains(PROMPT_PLACEHOLDER)).then(|| prompt.to_string()),
    })
}

pub fn split_command_line(command: &str) -> Result<Vec<String>, CliTemplateError> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut quoted = false;
    let mut chars = command.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                quoted = true;
            }
            '\\' if chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
            }
            ch if ch.is_whitespace() && !in_quotes => {
                if quoted || !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
                quoted = false;
            }
            _ => current.push(ch),
        }
    }

    if in_quotes {
        return Err(CliTemplateError::UnterminatedQuote);
    }
    if quoted || !current.is_empty() {
        parts.push(current);
    }
    Ok(parts)
}

fn looks_like_auth_failure(output: &str) -> bool {
    let normalized = output.to_ascii_lowercase();
    ["auth", "login", "api key", "apikey", "401", "unauthorized"]
        .iter()
        .any(|needle| normalized.contains(needle))
}
