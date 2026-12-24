//! 导入的设定先成为待确认的内容：在本地按标题拆分，与已有资料比对，
//! 作者确认后才写入资料。

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde_json::{json, Value};

use crate::domain::{
    character::CharacterDraft,
    entry::EntryDraft,
    entry_rich_text::{entry_rich_text_to_plain_text, normalize_entry_rich_text},
    event::EventDraft,
    proposal::{Proposal, ProposalContent, ProposalRepository, ProposalStatus},
    relation::EntityRef,
};

use super::{
    batch::delete_object,
    documents::paragraph,
    history::{
        edit_reversibly, revert_edit, write_object, ObjectContent, ObjectEdit, ObjectSnapshot,
        VersionSource,
    },
    library::{load_project_snapshot, LibraryProjectSnapshot},
};

const DEFAULT_ENTRY_TYPE: &str = "设定";
const DRAFT_STATUS: &str = "draft";
const DEFAULT_IMPORTANCE: i64 = 3;
/// `名称：说明` 里的名称，以及字段的取值，超过这个长度就当作正文。
const NAME_CHARS: usize = 16;
const FIELD_CHARS: usize = 60;

const ALIASES: &[&str] = &["别名", "又名", "外号", "称号", "aliases", "alias"];
const FACTION: &[&str] = &["阵营", "势力", "所属", "所属势力", "所属组织"];
const TIME: &[&str] = &["时间", "日期", "发生时间"];
const LOCATION: &[&str] = &["地点", "发生地点"];
const TAGS: &[&str] = &["标签", "tags", "tag"];

const SUMMARY: &[&str] = &["简介", "介绍", "概述", "摘要", "基本信息", "基本资料"];
const APPEARANCE: &[&str] = &["外貌", "外观", "外形", "形象", "长相"];
const GOALS: &[&str] = &["目标", "目的", "愿望"];
const MOTIVATIONS: &[&str] = &["动机"];
const FEARS: &[&str] = &["恐惧", "害怕"];
const VOICE: &[&str] = &["语气", "说话方式", "口吻"];
const DESCRIPTION: &[&str] = &["经过", "过程", "起因", "描述"];
const OUTCOME: &[&str] = &["结果", "结局", "影响", "后果"];
/// 只说明写的是同一个对象的某一面，没有对应的字段。
const OTHER_FACETS: &[&str] = &["性格", "背景", "经历", "生平", "能力", "关系", "人际关系"];

// ---- 拆分 ----

#[derive(Default)]
struct Section {
    title: String,
    level: u64,
    /// 标题下、第一个子标题之前的内容。
    own: Vec<Value>,
    children: Vec<Section>,
}

/// 分类标题对应的对象类型和词条类型。
type Class = (&'static str, &'static str);

/// 一节对应一条。`角色`、`地点` 这样的标题只说明下面各节的类型；
/// `外貌`、`动机` 这样的标题属于上一级的对象。
pub fn split(source: &str, blocks: Vec<Value>) -> Vec<ProposalContent> {
    let mut root = outline(blocks);
    let mut found = Vec::new();
    if !root.own.is_empty() {
        let own = std::mem::take(&mut root.own);
        found.push(content(source, None, &[], own));
    }
    // 只有一个最外层标题时，它是整份文件的名称。
    let whole = matches!(&root.children[..], [only] if !only.children.is_empty());
    for section in root.children {
        collect(section, None, &mut Vec::new(), whole, &mut found);
    }
    found
}

fn outline(blocks: Vec<Value>) -> Section {
    let mut open = vec![Section::default()];
    let fold = |open: &mut Vec<Section>| {
        if let Some(done) = open.pop() {
            if let Some(parent) = open.last_mut() {
                parent.children.push(done);
            }
        }
    };
    for block in blocks {
        let level = block["attrs"]["level"].as_u64().unwrap_or(1);
        if block["type"] != "heading" {
            if let Some(section) = open.last_mut() {
                section.own.push(block);
            }
            continue;
        }
        while open.len() > 1 && open.last().is_some_and(|section| section.level >= level) {
            fold(&mut open);
        }
        open.push(Section {
            title: plain(std::slice::from_ref(&block)).trim().into(),
            level,
            ..Section::default()
        });
    }
    while open.len() > 1 {
        fold(&mut open);
    }
    open.pop().unwrap_or_default()
}

