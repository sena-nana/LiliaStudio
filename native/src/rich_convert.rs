//! TipTap JSON ⇄ NanaUI RichText 双向转换器。
//!
//! 存量数据契约：合法内容是
//! TipTap 文档 JSON `{"type":"doc","content":[...]}`；空串与非 doc JSON 按
//! 纯文本包裹规则归一为段落（CRLF 归一、按 `\n` 分段）。
//!
//! RichText 只有「文字 + 样式区间」，所以块结构写成看得见的行首记号，
//! 保存时再认回来：列表是 `• ` 和 `1. `，下级缩进两格，引用是 `❝ `，
//! 分隔线是 `———`；标题靠相对字号，代码靠等宽字体识别。
//! 链接地址和 `@` 引用的目标在 RichText 里只有编号，由进程内的登记表对应。

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard};

use ameya_core::domain::{
    entry_rich_text::{mention_label, mention_node, mention_target},
    relation::EntityRef,
};
use nana_ui::core::RichLabelStyle;
use nana_ui::runtime::rich::{
    PaintColor, RichObject, RichSpanStyle, RichText, RichTextBuilder, OBJECT_REPLACEMENT,
};
use serde_json::{json, Value};

use crate::ui::{entity_key, parse_entity};

/// 与存量 `EMPTY_DOCUMENT` 常量一致。
pub const EMPTY_DOCUMENT: &str = r#"{"type":"doc","content":[{"type":"paragraph"}]}"#;

const BULLET: &str = "• ";
const QUOTE: &str = "❝ ";
const RULE: &str = "———";
const INDENT: &str = "  ";
const MONOSPACE: &str = "monospace";
/// 代码块和行内代码都用等宽字体，靠字号区分。
const CODE_BLOCK_EM: f32 = 0.95;
const HEADING_EM: [f32; 6] = [2.0, 1.5, 1.25, 1.1, 1.0, 0.9];

/// TipTap 文档 JSON → NanaUI RichText。非 JSON 或非 doc 结构的输入按
/// 纯文本处理。
pub fn tiptap_to_rich(value: &str) -> RichText {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return RichText::new("");
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
        if let Some(blocks) = doc_blocks(&parsed) {
            let mut writer = Writer::default();
            writer.blocks(blocks, "", "");
            return writer.builder.build();
        }
    }
    RichText::new(value.replace("\r\n", "\n").replace('\r', "\n"))
}

/// 保存用的内容：只有普通段落时是纯文字，否则是 TipTap 文档。
pub fn rich_to_stored(rich: &RichText) -> String {
    let document = rich_to_tiptap(rich);
    let plain = rich_to_tiptap(&RichText::new(rich.text())) == document
        && !["bulletList", "orderedList", "blockquote", "horizontalRule"]
            .iter()
            .any(|kind| document.contains(&format!("\"type\":\"{kind}\"")))
        && tiptap_to_rich(rich.text()).text() == rich.text();
    if plain {
        rich.text().into()
    } else {
        document
    }
}

/// NanaUI RichText → TipTap 文档 JSON 字符串（与存量数据格式兼容）。
pub fn rich_to_tiptap(rich: &RichText) -> String {
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in rich.text().split('\n') {
        lines.push(Line::new(line, offset));
        offset += line.len() + 1;
    }
    json!({ "type": "doc", "content": Reader { rich }.blocks(&lines) }).to_string()
}

// ---- @ 引用 ----

/// 正文里的 `@` 引用。外观由编辑器按主题上色，这里只记目标和名称。
pub fn mention_object(target: &EntityRef, label: &str) -> RichObject {
    let id = intern(&entity_key(target)) as u64;
    RichObject::label(id, label, mention_style(UNTINTED))
}

const UNTINTED: MentionColors = MentionColors {
    text: [0.0, 0.0, 0.0, 1.0],
    underline: [0.0; 4],
};

/// 引用的文字和下划线，随主题变化。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MentionColors {
    pub text: [f32; 4],
    pub underline: [f32; 4],
}

