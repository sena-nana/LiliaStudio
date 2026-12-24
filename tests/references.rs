use std::sync::Arc;

use ameya_core::{
    ai::settings::SecretStore,
    domain::{
        axiom::AxiomDraft,
        character::CharacterDraft,
        entry::{Entry, EntryDraft},
        entry_rich_text::{entry_rich_text_to_plain_text, mention_node},
        object_ref::FieldLink,
        project::ProjectDraft,
        relation::EntityRef,
    },
    services::audit::{audit_snapshot, Remedy},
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
    let project = studio
        .save_project(
            None,
            ProjectDraft {
                name: "雾港".into(),
                description: String::new(),
            },
        )
        .unwrap()
        .id;
    Fixture {
        studio,
        project,
        dir,
    }
}

fn character(name: &str, project: &str) -> CharacterDraft {
    CharacterDraft {
        project_id: project.into(),
        name: name.into(),
        aliases: vec![],
        summary: String::new(),
        appearance: String::new(),
        goals: "目标".into(),
        motivations: String::new(),
        fears: String::new(),
        voice: String::new(),
        faction: String::new(),
        tags: vec![],
    }
}

impl Fixture {
    fn character(&self, id: Option<&str>, name: &str) -> EntityRef {
        let saved = self
            .studio
            .save_character(id, character(name, &self.project), &[])
            .unwrap();
        EntityRef {
            entity_type: "character".into(),
            entity_id: saved.id,
        }
    }

    fn mentioning(&self, target: &EntityRef, label: &str) -> Entry {
        let body = serde_json::json!({"type": "doc", "content": [{
            "type": "paragraph",
            "content": [mention_node(target, label), {"type": "text", "text": "守着灯塔。"}]
        }]});
        self.studio
            .save_entry(
                None,
                EntryDraft {
                    project_id: self.project.clone(),
                    entry_type: "地点".into(),
                    title: "灯塔".into(),
                    summary: String::new(),
                    body: body.to_string(),
                    tags: vec![],
                    status: "draft".into(),
                },
            )
            .unwrap()
    }

    fn text(&self, project: &str) -> String {
        entry_rich_text_to_plain_text(&self.studio.snapshot(project).unwrap().entries[0].body)
    }
}

#[test]
fn renaming_an_object_updates_every_mention() {
    let bench = fixture();
    let erin = bench.character(None, "艾琳");
    let entry = bench.mentioning(&erin, "旧名");

    // 返回值和存储都用对象的当前名称。
    assert_eq!(entry_rich_text_to_plain_text(&entry.body), "艾琳守着灯塔。");
    let references = bench.studio.snapshot(&bench.project).unwrap().references;
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].target, erin);
    assert_eq!(references[0].source.entity_id, entry.id);

    bench.character(Some(&erin.entity_id), "艾琳娜");
    assert_eq!(bench.text(&bench.project), "艾琳娜守着灯塔。");
}

#[test]
fn removing_a_mention_removes_the_reference() {
    let bench = fixture();
    let erin = bench.character(None, "艾琳");
    let entry = bench.mentioning(&erin, "艾琳");
    bench
        .studio
        .save_entry(
            Some(&entry.id),
            EntryDraft {
                project_id: bench.project.clone(),
                entry_type: entry.entry_type,
                title: entry.title,
                summary: String::new(),
                body: "空无一人".into(),
                tags: vec![],
                status: entry.status,
            },
        )
        .unwrap();
    assert!(bench
        .studio
        .snapshot(&bench.project)
        .unwrap()
        .references
        .is_empty());
}

#[test]
fn mentions_of_deleted_objects_keep_their_name_and_are_reported() {
    let bench = fixture();
    let erin = bench.character(None, "艾琳");
    bench.mentioning(&erin, "艾琳");
    let reported = || {
        audit_snapshot(&bench.studio.snapshot(&bench.project).unwrap())
            .iter()
            .any(|issue| issue.key.starts_with("deleted:"))
    };
    assert!(!reported());

    bench.studio.delete_object(&erin).unwrap();
    assert_eq!(bench.text(&bench.project), "艾琳守着灯塔。");
    assert!(reported());

    bench.studio.restore_object(&erin).unwrap();
    assert!(!reported());
}

#[test]
fn archives_carry_mentions_to_the_new_objects() {
    let bench = fixture();
    let erin = bench.character(None, "艾琳");
    bench.character(None, "罗恩");
    bench.mentioning(&erin, "艾琳");
    let path = bench.dir.path().join("project.json");

    let import = || {
        bench.studio.export_project(&bench.project, &path).unwrap();
        let project = bench.studio.import_project(&path).unwrap().id;
        bench.studio.snapshot(&project).unwrap()
    };
    let copy = import();
    let copied = copy
        .characters
        .iter()
        .find(|item| item.name == "艾琳")
        .unwrap();
    assert_eq!(copy.references.len(), 1);
    assert_eq!(copy.references[0].target.entity_id, copied.id);
    assert_ne!(copied.id, erin.entity_id);

    // 归档不含已删除的对象，引用退回普通文字。
    bench.studio.delete_object(&erin).unwrap();
    let copy = import();
    assert!(copy.references.is_empty());
    assert_eq!(bench.text(&copy.project_id), "艾琳守着灯塔。");
    assert!(copy.characters.iter().any(|item| item.name == "罗恩"));
}

