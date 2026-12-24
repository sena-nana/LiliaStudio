use std::sync::Arc;

use ameya_core::{
    ai::settings::SecretStore,
    domain::{
        axiom::{is_rumor, Axiom, AxiomDraft},
        check_waiver::CheckWaiver,
        object_ref::FieldLink,
        relation::EntityRef,
    },
    services::{
        audit::{actionable_count, audit_snapshot, disputed_rumors, AuditIssue, Remedy},
        batch::BatchChange,
        library::LibraryProjectSnapshot,
    },
    studio::Studio,
};

struct NoSecrets;

impl SecretStore for NoSecrets {
    fn write_secret(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn read_secret(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn delete_secret(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

struct Fixture {
    studio: Studio,
    project: String,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let studio = Studio::open(
        dir.path().join("data"),
        dir.path().join("config"),
        Arc::new(NoSecrets),
    )
    .unwrap();
    let project = studio.create_sample_project().unwrap().id;
    Fixture {
        studio,
        project,
        dir,
    }
}

fn entity(entity_type: &str, id: &str) -> EntityRef {
    EntityRef {
        entity_type: entity_type.into(),
        entity_id: id.into(),
    }
}

fn conflicts(issues: Vec<AuditIssue>) -> Vec<AuditIssue> {
    issues
        .into_iter()
        .filter(|issue| matches!(issue.remedy, Remedy::Trust(_)))
        .collect()
}

impl Fixture {
    fn snapshot(&self) -> LibraryProjectSnapshot {
        self.studio.snapshot(&self.project).unwrap()
    }

    fn issues(&self) -> Vec<AuditIssue> {
        audit_snapshot(&self.snapshot())
    }

    fn rule(&self, object: &str) -> Axiom {
        self.snapshot()
            .axioms
            .into_iter()
            .find(|rule| rule.object == object)
            .unwrap()
    }

    fn save(&self, id: Option<&str>, subject: &str, object: &str, links: &[FieldLink]) -> Axiom {
        let draft = AxiomDraft {
            project_id: self.project.clone(),
            subject: subject.into(),
            predicate: "冬季状态".into(),
            object: object.into(),
            scope_time: String::new(),
            scope_location: String::new(),
            span: Default::default(),
            certainty: 1.0,
            source_entity_type: None,
            source_entity_id: None,
            natural_language: String::new(),
            tags: vec![],
        };
        self.studio.save_axiom(id, draft, links).unwrap()
    }

    fn keep(&self, issue: &AuditIssue, reason: &str) -> Result<(), String> {
        self.studio.keep_issue(
            &self.project,
            CheckWaiver {
                issue_key: issue.key.clone(),
                fingerprint: issue.fingerprint.clone().unwrap(),
                reason: reason.into(),
            },
        )
    }
}

#[test]
fn trusting_one_rule_turns_the_other_into_a_rumor() {
    let bench = fixture();
    let issue = conflicts(bench.issues()).remove(0);
    let Remedy::Trust(verdicts) = &issue.remedy else {
        unreachable!()
    };
    let verdict = verdicts
        .iter()
        .find(|verdict| verdict.claim == "封冻三个月")
        .unwrap();
    let undo = bench
        .studio
        .change_objects(std::slice::from_ref(&verdict.doubted), BatchChange::Doubt)
        .unwrap();
    assert!(conflicts(bench.issues()).is_empty());
    let rumor = bench.rule("全年通航");
    assert!(is_rumor(rumor.certainty));
    assert!(!is_rumor(bench.rule("封冻三个月").certainty));
    assert_eq!(
        disputed_rumors(&bench.snapshot())[&rumor.id],
        "银港 冬季状态 封冻三个月"
    );

    bench.studio.undo_change(&undo).unwrap();
    assert_eq!(bench.rule("全年通航").certainty, 1.0);
    assert_eq!(conflicts(bench.issues()).len(), 1);
}

#[test]
fn subjects_compare_by_reference_before_text() {
    let bench = fixture();
    let link = |id: &str| FieldLink {
        field: "subject".into(),
        target: entity("entry", id),
    };
    let entries = bench.snapshot().entries;
    let id = |title: &str| {
        &entries
            .iter()
            .find(|entry| entry.title == title)
            .unwrap()
            .id
    };
    let (guild, wall) = (id("银港商会"), id("北方城墙"));
    let before = conflicts(bench.issues()).len();

    let first = bench.save(None, "商会", "歇业", &[link(guild)]);
    let second = bench.save(None, "另一处", "营业", &[link(guild)]);
    assert_eq!(conflicts(bench.issues()).len(), before + 1);
    bench.save(Some(&second.id), "银港商会", "营业", &[link(wall)]);
    assert_eq!(conflicts(bench.issues()).len(), before);
    bench.save(Some(&second.id), "银港商会", "营业", &[]);
    assert_eq!(conflicts(bench.issues()).len(), before + 1);
    // 没写完的规则不算说法不同。
    bench.save(Some(&first.id), "银港商会", "", &[]);
    assert_eq!(conflicts(bench.issues()).len(), before);
}

#[test]
fn a_kept_issue_returns_when_its_content_changes() {
    let bench = fixture();
    let issue = conflicts(bench.issues()).remove(0);
    let total = actionable_count(&bench.issues());
    assert!(bench.keep(&issue, "  ").is_err());
    bench.keep(&issue, "账册是伪造的").unwrap();
    let kept = conflicts(bench.issues()).remove(0);
    assert_eq!(kept.kept.as_deref(), Some("账册是伪造的"));
    assert_eq!(actionable_count(&bench.issues()), total - 1);

    // 归档带着保留的决定，对应到新项目里的规则。
    let path = bench.dir.path().join("kept.json");
    bench.studio.export_project(&bench.project, &path).unwrap();
    let copy = bench.studio.import_project(&path).unwrap().id;
    let copied = conflicts(audit_snapshot(&bench.studio.snapshot(&copy).unwrap())).remove(0);
    assert_eq!(copied.kept.as_deref(), Some("账册是伪造的"));
    assert_ne!(copied.key, kept.key);

    // 只加标签不算改动内容。
    let rule = bench.rule("全年通航");
    bench
        .studio
        .change_objects(
            &[entity("axiom", &rule.id)],
            BatchChange::AddTag("账册".into()),
        )
        .unwrap();
    assert!(conflicts(bench.issues())[0].kept.is_some());
    bench.save(Some(&rule.id), "银港", "只通航半年", &[]);
    assert!(conflicts(bench.issues())[0].kept.is_none());

    bench.keep(&conflicts(bench.issues())[0], "改过了").unwrap();
    bench
        .studio
        .unkeep_issue(&bench.project, &issue.key)
        .unwrap();
    assert!(conflicts(bench.issues())[0].kept.is_none());
}

#[test]
fn references_to_a_deleted_object_can_be_dropped_and_brought_back() {
    let bench = fixture();
    let before = bench.snapshot();
    let ids = |snapshot: &LibraryProjectSnapshot| {
        let mut relations: Vec<_> = snapshot
            .relations
            .iter()
            .map(|item| item.id.clone())
            .collect();
        relations.sort();
        let mut references: Vec<_> = snapshot
            .references
            .iter()
            .map(|item| format!("{item:?}"))
            .collect();
        references.sort();
        (relations, references, snapshot.participants.len())
    };
    let deleted = |snapshot: &LibraryProjectSnapshot| {
        audit_snapshot(snapshot)
            .into_iter()
            .filter(|issue| matches!(issue.remedy, Remedy::Deleted { .. }))
            .count()
    };
    let wall = before
        .entries
        .iter()
        .find(|entry| entry.title == "北方城墙")
        .map(|entry| entity("entry", &entry.id))
        .unwrap();
    let ron = before
        .characters
        .iter()
        .find(|character| character.name == "罗恩")
        .map(|character| entity("character", &character.id))
        .unwrap();
    let targets = [wall.clone(), ron];
    for target in &targets {
        bench.studio.delete_object(target).unwrap();
    }
    assert_eq!(deleted(&bench.snapshot()), 2);

    let undo = bench
        .studio
        .change_objects(&targets, BatchChange::Detach)
        .unwrap();
    let detached = bench.snapshot();
    assert_eq!(deleted(&detached), 0);
    assert_eq!(detached.participants.len(), before.participants.len() - 1);
    let theft = |snapshot: &LibraryProjectSnapshot| {
        snapshot
            .events
            .iter()
            .find(|event| event.title == "矿脉失窃")
            .unwrap()
            .clone()
    };
    assert_eq!(theft(&detached).location, "北方城墙", "文字留下");

    bench.studio.undo_change(&undo).unwrap();
    assert_eq!(ids(&bench.snapshot()), ids(&before));
    assert_eq!(deleted(&bench.snapshot()), 2);
}

#[test]
fn objects_of_one_kind_sharing_a_name_are_reported_once() {
    let bench = fixture();
    let snapshot = bench.snapshot();
    let find = |name: &str| {
        let item = snapshot
            .characters
            .iter()
            .find(|item| item.name == name)
            .unwrap();
        entity("character", &item.id)
    };
    let before = actionable_count(&bench.issues());
    let rename = |entity: &EntityRef, name: &str, aliases: &[&str]| {
        let item = bench
            .snapshot()
            .characters
            .into_iter()
            .find(|item| item.id == entity.entity_id)
            .unwrap();
        bench
            .studio
            .save_character(
                Some(&entity.entity_id),
                ameya_core::domain::character::CharacterDraft {
                    project_id: item.project_id,
                    name: name.into(),
                    aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
                    summary: item.summary,
                    appearance: item.appearance,
                    goals: item.goals,
                    motivations: item.motivations,
                    fears: item.fears,
                    voice: String::new(),
                    faction: item.faction,
                    tags: item.tags,
                },
                &[],
            )
            .unwrap();
    };
    // 与自己的别名重复，或与其他类型的对象同名，都不算。
    rename(&find("塞拉"), "北方城墙", &["北方城墙"]);
    assert_eq!(actionable_count(&bench.issues()), before);

    rename(&find("塞拉"), "塞拉", &["老灯塔", "罗恩"]);
    let issues = bench.issues();
    assert_eq!(actionable_count(&issues), before + 1);
    let issue = issues
        .iter()
        .find(|issue| issue.key.starts_with("same-name:"))
        .unwrap();
    assert!(issue.title.starts_with("两个角色都叫"));
    assert!(issue.title.contains("「老灯塔」") && issue.title.contains("「罗恩」"));
    bench.keep(issue, "故意混淆身份").unwrap();
    assert_eq!(actionable_count(&bench.issues()), before);
}
