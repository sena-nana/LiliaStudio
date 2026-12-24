use std::sync::Arc;

use ameya_core::{
    ai::settings::SecretStore,
    domain::{
        event::{EventDraft, EventParticipantDraft},
        relation::{EntityRef, EventSpan, RelationDraft},
        state_change::{ChangeKind, StateChange},
    },
    services::{
        audit::{audit_snapshot, AuditIssue, AuditSeverity},
        batch::BatchChange,
        library::LibraryProjectSnapshot,
        timeline::{describe, sentence, Slot, State, Timeline},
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

struct Bench {
    studio: Studio,
    project: String,
    erin: EntityRef,
    ron: EntityRef,
    theft: String,
    famine: String,
    _dir: tempfile::TempDir,
}

fn entity(entity_type: &str, id: &str) -> EntityRef {
    EntityRef {
        entity_type: entity_type.into(),
        entity_id: id.into(),
    }
}

fn words(state: &State<'_>) -> String {
    let parts: Vec<_> = state.summary().into_iter().map(|(text, _)| text).collect();
    parts.join("，")
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let studio = Studio::open(
            dir.path().join("data"),
            dir.path().join("config"),
            Arc::new(NoSecrets),
        )
        .unwrap();
        let project = studio.create_sample_project().unwrap().id;
        let library = studio.snapshot(&project).unwrap();
        let person = |name: &str| {
            let found = library.characters.iter().find(|item| item.name == name);
            entity("character", &found.unwrap().id)
        };
        let event = |title: &str| {
            let found = library.events.iter().find(|item| item.title == title);
            found.unwrap().id.clone()
        };
        Self {
            erin: person("艾琳"),
            ron: person("罗恩"),
            theft: event("矿脉失窃"),
            famine: event("饥荒之夜"),
            studio,
            project,
            _dir: dir,
        }
    }

    fn library(&self) -> LibraryProjectSnapshot {
        self.studio.snapshot(&self.project).unwrap()
    }

    fn event(&self, title: &str, sort_key: i64, participants: &[&EntityRef]) -> String {
        let draft = EventDraft {
            project_id: self.project.clone(),
            title: title.into(),
            description: String::new(),
            time_label: String::new(),
            sort_key,
            undated: false,
            start_label: String::new(),
            end_label: String::new(),
            location: String::new(),
            importance: 3,
            outcome: String::new(),
            tags: vec![],
        };
        let participants = participants
            .iter()
            .map(|entity| EventParticipantDraft {
                entity_type: entity.entity_type.clone(),
                entity_id: entity.entity_id.clone(),
                role: String::new(),
            })
            .collect();
        let event = self.studio.save_event(None, draft, participants, &[]);
        event.unwrap().id
    }

    fn change(&self, event: &str, who: &EntityRef, kind: ChangeKind, key: &str, value: &str) {
        self.studio
            .save_change(blank(event, who, kind, key, value))
            .unwrap();
    }

    fn state(&self, who: &EntityRef, as_of: Option<&str>) -> String {
        words(&Timeline::new(&self.library()).state(who, as_of))
    }

    fn order(&self) -> Vec<String> {
        let library = self.library();
        let timeline = Timeline::new(&library);
        let titles = timeline.events().iter().map(|event| event.title.clone());
        titles.collect()
    }

    fn issues(&self, prefix: &str) -> Vec<AuditIssue> {
        let mut issues = audit_snapshot(&self.library());
        issues.retain(|issue| issue.key.starts_with(prefix));
        issues
    }
}

fn blank(event: &str, who: &EntityRef, kind: ChangeKind, key: &str, value: &str) -> StateChange {
    StateChange {
        id: String::new(),
        event_id: event.into(),
        entity: who.clone(),
        kind,
        key: key.into(),
        value: value.into(),
        target: None,
        note: String::new(),
    }
}

#[test]
fn a_state_is_exactly_what_earlier_events_left_behind() {
    let bench = Bench::new();
    let (erin, theft, famine) = (&bench.erin, &bench.theft, &bench.famine);
    let after = bench.event("回到城墙", 220, &[]);
    bench.change(&after, erin, ChangeKind::Place, "", "北方城墙");
    bench.change(&after, erin, ChangeKind::Role, "守夜人", "");
    bench.change(&after, erin, ChangeKind::Role, "议会", "顾问");

    assert_eq!(bench.state(erin, Some(theft)), "守夜人的代理指挥");
    assert_eq!(bench.state(erin, Some(famine)), "守夜人的代理指挥，在银港");
    assert_eq!(bench.state(erin, Some(&after)), "议会的顾问，在北方城墙");
    assert_eq!(bench.state(erin, None), bench.state(erin, Some(&after)));

    let library = bench.library();
    let state = Timeline::new(&library).state(erin, Some(famine));
    let traits: Vec<_> = state.traits.iter().map(|item| &*item.change.key).collect();
    assert_eq!(traits, ["责任感", "对商会的信任"]);
    assert_eq!(state.learned[0].change.value, "商会一直在囤粮");
    assert_eq!(state.place.unwrap().event.title, "饥荒之夜");
}

#[test]
fn what_is_lost_is_no_longer_held() {
    let bench = Bench::new();
    let (erin, theft, famine) = (&bench.erin, &bench.theft, &bench.famine);
    let library = bench.library();
    let metal = library.entries.iter().find(|item| item.title == "月光金属");
    let metal = entity("entry", &metal.unwrap().id);
    let gained = |event: &str, kind, value: &str| StateChange {
        target: Some(metal.clone()),
        ..blank(event, erin, kind, "", value)
    };
    bench.change(theft, erin, ChangeKind::Gained, "", "旧钥匙");
    bench
        .studio
        .save_change(gained(theft, ChangeKind::Gained, "月光金属"))
        .unwrap();
    // 名称写法不同，但指的是同一个对象。
    bench
        .studio
        .save_change(gained(famine, ChangeKind::Lost, "那块金属"))
        .unwrap();

    let held = |as_of: &str| {
        let library = bench.library();
        let state = Timeline::new(&library).state(erin, Some(as_of));
        let held = state
            .belongings
            .iter()
            .map(|item| item.change.value.clone());
        held.collect::<Vec<_>>()
    };
    assert_eq!(held(theft), ["旧钥匙", "月光金属"]);
    assert_eq!(held(famine), ["旧钥匙"]);
}

#[test]
fn an_undated_event_changes_nothing_until_it_is_placed() {
    let bench = Bench::new();
    let (ron, theft) = (&bench.ron, &bench.theft);
    bench.studio.arrange_event(theft, &Slot::Undated).unwrap();
    assert_eq!(bench.state(ron, None), "");
    assert_eq!(bench.order(), ["饥荒之夜"]);

    let first = Slot::Before(bench.famine.clone());
    bench.studio.arrange_event(theft, &first).unwrap();
    assert_eq!(bench.state(ron, None), "被停职");
    assert_eq!(bench.order(), ["矿脉失窃", "饥荒之夜"]);
}

#[test]
fn moving_an_event_keeps_the_others_in_order() {
    let bench = Bench::new();
    bench.event("丙", 214, &[]);
    bench.event("丁", 300, &[]);
    assert_eq!(bench.order(), ["矿脉失窃", "饥荒之夜", "丙", "丁"]);

    let before_famine = Slot::Before(bench.famine.clone());
    let library = bench.library();
    let id = |title: &str| {
        let found = library.events.iter().find(|item| item.title == title);
        found.unwrap().id.clone()
    };
    bench
        .studio
        .arrange_event(&id("丁"), &before_famine)
        .unwrap();
    assert_eq!(bench.order(), ["矿脉失窃", "丁", "饥荒之夜", "丙"]);
    bench
        .studio
        .arrange_event(&bench.theft, &Slot::Last)
        .unwrap();
    assert_eq!(bench.order(), ["丁", "饥荒之夜", "丙", "矿脉失窃"]);
    let first = Slot::Before(id("丁"));
    bench.studio.arrange_event(&id("丙"), &first).unwrap();
    assert_eq!(bench.order(), ["丙", "丁", "饥荒之夜", "矿脉失窃"]);
}

#[test]
fn a_change_can_be_edited_moved_removed_and_undone() {
    let bench = Bench::new();
    let of_ron = || {
        let library = bench.library();
        let mut changes = library.changes.into_iter();
        changes.find(|change| change.entity == bench.ron)
    };
    let change = of_ron().unwrap();
    let moved = StateChange {
        event_id: bench.famine.clone(),
        value: "被软禁".into(),
        ..change.clone()
    };
    bench.studio.save_change(moved.clone()).unwrap();
    assert_eq!(of_ron(), Some(moved));
    assert_eq!(bench.state(&bench.ron, Some(&bench.theft)), "");

    let undo = bench.studio.delete_change(&change.id).unwrap().unwrap();
    assert_eq!(of_ron(), None);
    bench.studio.undo_edit(&undo).unwrap();
    assert_eq!(of_ron().unwrap().value, "被软禁");

    let empty = blank(&bench.famine, &bench.ron, ChangeKind::Condition, "", " ");
    assert!(bench.studio.save_change(empty).is_err());
}

#[test]
fn renaming_and_history_reach_the_changes() {
    let bench = Bench::new();
    let library = bench.library();
    let wall = library.entries.iter().find(|item| item.title == "北方城墙");
    let wall = wall.unwrap().clone();
    let mut draft = serde_json::to_value(&wall).unwrap();
    draft["title"] = "旧城墙".into();
    bench
        .studio
        .save_entry(Some(&wall.id), serde_json::from_value(draft).unwrap())
        .unwrap();
    let sela = library.characters.iter().find(|item| item.name == "塞拉");
    let sela = entity("character", &sela.unwrap().id);
    assert_eq!(bench.state(&sela, None), "在旧城墙");

    let famine = entity("event", &bench.famine);
    bench.change(
        &bench.famine,
        &bench.ron,
        ChangeKind::Condition,
        "",
        "被软禁",
    );
    let versions = bench.studio.versions(&famine).unwrap();
    assert_eq!(versions[0].changed, ["变化"]);
    let first = versions.last().unwrap();
    bench.studio.restore_version(&first.id).unwrap();
    assert_eq!(bench.state(&bench.ron, None), "被停职");
}

#[test]
fn the_dead_do_not_act_unless_they_come_back() {
    let bench = Bench::new();
    let ron = &bench.ron;
    bench.change(&bench.theft, ron, ChangeKind::Condition, "", "去世");
    assert!(
        bench.issues("after-death").is_empty(),
        "死在自己参与的事件里"
    );
    let ghost = bench.event("夜访", 215, &[ron]);
    let issues = bench.issues("after-death");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, AuditSeverity::Conflict);
    assert_eq!(issues[0].title, "罗恩已经去世，又出现在「夜访」");

    bench.change(&bench.famine, ron, ChangeKind::Condition, "", "复生");
    assert!(bench.issues("after-death").is_empty());
    bench.change(&ghost, ron, ChangeKind::Condition, "", "假死");
    assert!(bench.issues("after-death").is_empty());
}

