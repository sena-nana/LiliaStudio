use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use ameya_core::{
    ai::{
        gateway::{AiGateway, Embeddings},
        openai_compatible::ChatMessage,
        settings::{AiProviderKind, SecretStore},
    },
    domain::{
        character::CharacterDraft,
        proposal::{Proposal, ProposalContent},
    },
    services::{
        extraction::extraction_chars,
        jobs::JobInput,
        proposals::{proposal_notes, ImportReport, KnownObjects, ProposalNote},
    },
    studio::{ImportSource, Studio},
};

type Answer = Box<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

struct Gateway(Answer);

impl AiGateway for Gateway {
    fn chat(
        &self,
        _: AiProviderKind,
        messages: Vec<ChatMessage>,
        _: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        (self.0)(&messages[1].content)
    }

    fn embed(&self, _: Vec<String>) -> Result<Embeddings, String> {
        Err("未配置".into())
    }

    fn embedding_model(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
}

#[derive(Default)]
struct Secrets(Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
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
    studio: Studio,
    project: String,
    dir: tempfile::TempDir,
}

/// 示例项目已有角色塞拉、罗恩和艾琳。
fn fixture(answer: impl Fn(&str) -> Result<String, String> + Send + Sync + 'static) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let studio = Studio::open_with_gateway(
        dir.path().join("data"),
        dir.path().join("config"),
        Arc::new(Secrets::default()),
        Arc::new(Gateway(Box::new(answer))),
    )
    .unwrap();
    let project = studio.create_sample_project().unwrap().id;
    Fixture {
        studio,
        project,
        dir,
    }
}

impl Fixture {
    fn offline() -> Self {
        fixture(|_| Err("没有启用".into()))
    }

    fn import(&self, source: ImportSource) -> Result<ImportReport, String> {
        self.studio.import_settings(Some(&self.project), source)
    }

    fn paste(&self, text: &str) {
        self.import(ImportSource::Text(text.into())).unwrap();
    }

    fn proposals(&self) -> Vec<Proposal> {
        self.studio.proposals(&self.project).unwrap()
    }

    fn named(&self, name: &str) -> Proposal {
        self.proposals()
            .into_iter()
            .find(|proposal| proposal.content.name == name)
            .unwrap()
    }

