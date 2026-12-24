use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use ameya_core::{
    ai::{
        gateway::{AiGateway, Embeddings},
        openai_compatible::ChatMessage,
        settings::{
            AiProviderKind, AiProviderSettingsDraft, SecretStore, CLAUDE_COMMAND_TEMPLATE,
            CODEX_COMMAND_TEMPLATE,
        },
    },
    domain::{
        chapter::Resolution, character::CharacterDraft, event::EventParticipantDraft,
        relation::EntityRef,
    },
    services::{
        audit::{actionable_count, audit_snapshot, AuditSeverity},
        chapters::{ChapterReview, ChapterState},
        jobs::JobInput,
        prompts::PromptTemplateDraft,
    },
    studio::{ImportSource, Preferences, Studio, ThemePreference},
};

type ChatHandler = Box<dyn Fn(&str, &dyn Fn() -> bool) -> Result<String, String> + Send + Sync>;

struct FakeGateway {
    prompts: Mutex<Vec<String>>,
    embedding_model: Option<String>,
    chat: ChatHandler,
}

impl FakeGateway {
    fn new(
        chat: impl Fn(&str, &dyn Fn() -> bool) -> Result<String, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            prompts: Mutex::new(Vec::new()),
            embedding_model: None,
            chat: Box::new(chat),
        }
    }
}

impl AiGateway for FakeGateway {
    fn chat(
        &self,
        _provider: AiProviderKind,
        messages: Vec<ChatMessage>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let prompt = messages
            .into_iter()
            .map(|message| message.content)
            .collect::<Vec<_>>()
            .join("\n");
        self.prompts.lock().unwrap().push(prompt.clone());
        (self.chat)(&prompt, cancelled)
    }

    fn embed(&self, input: Vec<String>) -> Result<Embeddings, String> {
        Ok(Embeddings {
            model: self.embedding_model.clone().ok_or("未配置")?,
            vectors: input
                .iter()
                .map(|text| {
                    if text.contains("粮") {
                        vec![1.0, 0.0]
                    } else {
                        vec![0.0, 1.0]
                    }
                })
                .collect(),
        })
    }

    fn embedding_model(&self) -> Result<Option<String>, String> {
        Ok(self.embedding_model.clone())
    }
}

#[derive(Default)]
struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn read_secret(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }

    fn write_secret(&self, name: &str, secret: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.into(), secret.into());
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

struct Fixture {
    studio: Arc<Studio>,
    gateway: Arc<FakeGateway>,
    project_id: String,
    dir: tempfile::TempDir,
}

fn fixture(gateway: FakeGateway) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let gateway = Arc::new(gateway);
    let studio = open(dir.path(), gateway.clone());
    let project_id = studio.create_sample_project().unwrap().id;
    Fixture {
        studio,
        gateway,
        project_id,
        dir,
    }
}

fn open(dir: &std::path::Path, gateway: Arc<FakeGateway>) -> Arc<Studio> {
    Arc::new(
        Studio::open_with_gateway(
            dir.join("data"),
            dir.join("config"),
            Arc::new(MemorySecrets::default()),
            gateway,
        )
        .unwrap(),
    )
}

fn question(text: &str) -> JobInput {
    JobInput::AgentChat {
        question: text.into(),
        template_id: None,
        target: None,
        as_of: None,
    }
}

#[test]
fn chat_job_runs_with_project_context_and_keeps_references() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok("罗恩在隐瞒矿脉枯竭 [1]".into())));
    let studio = &fixture.studio;
    let job = studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::ClaudeCli,
            question("罗恩为什么拒绝作证？"),
        )
        .unwrap();
    assert_eq!(job.status, "queued");

    let job = studio.run_job(&job.id).unwrap();

    assert_eq!(job.status, "succeeded");
    assert_eq!(job.output_text, "罗恩在隐瞒矿脉枯竭 [1]");
    assert_eq!(job.references[0].title, "罗恩");
    let prompt = fixture.gateway.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("罗恩为什么拒绝作证？"));
    assert!(prompt.contains("偿还当年隐瞒矿脉枯竭的过错"));
    assert!(prompt.contains("师徒"), "上下文要带上对象间关系");
    assert_eq!(studio.jobs(&fixture.project_id).unwrap().len(), 1);
}

