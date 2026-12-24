use std::sync::Arc;

use ameya_core::{
    ai::settings::SecretStore,
    domain::{
        event::{EventDraft, EventParticipantDraft},
        object_ref::FieldLink,
        relation::EntityRef,
    },
    services::{batch::BatchChange, library::LibraryProjectSnapshot},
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
    event: EntityRef,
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
    let event = studio
        .snapshot(&project)
        .unwrap()
        .events
        .into_iter()
        .find(|event| event.title == "矿脉失窃")
        .unwrap();
    Fixture {
        studio,
        project,
        event: EntityRef {
            entity_type: "event".into(),
            entity_id: event.id,
        },
        dir,
    }
}

impl Fixture {
    fn snapshot(&self) -> LibraryProjectSnapshot {
        self.studio.snapshot(&self.project).unwrap()
    }

    fn links(&self) -> Vec<FieldLink> {
        self.snapshot()
            .references
            .into_iter()
            .filter(|link| link.source == self.event)
            .map(|link| FieldLink {
                field: link.field,
                target: link.target,
            })
            .collect()
    }

    fn participants(&self) -> Vec<EventParticipantDraft> {
        self.snapshot()
            .participants
            .into_iter()
            .filter(|item| item.event_id == self.event.entity_id)
            .map(|item| EventParticipantDraft {
                entity_type: item.entity_type,
                entity_id: item.entity_id,
                role: item.role,
            })
            .collect()
    }

    fn draft(&self) -> EventDraft {
        let event = self
            .snapshot()
            .events
            .into_iter()
            .find(|event| event.id == self.event.entity_id)
            .unwrap();
        EventDraft {
            project_id: event.project_id,
            title: event.title,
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
        }
    }

    fn describe(&self, description: &str) {
        let draft = EventDraft {
            description: description.into(),
            ..self.draft()
        };
        self.studio
            .save_event(
                Some(&self.event.entity_id),
                draft,
                self.participants(),
                &self.links(),
            )
            .unwrap();
    }

    fn versions(&self) -> usize {
        self.studio.versions(&self.event).unwrap().len()
    }

    /// 让已有版本看起来是很久以前的，之后的修改不再合并进去。
    fn pass_time(&self) {
        rusqlite::Connection::open(self.dir.path().join("data/ameya.db"))
            .unwrap()
            .execute(
                "UPDATE object_versions SET created_at = '2020-01-01T00:00:00Z'",
                [],
            )
            .unwrap();
    }
}

#[test]
fn restoring_brings_back_fields_participants_and_links() {
    let bench = fixture();
    let (before, participants, links) = (bench.draft(), bench.participants(), bench.links());
    assert_eq!((participants.len(), links.len()), (2, 1));
    assert_eq!(bench.versions(), 0);

    let changed = EventDraft {
        location: "别处".into(),
        description: "改写".into(),
        ..before.clone()
    };
    bench
        .studio
        .save_event(Some(&bench.event.entity_id), changed, vec![], &[])
        .unwrap();
    assert!(bench.links().is_empty());

    let versions = bench.studio.versions(&bench.event).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].changed, ["地点", "参与者", "经过", "引用"]);
    assert!(versions[0].differs.is_empty());
    assert!(versions[1]
        .differs
        .iter()
        .any(|(label, text)| *label == "参与者" && text.contains("艾琳（调查者）")));

    bench.studio.restore_version(&versions[1].id).unwrap();
    assert_eq!(bench.draft(), before);
    assert_eq!(bench.participants(), participants);
    assert_eq!(bench.links(), links);
    let versions = bench.studio.versions(&bench.event).unwrap();
    assert_eq!(versions.len(), 3);
    assert!(versions[0].restored);
}

#[test]
fn quick_edits_merge_but_large_deletions_do_not() {
    let bench = fixture();
    bench.describe("第一稿");
    bench.describe("第二稿");
    assert_eq!(bench.versions(), 2);
    bench.describe("第二稿");
    assert_eq!(bench.versions(), 2);

    let long = "很长的经过。".repeat(200);
    bench.describe(&long);
    assert_eq!(bench.versions(), 2);
    bench.describe("误删");
    let versions = bench.studio.versions(&bench.event).unwrap();
    assert_eq!(versions.len(), 3);
    assert_eq!(versions[1].differs, [("经过", long)]);

    bench.pass_time();
    bench.describe("隔天再写");
    assert_eq!(bench.versions(), 4);
}

