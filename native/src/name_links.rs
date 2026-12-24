//! 在正文里找出已有对象的名称，供作者一次改为引用。

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

use ameya_core::domain::relation::EntityRef;
use nana_ui::runtime::rich::RichText;

/// 单个字的名称太容易误认，不提示。
const MIN_CHARS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FoundName {
    pub range: Range<usize>,
    pub title: String,
    pub target: EntityRef,
}

/// 可以引用的名称，按首字分组，长的在前。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Names(HashMap<char, Vec<(String, EntityRef)>>);

impl Names {
    /// 不列入正在写的 `current`，也不列入重名的对象，因为无法判断指哪一个。
    /// 别名同样不列入：引用总是显示对象的名称，换掉别名会改变原文。
    pub fn new(
        objects: impl IntoIterator<Item = (String, EntityRef)>,
        current: Option<&EntityRef>,
    ) -> Self {
        let mut unique = BTreeMap::new();
        for (title, entity) in objects {
            if title.chars().count() >= MIN_CHARS {
                unique
                    .entry(title)
                    .and_modify(|entity| *entity = None)
                    .or_insert(Some(entity));
            }
        }
        let mut names: HashMap<_, Vec<_>> = HashMap::new();
        for (title, entity) in unique {
            if let Some((first, entity)) = title.chars().next().zip(entity) {
                if Some(&entity) == current {
                    continue;
                }
                names.entry(first).or_default().push((title, entity));
            }
        }
        for group in names.values_mut() {
            group.sort_by_key(|(title, _)| std::cmp::Reverse(title.len()));
        }
        Self(names)
    }

    pub fn find(&self, rich: &RichText) -> Vec<FoundName> {
        let text = rich.text();
        let mut found = Vec::new();
        let mut from = 0;
        for (start, first) in text.char_indices() {
            // 正在输入的 `@名称` 由菜单处理。
            if start < from || text[..start].ends_with('@') {
                continue;
            }
            let Some((title, target)) = self.0.get(&first).and_then(|names| {
                names
                    .iter()
                    .find(|(title, _)| stands_alone(text, start, title))
            }) else {
                continue;
            };
            let range = start..start + title.len();
            from = range.end;
            if !is_code_or_link(rich, &range) {
                found.push(FoundName {
                    range,
                    title: title.clone(),
                    target: target.clone(),
                });
            }
        }
        found
    }
}

/// 中文名称可以紧挨着其他字；英文名称必须是完整的单词。
fn stands_alone(text: &str, start: usize, title: &str) -> bool {
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let Some(rest) = text[start..].strip_prefix(title) else {
        return false;
    };
    let joined_before = letter(title.chars().next()) && letter(text[..start].chars().next_back());
    let joined_after = letter(title.chars().next_back()) && letter(rest.chars().next());
    !joined_before && !joined_after
}

fn is_code_or_link(rich: &RichText, range: &Range<usize>) -> bool {
    rich.spans().iter().any(|(span, style)| {
        span.start < range.end
            && range.start < span.end
            && (style.shape.family.is_some() || style.effect.is_some())
    })
}

#[cfg(test)]
mod tests {
    use nana_ui::runtime::rich::{RichSpanStyle, RichText};

    use super::Names;
    use crate::{rich_convert::mention_object, ui::Kind};

    fn names(titles: &[&str]) -> Names {
        let titles = titles.iter().enumerate();
        let objects =
            titles.map(|(id, title)| (title.to_string(), Kind::Entry.entity(&id.to_string())));
        Names::new(objects, Some(&Kind::Entry.entity("9")))
    }

    fn found(titles: &[&str], rich: &RichText) -> Vec<String> {
        names(titles)
            .find(rich)
            .into_iter()
            .map(|name| name.title)
            .collect()
    }

    #[test]
    fn the_longest_name_wins_and_every_occurrence_counts() {
        let text = RichText::new("北境王庭派人到北境，北境王庭否认。");
        assert_eq!(
            found(&["北境", "北境王庭"], &text),
            ["北境王庭", "北境", "北境王庭"]
        );
    }

    #[test]
    fn ambiguous_short_partial_and_typed_names_are_left_alone() {
        assert!(found(&["银港", "银港", "港"], &RichText::new("银港的港")).is_empty());
        let current = ["", "", "", "", "", "", "", "", "", "自己"];
        assert!(found(&current, &RichText::new("写到自己")).is_empty());
        let text = RichText::new("Ann met Anna, @Ann");
        assert_eq!(names(&["Ann"]).find(&text).len(), 1);
    }

    #[test]
    fn existing_mentions_links_and_code_are_skipped() {
        let mut builder = RichText::builder();
        builder
            .object(mention_object(&Kind::Entry.entity("0"), "银港"))
            .push("银港", RichSpanStyle::new().family("monospace"))
            .push("银港", RichSpanStyle::new().effect(3))
            .push("银港", RichSpanStyle::new().bold());
        assert_eq!(found(&["银港"], &builder.build()).len(), 1);
    }
}