#[test]
fn chat_job_fills_selected_template_and_target() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok("ok".into())));
    let studio = &fixture.studio;
    let template = studio
        .prompt_templates()
        .unwrap()
        .into_iter()
        .find(|template| template.purpose == "character_analysis")
        .unwrap();
    let sela = studio
        .snapshot(&fixture.project_id)
        .unwrap()
        .characters
        .into_iter()
        .find(|character| character.name == "塞拉")
        .unwrap();

    let job = studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::OpenAiCompatible,
            JobInput::AgentChat {
                question: "立场会动摇吗".into(),
                template_id: Some(template.id),
                target: Some(EntityRef {
                    entity_type: "character".into(),
                    entity_id: sela.id.clone(),
                }),
                as_of: None,
            },
        )
        .unwrap();
    let job = studio.run_job(&job.id).unwrap();

    assert_eq!(job.references[0].entity_id, sela.id);
    let prompt = fixture.gateway.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("角色或目标：塞拉"));
    assert!(prompt.contains("分析问题：立场会动摇吗"));
    assert!(!prompt.contains("{{"));
}

#[test]
fn a_question_about_an_earlier_time_leaves_out_what_happens_later() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok("她还在城墙。".into())));
    let studio = &fixture.studio;
    let snapshot = studio.snapshot(&fixture.project_id).unwrap();
    let erin = &snapshot
        .characters
        .iter()
        .find(|item| item.name == "艾琳")
        .unwrap()
        .id;
    let theft = &snapshot
        .events
        .iter()
        .find(|item| item.title == "矿脉失窃")
        .unwrap()
        .id;
    for as_of in [Some(theft.clone()), None] {
        let job = studio
            .submit_job(
                &fixture.project_id,
                AiProviderKind::ClaudeCli,
                JobInput::AgentChat {
                    question: "艾琳现在在哪里？".into(),
                    template_id: None,
                    target: Some(EntityRef {
                        entity_type: "character".into(),
                        entity_id: erin.clone(),
                    }),
                    as_of,
                },
            )
            .unwrap();
        studio.run_job(&job.id).unwrap();
    }
    let prompts = fixture.gateway.prompts.lock().unwrap();
    assert!(prompts[0].contains("代理指挥"));
    assert!(!prompts[0].contains("去了银港"));
    assert!(!prompts[0].contains("饥荒之夜"));
    assert!(prompts[1].contains("去了银港"));
}

#[test]
fn simulation_uses_every_axiom_and_custom_template() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok("阶段一".into())));
    let studio = &fixture.studio;
    studio
        .save_prompt_template(PromptTemplateDraft {
            id: None,
            name: "我的推演".into(),
            purpose: "simulation".into(),
            template: "自定义：{{scenario}} / {{constraints}}\n{{project_context}}".into(),
        })
        .unwrap();

    let job = studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::CodexCli,
            JobInput::Simulation {
                scenario: "艾琳公开配方".into(),
                constraints: "三个月内".into(),
            },
        )
        .unwrap();
    let job = studio.run_job(&job.id).unwrap();

    assert_eq!(job.status, "succeeded");
    let prompt = fixture.gateway.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("自定义：艾琳公开配方 / 三个月内"));
    assert!(prompt.contains("封冻三个月"));
    assert!(prompt.contains("全年通航"));
}

#[test]
fn failed_job_can_be_retried_with_the_same_input() {
    let attempts = Mutex::new(0);
    let fixture = fixture(FakeGateway::new(move |_, _| {
        let mut attempts = attempts.lock().unwrap();
        *attempts += 1;
        if *attempts == 1 {
            Err("服务不可用".into())
        } else {
            Ok("恢复".into())
        }
    }));
    let studio = &fixture.studio;
    let job = studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::ClaudeCli,
            JobInput::Simulation {
                scenario: "商会撤资".into(),
                constraints: String::new(),
            },
        )
        .unwrap();
    let failed = studio.run_job(&job.id).unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.error_message.as_deref(), Some("服务不可用"));

    let retry = studio.retry_job(&job.id).unwrap();
    assert_eq!(retry.retry_of_job_id.as_deref(), Some(job.id.as_str()));
    assert_eq!(retry.input().unwrap(), job.input().unwrap());
    assert_eq!(studio.run_job(&retry.id).unwrap().status, "succeeded");
}