#[test]
fn old_versions_are_trimmed() {
    let bench = fixture();
    for round in 0..105 {
        bench.describe(&format!("第 {round} 稿"));
        bench.pass_time();
    }
    assert_eq!(bench.versions(), 100);
}

#[test]
fn daily_backups_are_kept_for_a_week_and_can_be_restored() {
    let bench = fixture();
    let data = bench.dir.path().join("data");
    let folder = data.join("backups");
    assert!(bench.studio.backups().unwrap().is_empty());
    std::fs::create_dir_all(&folder).unwrap();
    for day in 1..=8 {
        std::fs::write(folder.join(format!("2020-01-0{day}.db")), "").unwrap();
    }

    let reopen = || {
        Studio::open(
            data.clone(),
            bench.dir.path().join("config"),
            Arc::new(NoSecrets),
        )
        .unwrap()
    };
    let studio = reopen();
    let backups = studio.backups().unwrap();
    assert_eq!(backups.len(), 7);
    assert_eq!(backups[6].name, "2020-01-03");
    let today = backups[0].name.clone();

    bench.describe("备份之后才写的");
    // 同一天再次打开不覆盖早先的备份。
    drop(reopen());
    studio.restore_backup(&today).unwrap();
    let described = |studio: &Studio| {
        studio
            .snapshot(&bench.project)
            .unwrap()
            .events
            .iter()
            .any(|event| event.description == "备份之后才写的")
    };
    assert!(!described(&studio));

    let before = studio.backups().unwrap().pop().unwrap();
    assert!(before.before_restore);
    studio.restore_backup(&before.name).unwrap();
    assert!(described(&studio));
    assert!(studio.restore_backup("../data/ameya").is_err());
}

#[test]
fn a_batch_change_is_undone_without_losing_later_edits() {
    let fixture = fixture();
    let entries = fixture.snapshot().entries;
    let entity = |id: &str| EntityRef {
        entity_type: "entry".into(),
        entity_id: id.into(),
    };
    let mut picked: Vec<_> = entries.iter().map(|entry| entity(&entry.id)).collect();
    picked.push(fixture.event.clone());
    let already = entries[0].tags[0].clone();

    let tagged = fixture
        .studio
        .change_objects(&picked, BatchChange::AddTag(format!(" {already} ")))
        .unwrap();
    assert!(tagged.len() < picked.len(), "已有标签的对象不算改动");
    let links = fixture.links();
    assert!(!links.is_empty());
    fixture.describe("批量之后又写了一段");
    fixture.studio.undo_change(&tagged).unwrap();
    let after = fixture.snapshot();
    for entry in &entries {
        let now = after.entries.iter().find(|item| item.id == entry.id);
        assert_eq!(now.unwrap().tags, entry.tags);
    }
    assert!(!fixture.draft().tags.contains(&already));
    assert_eq!(fixture.draft().description, "批量之后又写了一段");
    assert_eq!(fixture.links(), links);

    let retyped = fixture
        .studio
        .change_objects(&picked, BatchChange::SetEntryType("遗迹".into()))
        .unwrap();
    assert_eq!(retyped.len(), entries.len());
    assert!(fixture
        .snapshot()
        .entries
        .iter()
        .all(|entry| entry.entry_type == "遗迹"));
    fixture.studio.undo_change(&retyped).unwrap();
    for entry in &entries {
        let after = fixture.snapshot().entries;
        let now = after.iter().find(|item| item.id == entry.id).unwrap();
        assert_eq!(now.entry_type, entry.entry_type);
    }

    let deleted = fixture
        .studio
        .change_objects(&picked, BatchChange::Delete)
        .unwrap();
    assert!(fixture.snapshot().entries.is_empty());
    fixture.studio.undo_change(&deleted).unwrap();
    assert_eq!(fixture.snapshot().entries.len(), entries.len());
    assert!(fixture
        .studio
        .change_objects(&picked, BatchChange::AddTag("  ".into()))
        .is_err());
}
