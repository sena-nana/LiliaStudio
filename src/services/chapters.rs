//! 章节的拆分、先后，以及检查结果是否还作数。

use rusqlite::Connection;
use serde_json::{json, Value};

use super::{
    chapter_check::Materials,
    library::{load_project_snapshot, LibraryProjectSnapshot},
};
use crate::domain::{
    chapter::{Chapter, ChapterRepository, Finding, Resolution},
    entry_rich_text::entry_rich_text_to_plain_text,
};

/// 章节标题独占一行，超过这个长度就当作正文。
const TITLE_CHARS: usize = 30;
const UNNUMBERED: &[&str] = &[
    "序章", "序幕", "楔子", "引子", "尾声", "终章", "后记", "番外",
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChapterReview {
    pub chapter: Chapter,
    pub findings: Vec<Finding>,
    pub state: ChapterState,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChapterState {
    Unchecked,
    /// 正文或所在的事件在检查之后改过。
    TextChanged,
    /// 用到的这些设定在检查之后改过。
    SettingChanged(Vec<String>),
    Checked,
}

impl ChapterReview {
    /// 还在正文里、还没处理的发现。
    pub fn open(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|finding| finding.resolution == Resolution::Open && self.holds(finding))
    }

    pub fn holds(&self, finding: &Finding) -> bool {
        self.chapter.body.contains(&finding.quote)
    }
}

pub fn review_chapters(
    connection: &Connection,
    project_id: &str,
) -> rusqlite::Result<Vec<ChapterReview>> {
    let repository = ChapterRepository::new(connection);
    let chapters = repository.list_project(project_id)?;
    let mut findings = repository.findings(project_id)?;
    let library = if chapters.iter().any(|chapter| chapter.check.is_some()) {
        load_project_snapshot(connection, project_id)?
    } else {
        LibraryProjectSnapshot::default()
    };
    let materials = Materials::new(connection, project_id, &library)?;
    Ok(chapters
        .into_iter()
        .map(|chapter| {
            let own;
            (own, findings) = std::mem::take(&mut findings)
                .into_iter()
                .partition(|finding| finding.chapter_id == chapter.id);
            ChapterReview {
                state: state(&chapter, &materials),
                findings: own,
                chapter,
            }
        })
        .collect())
}

fn state(chapter: &Chapter, materials: &Materials<'_>) -> ChapterState {
    let Some(check) = &chapter.check else {
        return ChapterState::Unchecked;
    };
    if check.body != chapter.body || check.event_id != chapter.event_id {
        return ChapterState::TextChanged;
    }
    let changed: Vec<_> = check
        .sources
        .iter()
        .filter(|source| {
            materials.fingerprint(&source.entity, chapter.event_id.as_deref())
                != Some(source.fingerprint.clone())
        })
        .map(|source| source.title.clone())
        .collect();
    if changed.is_empty() {
        ChapterState::Checked
    } else {
        ChapterState::SettingChanged(changed)
    }
}

/// 移到另一章之前，没有另一章时移到最后。
pub fn arrange_chapter(
    connection: &Connection,
    id: &str,
    before: Option<&str>,
) -> rusqlite::Result<()> {
    let repository = ChapterRepository::new(connection);
    let moved = repository
        .get(id)?
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    if before == Some(id) {
        return Ok(());
    }
    let mut chapters = repository.list_project(&moved.project_id)?;
    chapters.retain(|chapter| chapter.id != id);
    let at = before
        .and_then(|before| chapters.iter().position(|chapter| chapter.id == before))
        .unwrap_or(chapters.len());
    chapters.insert(at, moved);
    for (index, mut chapter) in chapters.into_iter().enumerate() {
        let position = index as i64 + 1;
        if chapter.position != position {
            chapter.position = position;
            repository.save(&chapter)?;
        }
    }
    Ok(())
}

// ---- 拆分 ----

/// 有「第一章」这样的标题时按它拆分，否则按最外面一层、不止一个的标题拆分；
/// 都没有就是一章。返回标题和正文，正文每行一段。
pub fn split_chapters(source: &str, blocks: &[Value]) -> Vec<(String, String)> {
    let rows: Vec<_> = blocks
        .iter()
        .flat_map(|block| {
            let level =
                (block["type"] == "heading").then(|| block["attrs"]["level"].as_u64().unwrap_or(1));
            text(block)
                .lines()
                .map(|line| (level, line.trim().to_string()))
                .collect::<Vec<_>>()
        })
        .filter(|(_, line)| !line.is_empty())
        .collect();
    let named = rows
        .iter()
        .any(|(_, line)| rank(line) == Some(Rank::Chapter));
    let outermost = (1..=6).find(|level| {
        rows.iter()
            .filter(|(found, _)| *found == Some(*level))
            .count()
            > 1
    });
    let whole = !named && outermost.is_none();
    let mut chapters: Vec<(String, Vec<String>)> = Vec::new();
    let mut volume = String::new();
    for (index, (level, line)) in rows.into_iter().enumerate() {
        let starts = if named {
            rank(&line) == Some(Rank::Chapter)
        } else if whole {
            index == 0 && level.is_some()
        } else {
            level == outermost
        };
        if named && rank(&line) == Some(Rank::Volume) {
            volume = line;
        } else if starts {
            let title = [std::mem::take(&mut volume), line].join(" ");
            chapters.push((title.trim().into(), Vec::new()));
        } else if let Some((_, body)) = chapters.last_mut() {
            body.push(line);
        } else if level.is_none() {
            chapters.push((source.into(), vec![line]));
        }
    }
    chapters.retain(|(_, body)| !body.is_empty());
    chapters
        .into_iter()
        .map(|(title, body)| (title, body.join("\n")))
        .collect()
}

/// 替换正文时不拆分，也不要标题。
pub fn chapter_body(blocks: &[Value]) -> String {
    let mut lines: Vec<_> = blocks
        .iter()
        .flat_map(|block| {
            text(block)
                .lines()
                .map(|line| line.trim().to_string())
                .collect::<Vec<_>>()
        })
        .filter(|line| !line.is_empty())
        .collect();
    let titled = blocks
        .first()
        .is_some_and(|block| block["type"] == "heading")
        || lines.first().is_some_and(|line| rank(line).is_some());
    if titled && lines.len() > 1 {
        lines.remove(0);
    }
    lines.join("\n")
}

#[derive(PartialEq)]
enum Rank {
    Volume,
    Chapter,
}

fn rank(line: &str) -> Option<Rank> {
    if line.chars().count() > TITLE_CHARS || line.ends_with(['。', '，', '；', '”', '…']) {
        return None;
    }
    let separated = |rest: &str| rest.chars().next().is_none_or(|c| !c.is_alphanumeric());
    if UNNUMBERED
        .iter()
        .any(|name| line.strip_prefix(name).is_some_and(separated))
    {
        return Some(Rank::Chapter);
    }
    let numeral = |c: char| c.is_ascii_digit() || "〇零一二两三四五六七八九十百千".contains(c);
    let rest = line.strip_prefix('第')?;
    let rest = rest.trim_start();
    let unit = rest.trim_start_matches(numeral);
    if unit.len() == rest.len() {
        return None;
    }
    let unit = unit.trim_start();
    if ["章", "回", "幕"].iter().any(|name| unit.starts_with(name)) {
        Some(Rank::Chapter)
    } else {
        ["卷", "部"]
            .iter()
            .any(|name| unit.strip_prefix(name).is_some_and(separated))
            .then_some(Rank::Volume)
    }
}

fn text(block: &Value) -> String {
    entry_rich_text_to_plain_text(&json!({ "type": "doc", "content": [block] }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::documents::read_pasted;

    fn titles(text: &str) -> Vec<String> {
        split_chapters("手稿", &read_pasted(text))
            .into_iter()
            .map(|(title, _)| title)
            .collect()
    }

    #[test]
    fn numbered_titles_split_even_without_heading_marks() {
        let text =
            "第一卷 冻原\n第一章 城墙\n雪停了。\n第一章里的事他不愿再提。\n第二章\n天亮了。\n尾声\n完。";
        assert_eq!(titles(text), ["第一卷 冻原 第一章 城墙", "第二章", "尾声"]);
        let chapters = split_chapters("手稿", &read_pasted(text));
        assert_eq!(chapters[0].1, "雪停了。\n第一章里的事他不愿再提。");
    }

    #[test]
    fn headings_split_at_the_outermost_repeated_level() {
        assert_eq!(
            titles("# 北境\n## 夜\n一\n### 其一\n二\n## 晨\n三"),
            ["夜", "晨"]
        );
        assert_eq!(titles("# 夜\n雪停了。"), ["夜"]);
        assert_eq!(titles("雪停了。\n天亮了。"), ["手稿"]);
    }

    #[test]
    fn text_before_the_first_title_is_kept() {
        assert_eq!(titles("写在前面。\n第一章\n雪停了。"), ["手稿", "第一章"]);
    }

    #[test]
    fn a_replacement_drops_its_title() {
        assert_eq!(
            chapter_body(&read_pasted("第一章 城墙\n雪停了。")),
            "雪停了。"
        );
        assert_eq!(chapter_body(&read_pasted("雪停了。")), "雪停了。");
    }
}