#[test]
fn cancelling_a_running_job_discards_its_result() {
    let (started, wait_started) = std::sync::mpsc::channel();
    let fixture = fixture(FakeGateway::new(move |_, cancelled| {
        started.send(()).unwrap();
        while !cancelled() {
            std::thread::yield_now();
        }
        Ok("迟到的结果".into())
    }));
    let studio = fixture.studio.clone();
    let job = studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::ClaudeCli,
            question("艾琳"),
        )
        .unwrap();
    let worker = std::thread::spawn({
        let (studio, id) = (studio.clone(), job.id.clone());
        move || studio.run_job(&id)
    });
    wait_started.recv().unwrap();
    studio.cancel_job(&job.id).unwrap();
    worker.join().unwrap().unwrap();

    let job = studio.jobs(&fixture.project_id).unwrap().remove(0);
    assert_eq!(job.status, "cancelled");
    assert_eq!(job.output_text, "");
    assert!(
        studio.cancel_job(&job.id).is_err(),
        "已结束的任务不能再取消"
    );
}

#[test]
fn reopening_marks_unfinished_jobs_as_retryable_failures() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok("ok".into())));
    fixture
        .studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::ClaudeCli,
            question("艾琳"),
        )
        .unwrap();
    let Fixture {
        studio,
        gateway,
        project_id,
        dir,
    } = fixture;
    drop(studio);

    let studio = open(dir.path(), gateway);

    let job = studio.jobs(&project_id).unwrap().remove(0);
    assert_eq!(job.status, "failed");
    assert!(job.error_message.unwrap().contains("中断"));
}

#[test]
fn embedding_job_enables_semantic_search() {
    let mut gateway = FakeGateway::new(|_, _| Ok("ok".into()));
    gateway.embedding_model = Some("story-embed".into());
    let fixture = fixture(gateway);
    let studio = &fixture.studio;
    assert!(studio
        .semantic_search(&fixture.project_id, "粮食")
        .unwrap()
        .is_empty());

    let job = studio
        .submit_job(
            &fixture.project_id,
            AiProviderKind::OpenAiCompatible,
            JobInput::EmbeddingIndex,
        )
        .unwrap();
    let job = studio.run_job(&job.id).unwrap();

    assert_eq!(job.status, "succeeded", "{:?}", job.error_message);
    let status = studio.index_status(&fixture.project_id).unwrap();
    assert_eq!(status.status, "ready");
    assert!(status.embedding_count > 0);
    let results = studio.semantic_search(&fixture.project_id, "粮食").unwrap();
    assert!(results.iter().any(|result| result.title == "银港商会"));
    assert!(results.iter().all(|result| result.title != "矿脉失窃"));
}

#[test]
fn audit_reports_conflicts_dangling_links_and_hints() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok(String::new())));
    let studio = &fixture.studio;
    let snapshot = studio.snapshot(&fixture.project_id).unwrap();
    let issues = audit_snapshot(&snapshot);
    assert_eq!(actionable_count(&issues), 1);
    assert_eq!(issues[0].severity, AuditSeverity::Conflict);
    assert_eq!(issues[0].targets.len(), 2);
    assert!(issues
        .iter()
        .any(|issue| issue.severity == AuditSeverity::Hint && issue.detail.contains("塞拉")));

    let ron = snapshot
        .characters
        .iter()
        .find(|character| character.name == "罗恩")
        .unwrap();
    let ron = EntityRef {
        entity_type: "character".into(),
        entity_id: ron.id.clone(),
    };
    studio.delete_object(&ron).unwrap();
    let issues = audit_snapshot(&studio.snapshot(&fixture.project_id).unwrap());
    // 一个对象不管有几处用到，都只算一个问题。
    assert_eq!(actionable_count(&issues), 2);
    let deleted = &issues[1];
    assert_eq!(deleted.title, "「罗恩」已经删除，还有地方用到");
    assert!(deleted.detail.contains("「矿脉失窃」的参与者"));
    assert!(deleted.detail.contains("「艾琳」的关系“师徒”"));

    let deleted = studio.deleted_objects(&fixture.project_id).unwrap();
    assert_eq!(deleted[0].title, "罗恩");
    studio.restore_object(&deleted[0].entity).unwrap();
    let issues = audit_snapshot(&studio.snapshot(&fixture.project_id).unwrap());
    assert_eq!(actionable_count(&issues), 1);
}