/// 给搜索命中的文字加底色。
pub fn mark_matches(text: &mut RichText, ranges: Vec<Range<usize>>, background: [f32; 4]) {
    let mark = RichSpanStyle::new().background_color(PaintColor::srgb(background));
    for range in ranges {
        text.apply_span(range, &mark);
    }
}

/// 给与设定矛盾的原句加下划线，正在看的一处再加底色。
pub fn mark_conflict(
    text: &mut RichText,
    range: Range<usize>,
    line: [f32; 4],
    background: Option<[f32; 4]>,
) {
    let mut style = RichSpanStyle::new()
        .underline()
        .decoration_color(PaintColor::srgb(line));
    if let Some(background) = background {
        style = style.background_color(PaintColor::srgb(background));
    }
    text.apply_span(range, &style);
}

fn mention_style(colors: MentionColors) -> RichLabelStyle {
    RichLabelStyle {
        underline: Some(colors.underline),
        ..RichLabelStyle::inline(colors.text)
    }
}

/// 给引用上色。表单里的正文统一用默认色，避免切换主题被当成修改。
pub fn tint_mentions(rich: &RichText, colors: MentionColors) -> RichText {
    let mut tinted = rich.clone();
    for (offset, object) in rich.objects() {
        if let Some(label) = object.tag_label() {
            let object = RichObject::label(object.id, label.clone(), mention_style(colors));
            tinted.set_object(*offset, object);
        }
    }
    tinted
}

pub fn untint_mentions(rich: &RichText) -> RichText {
    tint_mentions(rich, UNTINTED)
}

pub fn mentioned(object: u64) -> Option<EntityRef> {
    parse_entity(&interned(object as usize)?)
}

static NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn names() -> MutexGuard<'static, Vec<String>> {
    NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn intern(name: &str) -> usize {
    let mut names = names();
    names
        .iter()
        .position(|item| item == name)
        .unwrap_or_else(|| {
            names.push(name.into());
            names.len() - 1
        })
}

fn interned(id: usize) -> Option<String> {
    names().get(id).cloned()
}

// ---- tiptap → rich ----

fn kind(node: &Value) -> &str {
    node.get("type").and_then(Value::as_str).unwrap_or("")
}

