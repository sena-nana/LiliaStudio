//! 项目一致性检查。只读取快照，因此界面可以在每次数据变化后直接重算。

use std::collections::{HashMap, HashSet};

use crate::{
    domain::{
        entry_rich_text::entry_rich_text_to_plain_text,
        object_ref::{LinkField, ObjectRef, MENTION_FIELD},
        relation::EntityRef,
    },
    logic::{
        conflict::{detect_conflicts, Fact},
        repair::suggest_repairs,
    },
    services::library::LibraryProjectSnapshot,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AuditSeverity {
    Conflict,
    Warning,
    Hint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditIssue {
    /// 同一问题在两次检查之间保持不变，供列表选中态使用。
    pub key: String,
    pub severity: AuditSeverity,
    pub title: String,
    pub detail: String,
    pub targets: Vec<AuditTarget>,
    pub suggestions: Vec<String>,
    /// 确认后可以直接转换的字段引用。
    pub link: Option<ObjectRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditTarget {
    pub entity: EntityRef,
    pub title: String,
}

pub fn audit_snapshot(snapshot: &LibraryProjectSnapshot) -> Vec<AuditIssue> {
    let titles = entity_titles(snapshot);
    let mut issues = Vec::new();
    axiom_conflicts(snapshot, &titles, &mut issues);
    dangling_links(snapshot, &titles, &mut issues);
    dangling_mentions(snapshot, &titles, &mut issues);
    linkable_fields(snapshot, &titles, &mut issues);
    incomplete_objects(snapshot, &mut issues);
    isolated_objects(snapshot, &titles, &mut issues);
    issues.sort_by_key(|issue| issue.severity);
    issues
}

/// 需要处理的问题数；提示类不计入。
pub fn actionable_count(issues: &[AuditIssue]) -> usize {
    issues
        .iter()
        .filter(|issue| issue.severity != AuditSeverity::Hint)
        .count()
}

type Titles = HashMap<(String, String), String>;

fn entity_titles(snapshot: &LibraryProjectSnapshot) -> Titles {
    let mut titles = Titles::new();
    for entry in &snapshot.entries {
        titles.insert(("entry".into(), entry.id.clone()), entry.title.clone());
    }
    for character in &snapshot.characters {
        titles.insert(
            ("character".into(), character.id.clone()),
            character.name.clone(),
        );
    }
    for event in &snapshot.events {
        titles.insert(("event".into(), event.id.clone()), event.title.clone());
    }
    for axiom in &snapshot.axioms {
        titles.insert(("axiom".into(), axiom.id.clone()), axiom.subject.clone());
    }
    titles
}

fn target(entity_type: &str, id: &str, title: &str) -> AuditTarget {
    AuditTarget {
        entity: EntityRef {
            entity_type: entity_type.into(),
            entity_id: id.into(),
        },
        title: title.into(),
    }
}

fn axiom_conflicts(
    snapshot: &LibraryProjectSnapshot,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let facts: Vec<_> = snapshot
        .axioms
        .iter()
        .filter(|axiom| !axiom.subject.trim().is_empty() && !axiom.predicate.trim().is_empty())
        .map(|axiom| Fact {
            id: axiom.id.clone(),
            subject: axiom.subject.clone(),
            predicate: axiom.predicate.clone(),
            object: axiom.object.clone(),
            scope_time: axiom.scope_time.clone(),
            scope_location: axiom.scope_location.clone(),
        })
        .collect();
    for conflict in detect_conflicts(&facts) {
        let suggestions = suggest_repairs(&conflict);
        issues.push(AuditIssue {
            key: format!("conflict:{}", conflict.fact_ids.join(":")),
            severity: AuditSeverity::Conflict,
            title: "规则互相冲突".into(),
            detail: conflict.message,
            targets: conflict
                .fact_ids
                .iter()
                .map(|id| {
                    let title = &titles[&("axiom".to_string(), id.clone())];
                    let object = snapshot
                        .axioms
                        .iter()
                        .find(|axiom| &axiom.id == id)
                        .map(|axiom| format!("{title} {} {}", axiom.predicate, axiom.object));
                    target("axiom", id, object.as_deref().unwrap_or(title))
                })
                .collect(),
            suggestions,
            link: None,
        });
    }
}

fn dangling_links(
    snapshot: &LibraryProjectSnapshot,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let title_of = |entity_type: &str, id: &str| titles.get(&(entity_type.into(), id.into()));
    for relation in &snapshot.relations {
        let ends = [&relation.source, &relation.target];
        let alive: Vec<_> = ends
            .into_iter()
            .filter_map(|end| {
                title_of(&end.entity_type, &end.entity_id)
                    .map(|title| target(&end.entity_type, &end.entity_id, title))
            })
            .collect();
        // 两端都已删除时没有可打开的对象，也不会再出现在界面上。
        if alive.len() == 1 {
            issues.push(AuditIssue {
                key: format!("relation:{}", relation.id),
                severity: AuditSeverity::Warning,
                title: "关系指向已删除的对象".into(),
                detail: format!(
                    "「{}」的关系「{}」另一端已不存在",
                    alive[0].title, relation.relation_type
                ),
                targets: alive,
                suggestions: vec!["在对象的关系页移除这条关系，或从回收站恢复另一端。".into()],
                link: None,
            });
        }
    }
    for participant in &snapshot.participants {
        let missing = title_of(&participant.entity_type, &participant.entity_id).is_none();
        if let (true, Some(event)) = (missing, title_of("event", &participant.event_id)) {
            issues.push(AuditIssue {
                key: format!("participant:{}", participant.id),
                severity: AuditSeverity::Warning,
                title: "事件参与者已删除".into(),
                detail: format!("「{event}」仍引用一个不存在的参与者"),
                targets: vec![target("event", &participant.event_id, event)],
                suggestions: vec!["编辑事件移除该参与者，或从回收站恢复。".into()],
                link: None,
            });
        }
    }
}

fn dangling_mentions(
    snapshot: &LibraryProjectSnapshot,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let title_of =
        |entity: &EntityRef| titles.get(&(entity.entity_type.clone(), entity.entity_id.clone()));
    for reference in &snapshot.references {
        if let (Some(source), None) = (title_of(&reference.source), title_of(&reference.target)) {
            let EntityRef {
                entity_type,
                entity_id,
            } = &reference.source;
            let place = LinkField::find(entity_type, &reference.field)
                .map_or("正文", |field| field.label);
            issues.push(AuditIssue {
                key: format!(
                    "{}:{entity_id}:{}",
                    reference.field, reference.target.entity_id
                ),
                severity: AuditSeverity::Warning,
                title: format!("{place}引用了已删除的对象"),
                detail: format!("「{source}」的{place}仍在引用它"),
                targets: vec![target(entity_type, entity_id, source)],
                suggestions: vec![format!("修改{place}移除引用，或从回收站恢复对象。")],
                link: None,
            });
        }
    }
}

/// 字段文字与唯一一个对象的名称或别名相同，但还没有引用它。
fn linkable_fields(
    snapshot: &LibraryProjectSnapshot,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let characters = snapshot.characters.iter().map(|item| {
        (
            ("character", &item.id, &item.name),
            [("faction", &item.faction)].to_vec(),
        )
    });
    let events = snapshot.events.iter().map(|item| {
        (
            ("event", &item.id, &item.title),
            [("location", &item.location)].to_vec(),
        )
    });
    let axioms = snapshot.axioms.iter().map(|item| {
        (
            ("axiom", &item.id, &item.subject),
            [
                ("subject", &item.subject),
                ("object", &item.object),
                ("scope_location", &item.scope_location),
            ]
            .to_vec(),
        )
    });
    let mut names: HashMap<&str, HashSet<EntityRef>> = HashMap::new();
    for ((entity_type, entity_id), title) in titles {
        if entity_type != "axiom" {
            names
                .entry(title.trim())
                .or_default()
                .insert(target(entity_type, entity_id, title).entity);
        }
    }
    for character in &snapshot.characters {
        for alias in &character.aliases {
            names
                .entry(alias.trim())
                .or_default()
                .insert(target("character", &character.id, alias).entity);
        }
    }
    let linked: HashSet<_> = snapshot
        .references
        .iter()
        .filter(|reference| reference.field != MENTION_FIELD)
        .map(|reference| (&reference.source, reference.field.as_str()))
        .collect();
    for ((entity_type, id, title), fields) in characters.chain(events).chain(axioms) {
        let source = target(entity_type, id, title);
        for (name, text) in fields {
            let Some(field) = LinkField::find(entity_type, name) else {
                continue;
            };
            let matches: Vec<_> = names
                .get(text.trim())
                .into_iter()
                .flatten()
                .filter(|entity| field.accepts(entity) && **entity != source.entity)
                .collect();
            let [found] = matches[..] else {
                continue;
            };
            if text.trim().is_empty() || linked.contains(&(&source.entity, name)) {
                continue;
            }
            let found_title = &titles[&(found.entity_type.clone(), found.entity_id.clone())];
            issues.push(AuditIssue {
                key: format!("linkable:{name}:{id}"),
                severity: AuditSeverity::Hint,
                title: format!("{}可以改为引用", field.label),
                detail: format!(
                    "「{title}」的{}写着“{}”，改为引用「{found_title}」后，对方改名时会一起更新",
                    field.label,
                    text.trim()
                ),
                targets: vec![source.clone()],
                suggestions: Vec::new(),
                link: Some(ObjectRef {
                    source: source.entity.clone(),
                    field: name.into(),
                    target: found.clone(),
                }),
            });
        }
    }
}

fn incomplete_objects(snapshot: &LibraryProjectSnapshot, issues: &mut Vec<AuditIssue>) {
    let blank = |values: &[&str]| values.iter().all(|value| value.trim().is_empty());
    let mut hint = |entity_type: &str, id: &str, title: &str, missing: &str| {
        issues.push(AuditIssue {
            key: format!("incomplete:{entity_type}:{id}"),
            severity: AuditSeverity::Hint,
            title: "资料不完整".into(),
            detail: format!("「{title}」缺少{missing}"),
            targets: vec![target(entity_type, id, title)],
            suggestions: Vec::new(),
            link: None,
        });
    };
    for entry in &snapshot.entries {
        let summary = entry_rich_text_to_plain_text(&entry.summary);
        let body = entry_rich_text_to_plain_text(&entry.body);
        if blank(&[&summary, &body]) {
            hint("entry", &entry.id, &entry.title, "摘要和正文");
        }
    }
    for character in &snapshot.characters {
        if blank(&[&character.goals, &character.motivations]) {
            hint("character", &character.id, &character.name, "目标和动机");
        }
    }
    for event in &snapshot.events {
        if blank(&[&event.time_label, &event.start_label]) {
            hint("event", &event.id, &event.title, "时间");
        }
    }
}

fn isolated_objects(
    snapshot: &LibraryProjectSnapshot,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let mut linked = HashSet::new();
    for relation in &snapshot.relations {
        for (end, other) in [
            (&relation.source, &relation.target),
            (&relation.target, &relation.source),
        ] {
            if titles.contains_key(&(other.entity_type.clone(), other.entity_id.clone())) {
                linked.insert((end.entity_type.clone(), end.entity_id.clone()));
            }
        }
    }
    for reference in &snapshot.references {
        let ends = [&reference.source, &reference.target]
            .map(|end| (end.entity_type.clone(), end.entity_id.clone()));
        if ends.iter().all(|end| titles.contains_key(end)) {
            linked.extend(ends);
        }
    }
    for participant in &snapshot.participants {
        linked.insert(("event".into(), participant.event_id.clone()));
        linked.insert((
            participant.entity_type.clone(),
            participant.entity_id.clone(),
        ));
    }
    let objects = snapshot
        .characters
        .iter()
        .map(|character| ("character", &character.id, &character.name))
        .chain(
            snapshot
                .events
                .iter()
                .map(|event| ("event", &event.id, &event.title)),
        );
    for (entity_type, id, title) in objects {
        if !linked.contains(&(entity_type.to_string(), id.clone())) {
            issues.push(AuditIssue {
                key: format!("isolated:{entity_type}:{id}"),
                severity: AuditSeverity::Hint,
                title: "没有任何关联".into(),
                detail: format!("「{title}」未与其他对象建立关系"),
                targets: vec![target(entity_type, id, title)],
                suggestions: Vec::new(),
                link: None,
            });
        }
    }
}