#[test]
fn archive_file_round_trips_participants_and_changes() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok(String::new())));
    let studio = &fixture.studio;
    let path = fixture.dir.path().join("export.json");
    studio.export_project(&fixture.project_id, &path).unwrap();

    let imported = studio.import_project(&path).unwrap();

    let original = studio.snapshot(&fixture.project_id).unwrap();
    let copy = studio.snapshot(&imported.id).unwrap();
    assert_eq!(imported.name, "北境纪事 副本");
    assert_eq!(copy.participants.len(), original.participants.len());
    assert_eq!(copy.changes.len(), original.changes.len());
    assert_eq!(copy.relations.len(), original.relations.len());
    assert_eq!(
        actionable_count(&audit_snapshot(&copy)),
        1,
        "重映射后不应出现悬空引用"
    );
}

#[test]
fn archive_import_accepts_version_two_and_rolls_back_on_failure() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok(String::new())));
    let studio = &fixture.studio;
    let path = fixture.dir.path().join("export.json");
    studio.export_project(&fixture.project_id, &path).unwrap();
    let mut archive: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let object = archive.as_object_mut().unwrap();
    object.remove("participants");
    object.remove("changes");
    let ids = ["characters", "events"].map(|list| object[list][0]["id"].clone());
    object.insert(
        "traitDeltas".into(),
        serde_json::json!([{
            "characterId": ids[0], "sourceEventId": ids[1],
            "traitName": "责任感", "delta": 0.3, "reason": "独自承担追责。"
        }]),
    );
    object.insert("version".into(), 2.into());
    std::fs::write(&path, archive.to_string()).unwrap();
    let imported = studio.import_project(&path).unwrap();
    let changes = studio.snapshot(&imported.id).unwrap().changes;
    assert_eq!(changes[0].key, "责任感");
    assert_eq!(changes[0].note, "独自承担追责，原数值 +0.3");
    let project_count = studio.projects().unwrap().len();

    archive["version"] = 99.into();
    std::fs::write(&path, archive.to_string()).unwrap();
    assert!(studio.import_project(&path).unwrap_err().contains("99"));
    std::fs::write(&path, "{}").unwrap();
    assert!(studio.import_project(&path).is_err());
    assert_eq!(studio.projects().unwrap().len(), project_count);
}

#[test]
fn saving_an_event_keeps_its_participants() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok(String::new())));
    let studio = &fixture.studio;
    let snapshot = studio.snapshot(&fixture.project_id).unwrap();
    let event = snapshot.events[0].clone();
    let participants: Vec<_> = snapshot
        .participants
        .iter()
        .filter(|participant| participant.event_id == event.id)
        .map(|participant| EventParticipantDraft {
            entity_type: participant.entity_type.clone(),
            entity_id: participant.entity_id.clone(),
            role: participant.role.clone(),
        })
        .collect();
    assert_eq!(participants.len(), 2);

    let draft = ameya_core::domain::event::EventDraft {
        project_id: event.project_id,
        title: "  ".into(),
        description: event.description,
        time_label: event.time_label,
        sort_key: event.sort_key,
        undated: false,
        start_label: event.start_label,
        end_label: event.end_label,
        location: event.location,
        importance: event.importance,
        outcome: event.outcome,
        tags: event.tags,
    };
    assert_eq!(
        studio
            .save_event(Some(&event.id), draft.clone(), participants.clone(), &[])
            .unwrap_err(),
        "请填写标题"
    );
    let draft = ameya_core::domain::event::EventDraft {
        title: "改名".into(),
        ..draft
    };
    studio
        .save_event(Some(&event.id), draft, participants, &[])
        .unwrap();
    let after = studio.snapshot(&fixture.project_id).unwrap();
    assert_eq!(after.participants.len(), snapshot.participants.len());
}