fn children(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn doc_blocks(value: &Value) -> Option<&[Value]> {
    let content = value.get("content");
    (kind(value) == "doc" && content.is_none_or(Value::is_array)).then(|| children(value))
}

/// 相对字号与继承字号无关，保存时据此认回标题级别。
fn heading_style(level: u64) -> RichSpanStyle {
    let index = (level.clamp(1, 6) - 1) as usize;
    RichSpanStyle::new().size_em(HEADING_EM[index]).weight(700)
}

fn apply_marks(mut style: RichSpanStyle, marks: &[Value]) -> RichSpanStyle {
    for mark in marks {
        style = match kind(mark) {
            "bold" => style.bold(),
            "italic" => style.italic(true),
            "strike" => style.line_through(),
            "underline" => style.underline(),
            "code" => style.family(MONOSPACE),
            "link" => match u16::try_from(intern(&mark.to_string())) {
                Ok(id) => style.underline().effect(id),
                Err(_) => style,
            },
            _ => style,
        };
    }
    style
}

#[derive(Default)]
struct Writer {
    builder: RichTextBuilder,
}

impl Writer {
    /// `first` 写在第一行行首，`rest` 写在其余各行行首。
    fn blocks(&mut self, blocks: &[Value], first: &str, rest: &str) {
        if blocks.is_empty() {
            self.builder.plain(first);
        }
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                self.builder.plain("\n");
            }
            self.block(block, if index == 0 { first } else { rest }, rest);
        }
    }

    fn block(&mut self, node: &Value, first: &str, rest: &str) {
        match kind(node) {
            "heading" => {
                let level = node.pointer("/attrs/level").or_else(|| node.get("level"));
                let style = heading_style(level.and_then(Value::as_u64).unwrap_or(1));
                self.line(node, style, first, rest);
            }
            "codeBlock" => {
                let style = RichSpanStyle::new()
                    .family(MONOSPACE)
                    .size_em(CODE_BLOCK_EM);
                self.line(node, style, first, rest);
            }
            "horizontalRule" => {
                self.builder.plain(first).plain(RULE);
            }
            "blockquote" => self.blocks(
                children(node),
                &format!("{first}{QUOTE}"),
                &format!("{rest}{QUOTE}"),
            ),
            "bulletList" => {
                for (index, item) in children(node).iter().enumerate() {
                    self.item(item, index, BULLET, first, rest);
                }
            }
            "orderedList" => {
                let start = node.pointer("/attrs/start").and_then(Value::as_u64);
                for (index, item) in children(node).iter().enumerate() {
                    let marker = format!("{}. ", start.unwrap_or(1) + index as u64);
                    self.item(item, index, &marker, first, rest);
                }
            }
            // 未知节点降级：容器按块抽取文本，行内内容当作段落。
            "" | "paragraph" => self.line(node, RichSpanStyle::new(), first, rest),
            _ if children(node)
                .iter()
                .any(|child| child.get("content").is_some()) =>
            {
                self.blocks(children(node), first, rest);
            }
            _ => self.line(node, RichSpanStyle::new(), first, rest),
        }
    }

    fn item(&mut self, item: &Value, index: usize, marker: &str, first: &str, rest: &str) {
        if index > 0 {
            self.builder.plain("\n");
        }
        let lead = if index == 0 { first } else { rest };
        self.blocks(
            children(item),
            &format!("{lead}{marker}"),
            &format!("{rest}{INDENT}"),
        );
    }

    fn line(&mut self, node: &Value, style: RichSpanStyle, first: &str, rest: &str) {
        self.builder.plain(first);
        self.inline(node, &style, rest);
    }

    fn inline(&mut self, node: &Value, base: &RichSpanStyle, rest: &str) {
        if let Some(target) = mention_target(node) {
            self.builder
                .object(mention_object(&target, mention_label(node)));
            return;
        }
        if kind(node) == "hardBreak" {
            self.builder.plain("\n").plain(rest);
            return;
        }
        if let Some(text) = node.get("text").and_then(Value::as_str) {
            let marks = node.get("marks").and_then(Value::as_array);
            let style = apply_marks(base.clone(), marks.map_or(&[], Vec::as_slice));
            for (index, part) in text.split('\n').enumerate() {
                if index > 0 {
                    self.builder.plain("\n").plain(rest);
                }
                if style.is_empty() {
                    self.builder.plain(part);
                } else if !part.is_empty() {
                    self.builder.push(part, style.clone());
                }
            }
            return;
        }
        for child in children(node) {
            self.inline(child, base, rest);
        }
    }
}

// ---- rich → tiptap ----

/// 一行去掉行首记号后的内容。
#[derive(Clone, Copy)]
struct Line<'a> {
    text: &'a str,
    start: usize,
}

enum Marker {
    Bullet,
    Ordered(u64),
}

impl<'a> Line<'a> {
    fn new(text: &'a str, start: usize) -> Self {
        Self { text, start }
    }

    fn skip(&self, bytes: usize) -> Self {
        Self {
            text: &self.text[bytes..],
            start: self.start + bytes,
        }
    }

    fn without(&self, prefix: &str) -> Option<Self> {
        self.text
            .starts_with(prefix)
            .then(|| self.skip(prefix.len()))
    }

    fn marker(&self) -> Option<(Marker, Self)> {
        if let Some(content) = self.without(BULLET) {
            return Some((Marker::Bullet, content));
        }
        let digits = self.text.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=3).contains(&digits) || !self.text[digits..].starts_with(". ") {
            return None;
        }
        let number = self.text[..digits].parse().ok()?;
        Some((Marker::Ordered(number), self.skip(digits + 2)))
    }
}

struct Reader<'a> {
    rich: &'a RichText,
}