fn collect(
    mut section: Section,
    inherited: Option<Class>,
    path: &mut Vec<String>,
    whole: bool,
    found: &mut Vec<ProposalContent>,
) {
    let has_children = !section.children.is_empty();
    let class = class_of(&section.title)
        .filter(|_| has_children || inherited.is_none())
        .or_else(|| {
            // 分类里再分一层，例如「角色」下的「北境」。
            let grouped = section.own.is_empty() && has_children && !describes_one(&section);
            inherited.filter(|_| grouped)
        });
    let holds_classes = holds_classes(&section);
    let leaf = class.is_none()
        && !(whole && !describes_one(&section))
        && !holds_classes
        && (!section.own.is_empty() || !has_children || describes_one(&section));
    if leaf {
        // 没有归类的空标题只是占位。
        if !section.own.is_empty() || has_children || inherited.is_some() {
            let title = section.title.clone();
            found.push(content(&title, inherited, path, flatten(section)));
        }
        return;
    }
    let own = std::mem::take(&mut section.own);
    if !own.is_empty() {
        let listed = class.and_then(|class| definitions(&own).map(|items| (class, items)));
        match listed {
            Some((class, items)) => {
                path.push(section.title.clone());
                for (name, text) in items {
                    found.push(content(&name, Some(class), path, vec![paragraph(&text)]));
                }
                path.pop();
            }
            None => found.push(content(&section.title, None, path, own)),
        }
    }
    path.push(section.title.clone());
    for child in section.children {
        collect(child, class.or(inherited), path, false, found);
    }
    path.pop();
}

fn holds_classes(section: &Section) -> bool {
    section
        .children
        .iter()
        .any(|child| class_of(&child.title).is_some() || holds_classes(child))
}

fn describes_one(section: &Section) -> bool {
    section.children.iter().any(|child| {
        [
            SUMMARY,
            APPEARANCE,
            GOALS,
            MOTIVATIONS,
            FEARS,
            VOICE,
            DESCRIPTION,
            OUTCOME,
            OTHER_FACETS,
        ]
        .iter()
        .any(|names| names.contains(&bare(&child.title)))
    })
}

fn flatten(section: Section) -> Vec<Value> {
    let mut blocks = section.own;
    for child in section.children {
        blocks.push(json!({
            "type": "heading",
            "attrs": { "level": child.level.clamp(1, 6) },
            "content": [{ "type": "text", "text": child.title }]
        }));
        blocks.extend(flatten(child));
    }
    blocks
}

fn content(
    title: &str,
    class: Option<Class>,
    path: &[String],
    blocks: Vec<Value>,
) -> ProposalContent {
    let (entity_type, entry_type) = class.unwrap_or(("entry", DEFAULT_ENTRY_TYPE));
    let name = match bare(title) {
        "" => title.trim(),
        name => name,
    };
    ProposalContent {
        entity_type: entity_type.into(),
        entry_type: entry_type.into(),
        name: name.into(),
        path: path.to_vec(),
        body: document(blocks),
        ..ProposalContent::default()
    }
}

/// 分类下直接列出的 `名称：说明`，每一行都是这样才算。
fn definitions(blocks: &[Value]) -> Option<Vec<(String, String)>> {
    let lines: Vec<_> = blocks.iter().flat_map(lines).collect();
    let items = lines
        .iter()
        .map(|line| {
            let (name, text) = labelled(line)?;
            (name.chars().count() <= NAME_CHARS && !is_field(name))
                .then(|| (name.to_string(), text.to_string()))
        })
        .collect::<Option<Vec<_>>>()?;
    (!items.is_empty()).then_some(items)
}

/// 列表按条目，其他按整块。
fn lines(block: &Value) -> Vec<String> {
    match (block["type"].as_str(), block["content"].as_array()) {
        (Some("bulletList" | "orderedList"), Some(items)) => items
            .iter()
            .map(|item| plain(std::slice::from_ref(item)))
            .collect(),
        _ => vec![plain(std::slice::from_ref(block))],
    }
}