#[test]
fn provider_settings_replace_retired_command_templates() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok(String::new())));
    let studio = &fixture.studio;
    let draft = |kind, template: &str| AiProviderSettingsDraft {
        kind,
        base_url: None,
        api_key: None,
        clear_api_key: false,
        chat_model: None,
        embedding_model: None,
        command_template: Some(template.into()),
        enabled: true,
    };
    studio
        .save_provider_settings(draft(
            AiProviderKind::ClaudeCli,
            r#"claude -p "{prompt}" --output-format json --cwd "{workspace}" --max-turns {max_turns}"#,
        ))
        .unwrap();
    studio
        .save_provider_settings(draft(AiProviderKind::CodexCli, "my-codex -"))
        .unwrap();

    let template = |kind| {
        studio
            .provider_settings()
            .unwrap()
            .into_iter()
            .find(|provider| provider.kind == kind)
            .unwrap()
            .command_template
            .unwrap()
    };
    assert_eq!(template(AiProviderKind::ClaudeCli), CLAUDE_COMMAND_TEMPLATE);
    assert_eq!(template(AiProviderKind::CodexCli), "my-codex -");
    assert!(!CODEX_COMMAND_TEMPLATE.contains("--ask-for-approval"));
}

#[test]
fn preferences_and_archived_projects_round_trip() {
    let fixture = fixture(FakeGateway::new(|_, _| Ok(String::new())));
    let studio = &fixture.studio;
    assert_eq!(studio.preferences(), Preferences::default());
    let preferences = Preferences {
        theme: ThemePreference::Dark,
        last_project_id: Some(fixture.project_id.clone()),
        recent: vec![EntityRef {
            entity_type: "character".into(),
            entity_id: "c1".into(),
        }],
    };
    studio.save_preferences(&preferences).unwrap();
    assert_eq!(studio.preferences(), preferences);

    studio.archive_project(&fixture.project_id).unwrap();
    assert!(studio.projects().unwrap().is_empty());
    assert_eq!(studio.archived_projects().unwrap().len(), 1);
    studio.unarchive_project(&fixture.project_id).unwrap();
    assert_eq!(studio.projects().unwrap().len(), 1);
}

// ---- 章节 ----

/// 从提示词里找到这条资料的编号，照要求的格式写出一处矛盾。
fn conflict(prompt: &str, quote: &str, title: &str, basis: &str) -> String {
    let source = prompt
        .lines()
        .find(|line| line.starts_with('[') && line.ends_with(&format!("] {title}")))
        .and_then(|line| line[1..].split(']').next())
        .unwrap_or("0");
    format!(
        r#"{{"kind":"conflict","quote":"{quote}","note":"与资料不符","source":{source},"basis":"{basis}"}}"#
    )
}

const ROLL_CALL: &str = "罗恩站在队伍前面，照常点名发令";
const HARBOR: &str = "三艘粮船刚刚靠岸";
const FROZEN: &str = "银港每年冬季封冻三个月，期间没有海运。";

/// 两处真的矛盾、一条新设定，另有三条捏造的结果。
fn reviewer(prompt: &str) -> String {
    let answers = [
        conflict(prompt, ROLL_CALL, "罗恩", "此时：被停职。"),
        conflict(prompt, HARBOR, "银港 冬季状态 封冻三个月", FROZEN),
        r#"{"kind":"new","quote":"在灰鸦驿站换了马","type":"地点","name":"灰鸦驿站"}"#.into(),
        conflict(prompt, ROLL_CALL, "罗恩", "罗恩已经死去。"),
        conflict(prompt, "罗恩拔出了剑", "罗恩", "此时：被停职。"),
        format!(
            r#"{{"kind":"conflict","quote":"{HARBOR}","note":"无据","source":99,"basis":"封冻"}}"#
        ),
    ];
    format!("```json\n[{}]\n```", answers.join(","))
}