impl Reader<'_> {
    fn blocks(&self, lines: &[Line<'_>]) -> Vec<Value> {
        let mut blocks = Vec::new();
        let mut rest = lines;
        while let Some(line) = rest.first() {
            let (block, used) = if line.without(QUOTE).is_some() {
                let quoted: Vec<_> = rest.iter().map_while(|line| line.without(QUOTE)).collect();
                (node("blockquote", self.blocks(&quoted)), quoted.len())
            } else if let Some((marker, _)) = line.marker() {
                self.list(&marker, rest)
            } else if line.text == RULE {
                (json!({ "type": "horizontalRule" }), 1)
            } else if self.is_code(line) {
                let code: Vec<_> = rest
                    .iter()
                    .take_while(|line| self.is_code(line))
                    .map(|line| line.text)
                    .collect();
                let text = json!({ "type": "text", "text": code.join("\n") });
                (node("codeBlock", vec![text]), code.len())
            } else {
                (self.text_block(line), 1)
            };
            blocks.push(block);
            rest = &rest[used..];
        }
        blocks
    }

    fn list(&self, first: &Marker, lines: &[Line<'_>]) -> (Value, usize) {
        let mut items = Vec::new();
        let mut used = 0;
        while let Some((marker, content)) = lines.get(used).and_then(Line::marker) {
            if std::mem::discriminant(&marker) != std::mem::discriminant(first) {
                break;
            }
            let mut inner = vec![content];
            inner.extend(
                lines[used + 1..]
                    .iter()
                    .map_while(|line| line.without(INDENT)),
            );
            used += inner.len();
            items.push(node("listItem", self.blocks(&inner)));
        }
        let list = match first {
            Marker::Bullet => node("bulletList", items),
            Marker::Ordered(1) => node("orderedList", items),
            Marker::Ordered(start) => {
                let mut list = node("orderedList", items);
                list["attrs"] = json!({ "start": start });
                list
            }
        };
        (list, used)
    }

    fn styles(&self, line: &Line<'_>) -> impl Iterator<Item = &RichSpanStyle> {
        let range = line.start..line.start + line.text.len();
        self.rich
            .spans()
            .iter()
            .filter(move |(run, _)| run.start < range.end && range.start < run.end)
            .map(|(_, style)| style)
    }

    fn is_code(&self, line: &Line<'_>) -> bool {
        self.styles(line).any(is_code_block)
    }

    fn text_block(&self, line: &Line<'_>) -> Value {
        let level = self
            .styles(line)
            .find_map(|style| style.shape.size_em)
            .and_then(|size| HEADING_EM.iter().position(|em| *em == size));
        let content = self.inline(line, level.is_some());
        match level {
            Some(level) => {
                let mut heading = node("heading", content);
                heading["attrs"] = json!({ "level": level + 1 });
                heading
            }
            None => node("paragraph", content),
        }
    }

    fn inline(&self, line: &Line<'_>, heading: bool) -> Vec<Value> {
        let range = line.start..line.start + line.text.len();
        let objects: Vec<_> = self
            .rich
            .objects()
            .iter()
            .filter(|(offset, _)| range.contains(offset))
            .collect();
        let mut bounds = BTreeSet::from([range.start, range.end]);
        for (run, _) in self.rich.spans().iter() {
            bounds.extend([run.start, run.end].iter().filter(|at| range.contains(at)));
        }
        for (offset, _) in &objects {
            bounds.extend([*offset, offset + OBJECT_REPLACEMENT.len_utf8()]);
        }
        let points: Vec<usize> = bounds.into_iter().collect();
        let mut parts = Vec::new();
        for pair in points.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            let object = objects.iter().find(|(offset, _)| *offset == start);
            if let Some((_, object)) = object {
                parts.extend(mention_json(object));
                continue;
            }
            let mut text = json!({ "type": "text", "text": &self.rich.text()[start..end] });
            let marks = self
                .rich
                .style_at(start)
                .map_or_else(Vec::new, |style| marks_of(style, heading));
            if !marks.is_empty() {
                text["marks"] = marks.into();
            }
            parts.push(text);
        }
        parts
    }
}

fn node(kind: &str, content: Vec<Value>) -> Value {
    if content.is_empty() {
        json!({ "type": kind })
    } else {
        json!({ "type": kind, "content": content })
    }
}

