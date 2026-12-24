//! Ctrl+K：同一个输入框既找对象也执行命令。

use ameya_core::{
    domain::relation::EntityRef,
    services::{library::LibraryProjectSnapshot, search::SearchResult},
};
use nana_ui::runtime::CommandPaletteItem;

use crate::{
    message::Msg,
    ui::{entity_key, parse_entity, Area, ObjectRow, SettingsPage, Shelf},
};

const OBJECT_PREFIX: &str = "open:";
const OBJECT_LIMIT: usize = 12;
const RECENT_LIMIT: usize = 8;

fn commands() -> Vec<(String, String, Option<&'static str>, Msg)> {
    let mut commands = vec![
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

pub fn message(action: &str) -> Option<Msg> {
    if let Some(key) = action.strip_prefix(OBJECT_PREFIX) {
        return parse_entity(key).map(Msg::Open);
    }
    commands()
        .into_iter()
        .find(|(id, ..)| id == action)
        .map(|(.., message)| message)
}

/// 还没输入时先列最近打开的对象。标题命中排在正文命中之前；语义结果补在后面，
/// 不重复列出。文字对不上的只有语义结果，所以只给它写明原因。
pub fn items(
    query: &str,
    recent: &[EntityRef],
    objects: &[ObjectRow],
    semantic: &[SearchResult],
) -> Vec<CommandPaletteItem> {
    let query = query.trim().to_lowercase();
    let object =
        |key: String, title: &str| CommandPaletteItem::new(format!("{OBJECT_PREFIX}{key}"), title);
    let mut items = Vec::new();
    if query.is_empty() {
        let open = |entity: &EntityRef| objects.iter().find(|row| row.entity == *entity);
        for row in recent.iter().filter_map(open).take(RECENT_LIMIT) {
            items.push(object(entity_key(&row.entity), &row.title));
        }
    } else {
        let (mut titles, mut texts) = (Vec::new(), Vec::new());
        for row in objects {
            if row.title.to_lowercase().contains(&query) {
                titles.push(row);
            } else if row.text.contains(&query) {
                texts.push(row);
            }
        }
        let matched: Vec<_> = titles.into_iter().chain(texts).take(OBJECT_LIMIT).collect();
        for row in &matched {
            items.push(object(entity_key(&row.entity), &row.title));
        }
        for result in semantic {
            let key = format!("{}:{}", result.entity_type, result.entity_id);
            if !matched.iter().any(|row| entity_key(&row.entity) == key) {
                items.push(object(key, &result.title).category("语义相关"));
            }
        }
    }
    for (id, label, shortcut, _) in commands() {
        if query.is_empty() || label.to_lowercase().contains(&query) {
            let mut item = CommandPaletteItem::new(id, label);
            if let Some(shortcut) = shortcut {
                item = item.shortcut(shortcut);
            }
            items.push(item);
        }
    }
    items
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
        let ids: Vec<String> = items("城墙", &[], &objects, &[hit("b"), hit("c")])
            .iter()
            .map(|item| item.action.as_str().to_string())
            .collect();
        assert_eq!(ids, ["open:entry:b", "open:entry:a", "open:entry:c"]);
        assert!(matches!(message(&ids[0]), Some(Msg::Open(_))));
    }

    #[test]
    fn recent_objects_come_first_before_typing() {
        let objects = [row("a", "矿脉", ""), row("b", "北方城墙", "")];
        let recent = [Kind::Entry.entity("b"), Kind::Entry.entity("已删除")];
        let items = items("", &recent, &objects, &[]);
        assert_eq!(items[0].action.as_str(), "open:entry:b");
        assert!(!items[1].action.as_str().starts_with(OBJECT_PREFIX));
    }

    #[test]
    fn every_command_resolves_to_a_message() {
        for (id, ..) in commands() {
            assert!(message(&id).is_some(), "{id}");
        }
    }
}