fn labelled(line: &str) -> Option<(&str, &str)> {
    let (label, value) = line.split_once(['：', ':'])?;
    let (label, value) = (label.trim(), value.trim());
    (!label.is_empty() && !value.is_empty()).then_some((label, value))
}

/// 去掉标题里的序号。
fn bare(title: &str) -> &str {
    let title = title.trim();
    let unnumbered = title.trim_start_matches(|c: char| {
        c.is_ascii_digit() || "一二三四五六七八九十（）()".contains(c)
    });
    match unnumbered.strip_prefix(['、', '.', '．', ' ']) {
        Some(rest) if unnumbered.len() < title.len() => rest.trim(),
        _ => title,
    }
}

fn class_of(title: &str) -> Option<Class> {
    let mut name = bare(title);
    for suffix in ["设定", "资料", "列表", "一览", "档案", "介绍", "集"] {
        if let Some(rest) = name.strip_suffix(suffix).filter(|rest| !rest.is_empty()) {
            name = rest;
        }
    }
    Some(match name {
        "角色" | "人物" | "主角" | "配角" | "反派" | "登场人物" | "主要人物" | "主要角色"
        | "次要人物" | "次要角色" => ("character", ""),
        "事件" | "历史事件" | "大事" | "大事记" | "年表" | "历史" => ("event", ""),
        "地点" | "地理" | "场所" | "地名" | "城市" => ("entry", "地点"),
        "组织" | "势力" | "阵营" | "门派" | "家族" | "派系" => ("entry", "组织"),
        "物品" | "道具" | "武器" | "装备" | "法宝" => ("entry", "物品"),
        "设定" | "世界观" | "世界" | "规则" | "体系" | "力量体系" | "种族" | "文化" | "其他"
        | "其它" => ("entry", DEFAULT_ENTRY_TYPE),
        _ => return None,
    })
}

// ---- 与已有资料比对 ----

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProposalNote {
    /// 会补充到已有对象。
    Merge(String),
    /// 已有对象里已经有全部内容。
    Known(String),
    /// 可能与已有对象是同一个。
    Similar(String),
    /// 与同时待确认的另一条同名。
    Repeated,
}

struct Known {
    entity: EntityRef,
    title: String,
    names: Vec<String>,
    text: String,
}

/// 已有对象的名称和全文，供多条内容依次比对。
pub struct KnownObjects(Vec<Known>);

