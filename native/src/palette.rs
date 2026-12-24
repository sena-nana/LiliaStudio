//! 搜索的结果：同一个输入框既找对象也执行命令。

use ameya_core::{
    domain::relation::EntityRef,
    services::{chapters::ChapterReview, library::LibraryProjectSnapshot, search::SearchResult},
};

use crate::{
    message::Msg,
    ui::{parse_entity, Area, ObjectRow, SettingsPage, Shelf},
};

const OBJECT_LIMIT: usize = 12;
const RECENT_LIMIT: usize = 8;
const CHAPTER_LIMIT: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Object(EntityRef),
    Chapter(String),
    Command(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Found {
    pub target: Target,
    pub label: String,
    /// 快捷键，或者为什么找到它。
    pub hint: Option<&'static str>,
}

fn commands() -> Vec<(String, String, Option<&'static str>, Msg)> {
    let mut commands = vec![
        (
            "note.new".into(),
            "记一笔".into(),
            Some("Ctrl N"),
            Msg::ToggleNote,
        ),
        ("window.mini".into(), "打开小窗".into(), None, Msg::OpenMini),
        (
            "project.new".into(),
            "新建项目".into(),
            None,
            Msg::EditProject { create: true },
        ),
        (
            "project.edit".into(),
            "编辑当前项目".into(),
            None,
            Msg::EditProject { create: false },
        ),
        (
            "settings.import".into(),
            "导入设定".into(),
            None,
            Msg::OpenImport,
        ),
        (
            "chapter.add".into(),
            "添加章节".into(),
            None,
            Msg::EditChapter(None),
        ),
    ];
    for (index, area) in Area::LENSES.into_iter().enumerate() {
        commands.push((
            format!("go.{index}"),
            format!("前往{}", area.label()),
            Some(["Ctrl 1", "Ctrl 2", "Ctrl 3", "Ctrl 4"][index]),
            Msg::Go(area),
        ));
    }
    for shelf in Shelf::all(&LibraryProjectSnapshot::default()) {
        commands.push((
            format!("new.{}", shelf.label()),
            format!("新建{}", shelf.label()),
            None,
            Msg::New(shelf),
        ));
    }
    for page in SettingsPage::ALL {
        commands.push((
            format!("settings.{page:?}"),
            format!("设置：{}", page.label()),
            None,
            Msg::OpenSettings(page),
        ));
    }
    commands
}

pub fn message(target: &Target) -> Option<Msg> {
    match target {
        Target::Object(entity) => Some(Msg::Open(entity.clone())),
        Target::Chapter(id) => Some(Msg::OpenChapter(id.clone())),
        Target::Command(id) => commands()
            .into_iter()
            .find(|(command, ..)| command == id)
            .map(|(.., message)| message),
    }
}

/// 还没输入时先列最近打开的对象。标题命中排在正文命中之前；语义结果补在后面，
/// 不重复列出。文字对不上的只有语义结果，所以只给它写明原因。
pub fn objects_found(
    query: &str,
    recent: &[EntityRef],
    objects: &[ObjectRow],
    semantic: &[SearchResult],
) -> Vec<Found> {
    let query = query.trim().to_lowercase();
    let object = |entity: &EntityRef, title: &str, hint| Found {
        target: Target::Object(entity.clone()),
        label: title.into(),
        hint,
    };
    if query.is_empty() {
        let open = |entity: &EntityRef| objects.iter().find(|row| row.entity == *entity);
        return recent
            .iter()
            .filter_map(open)
            .take(RECENT_LIMIT)
            .map(|row| object(&row.entity, &row.title, None))
            .collect();
    }
    let (mut titles, mut texts) = (Vec::new(), Vec::new());
    for row in objects {
        if row.title.to_lowercase().contains(&query) {
            titles.push(row);
        } else if row.text.contains(&query) {
            texts.push(row);
        }
    }
    let mut found: Vec<_> = titles
        .into_iter()
        .chain(texts)
        .take(OBJECT_LIMIT)
        .map(|row| object(&row.entity, &row.title, None))
        .collect();
    for result in semantic {
        let entity = parse_entity(&format!("{}:{}", result.entity_type, result.entity_id));
        let listed = |target: &Target| found.iter().any(|item| item.target == *target);
        if let Some(entity) = entity.filter(|entity| !listed(&Target::Object(entity.clone()))) {
            found.push(object(&entity, &result.title, Some("语义相关")));
        }
    }
    found
}

/// 标题或正文里写到的章节，标题命中在前。
pub fn chapters_found(query: &str, chapters: &[ChapterReview]) -> Vec<Found> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let (titles, texts): (Vec<_>, Vec<_>) = chapters
        .iter()
        .map(|review| &review.chapter)
        .filter(|chapter| {
            [&chapter.title, &chapter.body]
                .into_iter()
                .any(|text| text.to_lowercase().contains(&query))
        })
        .partition(|chapter| chapter.title.to_lowercase().contains(&query));
    titles
        .into_iter()
        .chain(texts)
        .take(CHAPTER_LIMIT)
        .map(|chapter| Found {
            target: Target::Chapter(chapter.id.clone()),
            label: chapter.title.clone(),
            hint: Some("章节"),
        })
        .collect()
}

pub fn commands_found(query: &str) -> Vec<Found> {
    let query = query.trim().to_lowercase();
    commands()
        .into_iter()
        .filter(|(_, label, ..)| label.to_lowercase().contains(&query))
        .map(|(id, label, hint, _)| Found {
            target: Target::Command(id),
            label,
            hint,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Kind;

    fn row(id: &str, title: &str, text: &str) -> ObjectRow {
        ObjectRow {
            entity: Kind::Entry.entity(id),
            kind: Kind::Entry,
            title: title.into(),
            shelf: Shelf::of(Kind::Entry),
            summary: String::new(),
            links: 0,
            text: text.into(),
            facet: String::new(),
            tags: Vec::new(),
            condition: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn title_matches_come_first_and_semantic_results_are_not_repeated() {
        let objects = [
            row("a", "矿脉", "提到城墙"),
            row("b", "北方城墙", "北方城墙"),
        ];
        let hit = |id: &str| SearchResult {
            entity_type: "entry".into(),
            entity_id: id.into(),
            title: id.into(),
            snippet: String::new(),
            score: 1.0,
        };
        let found = objects_found("城墙", &[], &objects, &[hit("b"), hit("c")]);
        let entry = |id: &str| Target::Object(Kind::Entry.entity(id));
        let targets: Vec<_> = found.iter().map(|item| item.target.clone()).collect();
        assert_eq!(targets, [entry("b"), entry("a"), entry("c")]);
        assert_eq!(found[2].hint, Some("语义相关"));
    }

    #[test]
    fn recent_objects_come_first_before_typing() {
        let objects = [row("a", "矿脉", ""), row("b", "北方城墙", "")];
        let recent = [Kind::Entry.entity("b"), Kind::Entry.entity("已删除")];
        let found = objects_found("", &recent, &objects, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "北方城墙");
    }

    #[test]
    fn every_command_resolves_to_a_message() {
        for (id, ..) in commands() {
            let target = Target::Command(id);
            assert!(message(&target).is_some(), "{target:?}");
        }
    }
}
