//! 统一的模型调用边界：任务执行器只依赖 [`AiGateway`]，不关心请求走 HTTP 还是本地 CLI。

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use crate::ai::{
    claude_cli::{ClaudeCliConfig, ClaudeCliProvider, CLAUDE_OUTPUT_FORMAT, CLAUDE_TEST_PROMPT},
    cli_provider::DEFAULT_CLI_OUTPUT_FORMAT,
    codex_cli::{CodexCliConfig, CodexCliProvider},
    openai_compatible::{ChatMessage, OpenAiCompatibleClient, UreqOpenAiTransport},
    process_runner::{
        run_process_until_cancelled, ProcessRunError, ProcessRunOutput, ProcessRunSpec,
        ProcessRunner,
    },
    provider_resolver::{
        load_openai_settings, resolve_openai_chat_provider, resolve_openai_embedding_provider,
        resolve_optional_openai_embedding_model, OPENAI_AGENT_MESSAGES, OPENAI_RAG_MESSAGES,
    },
    settings::{load_provider_settings, AiProviderKind, SecretStore},
};

const CHAT_TEMPERATURE: f32 = 0.2;
const CLI_MAX_TURNS: u32 = 1;
const CLI_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq)]
pub struct Embeddings {
    pub model: String,
    pub vectors: Vec<Vec<f32>>,
}

pub trait AiGateway: Send + Sync {
    fn chat(
        &self,
        provider: AiProviderKind,
        messages: Vec<ChatMessage>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, String>;

    fn embed(&self, input: Vec<String>) -> Result<Embeddings, String>;

    /// 未配置嵌入模型时返回 `None`。
    fn embedding_model(&self) -> Result<Option<String>, String>;
}

pub struct ProviderGateway {
    config_dir: PathBuf,
    /// CLI 的工作目录，与数据库目录隔离。
    workspace: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl ProviderGateway {
    pub fn new(config_dir: PathBuf, workspace: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            config_dir,
            workspace,
            secrets,
        }
    }

    fn cli_template(&self, kind: AiProviderKind) -> Result<String, String> {
        let provider = load_provider_settings(&self.config_dir, &self.secrets)?
            .into_iter()
            .find(|provider| provider.kind == kind)
            .filter(|provider| provider.enabled)
            .ok_or_else(|| format!("请先在设置中启用 {}", kind.label()))?;
        provider
            .command_template
            .ok_or_else(|| format!("请先填写 {} 的命令模板", kind.label()))
    }

    fn run_cli(
        &self,
        kind: AiProviderKind,
        prompt: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let command_template = self.cli_template(kind)?;
        fs::create_dir_all(&self.workspace)
            .map_err(|error| format!("创建 {} 工作目录失败：{error}", kind.label()))?;
        let workspace = self.workspace.to_string_lossy().into_owned();
        let runner = CancellableRunner(cancelled);
        let result = if kind == AiProviderKind::ClaudeCli {
            ClaudeCliProvider::new(
                ClaudeCliConfig {
                    command_template,
                    workspace,
                    max_turns: CLI_MAX_TURNS,
                    output_format: CLAUDE_OUTPUT_FORMAT.into(),
                    timeout: CLI_TIMEOUT,
                },
                &runner,
            )
            .run_prompt(prompt)
        } else {
            CodexCliProvider::new(
                CodexCliConfig {
                    command_template,
                    workspace,
                    max_turns: CLI_MAX_TURNS,
                    output_format: DEFAULT_CLI_OUTPUT_FORMAT.into(),
                    timeout: CLI_TIMEOUT,
                },
                &runner,
            )
            .run_prompt(prompt)
        };
        result.map_err(|error| error.message)
    }
}

impl AiGateway for ProviderGateway {
    fn chat(
        &self,
        provider: AiProviderKind,
        messages: Vec<ChatMessage>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let answer = if provider == AiProviderKind::OpenAiCompatible {
            let (settings, api_key) = load_openai_settings(&self.config_dir, &self.secrets)?;
            let resolved = resolve_openai_chat_provider(settings, api_key, OPENAI_AGENT_MESSAGES)?;
            OpenAiCompatibleClient::new(resolved.base_url, resolved.api_key, UreqOpenAiTransport)
                .chat(&resolved.model, messages, CHAT_TEMPERATURE)
                .map_err(|error| error.message)?
        } else {
            let prompt = messages
                .into_iter()
                .map(|message| message.content)
                .collect::<Vec<_>>()
                .join("\n\n");
            self.run_cli(provider, &prompt, cancelled)?
        };
        if answer.trim().is_empty() {
            return Err("模型返回了空内容".into());
        }
        Ok(answer)
    }

    fn embed(&self, input: Vec<String>) -> Result<Embeddings, String> {
        let (settings, api_key) = load_openai_settings(&self.config_dir, &self.secrets)?;
        let resolved = resolve_openai_embedding_provider(settings, api_key, OPENAI_RAG_MESSAGES)?;
        let expected = input.len();
        let result =
            OpenAiCompatibleClient::new(resolved.base_url, resolved.api_key, UreqOpenAiTransport)
                .embeddings(&resolved.model, input)
                .map_err(|error| error.message)?;
        if result.vectors.len() != expected {
            return Err(format!(
                "嵌入模型返回了 {} 条向量，应为 {expected} 条",
                result.vectors.len()
            ));
        }
        Ok(Embeddings {
            model: resolved.model,
            vectors: result.vectors,
        })
    }

    fn embedding_model(&self) -> Result<Option<String>, String> {
        let (settings, api_key) = load_openai_settings(&self.config_dir, &self.secrets)?;
        Ok(resolve_optional_openai_embedding_model(settings, api_key))
    }
}

/// 用一次最小对话验证接口可用。
pub fn test_provider(gateway: &dyn AiGateway, provider: AiProviderKind) -> Result<String, String> {
    gateway.chat(
        provider,
        vec![ChatMessage {
            role: "user".into(),
            content: CLAUDE_TEST_PROMPT.into(),
        }],
        &|| false,
    )
}

struct CancellableRunner<'a>(&'a dyn Fn() -> bool);

impl ProcessRunner for CancellableRunner<'_> {
    fn run(&self, spec: ProcessRunSpec) -> Result<ProcessRunOutput, ProcessRunError> {
        run_process_until_cancelled(spec, self.0)
    }
}