fn check(fixture: &Fixture, chapter: &str) -> ameya_core::services::jobs::AiJob {
    let input = JobInput::ChapterCheck {
        chapter: chapter.into(),
        title: "第一章".into(),
    };
    let job = fixture
        .studio
        .submit_job(&fixture.project_id, AiProviderKind::ClaudeCli, input)
        .unwrap();
    fixture.studio.run_job(&job.id).unwrap()
}

fn first(fixture: &Fixture) -> ChapterReview {
    fixture
        .studio
        .chapters(&fixture.project_id)
        .unwrap()
        .remove(0)
}

#[test]
fn a_check_marks_planted_conflicts_and_drops_invented_grounds() {
    let fixture = fixture(FakeGateway::new(|prompt, _| Ok(reviewer(prompt))));
    let chapter = first(&fixture);
    assert_eq!(chapter.state, ChapterState::Unchecked);
    let scope = fixture.studio.chapter_scope(&chapter.chapter.id).unwrap();
    assert_eq!(scope.chars, chapter.chapter.body.chars().count());

    let job = check(&fixture, &chapter.chapter.id);

    assert_eq!(job.output_text, "发现 2 处矛盾，1 条新设定等待确认");
    assert_eq!(job.references.len(), scope.sources);
    let prompt = fixture.gateway.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("代理指挥"));
    assert!(!prompt.contains("在银港"), "这一章之后的变化不能发出去");
    let review = first(&fixture);
    assert_eq!(review.state, ChapterState::Checked);
    let found: Vec<_> = review
        .findings
        .iter()
        .map(|finding| (finding.quote.as_str(), finding.basis.as_str()))
        .collect();
    assert_eq!(found, [(ROLL_CALL, "此时：被停职。"), (HARBOR, FROZEN)]);
    let logs = fixture.studio.job_logs(&job.id).unwrap();
    assert!(logs.iter().any(|log| log.message.contains("丢弃 3 条")));
    let proposals = fixture.studio.proposals(&fixture.project_id).unwrap();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].source, "章节「第一章 封港之前」");
    assert_eq!(proposals[0].content.name, "灰鸦驿站");
}

#[test]
fn settled_findings_follow_the_text_through_a_replacement_and_a_new_check() {
    let fixture = fixture(FakeGateway::new(|prompt, _| Ok(reviewer(prompt))));
    let studio = &fixture.studio;
    let id = first(&fixture).chapter.id;
    check(&fixture, &id);
    let findings = first(&fixture).findings;
    assert!(studio
        .settle_finding(&findings[0].id, Resolution::Kept, " ")
        .is_err());
    studio
        .settle_finding(&findings[0].id, Resolution::Kept, "他在违抗命令")
        .unwrap();
    studio
        .settle_finding(&findings[1].id, Resolution::Setting, "")
        .unwrap();

    let body = first(&fixture).chapter.body;
    let old = studio
        .replace_chapter(
            &id,
            ImportSource::Text(body.replace(HARBOR, "码头空无一人")),
        )
        .unwrap();
    let review = first(&fixture);
    assert_eq!(old, body);
    assert_eq!(review.state, ChapterState::TextChanged);
    assert!(review.holds(&review.findings[0]));
    assert!(!review.holds(&review.findings[1]), "已不在正文中");
    assert_eq!(review.open().count(), 0);

    studio.set_chapter_body(&id, old).unwrap();
    assert_eq!(first(&fixture).state, ChapterState::Checked);
    check(&fixture, &id);
    let review = first(&fixture);
    assert_eq!(review.findings.len(), 2);
    assert_eq!(review.findings[0].reason, "他在违抗命令");
    assert_eq!(
        review.findings[1].resolution,
        Resolution::Open,
        "设定没有改，仍然要提醒"
    );
    assert_eq!(studio.proposals(&fixture.project_id).unwrap().len(), 1);
}