impl KnownObjects {
    pub fn new(library: &LibraryProjectSnapshot) -> Self {
        let known =
            |entity_type: &str, id: &str, title: &str, aliases: &[String], texts: &[&str]| Known {
                entity: EntityRef {
                    entity_type: entity_type.into(),
                    entity_id: id.into(),
                },
                title: title.into(),
                names: std::iter::once(title)
                    .chain(aliases.iter().map(String::as_str))
                    .map(folded)
                    .filter(|name| !name.is_empty())
                    .collect(),
                text: texts
                    .iter()
                    .map(|text| entry_rich_text_to_plain_text(text))
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
        let entries = library.entries.iter().map(|item| {
            known(
                "entry",
                &item.id,
                &item.title,
                &[],
                &[&item.summary, &item.body],
            )
        });
        let characters = library.characters.iter().map(|item| {
            let texts = [
                item.summary.as_str(),
                &item.appearance,
                &item.goals,
                &item.motivations,
                &item.fears,
            ];
            known("character", &item.id, &item.name, &item.aliases, &texts)
        });
        let events = library.events.iter().map(|item| {
            let texts = [item.description.as_str(), &item.outcome];
            known("event", &item.id, &item.title, &[], &texts)
        });
        Self(entries.chain(characters).chain(events).collect())
    }

    fn get(&self, entity: &EntityRef) -> Option<&Known> {
        self.0.iter().find(|known| known.entity == *entity)
    }

    /// 名称或别名就是这个词的对象，名称相同的优先。
    pub fn named(&self, name: &str) -> Option<(&EntityRef, &str)> {
        let name = folded(name);
        self.0
            .iter()
            .find(|known| known.names.first() == Some(&name))
            .or_else(|| self.0.iter().find(|known| known.names.contains(&name)))
            .map(|known| (&known.entity, known.title.as_str()))
    }

    /// 同类而且名称完全相同的唯一一个对象。
    fn same(&self, content: &ProposalContent) -> Option<&Known> {
        let name = folded(&content.name);
        let mut same = self.0.iter().filter(|known| {
            known.entity.entity_type == content.entity_type && known.names.first() == Some(&name)
        });
        same.next().filter(|_| same.next().is_none())
    }

    /// 名称或别名相同，或者一个名称包含另一个。
    fn similar(&self, content: &ProposalContent) -> Option<&Known> {
        let name = folded(&content.name);
        let within = |short: &str, long: &str| short.chars().count() > 1 && long.contains(short);
        self.0
            .iter()
            .find(|known| known.names.contains(&name))
            .or_else(|| {
                self.0.iter().find(|known| {
                    known.entity.entity_type == content.entity_type
                        && known
                            .names
                            .iter()
                            .any(|known| within(known, &name) || within(&name, known))
                })
            })
    }

    /// 决定默认怎么处理：同名的补充进去，拿不准的先不选。
    pub fn settle(&self, content: &mut ProposalContent) {
        let same = self.same(content);
        content.merge = same.map(|known| known.entity.clone());
        content.selected = match same {
            Some(known) => !known.holds(content),
            None => self.similar(content).is_none(),
        };
    }

    pub fn note(&self, content: &ProposalContent) -> Option<ProposalNote> {
        if let Some(known) = content.merge.as_ref().and_then(|target| self.get(target)) {
            let title = known.title.clone();
            return Some(if known.holds(content) {
                ProposalNote::Known(title)
            } else {
                ProposalNote::Merge(title)
            });
        }
        self.similar(content)
            .map(|known| ProposalNote::Similar(known.title.clone()))
    }
}

impl Known {
    fn holds(&self, content: &ProposalContent) -> bool {
        entry_rich_text_to_plain_text(&content.body)
            .lines()
            .filter(|line| !line.trim().is_empty())
            .all(|line| self.text.contains(line.trim()))
    }
}

/// 每条待确认内容旁边的说明；没有需要说明的就不列出。
pub fn proposal_notes(
    library: &LibraryProjectSnapshot,
    proposals: &[Proposal],
) -> HashMap<String, ProposalNote> {
    let known = KnownObjects::new(library);
    let mut names = HashSet::new();
    proposals
        .iter()
        .filter_map(|proposal| {
            let content = &proposal.content;
            let first = names.insert((content.entity_type.clone(), folded(&content.name)));
            let note = known
                .note(content)
                .or((!first).then_some(ProposalNote::Repeated))?;
            Some((proposal.id.clone(), note))
        })
        .collect()
}

fn folded(name: &str) -> String {
    name.trim().to_lowercase()
}

// ---- 存入待确认 ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub project_id: String,
    pub added: usize,
    /// 已经在待确认里、内容也相同的条数。
    pub repeated: usize,
}

/// `sources` 是来源名称和从中拆出的内容，一个来源成为一组。
pub fn propose(
    connection: &Connection,
    project_id: &str,
    sources: Vec<(String, Vec<ProposalContent>)>,
) -> rusqlite::Result<ImportReport> {
    let repository = ProposalRepository::new(connection);
    let known = KnownObjects::new(&load_project_snapshot(connection, project_id)?);
    let mut seen: HashSet<_> = repository
        .list_pending(project_id)?
        .into_iter()
        .map(|proposal| (proposal.content.name, proposal.content.body))
        .collect();
    let mut names = HashSet::new();
    let mut report = ImportReport {
        project_id: project_id.into(),
        added: 0,
        repeated: 0,
    };
    for (source, contents) in sources {
        let mut fresh = Vec::new();
        for mut content in contents {
            if !seen.insert((content.name.clone(), content.body.clone())) {
                report.repeated += 1;
                continue;
            }
            known.settle(&mut content);
            if !names.insert((content.entity_type.clone(), folded(&content.name))) {
                content.selected = false;
            }
            fresh.push(content);
        }
        report.added += fresh.len();
        repository.create_batch(project_id, &source, &fresh)?;
    }
    Ok(report)
}