fn mention_json(object: &RichObject) -> Option<Value> {
    let target = mentioned(object.id)?;
    Some(mention_node(&target, object.tag_label()?))
}

fn is_monospace(style: &RichSpanStyle) -> bool {
    style.shape.family.as_deref() == Some(MONOSPACE)
}

fn is_code_block(style: &RichSpanStyle) -> bool {
    is_monospace(style) && style.shape.size_em == Some(CODE_BLOCK_EM)
}

fn marks_of(style: &RichSpanStyle, heading: bool) -> Vec<Value> {
    let mark = |kind: &str| json!({ "type": kind });
    let decoration = style.paint.decoration.unwrap_or_default();
    let link = style
        .effect
        .and_then(|id| interned(id.into()))
        .and_then(|link| serde_json::from_str(&link).ok());
    let mut marks = Vec::new();
    // 标题本来就是粗体，不再记一次。
    if !heading && style.shape.weight.is_some_and(|weight| weight >= 600) {
        marks.push(mark("bold"));
    }
    if style.shape.italic == Some(true) {
        marks.push(mark("italic"));
    }
    if decoration.line_through {
        marks.push(mark("strike"));
    }
    if decoration.underline && link.is_none() {
        marks.push(mark("underline"));
    }
    if is_monospace(style) {
        marks.push(mark("code"));
    }
    marks.extend(link);
    marks
}