#[test]
fn changing_a_source_marks_the_chapter_as_outdated() {
    let fixture = fixture(FakeGateway::new(|prompt, _| Ok(reviewer(prompt))));
    let studio = &fixture.studio;
    let id = first(&fixture).chapter.id;
    check(&fixture, &id);
    let library = studio.snapshot(&fixture.project_id).unwrap();
    let ron = library
        .characters
        .iter()
        .find(|character| character.name == "罗恩")
        .unwrap()
        .clone();
    let draft = CharacterDraft {
        project_id: ron.project_id,
        name: ron.name,
        aliases: ron.aliases,
        summary: ron.summary,
        appearance: ron.appearance,
        goals: "重新掌管城墙".into(),
        motivations: ron.motivations,
        fears: ron.fears,
        voice: ron.voice,
        faction: ron.faction,
        tags: ron.tags,
    };
    studio.save_character(Some(&ron.id), draft, &[]).unwrap();
    assert_eq!(
        first(&fixture).state,
        ChapterState::SettingChanged(vec!["罗恩".into()])
    );
}

#[test]
fn a_failed_part_keeps_the_rest_and_says_what_was_missed() {
    let fixture = fixture(FakeGateway::new(|prompt, _| {
        if prompt.contains("第二段开头") {
            Err("连接中断".into())
        } else {
            Ok(reviewer(prompt))
        }
    }));
    let studio = &fixture.studio;
    let text = format!(
        "{ROLL_CALL}。\n{}\n第二段开头{}",
        "雪".repeat(1900),
        "风".repeat(1500)
    );
    let ids = studio
        .add_chapters(&fixture.project_id, ImportSource::Text(text))
        .unwrap();
    let job = check(&fixture, &ids[0]);

    assert_eq!(job.status, "succeeded");
    assert_eq!(job.output_text, "发现 1 处矛盾，有 1 段没有检查");
    let review = studio.chapters(&fixture.project_id).unwrap().pop().unwrap();
    assert_eq!(review.chapter.title, "第 2 章");
    let theft = first(&fixture).chapter.event_id;
    assert_eq!(review.chapter.event_id, theft, "沿用上一章的时间");
    assert_eq!(review.chapter.check.unwrap().missed.len(), 1);
}

#[test]
fn chapters_split_move_and_travel_with_the_archive() {
    let source = fixture(FakeGateway::new(|prompt, _| Ok(reviewer(prompt))));
    let studio = &source.studio;
    let id = first(&source).chapter.id;
    check(&source, &id);
    let added = studio
        .add_chapters(
            &source.project_id,
            ImportSource::Text("第二章 码头\n风停了。\n第三章 账册\n天亮了。".into()),
        )
        .unwrap();
    studio.arrange_chapter(&added[1], Some(&id)).unwrap();
    studio.delete_chapter(&added[0]).unwrap();
    let titles = |project: &str| -> Vec<_> {
        studio
            .chapters(project)
            .unwrap()
            .into_iter()
            .map(|review| review.chapter.title)
            .collect()
    };
    assert_eq!(
        titles(&source.project_id),
        ["第三章 账册", "第一章 封港之前"]
    );
    studio.restore_chapter(&added[0]).unwrap();
    assert_eq!(titles(&source.project_id).len(), 3);

    let path = source.dir.path().join("archive.json");
    studio.export_project(&source.project_id, &path).unwrap();
    let copy = studio.import_project(&path).unwrap();
    let copied = studio.chapters(&copy.id).unwrap().remove(1);
    assert_eq!(copied.chapter.title, "第一章 封港之前");
    assert_eq!(copied.state, ChapterState::Checked, "搬走后不必重新检查");
    assert_eq!(copied.findings.len(), 2);
    let copied_ids = studio.snapshot(&copy.id).unwrap();
    assert!(copied_ids
        .characters
        .iter()
        .any(|character| character.id == copied.findings[0].entity.entity_id));
}