#[test]
fn a_relation_holds_between_its_events() {
    let bench = Bench::new();
    let later = bench.event("和解", 220, &[]);
    let span = |start: &str, end: &str| EventSpan {
        start_event_id: Some(start.into()),
        end_event_id: Some(end.into()),
    };
    let draft = RelationDraft {
        project_id: bench.project.clone(),
        source: bench.erin.clone(),
        target: bench.ron.clone(),
        relation_type: "对立".into(),
        description: String::new(),
        confidence: 1.0,
        directed: false,
        span: span(&bench.famine, &later),
    };
    let relation = bench.studio.save_relation(None, draft.clone()).unwrap();
    let holds = |as_of: Option<&str>| {
        let library = bench.library();
        let found = library.relations.iter().find(|item| item.id == relation.id);
        Timeline::new(&library).holds(&found.unwrap().span, as_of)
    };
    assert!(!holds(Some(&bench.theft)));
    assert!(holds(Some(&bench.famine)));
    assert!(!holds(Some(&later)));
    assert!(!holds(None));
    assert!(bench.issues("span").is_empty());

    let reversed = RelationDraft {
        span: span(&later, &bench.famine),
        ..draft
    };
    bench
        .studio
        .save_relation(Some(&relation.id), reversed)
        .unwrap();
    assert_eq!(bench.issues("span").len(), 1);

    // 结束的事件删除后按不限处理，去掉引用可以撤销。
    let event = entity("event", &bench.famine);
    bench.studio.delete_object(&event).unwrap();
    assert_eq!(bench.issues("deleted").len(), 1);
    let undo = bench
        .studio
        .change_objects(std::slice::from_ref(&event), BatchChange::Detach)
        .unwrap();
    assert!(bench.issues("deleted").is_empty());
    bench.studio.undo_change(&undo).unwrap();
    assert_eq!(bench.issues("deleted").len(), 1);
}

#[test]
fn changes_read_as_sentences() {
    let who = entity("character", "c");
    let read = |kind, key, value, note: &str| {
        sentence(&StateChange {
            note: note.into(),
            ..blank("e", &who, kind, key, value)
        })
    };
    assert_eq!(
        read(ChangeKind::Place, "", "银港", "带守军南下。"),
        "去了银港，带守军南下"
    );
    assert_eq!(
        read(ChangeKind::Role, "守夜人", "指挥官", ""),
        "成为守夜人的指挥官"
    );
    assert_eq!(read(ChangeKind::Role, "守夜人", "", ""), "不再属于守夜人");
    assert_eq!(read(ChangeKind::Learned, "", "真相", ""), "得知真相");
    let change = blank("e", &who, ChangeKind::Trait, "责任感", "独自扛下");
    assert_eq!(describe(&change, "艾琳"), "艾琳的责任感：独自扛下");
}