/// 标题只占一行：在标题末尾换行后，新的一行回到正文样式。
pub fn end_headings_at_line_breaks(rich: &mut RichText) {
    let breaks: Vec<_> = rich
        .text()
        .match_indices('\n')
        .map(|(at, _)| at)
        .filter(|at| {
            rich.style_at(*at)
                .is_some_and(|style| style.shape.size_em.is_some() && !is_code_block(style))
        })
        .collect();
    for at in breaks {
        rich.set_span(at..at + 1, RichSpanStyle::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Value {
        json!({ "type": "text", "text": text })
    }

    fn marked(value: &str, marks: &[&str]) -> Value {
        let marks: Vec<_> = marks.iter().map(|mark| json!({ "type": mark })).collect();
        json!({ "type": "text", "text": value, "marks": marks })
    }

    fn paragraph(content: Vec<Value>) -> Value {
        node("paragraph", content)
    }

    fn item(value: &str) -> Value {
        node("listItem", vec![paragraph(vec![text(value)])])
    }

    fn doc(content: Vec<Value>) -> Value {
        json!({ "type": "doc", "content": content })
    }

    fn saved(rich: &RichText) -> Value {
        serde_json::from_str(&rich_to_tiptap(rich)).unwrap()
    }

    #[track_caller]
    fn assert_kept(content: Vec<Value>, shown: &str) {
        let document = doc(content);
        let rich = tiptap_to_rich(&document.to_string());
        assert_eq!(rich.text(), shown);
        assert_eq!(saved(&rich), document);
    }

    #[test]
    fn headings_and_marks_survive_editing() {
        let link = json!({ "type": "link", "attrs": { "href": "https://example.com" } });
        assert_kept(
            vec![
                json!({ "type": "heading", "attrs": { "level": 2 }, "content": [text("标题")] }),
                paragraph(vec![
                    text("今天"),
                    marked("加粗", &["bold", "italic"]),
                    marked("旧文", &["strike"]),
                    marked("下划线", &["underline"]),
                    marked("代码", &["code"]),
                    json!({ "type": "text", "text": "链接", "marks": [link] }),
                ]),
                json!({ "type": "horizontalRule" }),
                paragraph(vec![]),
                node("codeBlock", vec![text("第一行\n第二行")]),
            ],
            "标题\n今天加粗旧文下划线代码链接\n———\n\n第一行\n第二行",
        );
    }

    #[test]
    fn lists_and_quotes_survive_editing() {
        assert_kept(
            vec![
                node(
                    "bulletList",
                    vec![
                        node(
                            "listItem",
                            vec![
                                paragraph(vec![text("外层")]),
                                paragraph(vec![text("同一条的第二段")]),
                                node("orderedList", vec![item("内层一"), item("内层二")]),
                            ],
                        ),
                        item("第二条"),
                    ],
                ),
                json!({
                    "type": "orderedList",
                    "attrs": { "start": 3 },
                    "content": [item("第三")]
                }),
                node(
                    "blockquote",
                    vec![
                        paragraph(vec![text("引用")]),
                        node("bulletList", vec![item("引用里的条目")]),
                    ],
                ),
                paragraph(vec![text("结尾")]),
            ],
            "• 外层\n  同一条的第二段\n  1. 内层一\n  2. 内层二\n• 第二条\n3. 第三\n❝ 引用\n❝ • 引用里的条目\n结尾",
        );
    }

    #[test]
    fn mentions_survive_editing_and_ignore_tint() {
        let erin = EntityRef {
            entity_type: "character".into(),
            entity_id: "character_1".into(),
        };
        let document = doc(vec![paragraph(vec![
            text("由"),
            mention_node(&erin, "艾琳"),
            text("看守"),
        ])]);
        let rich = tiptap_to_rich(&document.to_string());
        assert_eq!(rich.objects().len(), 1);
        let tinted = tint_mentions(
            &rich,
            MentionColors {
                text: [0.1, 0.5, 0.4, 1.0],
                underline: [0.9, 0.9, 0.9, 1.0],
            },
        );
        assert_ne!(tinted, rich);
        assert_eq!(untint_mentions(&tinted), rich);

        let mut edited = tinted;
        edited.replace_range(0.."由".len(), "一直由");
        assert_eq!(
            saved(&edited),
            doc(vec![paragraph(vec![
                text("一直由"),
                mention_node(&erin, "艾琳"),
                text("看守"),
            ])])
        );
    }

    #[test]
    fn typing_after_a_heading_returns_to_body_text() {
        let document = doc(vec![
            json!({ "type": "heading", "attrs": { "level": 1 }, "content": [text("标题")] }),
        ]);
        let mut rich = tiptap_to_rich(&document.to_string());
        let end = rich.text().len();
        let style = rich.style_at(0).cloned().unwrap();
        rich.replace_range(end..end, "\n");
        rich.set_span(end..end + 1, style);
        end_headings_at_line_breaks(&mut rich);
        assert!(rich.style_at(end).is_none_or(RichSpanStyle::is_empty));
        assert!(rich.style_at(0).is_some());
    }

    #[test]
    fn plain_text_becomes_paragraphs() {
        let rich = tiptap_to_rich("第一行\n第二行\r\n说\"引号\"");
        assert_eq!(rich.text(), "第一行\n第二行\n说\"引号\"");
        assert!(rich.spans().is_empty());
        assert_eq!(
            saved(&rich),
            doc(vec![
                paragraph(vec![text("第一行")]),
                paragraph(vec![text("第二行")]),
                paragraph(vec![text("说\"引号\"")]),
            ])
        );
        let other = r#"{"type":"paragraph","content":[{"type":"text","text":"x"}]}"#;
        assert_eq!(tiptap_to_rich(other).text(), other);
    }

    #[test]
    fn unknown_nodes_and_hard_breaks_degrade_to_lines() {
        let document = doc(vec![
            paragraph(vec![text("a"), json!({ "type": "hardBreak" }), text("b")]),
            node("fancyCard", vec![paragraph(vec![text("卡片")])]),
            paragraph(vec![text("后")]),
        ]);
        assert_eq!(
            tiptap_to_rich(&document.to_string()).text(),
            "a\nb\n卡片\n后"
        );
    }

    #[test]
    fn empty_inputs_match_the_empty_document() {
        let empty: Value = serde_json::from_str(EMPTY_DOCUMENT).unwrap();
        assert_eq!(saved(&RichText::new("")), empty);
        assert_eq!(tiptap_to_rich(EMPTY_DOCUMENT).text(), "");
        assert!(tiptap_to_rich("   \n  ").text().is_empty());
    }
}