    fn note(&self, name: &str) -> Option<ProposalNote> {
        let library = self.studio.snapshot(&self.project).unwrap();
        proposal_notes(&library, &self.proposals()).remove(&self.named(name).id)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn selected(&self) -> Vec<String> {
        self.proposals()
            .into_iter()
            .filter(|proposal| proposal.content.selected)
            .map(|proposal| proposal.id)
            .collect()
    }

    fn extract(&self) -> ameya_core::services::jobs::AiJob {
        let input = JobInput::ImportExtract {
            source: "旧设定".into(),
            proposals: self.proposals().into_iter().map(|item| item.id).collect(),
        };
        let job = self
            .studio
            .submit_job(&self.project, AiProviderKind::ClaudeCli, input)
            .unwrap();
        self.studio.run_job(&job.id).unwrap()
    }
}

#[test]
fn importing_adds_nothing_until_accepted_and_undoes_as_a_whole() {
    let fixture = Fixture::offline();
    let studio = &fixture.studio;
    let before = studio.snapshot(&fixture.project).unwrap();
    let path = fixture.write(
        "旧设定.md",
        "# 人物\n## 塞拉\n左手有烧伤。\n## 维恩\n别名：渡鸦\n\n情报贩子。\n# 事件\n## 大火\n时间：213 年冬\n\n仓库烧毁。\n",
    );
    let report = fixture.import(ImportSource::Files(vec![path])).unwrap();
    assert_eq!((report.added, report.repeated), (3, 0));
    assert_eq!(studio.snapshot(&fixture.project).unwrap(), before);
    assert_eq!(
        fixture.note("塞拉"),
        Some(ProposalNote::Merge("塞拉".into()))
    );

    let undo = studio.accept_proposals(&fixture.selected()).unwrap();
    assert_eq!((undo.created.len(), undo.merged.len()), (2, 1));
    let after = studio.snapshot(&fixture.project).unwrap();
    let character = |name: &str| {
        let found = after.characters.iter().find(|item| item.name == name);
        found.unwrap().clone()
    };
    assert!(character("塞拉").summary.contains("左手有烧伤"));
    assert_eq!(character("维恩").aliases, ["渡鸦"]);
    let fire = after.events.iter().find(|item| item.title == "大火");
    assert_eq!(fire.unwrap().sort_key, 213);
    assert!(fixture.proposals().is_empty());

    studio.undo_accept(&undo).unwrap();
    let undone = studio.snapshot(&fixture.project).unwrap();
    assert_eq!(undone.entries, before.entries);
    assert_eq!(undone.events, before.events);
    let texts = |characters: &[ameya_core::domain::character::Character]| {
        characters
            .iter()
            .map(|item| (item.id.clone(), item.summary.clone()))
            .collect::<HashMap<_, _>>()
    };
    assert_eq!(texts(&undone.characters), texts(&before.characters));
    assert_eq!(fixture.proposals().len(), 3);
}

#[test]
fn undo_keeps_what_was_written_after_accepting() {
    let fixture = Fixture::offline();
    let studio = &fixture.studio;
    fixture.paste("# 人物\n## 塞拉\n左手有烧伤。");
    let undo = studio.accept_proposals(&fixture.selected()).unwrap();
    let sela = studio.snapshot(&fixture.project).unwrap().characters;
    let sela = sela.into_iter().find(|item| item.name == "塞拉").unwrap();
    studio
        .save_character(
            Some(&sela.id),
            CharacterDraft {
                project_id: sela.project_id,
                name: sela.name,
                aliases: sela.aliases,
                summary: "后来重写的简介".into(),
                appearance: sela.appearance,
                goals: sela.goals,
                motivations: sela.motivations,
                fears: sela.fears,
                voice: String::new(),
                faction: sela.faction,
                tags: sela.tags,
            },
            &[],
        )
        .unwrap();
    studio.undo_accept(&undo).unwrap();
    let after = studio.snapshot(&fixture.project).unwrap().characters;
    let after = after.into_iter().find(|item| item.id == sela.id).unwrap();
    assert!(after.summary.contains("后来重写的简介"));
}

#[test]
fn doubtful_matches_start_unselected() {
    let fixture = Fixture::offline();
    let studio = &fixture.studio;
    fixture.paste("# 人物\n## 老塞拉\n甲\n## 维恩\n乙\n## 维恩\n丙\n# 塞拉\n丁");
    assert_eq!(fixture.selected().len(), 1);
    assert_eq!(
        fixture.note("老塞拉"),
        Some(ProposalNote::Similar("塞拉".into()))
    );
    assert_eq!(
        fixture.note("塞拉"),
        Some(ProposalNote::Similar("塞拉".into()))
    );

    // 改成角色后就是同一个对象，自动改为补充。
    let id = fixture.named("塞拉").id;
    studio.classify_proposal(&id, "character", "").unwrap();
    assert_eq!(
        fixture.note("塞拉"),
        Some(ProposalNote::Merge("塞拉".into()))
    );
    assert_eq!(fixture.selected().len(), 2);

    // 作者选择单独新建时听作者的。
    studio.merge_proposal(&id, None).unwrap();
    let undo = studio.accept_proposals(&[id]).unwrap();
    assert_eq!((undo.created.len(), undo.merged.len()), (1, 0));
}

#[test]
fn the_same_file_is_not_queued_twice() {
    let fixture = Fixture::offline();
    let studio = &fixture.studio;
    let path = fixture.write("设定.txt", "【甲】\n一\n【乙】\n二");
    let files = ImportSource::Files(vec![path.clone()]);
    fixture.import(files.clone()).unwrap();
    assert!(fixture
        .import(files)
        .unwrap_err()
        .contains("已经在待确认里"));
    let error = fixture
        .import(ImportSource::Files(vec![path, fixture.write("图.png", "")]))
        .unwrap_err();
    assert!(error.contains("图.png"), "{error}");
    assert!(fixture.import(ImportSource::Text(" \n".into())).is_err());

    let ids: Vec<_> = fixture
        .proposals()
        .into_iter()
        .map(|item| item.id)
        .collect();
    studio.dismiss_proposals(&ids).unwrap();
    assert!(fixture.proposals().is_empty());
    studio.restore_proposals(&ids).unwrap();
    assert_eq!(fixture.proposals().len(), 2);
}

#[test]
fn recognition_only_uses_what_the_text_says() {
    let fixture = fixture(|prompt| {
        assert!(prompt.contains("[1] 维恩") && !prompt.contains("改过"));
        Ok("好的：\n```json\n[{\"id\":1,\"type\":\"角色\",\"name\":\"维恩\",\"aliases\":[\"渡鸦\",\"编造的名字\"],\"faction\":\"银港商会\",\"time\":null},{\"id\":9,\"type\":\"角色\"},{\"id\":2,\"type\":\"怪物\"}]\n```".into())
    });
    let studio = &fixture.studio;
    fixture.paste("# 维恩\n人称渡鸦，替银港商会打探消息。\n# 灰雾\n海上的雾。\n# 改过\n内容");
    studio
        .classify_proposal(&fixture.named("改过").id, "event", "")
        .unwrap();
    let proposals = fixture.proposals();
    assert_eq!(
        extraction_chars(&proposals),
        "维恩\n人称渡鸦，替银港商会打探消息。灰雾\n海上的雾。"
            .chars()
            .count()
    );

    let job = fixture.extract();
    assert_eq!(job.status, "succeeded");
    assert_eq!(job.output_text, "识别了 1 条，1 条保持原样");
    let vern = fixture.named("维恩").content;
    assert_eq!(vern.entity_type, "character");
    assert_eq!(vern.aliases, ["渡鸦"]);
    assert_eq!(vern.faction, "银港商会");
    assert_eq!(fixture.named("改过").content.entity_type, "event");

    let undo = studio
        .accept_proposals(&[fixture.named("维恩").id])
        .unwrap();
    let after = studio.snapshot(&fixture.project).unwrap().characters;
    let vern = after
        .iter()
        .find(|item| item.id == undo.created[0].entity_id);
    assert_eq!(vern.unwrap().faction, "银港商会");
}

#[test]
fn one_failed_part_keeps_the_others() {
    let fixture = fixture(|prompt| {
        if prompt.contains("灰雾") {
            return Err("连接中断".into());
        }
        Ok("[{\"id\":1,\"type\":\"地点\"}]".into())
    });
    let long = "很长的原文。".repeat(800);
    fixture.paste(&format!(
        "# 北湾\n{long}\n# 南湾\n{long}\n# 灰雾\n海上的雾。"
    ));
    let job = fixture.extract();
    assert_eq!(job.status, "succeeded", "{:?}", job.error_message);
    assert_eq!(fixture.named("北湾").content.entry_type, "地点");
    assert_eq!(fixture.named("灰雾").content.entry_type, "设定");
    let logs = fixture.studio.job_logs(&job.id).unwrap();
    assert!(logs.iter().any(|log| log.message.contains("连接中断")));
}

#[test]
fn a_failure_everywhere_fails_the_job() {
    let fixture = Fixture::offline();
    fixture.paste("# 灰雾\n海上的雾。");
    let job = fixture.extract();
    assert_eq!(job.status, "failed");
    assert_eq!(job.error_message.as_deref(), Some("没有启用"));
}

#[test]
fn importing_without_a_project_creates_one_only_when_something_was_read() {
    let fixture = Fixture::offline();
    let studio = &fixture.studio;
    let count = || studio.projects().unwrap().len();
    let blank = ImportSource::Files(vec![fixture.write("空.md", "")]);
    assert!(studio.import_settings(None, blank).is_err());
    assert_eq!(count(), 1);
    let path = fixture.write("南境设定.md", "# 灰雾\n海上的雾。");
    let report = studio
        .import_settings(None, ImportSource::Files(vec![path]))
        .unwrap();
    assert_eq!(count(), 2);
    let created = studio.projects().unwrap();
    let created = created.iter().find(|item| item.id == report.project_id);
    assert_eq!(created.unwrap().name, "南境设定");
    assert_eq!(studio.proposals(&report.project_id).unwrap().len(), 1);
}

#[test]
fn a_note_is_added_to_a_known_object_or_becomes_a_new_one() {
    let fixture = Fixture::offline();
    let studio = &fixture.studio;
    let note = |name: &str, body: &str, merge| {
        let content = ProposalContent {
            entity_type: "entry".into(),
            entry_type: "地点".into(),
            name: name.into(),
            body: body.into(),
            merge,
            ..ProposalContent::default()
        };
        studio.write_note(&fixture.project, content)
    };
    let before = studio.snapshot(&fixture.project).unwrap();
    assert_eq!(note(" ", "没有名称", None).unwrap_err(), "第一行写名称");

    let created = note("灯塔", "夜里点灯。", None).unwrap();
    let after = studio.snapshot(&fixture.project).unwrap();
    let tower = after.entries.iter().find(|item| item.title == "灯塔");
    assert_eq!(tower.unwrap().entry_type, "地点");
    assert_eq!(created.created.len(), 1);

    // 选的类型不影响补充：内容接到指定的角色后面。
    let known = KnownObjects::new(&after);
    let (erin, name) = known.named("守夜人队长").expect("按别名找到");
    assert_eq!(name, "艾琳");
    let summary = || {
        let characters = studio.snapshot(&fixture.project).unwrap().characters;
        let erin = characters.into_iter().find(|item| item.name == "艾琳");
        erin.unwrap().summary
    };
    let merged = note("守夜人队长", "怕黑。", Some(erin.clone())).unwrap();
    assert!(summary().contains("怕黑。"));
    // 同一段话不会写两遍。
    let again = note("守夜人队长", "怕黑。", Some(erin.clone())).unwrap();
    assert!(again.created.is_empty() && again.merged.is_empty());

    studio.undo_accept(&merged).unwrap();
    studio.undo_accept(&created).unwrap();
    let undone = studio.snapshot(&fixture.project).unwrap();
    assert_eq!(undone.entries.len(), before.entries.len());
    assert!(!summary().contains("怕黑。"));
}
