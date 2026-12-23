use std::sync::Arc;

use ameya_core::{
    ai::settings::SecretStore,
    domain::{
        character::CharacterDraft,
        entry::{Entry, EntryDraft},
        entry_rich_text::{entry_rich_text_to_plain_text, mention_node},
        project::ProjectDraft,
        relation::EntityRef,
    },
    services::audit::audit_snapshot,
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
        faction: String::new(),
        tags: vec![],
    }
}

impl Fixture {
    fn character(&self, id: Option<&str>, name: &str) -> EntityRef {
        let saved = self
            .studio
            .save_character(id, character(name, &self.project))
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
            .any(|issue| issue.key.starts_with("mention:"))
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