// ---- 修改 ----

/// 改动名称或类型后重新比对。作者改过默认的勾选时保持他的选择。
pub fn revise(
    connection: &Connection,
    id: &str,
    change: impl FnOnce(&mut ProposalContent),
) -> rusqlite::Result<()> {
    let repository = ProposalRepository::new(connection);
    let Some(proposal) = repository
        .get(id)?
        .filter(|proposal| proposal.status == ProposalStatus::Pending)
    else {
        return Ok(());
    };
    let known = KnownObjects::new(&load_project_snapshot(connection, &proposal.project_id)?);
    let selected = proposal.content.selected;
    let mut usual = proposal.content.clone();
    known.settle(&mut usual);
    let mut content = proposal.content;
    change(&mut content);
    known.settle(&mut content);
    if usual.selected != selected {
        content.selected = selected;
    }
    repository.save_content(id, &content)
}

// ---- 加入资料 ----

/// 一次加入所做的全部改动，用来整体撤销。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AcceptUndo {
    proposals: Vec<String>,
    pub created: Vec<EntityRef>,
    pub merged: Vec<ObjectEdit>,
}

pub fn accept(connection: &Connection, ids: &[String]) -> rusqlite::Result<AcceptUndo> {
    let repository = ProposalRepository::new(connection);
    let mut undo = AcceptUndo::default();
    for id in ids {
        let Some(proposal) = repository
            .get(id)?
            .filter(|proposal| proposal.status == ProposalStatus::Pending)
        else {
            continue;
        };
        add(
            connection,
            &proposal.project_id,
            proposal.content,
            &mut undo,
        )?;
        undo.proposals.push(proposal.id);
    }
    repository.set_status(&undo.proposals, ProposalStatus::Accepted)?;
    Ok(undo)
}

/// 直接写入一条内容，不经过待确认。
pub fn jot(
    connection: &Connection,
    project_id: &str,
    content: ProposalContent,
) -> rusqlite::Result<AcceptUndo> {
    let mut undo = AcceptUndo::default();
    add(connection, project_id, content, &mut undo)?;
    Ok(undo)
}

/// 补充到指定的对象，它不在了就新建。
fn add(
    connection: &Connection,
    project_id: &str,
    mut content: ProposalContent,
    undo: &mut AcceptUndo,
) -> rusqlite::Result<()> {
    let target = match content.merge.take() {
        Some(target) => is_alive(connection, &target)?.then_some(target),
        None => None,
    };
    match target {
        Some(target) => {
            content.entity_type.clone_from(&target.entity_type);
            let added = object_content(project_id, &content);
            undo.merged
                .extend(edit_reversibly(connection, &target, |snapshot| {
                    merge(&mut snapshot.content, added);
                })?);
        }
        None => {
            let snapshot = ObjectSnapshot {
                content: object_content(project_id, &content),
                links: Vec::new(),
            };
            undo.created.push(write_object(
                connection,
                None,
                snapshot,
                VersionSource::Edit,
            )?);
        }
    }
    Ok(())
}

/// 新建的对象进回收站，补充的内容退回原样，待确认的内容重新列出。
pub fn undo_accept(connection: &Connection, undo: &AcceptUndo) -> rusqlite::Result<()> {
    for entity in &undo.created {
        delete_object(connection, entity)?;
    }
    for edit in undo.merged.iter().rev() {
        revert_edit(connection, edit)?;
    }
    ProposalRepository::new(connection).set_status(&undo.proposals, ProposalStatus::Pending)
}

fn is_alive(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<bool> {
    let table = match entity.entity_type.as_str() {
        "entry" => "entries",
        "character" => "characters",
        "event" => "events",
        _ => return Ok(false),
    };
    connection.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1 AND deleted_at IS NULL)"),
        [&entity.entity_id],
        |row| row.get(0),
    )
}