fn rule(project: &str) -> AxiomDraft {
    AxiomDraft {
        project_id: project.into(),
        subject: "老灯塔".into(),
        predicate: "惧怕".into(),
        object: "海雾".into(),
        scope_time: String::new(),
        scope_location: String::new(),
        span: Default::default(),
        certainty: 1.0,
        source_entity_type: None,
        source_entity_id: None,
        natural_language: String::new(),
        tags: vec![],
    }
}

#[test]
fn matching_field_text_is_suggested_and_follows_renames_once_linked() {
    let bench = fixture();
    let mut draft = character("罗恩", &bench.project);
    draft.aliases = vec!["老灯塔".into()];
    let ron = bench.studio.save_character(None, draft, &[]).unwrap().id;
    bench
        .studio
        .save_axiom(None, rule(&bench.project), &[])
        .unwrap();
    let suggested = || -> Vec<_> {
        audit_snapshot(&bench.studio.snapshot(&bench.project).unwrap())
            .into_iter()
            .filter_map(|issue| match issue.remedy {
                Remedy::Link(link) => Some(link),
                _ => None,
            })
            .collect()
    };
    let links = suggested();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].field, "subject");
    assert_eq!(links[0].target.entity_id, ron);

    bench.studio.link_fields(&bench.project, &links).unwrap();
    assert!(suggested().is_empty());
    bench.character(Some(&ron), "罗恩爵士");
    let snapshot = bench.studio.snapshot(&bench.project).unwrap();
    assert_eq!(snapshot.axioms[0].subject, "罗恩爵士");

    // 归档带着字段引用，指向新项目里的对象。
    let path = bench.dir.path().join("links.json");
    bench.studio.export_project(&bench.project, &path).unwrap();
    let copy = bench.studio.import_project(&path).unwrap().id;
    let copy = bench.studio.snapshot(&copy).unwrap();
    assert_eq!(copy.references.len(), 1);
    assert_eq!(copy.references[0].target.entity_id, copy.characters[0].id);
    assert_ne!(copy.characters[0].id, ron);

    // 保存时没有列出的字段只剩文字。
    bench
        .studio
        .save_axiom(Some(&snapshot.axioms[0].id), rule(&bench.project), &[])
        .unwrap();
    let snapshot = bench.studio.snapshot(&bench.project).unwrap();
    assert!(snapshot.references.is_empty());
    assert_eq!(snapshot.axioms[0].subject, "老灯塔");
}

#[test]
fn ambiguous_names_and_wrong_kinds_are_not_linked() {
    let bench = fixture();
    bench.character(None, "老灯塔");
    let other = bench.character(None, "老灯塔");
    let saved = bench
        .studio
        .save_axiom(None, rule(&bench.project), &[])
        .unwrap();
    let issues = audit_snapshot(&bench.studio.snapshot(&bench.project).unwrap());
    assert!(issues
        .iter()
        .all(|issue| !matches!(issue.remedy, Remedy::Link(_))));

    let link = |field: &str| FieldLink {
        field: field.into(),
        target: other.clone(),
    };
    let save = |field| {
        bench
            .studio
            .save_axiom(Some(&saved.id), rule(&bench.project), &[link(field)])
    };
    assert!(save("scope_location").is_err());
    save("subject").unwrap();
    bench.studio.delete_object(&other).unwrap();
    let issues = audit_snapshot(&bench.studio.snapshot(&bench.project).unwrap());
    assert!(issues
        .iter()
        .any(|issue| issue.detail.contains("「老灯塔」的主语")));
}

#[test]
fn every_kind_of_long_text_can_mention_objects() {
    let bench = fixture();
    let erin = bench.character(None, "艾琳");
    let text = serde_json::json!({"type": "doc", "content": [{
        "type": "paragraph",
        "content": [{"type": "text", "text": "教过"}, mention_node(&erin, "艾琳")]
    }]})
    .to_string();
    let mut ron = character("罗恩", &bench.project);
    ron.summary = text.clone();
    bench.studio.save_character(None, ron, &[]).unwrap();
    bench
        .studio
        .save_axiom(
            None,
            AxiomDraft {
                project_id: bench.project.clone(),
                subject: "守夜人".into(),
                predicate: String::new(),
                object: String::new(),
                scope_time: String::new(),
                scope_location: String::new(),
                span: Default::default(),
                certainty: 1.0,
                source_entity_type: None,
                source_entity_id: None,
                natural_language: text,
                tags: vec![],
            },
            &[],
        )
        .unwrap();
    bench.character(Some(&erin.entity_id), "艾琳娜");

    let path = bench.dir.path().join("归档.json");
    bench.studio.export_project(&bench.project, &path).unwrap();
    let copy = bench.studio.import_project(&path).unwrap();
    for project in [&bench.project, &copy.id] {
        let library = bench.studio.snapshot(project).unwrap();
        let ron = library.characters.iter().find(|item| item.name == "罗恩");
        let erin = library.characters.iter().find(|item| item.name == "艾琳娜");
        for document in [&ron.unwrap().summary, &library.axioms[0].natural_language] {
            assert_eq!(entry_rich_text_to_plain_text(document), "教过艾琳娜");
        }
        assert_eq!(library.references.len(), 2);
        assert!(library
            .references
            .iter()
            .all(|item| item.target.entity_id == erin.unwrap().id));
    }
}
