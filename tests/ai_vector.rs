use ameya_core::{
    ai::{
        cli_provider::build_cli_invocation,
        openai_compatible::{
            chat_url, embeddings_url, parse_chat_content, parse_embeddings, ChatMessage,
            OpenAiCompatibleClient, OpenAiRequest, OpenAiResponse, OpenAiTransport,
            ProviderErrorCode,
        },
        process_runner::{
            run_process, run_process_until_cancelled, ProcessRunErrorCode, ProcessRunSpec,
        },
        settings::{mask_secret, AiProviderConfig},
    },
    vector::{
        chunking::{chunk_text, estimate_tokens},
        search::cosine_similarity,
    },
};
use std::{io::Write, sync::Mutex, time::Duration};

struct FakeTransport {
    response: OpenAiResponse,
    requests: Mutex<Vec<OpenAiRequest>>,
}

impl FakeTransport {
    fn new(response: OpenAiResponse) -> Self {
        Self {
            response,
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl OpenAiTransport for FakeTransport {
    fn post_json(
        &self,
        request: OpenAiRequest,
    ) -> Result<OpenAiResponse, ameya_core::ai::openai_compatible::ProviderError> {
        self.requests.lock().expect("request lock").push(request);
        Ok(self.response.clone())
    }
}

#[test]
fn renders_cli_command_template_without_losing_quoted_prompt() {
    let prompt = "请审计 \"艾琳\" 的行为\n--{workspace}";
    let invocation = build_cli_invocation(
        r#"codex exec --cd "{workspace}" "{prompt}""#,
        "D:/PROJECT/my workspace",
        prompt,
        3,
        "json",
    )
    .unwrap();

    assert_eq!(invocation.program, "codex");
    assert_eq!(
        invocation.args,
        vec!["exec", "--cd", "D:/PROJECT/my workspace", prompt]
    );
    assert_eq!(invocation.stdin, None);
}

#[test]
fn cli_template_without_prompt_placeholder_sends_prompt_through_stdin() {
    let invocation =
        build_cli_invocation(r#"claude -p --tools """#, "/tmp", "长提示词", 1, "json").unwrap();

    assert_eq!(invocation.args, vec!["-p", "--tools", ""]);
    assert_eq!(invocation.stdin.as_deref(), Some("长提示词"));
}

#[test]
fn parses_openai_compatible_responses() {
    assert_eq!(
        chat_url("https://api.example.test/v1/"),
        "https://api.example.test/v1/chat/completions"
    );
    assert_eq!(
        embeddings_url("https://api.example.test/v1"),
        "https://api.example.test/v1/embeddings"
    );
    let chat = parse_chat_content(
        r#"{"choices":[{"message":{"role":"assistant","content":"审计完成"}}]}"#,
    )
    .unwrap();
    let embeddings = parse_embeddings(r#"{"data":[{"embedding":[1.0,0.0,0.5]}]}"#).unwrap();

    assert_eq!(chat, "审计完成");
    assert_eq!(embeddings[0], vec![1.0, 0.0, 0.5]);
}

#[test]
fn builds_cli_invocation_as_program_and_argument_array() {
    let invocation = build_cli_invocation(
        r#"codex exec --cd "{workspace}" --max-turns {max_turns} --format {output_format} "{prompt}""#,
        "D:/PROJECT/workspace/ameya",
        "请审计角色行为",
        3,
        "json",
    )
    .unwrap();

    assert_eq!(invocation.program, "codex");
    assert_eq!(
        invocation.args,
        vec![
            "exec",
            "--cd",
            "D:/PROJECT/workspace/ameya",
            "--max-turns",
            "3",
            "--format",
            "json",
            "请审计角色行为"
        ]
    );
}

#[test]
fn process_runner_captures_stdout_stderr_and_exit_code() {
    let spec = ProcessRunSpec {
        program: current_test_binary(),
        args: vec!["process_runner_child_probe".into(), "--nocapture".into()],
        working_dir: None,
        stdin: None,
        timeout: Duration::from_secs(5),
    };

    let output = run_process(spec).expect("process output");

    assert_eq!(output.exit_code, Some(7));
    assert!(output.stdout.contains("probe stdout"));
    assert!(output.stderr.contains("probe stderr"));
}

#[test]
fn process_runner_returns_structured_timeout_error() {
    let spec = ProcessRunSpec {
        program: current_test_binary(),
        args: vec!["process_runner_child_sleep".into()],
        working_dir: None,
        stdin: None,
        timeout: Duration::from_millis(50),
    };

    let error = run_process(spec).expect_err("sleeping process should time out");

    assert_eq!(error.code, ProcessRunErrorCode::TimedOut);
    assert!(error.message.contains("timed out"));
}

#[test]
fn process_runner_can_cancel_running_child_process() {
    let started_at = std::time::Instant::now();
    let spec = ProcessRunSpec {
        program: current_test_binary(),
        args: vec!["process_runner_child_sleep".into()],
        working_dir: None,
        stdin: None,
        timeout: Duration::from_secs(5),
    };

    let error =
        run_process_until_cancelled(spec, || started_at.elapsed() >= Duration::from_millis(50))
            .expect_err("sleeping process should be cancelled");

    assert_eq!(error.code, ProcessRunErrorCode::Cancelled);
}

#[test]
fn openai_provider_chat_sends_bearer_token_and_extracts_content() {
    let transport = FakeTransport::new(OpenAiResponse {
        status: 200,
        body: r#"{"choices":[{"message":{"role":"assistant","content":"可用"}}]}"#.into(),
    });
    let client = OpenAiCompatibleClient::new(
        "https://api.example.test/v1".into(),
        "sk-test".into(),
        transport,
    );

    let content = client
        .chat(
            "story-chat",
            vec![ChatMessage {
                role: "user".into(),
                content: "ping".into(),
            }],
            0.2,
        )
        .expect("chat succeeds");

    assert_eq!(content, "可用");
    let requests = client.transport().requests.lock().expect("request lock");
    assert_eq!(
        requests[0].url,
        "https://api.example.test/v1/chat/completions"
    );
    assert_eq!(requests[0].bearer_token, "sk-test");
    assert!(requests[0].body.contains("\"model\":\"story-chat\""));
}

#[test]
fn openai_provider_embeddings_returns_vectors_and_dimension() {
    let transport = FakeTransport::new(OpenAiResponse {
        status: 200,
        body: r#"{"data":[{"embedding":[1.0,0.0]},{"embedding":[0.0,1.0]}]}"#.into(),
    });
    let client = OpenAiCompatibleClient::new(
        "https://api.example.test/v1".into(),
        "sk-test".into(),
        transport,
    );

    let result = client
        .embeddings("story-embed", vec!["月光剑".into(), "潮汐城".into()])
        .expect("embedding succeeds");

    assert_eq!(result.dimension, 2);
    assert_eq!(result.vectors.len(), 2);
}

#[test]
fn openai_provider_classifies_auth_failures() {
    let transport = FakeTransport::new(OpenAiResponse {
        status: 401,
        body: r#"{"error":{"message":"invalid api key"}}"#.into(),
    });
    let client = OpenAiCompatibleClient::new(
        "https://api.example.test/v1".into(),
        "bad-key".into(),
        transport,
    );

    let error = client
        .chat(
            "story-chat",
            vec![ChatMessage {
                role: "user".into(),
                content: "ping".into(),
            }],
            0.2,
        )
        .expect_err("auth should fail");

    assert_eq!(error.code, ProviderErrorCode::AuthFailed);
    assert_eq!(error.status, Some(401));
    assert!(error.message.contains("invalid api key"));
}

#[test]
fn masks_provider_secrets_for_display() {
    let config = AiProviderConfig::openai_compatible(
        "https://api.example.test/v1".into(),
        "sk-1234567890abcdef".into(),
        "chat-model".into(),
        "embedding-model".into(),
    );

    assert_eq!(mask_secret(config.api_key.as_deref()), "sk-********cdef");
}

#[test]
fn chunks_text_by_stable_boundaries() {
    let chunks = chunk_text("第一段。\n\n第二段包含更多世界观设定。\n\n第三段。", 12);

    assert_eq!(chunks.len(), 4);
    assert_eq!(chunks[0].text, "第一段。");
    assert_eq!(chunks[1].ordinal, 1);
    assert!(chunks[1].text.starts_with("第二段"));
    assert_eq!(chunks[3].text, "第三段。");
    assert_eq!(chunks[0].estimated_tokens, estimate_tokens("第一段。"));
    assert!(chunks.iter().all(|chunk| chunk.estimated_tokens > 0));
    assert_eq!(
        chunks[0].content_hash,
        chunk_text("第一段。", 12)[0].content_hash
    );
}

#[test]
fn cosine_similarity_scores_identical_vectors_highest() {
    let same = cosine_similarity(&[1.0, 0.0, 1.0], &[1.0, 0.0, 1.0]).unwrap();
    let different = cosine_similarity(&[1.0, 0.0, 0.0], &[0.0, 1.0, 0.0]).unwrap();

    assert!(same > 0.99);
    assert_eq!(different, 0.0);
}

fn current_test_binary() -> String {
    std::env::current_exe()
        .expect("current test exe")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn process_runner_child_probe() {
    if std::env::args().any(|arg| arg == "process_runner_child_probe") {
        println!("probe stdout");
        eprintln!("probe stderr");
        std::io::stdout().flush().expect("flush stdout");
        std::io::stderr().flush().expect("flush stderr");
        std::process::exit(7);
    }
}

#[test]
fn process_runner_child_sleep() {
    if std::env::args().any(|arg| arg == "process_runner_child_sleep") {
        std::thread::sleep(Duration::from_secs(5));
    }
}