fn object_content(project_id: &str, content: &ProposalContent) -> ObjectContent {
    let mut blocks = blocks_of(&content.body);
    let mut tags = take_field(&mut blocks, TAGS).map_or_else(Vec::new, |tags| list(&tags));
    tags.dedup();
    let name = content.name.trim().to_string();
    let project_id = project_id.to_string();
    match content.entity_type.as_str() {
        "character" => {
            let written = take_field(&mut blocks, ALIASES).map(|value| list(&value));
            let faction = take_field(&mut blocks, FACTION);
            ObjectContent::Character(CharacterDraft {
                project_id,
                name,
                aliases: written.unwrap_or_else(|| content.aliases.clone()),
                appearance: document(take_facet(&mut blocks, APPEARANCE)),
                goals: document(take_facet(&mut blocks, GOALS)),
                motivations: document(take_facet(&mut blocks, MOTIVATIONS)),
                fears: document(take_facet(&mut blocks, FEARS)),
                voice: document(take_facet(&mut blocks, VOICE)),
                summary: document(leading(blocks, SUMMARY)),
                faction: faction.unwrap_or_else(|| content.faction.clone()),
                tags,
            })
        }
        "event" => {
            let time_label =
                take_field(&mut blocks, TIME).unwrap_or_else(|| content.time_label.clone());
            let location =
                take_field(&mut blocks, LOCATION).unwrap_or_else(|| content.location.clone());
            ObjectContent::Event(
                EventDraft {
                    project_id,
                    title: name,
                    sort_key: year(&time_label).unwrap_or_default(),
                    undated: year(&time_label).is_none(),
                    outcome: document(take_facet(&mut blocks, OUTCOME)),
                    description: document(leading(blocks, DESCRIPTION)),
                    time_label,
                    start_label: String::new(),
                    end_label: String::new(),
                    location,
                    importance: DEFAULT_IMPORTANCE,
                    tags,
                },
                Vec::new(),
                Vec::new(),
            )
        }
        _ => ObjectContent::Entry(EntryDraft {
            project_id,
            entry_type: if content.entry_type.trim().is_empty() {
                DEFAULT_ENTRY_TYPE.into()
            } else {
                content.entry_type.trim().into()
            },
            title: name,
            summary: document(take_facet(&mut blocks, SUMMARY)),
            body: document(blocks),
            tags,
            status: DRAFT_STATUS.into(),
        }),
    }
}

/// 列表里用来认出这一条的文字，不含单独成行的字段。
pub fn gist(content: &ProposalContent) -> String {
    let mut blocks = blocks_of(&content.body);
    for names in [ALIASES, FACTION, TIME, LOCATION, TAGS] {
        take_field(&mut blocks, names);
    }
    plain(&blocks)
}

/// 已经写着的内容不动：短字段只填空白，长文字接在后面，重复的段落略过。
fn merge(current: &mut ObjectContent, added: ObjectContent) {
    fn fill(current: &mut String, added: String) {
        if current.trim().is_empty() {
            *current = added;
        }
    }
    fn union(current: &mut Vec<String>, added: Vec<String>) {
        for value in added {
            if !current.contains(&value) {
                current.push(value);
            }
        }
    }
    fn append(current: &mut String, added: &str) {
        let known = entry_rich_text_to_plain_text(current);
        let fresh: Vec<_> = blocks_of(added)
            .into_iter()
            .filter(|block| {
                let text = plain(std::slice::from_ref(block));
                !text.trim().is_empty() && !known.contains(text.trim())
            })
            .collect();
        if !fresh.is_empty() {
            let mut blocks = blocks_of(current);
            blocks.extend(fresh);
            *current = document(blocks);
        }
    }
    match (current, added) {
        (ObjectContent::Entry(current), ObjectContent::Entry(added)) => {
            append(&mut current.summary, &added.summary);
            append(&mut current.body, &added.body);
            union(&mut current.tags, added.tags);
        }
        (ObjectContent::Character(current), ObjectContent::Character(added)) => {
            append(&mut current.summary, &added.summary);
            append(&mut current.appearance, &added.appearance);
            append(&mut current.goals, &added.goals);
            append(&mut current.motivations, &added.motivations);
            append(&mut current.fears, &added.fears);
            append(&mut current.voice, &added.voice);
            fill(&mut current.faction, added.faction);
            union(&mut current.aliases, added.aliases);
            union(&mut current.tags, added.tags);
        }
        (ObjectContent::Event(current, ..), ObjectContent::Event(added, ..)) => {
            append(&mut current.description, &added.description);
            append(&mut current.outcome, &added.outcome);
            if current.undated && !added.undated {
                current.sort_key = added.sort_key;
                current.undated = false;
            }
            fill(&mut current.time_label, added.time_label);
            fill(&mut current.location, added.location);
            union(&mut current.tags, added.tags);
        }
        _ => {}
    }
}

