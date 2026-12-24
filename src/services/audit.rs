//! 项目一致性检查。只读取快照，因此界面可以在每次数据变化后直接重算。

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    domain::{
        axiom::{is_rumor, Axiom},
        entry_rich_text::entry_rich_text_to_plain_text,
        object_ref::{LinkField, ObjectRef, MENTION_FIELD},
        relation::{EntityRef, EventSpan},
    },
    logic::conflict::{Fact, Term},
    services::{library::LibraryProjectSnapshot, timeline::Timeline},
};

/// 一段说明里最多列出几处。
const LISTED_PLACES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AuditSeverity {
    Conflict,
    Warning,
    Hint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditIssue {
    /// 同一问题在两次检查之间保持不变，也用来登记有意保留。
    pub key: String,
    pub severity: AuditSeverity,
    pub title: String,
    pub detail: String,
    /// 可以打开的相关对象。
    pub targets: Vec<AuditTarget>,
    pub remedy: Remedy,
    /// 可以有意保留的问题才有；内容变了指纹就变。
    pub fingerprint: Option<String>,
    /// 已经有意保留时的原因。
    pub kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditTarget {
    pub entity: EntityRef,
    pub title: String,
}

/// 不离开检查页就能做的处理。
#[derive(Debug, Clone, PartialEq)]
pub enum Remedy {
    /// 只能打开对象修改。
    Edit,
    /// 以其中一条规则为准，另一条改为传闻。
    Trust([Verdict; 2]),
    /// 恢复已删除的对象，或去掉对它的引用。
    Deleted { entity: EntityRef, title: String },
    /// 把字段里的文字改为引用。
    Link(ObjectRef),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// 为准的说法。
    pub claim: String,
    pub doubted: EntityRef,
}

pub fn audit_snapshot(snapshot: &LibraryProjectSnapshot) -> Vec<AuditIssue> {
    let titles = entity_titles(snapshot);
    let mut issues = Vec::new();
    let timeline = Timeline::new(snapshot);
    rule_conflicts(snapshot, &mut issues);
    acts_after_death(snapshot, &timeline, &titles, &mut issues);
    reversed_spans(snapshot, &timeline, &titles, &mut issues);
    deleted_objects_in_use(snapshot, &titles, &mut issues);
    shared_names(snapshot, &mut issues);
    linkable_fields(snapshot, &titles, &mut issues);
    incomplete_objects(snapshot, &mut issues);
    isolated_objects(snapshot, &titles, &mut issues);
    for issue in &mut issues {
        issue.kept = snapshot
            .waivers
            .iter()
            .find(|waiver| {
                waiver.issue_key == issue.key
                    && issue.fingerprint.as_ref() == Some(&waiver.fingerprint)
            })
            .map(|waiver| waiver.reason.clone());
    }
    issues.sort_by_key(|issue| issue.severity);
    issues
}

/// 需要处理的问题数；建议和有意保留的不计入。
pub fn actionable_count(issues: &[AuditIssue]) -> usize {
    issues.iter().filter(|issue| issue.actionable()).count()
}

impl AuditIssue {
    pub fn actionable(&self) -> bool {
        self.severity != AuditSeverity::Hint && self.kept.is_none()
    }
}

/// 涉及几个对象的问题，标识不受对象顺序影响。
fn group_key(kind: &str, ids: impl IntoIterator<Item = String>) -> String {
    let mut ids: Vec<_> = ids.into_iter().collect();
    ids.sort();
    format!("{kind}:{}", ids.join(":"))
}

/// 把标识里的对象换成另一个项目里的对应对象，有一个找不到就返回空。
pub fn remap_key(key: &str, remap: impl Fn(&str) -> Option<String>) -> Option<String> {
    let (kind, ids) = key.split_once(':')?;
    let ids = ids.split(':').map(remap).collect::<Option<Vec<_>>>()?;
    Some(group_key(kind, ids))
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

/// 说法不同的两条规则，按标识排序，与载入顺序无关。
fn contradictions(snapshot: &LibraryProjectSnapshot) -> Vec<[&Axiom; 2]> {
    let links: HashMap<_, _> = snapshot
        .references
        .iter()
        .filter(|reference| reference.source.entity_type == "axiom")
        .map(|reference| {
            (
                (
                    reference.source.entity_id.as_str(),
                    reference.field.as_str(),
                ),
                reference.target.entity_id.as_str(),
            )
        })
        .collect();
    let timeline = Timeline::new(snapshot);
    let mut rules: Vec<_> = snapshot
        .axioms
        .iter()
        .map(|axiom| {
            let term = |field, text| Term {
                text,
                link: links.get(&(axiom.id.as_str(), field)).copied(),
            };
            let fact = Fact {
                subject: term("subject", &axiom.subject),
                predicate: &axiom.predicate,
                object: term("object", &axiom.object),
                scope_time: &axiom.scope_time,
                scope_location: term("scope_location", &axiom.scope_location),
                range: timeline.range(&axiom.span),
            };
            (axiom, fact)
        })
        .collect();
    rules.sort_by(|(left, _), (right, _)| {
        (&left.created_at, &left.id).cmp(&(&right.created_at, &right.id))
    });
    let mut pairs = Vec::new();
    for (index, (left, fact)) in rules.iter().enumerate() {
        for (right, other) in &rules[index + 1..] {
            if fact.contradicts(other) {
                pairs.push([*left, *right]);
            }
        }
    }
    pairs
}

/// 与某条确定的规则说法不同的传闻：传闻的标识，和那条规则的说法。
pub fn disputed_rumors(snapshot: &LibraryProjectSnapshot) -> HashMap<String, String> {
    let mut disputed = HashMap::new();
    for [left, right] in contradictions(snapshot) {
        for (rumor, rule) in [(left, right), (right, left)] {
            if is_rumor(rumor.certainty) && !is_rumor(rule.certainty) {
                disputed
                    .entry(rumor.id.clone())
                    .or_insert_with(|| statement(rule));
            }
        }
    }
    disputed
}

fn statement(rule: &Axiom) -> String {
    [&rule.subject, &rule.predicate, &rule.object]
        .map(|part| part.trim())
        .join(" ")
}

fn rule_conflicts(snapshot: &LibraryProjectSnapshot, issues: &mut Vec<AuditIssue>) {
    for pair in contradictions(snapshot) {
        if pair.iter().any(|rule| is_rumor(rule.certainty)) {
            continue;
        }
        let [left, right] = pair;
        let written = pair.map(|rule| {
            entry_rich_text_to_plain_text(&rule.natural_language)
                .trim()
                .trim_end_matches('。')
                .to_string()
        });
        let detail = if written.iter().all(String::is_empty) {
            "两条规则都标为确定，适用的范围也有重叠。".into()
        } else {
            let [first, second] = [0, 1].map(|index| {
                if written[index].is_empty() {
                    statement(pair[index])
                } else {
                    written[index].clone()
                }
            });
            format!("一条写着“{first}”，另一条写着“{second}”。")
        };
        let verdict = |trusted: &Axiom, doubted: &Axiom| Verdict {
            claim: trusted.object.trim().into(),
            doubted: target("axiom", &doubted.id, "").entity,
        };
        issues.push(AuditIssue {
            key: group_key("conflict", pair.map(|rule| rule.id.clone())),
            severity: AuditSeverity::Conflict,
            title: format!(
                "{} {}：{}，还是{}？",
                left.subject.trim(),
                left.predicate.trim(),
                left.object.trim(),
                right.object.trim()
            ),
            detail,
            targets: pair
                .map(|rule| target("axiom", &rule.id, &statement(rule)))
                .to_vec(),
            remedy: Remedy::Trust([verdict(left, right), verdict(right, left)]),
            fingerprint: Some(
                [0, 1]
                    .map(|index| {
                        let rule = pair[index];
                        [
                            &statement(rule),
                            rule.scope_time.trim(),
                            rule.scope_location.trim(),
                            &written[index],
                        ]
                        .into_iter()
                        .chain(
                            [&rule.span.start_event_id, &rule.span.end_event_id]
                                .into_iter()
                                .flatten()
                                .map(String::as_str),
                        )
                        .collect::<Vec<_>>()
                        .join("\n")
                    })
                    .join("\n\n"),
            ),
            kept: None,
        });
    }
}

/// 去世之后又参与事件；同一事件里复生的不算。
fn acts_after_death(
    snapshot: &LibraryProjectSnapshot,
    timeline: &Timeline<'_>,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let mut seen = HashSet::new();
    for participant in &snapshot.participants {
        let entity = target(&participant.entity_type, &participant.entity_id, "").entity;
        let Some(position) = timeline.position(&participant.event_id) else {
            continue;
        };
        let Some(name) = titles.get(&(entity.entity_type.clone(), entity.entity_id.clone())) else {
            continue;
        };
        let Some(before) = position
            .checked_sub(1)
            .map(|position| timeline.events()[position])
        else {
            continue;
        };
        let died = timeline.state(&entity, Some(&before.id));
        let still_dead = timeline
            .state(&entity, Some(&participant.event_id))
            .is_dead();
        let Some(death) = died.condition.filter(|_| died.is_dead() && still_dead) else {
            continue;
        };
        if !seen.insert((entity.entity_id.clone(), &participant.event_id)) {
            continue;
        }
        let event = timeline.events()[position];
        issues.push(AuditIssue {
            key: group_key(
                "after-death",
                [participant.event_id.clone(), entity.entity_id.clone()],
            ),
            severity: AuditSeverity::Conflict,
            title: format!("{name}已经去世，又出现在「{}」", event.title),
            detail: format!(
                "{name}在「{}」里{}，「{}」排在这之后。如果又活了过来，可以在中间的事件里记一条状况变化。",
                death.event.title,
                death.change.value.trim(),
                event.title
            ),
            targets: vec![
                AuditTarget {
                    entity: entity.clone(),
                    title: name.clone(),
                },
                target("event", &death.event.id, &death.event.title),
                target("event", &event.id, &event.title),
            ],
            remedy: Remedy::Edit,
            fingerprint: Some(
                [
                    death.change.value.trim(),
                    &death.event.id,
                    participant.role.trim(),
                ]
                .join("\n"),
            ),
            kept: None,
        });
    }
}

/// 关系或规则结束得比开始还早。
fn reversed_spans(
    snapshot: &LibraryProjectSnapshot,
    timeline: &Timeline<'_>,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let mut check = |id: &str, span: &EventSpan, what: String, owners: Vec<AuditTarget>| {
        let (Some(start), Some(end)) = timeline.range(span) else {
            return;
        };
        if start < end {
            return;
        }
        let [start, end] = [start, end].map(|position| timeline.events()[position]);
        let title = if start.id == end.id {
            format!("{what}在同一个事件里开始又结束")
        } else {
            format!("{what}结束得比开始还早")
        };
        issues.push(AuditIssue {
            key: format!("span:{id}"),
            severity: AuditSeverity::Conflict,
            title,
            detail: format!(
                "写着从「{}」开始，到「{}」为止。可以改起止的事件，或者调整事件的先后。",
                start.title, end.title
            ),
            targets: owners
                .into_iter()
                .chain([
                    target("event", &start.id, &start.title),
                    target("event", &end.id, &end.title),
                ])
                .collect(),
            remedy: Remedy::Edit,
            fingerprint: None,
            kept: None,
        });
    };
    for relation in &snapshot.relations {
        let [source, other] = [&relation.source, &relation.target]
            .map(|end| titles.get(&(end.entity_type.clone(), end.entity_id.clone())));
        if let (Some(source), Some(other)) = (source, other) {
            check(
                &relation.id,
                &relation.span,
                format!("{source}和{other}的关系“{}”", relation.relation_type),
                vec![AuditTarget {
                    entity: relation.source.clone(),
                    title: source.clone(),
                }],
            );
        }
    }
    for rule in &snapshot.axioms {
        let statement = statement(rule);
        check(
            &rule.id,
            &rule.span,
            format!("规则“{statement}”"),
            vec![target("axiom", &rule.id, &statement)],
        );
    }
}

/// 每个已删除但仍被用到的对象算一个问题。
fn deleted_objects_in_use(
    snapshot: &LibraryProjectSnapshot,
    titles: &Titles,
    issues: &mut Vec<AuditIssue>,
) {
    let title_of =
        |entity: &EntityRef| titles.get(&(entity.entity_type.clone(), entity.entity_id.clone()));
    let mut uses: BTreeMap<(&str, &str), Vec<(AuditTarget, String)>> = BTreeMap::new();
    let mut add = |missing: &EntityRef, user: &EntityRef, place: &dyn Fn(&str) -> String| {
        if let (None, Some(title)) = (title_of(missing), title_of(user)) {
            let deleted = snapshot
                .deleted
                .iter()
                .find(|object| object.entity == *missing);
            // 不在回收站里的对象既不能恢复，也说不出名称。
            if let Some(deleted) = deleted {
                uses.entry((&deleted.entity.entity_type, &deleted.entity.entity_id))
                    .or_default()
                    .push((
                        target(&user.entity_type, &user.entity_id, title),
                        place(title),
                    ));
            }
        }
    };
    for reference in &snapshot.references {
        let label = LinkField::find(&reference.source.entity_type, &reference.field)
            .map_or("正文", |field| field.label);
        add(&reference.target, &reference.source, &|title| {
            format!("「{title}」的{label}")
        });
    }
    for participant in &snapshot.participants {
        let missing = target(&participant.entity_type, &participant.entity_id, "").entity;
        let event = target("event", &participant.event_id, "").entity;
        add(&missing, &event, &|title| format!("「{title}」的参与者"));
    }
    for relation in &snapshot.relations {
        for (missing, user) in [
            (&relation.source, &relation.target),
            (&relation.target, &relation.source),
        ] {
            add(missing, user, &|title| {
                format!("「{title}」的关系“{}”", relation.relation_type)
            });
        }
    }
    for change in &snapshot.changes {
        let event = target("event", &change.event_id, "").entity;
        for missing in std::iter::once(&change.entity).chain(&change.target) {
            add(missing, &event, &|title| format!("「{title}」带来的变化"));
        }
    }
    let relations = snapshot
        .relations
        .iter()
        .map(|relation| (&relation.source, &relation.span, "一条关系"));
    let rules: Vec<_> = snapshot
        .axioms
        .iter()
        .map(|rule| (target("axiom", &rule.id, "").entity, &rule.span))
        .collect();
    let rules = rules.iter().map(|(rule, span)| (rule, *span, "规则"));
    for (user, span, what) in relations.chain(rules) {
        for id in [&span.start_event_id, &span.end_event_id]
            .into_iter()
            .flatten()
        {
            let missing = target("event", id, "").entity;
            add(&missing, user, &|title| {
                format!("「{title}」{what}的起止事件")
            });
        }
    }
    for deleted in &snapshot.deleted {
        let EntityRef {
            entity_type,
            entity_id,
        } = &deleted.entity;
        let Some(uses) = uses.remove(&(entity_type.as_str(), entity_id.as_str())) else {
            continue;
        };
        let mut targets: Vec<AuditTarget> = Vec::new();
        let mut places = Vec::new();
        for (user, place) in uses {
            if !targets.contains(&user) {
                targets.push(user);
            }
            if !places.contains(&place) {
                places.push(place);
            }
        }
        let listed = places[..places.len().min(LISTED_PLACES)].join("、");
        let more = if places.len() > LISTED_PLACES {
            format!("等 {} 处", places.len())
        } else {
            String::new()
        };
        issues.push(AuditIssue {
            key: format!("deleted:{entity_id}"),
            severity: AuditSeverity::Warning,
            title: format!("「{}」已经删除，还有地方用到", deleted.title),
            detail: format!(
                "用到的有{listed}{more}。去掉引用后文字会留下，关系、参与和变化会移除。"
            ),
            targets,
            remedy: Remedy::Deleted {
                entity: deleted.entity.clone(),
                title: deleted.title.clone(),
            },
            fingerprint: None,
            kept: None,
        });
    }
}

struct Named<'a> {
    target: AuditTarget,
    /// 同类对象才互相比较；词条按类型区分。
    group: &'a str,
    label: &'a str,
    aliases: &'a [String],
}

fn shared_names(snapshot: &LibraryProjectSnapshot, issues: &mut Vec<AuditIssue>) {
    let entries = snapshot.entries.iter().map(|entry| Named {
        target: target("entry", &entry.id, &entry.title),
        group: &entry.entry_type,
        label: if entry.entry_type.trim().is_empty() {
            "词条"
        } else {
            &entry.entry_type
        },
        aliases: &[],
    });
    let characters = snapshot.characters.iter().map(|character| Named {
        target: target("character", &character.id, &character.name),
        group: "character",
        label: "角色",
        aliases: &character.aliases,
    });
    let events = snapshot.events.iter().map(|event| Named {
        target: target("event", &event.id, &event.title),
        group: "event",
        label: "事件",
        aliases: &[],
    });
    let objects: Vec<_> = entries.chain(characters).chain(events).collect();
    let mut named: BTreeMap<_, (String, Vec<&Named>)> = BTreeMap::new();
    for object in &objects {
        let mut seen = HashSet::new();
        for name in std::iter::once(&object.target.title).chain(object.aliases) {
            let folded = name.trim().to_lowercase();
            if !folded.is_empty() && seen.insert(folded.clone()) {
                named
                    .entry((&object.target.entity.entity_type, object.group, folded))
                    .or_insert_with(|| (name.trim().into(), Vec::new()))
                    .1
                    .push(object);
            }
        }
    }
    // 同一批对象共用几个名称时合成一个问题。
    let mut groups: BTreeMap<String, (Vec<String>, Vec<&Named>)> = BTreeMap::new();
    for (name, objects) in named.into_values().filter(|(_, objects)| objects.len() > 1) {
        let ids = objects
            .iter()
            .map(|object| object.target.entity.entity_id.clone());
        groups
            .entry(group_key("same-name", ids))
            .or_insert_with(|| (Vec::new(), objects))
            .0
            .push(name);
    }
    for (key, (names, objects)) in groups {
        let shared = names
            .iter()
            .map(|name| format!("「{name}」"))
            .collect::<Vec<_>>()
            .join("");
        let count = match objects.len() {
            2 => "两".into(),
            count => count.to_string(),
        };
        issues.push(AuditIssue {
            key,
            severity: AuditSeverity::Warning,
            title: format!("{count}个{}都叫{shared}", objects[0].label),
            detail: "写到这个名称时分不清指的是哪一个，也不会提示转为引用。可以给其中一个改名。"
                .into(),
            targets: objects.iter().map(|object| object.target.clone()).collect(),
            remedy: Remedy::Edit,
            fingerprint: Some(names.join("\n")),
            kept: None,
        });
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
                remedy: Remedy::Link(ObjectRef {
                    source: source.entity.clone(),
                    field: name.into(),
                    target: found.clone(),
                }),
                fingerprint: None,
                kept: None,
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
            remedy: Remedy::Edit,
            fingerprint: None,
            kept: None,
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
    for change in &snapshot.changes {
        linked.insert(("event".into(), change.event_id.clone()));
        linked.insert((
            change.entity.entity_type.clone(),
            change.entity.entity_id.clone(),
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
                remedy: Remedy::Edit,
                fingerprint: None,
                kept: None,
            });
        }
    }
}