// ---- 从原文取字段 ----

fn is_field(label: &str) -> bool {
    [ALIASES, FACTION, TIME, LOCATION, TAGS]
        .iter()
        .any(|names| names.contains(&label.to_lowercase().as_str()))
}

/// 取出 `别名：老灯塔` 这样单独一行的字段，并从正文里移走。
fn take_field(blocks: &mut Vec<Value>, names: &[&str]) -> Option<String> {
    let read = |block: &Value| {
        let text = plain(std::slice::from_ref(block));
        let (label, value) = labelled(&text)?;
        let short = value.chars().count() <= FIELD_CHARS && !text.trim().contains('\n');
        (short && names.contains(&label.to_lowercase().as_str())).then(|| value.to_string())
    };
    for index in 0..blocks.len() {
        match blocks[index]["type"].as_str() {
            Some("heading") => return None,
            Some("paragraph") => {
                if let Some(value) = read(&blocks[index]) {
                    blocks.remove(index);
                    return Some(value);
                }
            }
            Some("bulletList" | "orderedList") => {
                let Some(items) = blocks[index]["content"].as_array_mut() else {
                    continue;
                };
                let found = items
                    .iter()
                    .enumerate()
                    .find_map(|(at, item)| Some((at, read(item)?)));
                if let Some((at, value)) = found {
                    items.remove(at);
                    if items.is_empty() {
                        blocks.remove(index);
                    }
                    return Some(value);
                }
            }
            _ => {}
        }
    }
    None
}

/// 取出这个小标题下的内容，直到下一个同级或更高的标题。
fn take_facet(blocks: &mut Vec<Value>, names: &[&str]) -> Vec<Value> {
    let level = |block: &Value| {
        (block["type"] == "heading").then(|| block["attrs"]["level"].as_u64().unwrap_or(1))
    };
    let found = blocks.iter().enumerate().find_map(|(index, block)| {
        let own = level(block)?;
        let title = plain(std::slice::from_ref(block));
        names.contains(&bare(&title)).then_some((index, own))
    });
    let Some((start, own)) = found else {
        return Vec::new();
    };
    let end = blocks[start + 1..]
        .iter()
        .position(|block| level(block).is_some_and(|level| level <= own))
        .map_or(blocks.len(), |offset| start + 1 + offset);
    blocks.drain(start..end).skip(1).collect()
}

/// 对应主要正文的小标题不必保留，内容并到开头。
fn leading(mut blocks: Vec<Value>, names: &[&str]) -> Vec<Value> {
    let facet = take_facet(&mut blocks, names);
    let at = blocks
        .iter()
        .position(|block| block["type"] == "heading")
        .unwrap_or(blocks.len());
    blocks.splice(at..at, facet);
    blocks
}

fn list(value: &str) -> Vec<String> {
    value
        .trim_matches(['[', ']'])
        .split(['、', '，', ',', '；', ';', '/'])
        .map(|item| item.trim().trim_matches(['"', '\'', '#']))
        .filter(|item| !item.is_empty())
        .map(Into::into)
        .collect()
}

/// `第三纪 213 年秋` 里的 213；没有年份时为空。
fn year(label: &str) -> Option<i64> {
    label
        .split('年')
        .next()
        .filter(|before| before.len() < label.len())
        .and_then(|before| {
            let digits: String = before
                .trim_end()
                .chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.chars().rev().collect::<String>().parse().ok()
        })
}

fn blocks_of(body: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(&normalize_entry_rich_text(body))
        .ok()
        .and_then(|mut document| match document["content"].take() {
            Value::Array(blocks) => Some(blocks),
            _ => None,
        })
        .unwrap_or_default()
        .into_iter()
        .filter(|block| !plain(std::slice::from_ref(block)).trim().is_empty())
        .collect()
}

fn document(blocks: Vec<Value>) -> String {
    if blocks.is_empty() {
        return normalize_entry_rich_text("");
    }
    json!({ "type": "doc", "content": blocks }).to_string()
}

fn plain(blocks: &[Value]) -> String {
    entry_rich_text_to_plain_text(&json!({ "type": "doc", "content": blocks }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::documents::read_pasted;

    fn found(text: &str) -> Vec<String> {
        split("旧设定", read_pasted(text))
            .iter()
            .map(|item| {
                let kind = if item.entity_type == "entry" {
                    &item.entry_type
                } else {
                    &item.entity_type
                };
                format!("{kind} {}", item.name)
            })
            .collect()
    }

    #[test]
    fn headings_that_name_a_kind_classify_what_is_below() {
        let text = "开头说明\n# 北境设定集\n总述\n## 一、人物\n### 1. 艾琳\n队长\n#### 外貌\n短发\n### 罗恩\n## 地点\n- 银港：冬季封冻\n- 北方城墙：抵御风暴\n## 魔法体系\n灌注金属";
        assert_eq!(
            found(text),
            [
                "设定 旧设定",
                "设定 北境设定集",
                "character 艾琳",
                "character 罗恩",
                "地点 银港",
                "地点 北方城墙",
                "设定 魔法体系",
            ]
        );
    }

    #[test]
    fn a_heading_with_facets_is_one_object() {
        assert_eq!(found("# 艾琳\n## 外貌\n短发\n## 性格\n固执"), ["设定 艾琳"]);
        assert_eq!(found("# 甲\n一\n# 乙\n二"), ["设定 甲", "设定 乙"]);
        assert_eq!(
            found("# 角色\n## 北境\n### 艾琳\n队长\n## 塞拉\n账房"),
            ["character 艾琳", "character 塞拉"]
        );
        assert_eq!(found("只有一段话"), ["设定 旧设定"]);
        assert!(found(" \n").is_empty());
    }

    #[test]
    fn fields_and_facets_move_into_their_places() {
        let body = document(read_pasted(
            "- 别名：老灯塔、守塔人\n- 身高：一米八\n\n标签：北境\n## 简介\n退役的守夜人\n## 动机\n弥补过错\n## 往事\n失踪过",
        ));
        let mut proposal = ProposalContent {
            entity_type: "character".into(),
            name: "罗恩".into(),
            body,
            ..ProposalContent::default()
        };
        let ObjectContent::Character(character) = object_content("p", &proposal) else {
            unreachable!()
        };
        let text = entry_rich_text_to_plain_text;
        assert_eq!(character.aliases, ["老灯塔", "守塔人"]);
        assert_eq!(character.tags, ["北境"]);
        assert_eq!(text(&character.motivations), "弥补过错");
        assert_eq!(
            text(&character.summary),
            "身高：一米八\n退役的守夜人\n往事\n失踪过"
        );

        // 换成没有这些字段的类型时，文字都留在正文里。
        proposal.entity_type = "entry".into();
        let ObjectContent::Entry(entry) = object_content("p", &proposal) else {
            unreachable!()
        };
        assert!(text(&entry.body).contains("别名：老灯塔、守塔人"));
        assert_eq!(text(&entry.summary), "退役的守夜人");
    }

    #[test]
    fn a_year_orders_the_event() {
        assert_eq!(year("第三纪 213 年秋"), Some(213));
        assert_eq!(year("213年"), Some(213));
        assert_eq!(year("去年"), None);
        assert_eq!(year("213"), None);
    }
}
