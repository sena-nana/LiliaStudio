//! 读取作者手里的旧设定。Markdown、纯文本和 Word 都转成与正文相同的 TipTap 块，
//! 标题保留层级，之后再按标题拆分。

use std::{
    collections::HashMap,
    io::{Cursor, Read},
    path::Path,
};

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use roxmltree::{Document, Node};
use serde_json::{json, Value};

pub const EXTENSIONS: [&str; 4] = ["md", "markdown", "txt", "docx"];

/// 压缩包里单个部件解压后的上限，防止异常文件耗尽内存。
const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
/// 中文序号开头的一行超过这个长度就当作正文。
const HEADING_CHARS: usize = 20;
const WORD_NAMESPACE: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

pub fn read_document(path: &Path, bytes: &[u8]) -> Result<Vec<Value>, String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();
    match extension.as_str() {
        "md" | "markdown" => Ok(markdown(&decode(bytes))),
        "txt" => Ok(plain_text(&decode(bytes))),
        "docx" => word(bytes),
        "doc" => Err("旧版 Word 文件不能直接读取，请先另存为 .docx".into()),
        _ => Err("只能读取 Markdown、文本和 Word 文件".into()),
    }
}

/// 粘贴的文字有 Markdown 标题时按 Markdown 读取。
pub fn read_pasted(text: &str) -> Vec<Value> {
    let marked = text.lines().any(|line| {
        let level = line.chars().take_while(|c| *c == '#').count();
        (1..=6).contains(&level) && line[level..].starts_with(' ')
    });
    if marked {
        markdown(text)
    } else {
        plain_text(text)
    }
}

/// 不是 UTF 编码的中文文本按 GB18030 读取。
fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => encoding_rs::GB18030.decode(bytes).0.into_owned(),
    }
}

// ---- 块 ----

pub fn paragraph(text: &str) -> Value {
    json!({ "type": "paragraph", "content": [{ "type": "text", "text": text }] })
}

fn heading(level: usize, content: Vec<Value>) -> Value {
    json!({ "type": "heading", "attrs": { "level": level.clamp(1, 6) }, "content": content })
}

fn text_node(text: &str, marks: &[Value]) -> Value {
    let mut node = json!({ "type": "text", "text": text });
    if !marks.is_empty() {
        node["marks"] = marks.into();
    }
    node
}

/// 相同格式的相邻文字合成一段。
fn push_text(content: &mut Vec<Value>, text: &str, marks: &[Value]) {
    if text.is_empty() {
        return;
    }
    let node = text_node(text, marks);
    if let Some(last) = content.last_mut() {
        if last.get("marks") == node.get("marks") {
            if let Some(before) = last["text"].as_str() {
                last["text"] = format!("{before}{text}").into();
                return;
            }
        }
    }
    content.push(node);
}

// ---- 纯文本 ----

/// 每行一段。`# 名称`、`【名称】` 和 `一、名称` 当作标题。
fn plain_text(text: &str) -> Vec<Value> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| match plain_heading(line) {
            Some((level, title)) => heading(level, vec![text_node(title, &[])]),
            None => paragraph(line),
        })
        .collect()
}

fn plain_heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return Some((hashes, line[hashes..].trim())).filter(|(_, title)| !title.is_empty());
    }
    let bracketed = line
        .strip_prefix('【')
        .and_then(|rest| rest.strip_suffix('】'))
        .map(str::trim)
        .filter(|title| !title.is_empty() && !title.contains(['【', '】']));
    if let Some(title) = bracketed {
        return Some((3, title));
    }
    let short = line.chars().count() <= HEADING_CHARS
        && !line.contains([':', '：'])
        && !line.ends_with(['。', '，', '；', '！', '？', '…', '”']);
    if !short {
        return None;
    }
    let numeral = |c: char| "一二三四五六七八九十百".contains(c);
    let (level, rest) = match line.strip_prefix('（') {
        Some(rest) => (2, rest.trim_start_matches(numeral).strip_prefix('）')?),
        None => (1, line.trim_start_matches(numeral).strip_prefix('、')?),
    };
    let title = rest.trim();
    (!title.is_empty() && line.contains(numeral)).then_some((level, title))
}

// ---- Markdown ----

struct Frame {
    kind: &'static str,
    attrs: Option<Value>,
    content: Vec<Value>,
    /// 列表项里直接写的文字没有段落标记，由这里补上。
    implicit: bool,
}

#[derive(Default)]
struct Builder {
    frames: Vec<Frame>,
    marks: Vec<Value>,
}

impl Builder {
    fn open(&mut self, kind: &'static str, attrs: Option<Value>) {
        self.close_implicit();
        self.frames.push(Frame {
            kind,
            attrs,
            content: Vec::new(),
            implicit: false,
        });
    }

    fn close(&mut self) {
        self.close_implicit();
        self.pop();
    }

    fn close_implicit(&mut self) {
        if self.frames.last().is_some_and(|frame| frame.implicit) {
            self.pop();
        }
    }

    fn pop(&mut self) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        if frame.content.is_empty() {
            return;
        }
        let mut node = json!({ "type": frame.kind, "content": frame.content });
        if let Some(attrs) = frame.attrs {
            node["attrs"] = attrs;
        }
        if let Some(parent) = self.frames.last_mut() {
            parent.content.push(node);
        }
    }

    fn text(&mut self, text: &str) {
        let inline = self
            .frames
            .last()
            .is_some_and(|frame| matches!(frame.kind, "paragraph" | "heading" | "codeBlock"));
        if !inline {
            self.frames.push(Frame {
                kind: "paragraph",
                attrs: None,
                content: Vec::new(),
                implicit: true,
            });
        }
        if let Some(frame) = self.frames.last_mut() {
            push_text(&mut frame.content, text, &self.marks);
        }
    }

    /// 中文写作里换行就是另起一段，不像 Markdown 那样并成一行。
    fn line_break(&mut self) {
        match self.frames.last() {
            Some(frame) if frame.kind == "paragraph" => {
                let implicit = frame.implicit;
                self.pop();
                self.frames.push(Frame {
                    kind: "paragraph",
                    attrs: None,
                    content: Vec::new(),
                    implicit,
                });
            }
            _ => self.text(" "),
        }
    }
}

fn markdown(text: &str) -> Vec<Value> {
    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut builder = Builder::default();
    builder.open("doc", None);
    let mut links = Vec::new();
    let mut metadata = false;
    for event in Parser::new_ext(text, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => builder.open("paragraph", None),
                Tag::Heading { level, .. } => {
                    builder.open("heading", Some(json!({ "level": level as usize })));
                }
                Tag::BlockQuote(_) => builder.open("blockquote", None),
                Tag::CodeBlock(_) => builder.open("codeBlock", None),
                Tag::List(None) => builder.open("bulletList", None),
                Tag::List(Some(1)) => builder.open("orderedList", None),
                Tag::List(Some(start)) => {
                    builder.open("orderedList", Some(json!({ "start": start })));
                }
                Tag::Item => builder.open("listItem", None),
                Tag::Emphasis => builder.marks.push(json!({ "type": "italic" })),
                Tag::Strong => builder.marks.push(json!({ "type": "bold" })),
                Tag::Strikethrough => builder.marks.push(json!({ "type": "strike" })),
                Tag::Link {
                    link_type,
                    dest_url,
                    ..
                } => {
                    // 笔记软件里的 `[[名称]]` 指向另一篇笔记，这里只留名称。
                    let web = !matches!(link_type, LinkType::WikiLink { .. });
                    links.push(web);
                    if web {
                        builder.marks.push(
                            json!({ "type": "link", "attrs": { "href": dest_url.as_ref() } }),
                        );
                    }
                }
                Tag::MetadataBlock(_) => metadata = true,
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::BlockQuote(_)
                | TagEnd::CodeBlock
                | TagEnd::List(_)
                | TagEnd::Item => builder.close(),
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                    builder.marks.pop();
                }
                TagEnd::Link => {
                    if links.pop() == Some(true) {
                        builder.marks.pop();
                    }
                }
                TagEnd::MetadataBlock(_) => metadata = false,
                _ => {}
            },
            Event::Text(text) if metadata => {
                for line in text.lines().filter(|line| !line.trim().is_empty()) {
                    builder.open("paragraph", None);
                    builder.text(line.trim());
                    builder.close();
                }
            }
            Event::Text(text) => {
                let code = builder
                    .frames
                    .last()
                    .is_some_and(|frame| frame.kind == "codeBlock");
                builder.text(if code {
                    text.trim_end_matches('\n')
                } else {
                    &text
                });
            }
            Event::Code(text) => {
                builder.marks.push(json!({ "type": "code" }));
                builder.text(&text);
                builder.marks.pop();
            }
            Event::SoftBreak | Event::HardBreak => builder.line_break(),
            Event::InlineHtml(html) if html.starts_with("<br") => builder.line_break(),
            Event::Html(html) | Event::InlineHtml(html) => {
                let html = html.trim();
                if !html.is_empty() {
                    builder.text(html);
                }
            }
            _ => {}
        }
    }
    builder.close_implicit();
    builder
        .frames
        .pop()
        .map_or_else(Vec::new, |doc| doc.content)
}

// ---- Word ----

fn word(bytes: &[u8]) -> Result<Vec<Value>, String> {
    let broken = |_| "这个 Word 文件已损坏或加了密码".to_string();
    let mut package = zip::ZipArchive::new(Cursor::new(bytes)).map_err(broken)?;
    let mut part = |name: &str| -> Result<String, String> {
        let file = package.by_name(name).map_err(broken)?;
        let mut text = String::new();
        let read = file
            .take(MAX_PART_BYTES)
            .read_to_string(&mut text)
            .map_err(|error| format!("读取 Word 文件失败：{error}"))?;
        if read as u64 == MAX_PART_BYTES {
            return Err("这个 Word 文件太大".into());
        }
        Ok(text)
    };
    let body = part("word/document.xml")?;
    // 没有样式或编号的文件也能读，只是认不出标题级别和有序列表。
    let styles = part("word/styles.xml").unwrap_or_default();
    let numbering = part("word/numbering.xml").unwrap_or_default();
    let levels = heading_styles(&styles);
    let ordered = ordered_lists(&numbering);
    let body = Document::parse(&body).map_err(|_| "这个 Word 文件的内容无法解析")?;
    let mut blocks: Vec<Value> = Vec::new();
    let Some(root) = child(body.root_element(), "body") else {
        return Ok(blocks);
    };
    for block in root.descendants().filter(|node| {
        (is(*node, "p") || is(*node, "tr"))
            // 表格一行成一段；单元格和文本框里的段落已经算在外层，替代内容与正文重复。
            && !node.ancestors().skip(1).any(|outer| is(outer, "tr") || is(outer, "p") || is_fallback(outer))
    }) {
        if is(block, "tr") {
            let cells: Vec<_> = block
                .children()
                .filter(|cell| is(*cell, "tc"))
                .map(|cell| plain(&runs(cell)))
                .filter(|cell| !cell.trim().is_empty())
                .collect();
            if !cells.is_empty() {
                blocks.push(paragraph(&cells.join("：")));
            }
            continue;
        }
        let content = runs(block);
        if plain(&content).trim().is_empty() {
            continue;
        }
        let properties = child(block, "pPr");
        let level = properties.and_then(|properties| {
            child(properties, "outlineLvl")
                .and_then(outline_level)
                .or_else(|| {
                    levels
                        .get(attribute(child(properties, "pStyle")?, "val")?)
                        .copied()
                })
        });
        if let Some(level) = level {
            blocks.push(heading(level, content));
            continue;
        }
        let node = json!({ "type": "paragraph", "content": content });
        let list = properties
            .and_then(|properties| child(properties, "numPr"))
            .and_then(|list| child(list, "numId"))
            .and_then(|id| attribute(id, "val"))
            .filter(|id| *id != "0");
        let Some(list) = list else {
            blocks.push(node);
            continue;
        };
        let kind = if ordered.get(list).copied().unwrap_or_default() {
            "orderedList"
        } else {
            "bulletList"
        };
        let item = json!({ "type": "listItem", "content": [node] });
        match blocks.last_mut() {
            Some(last) if last["type"] == kind => {
                if let Some(items) = last["content"].as_array_mut() {
                    items.push(item);
                }
            }
            _ => blocks.push(json!({ "type": kind, "content": [item] })),
        }
    }
    Ok(blocks)
}

fn is(node: Node, name: &str) -> bool {
    node.has_tag_name((WORD_NAMESPACE, name))
}

fn is_fallback(node: Node) -> bool {
    node.is_element() && node.tag_name().name() == "Fallback"
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|node| is(*node, name))
}

fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((WORD_NAMESPACE, name))
}

/// Word 的大纲级别从 0 开始，9 表示正文。
fn outline_level(node: Node) -> Option<usize> {
    let level: usize = attribute(node, "val")?.parse().ok()?;
    (level < 9).then_some(level + 1)
}

fn plain(content: &[Value]) -> String {
    content
        .iter()
        .filter_map(|node| node["text"].as_str())
        .collect()
}

/// 段落里的文字；修订中删除的部分写在另一种元素里，自然略过。
fn runs(block: Node) -> Vec<Value> {
    let mut content = Vec::new();
    for run in block
        .descendants()
        .filter(|node| is(*node, "r") && !node.ancestors().any(is_fallback))
    {
        let format = child(run, "rPr");
        let on = |name| {
            format
                .and_then(|format| child(format, name))
                .is_some_and(|flag| !matches!(attribute(flag, "val"), Some("0" | "false")))
        };
        let marks: Vec<_> = [("b", "bold"), ("i", "italic"), ("strike", "strike")]
            .into_iter()
            .filter(|(name, _)| on(name))
            .map(|(_, mark)| json!({ "type": mark }))
            .collect();
        for part in run.children() {
            if is(part, "t") {
                push_text(&mut content, part.text().unwrap_or_default(), &marks);
            } else if is(part, "tab") || is(part, "br") {
                push_text(&mut content, " ", &marks);
            }
        }
    }
    content
}

/// 样式标识到标题级别；大纲级别可以从所基于的样式继承。
fn heading_styles(xml: &str) -> HashMap<String, usize> {
    let Ok(document) = Document::parse(xml) else {
        return HashMap::new();
    };
    let mut own = HashMap::new();
    let mut based_on = HashMap::new();
    for style in document.descendants().filter(|node| is(*node, "style")) {
        let Some(id) = attribute(style, "styleId") else {
            continue;
        };
        let named = child(style, "name")
            .and_then(|name| attribute(name, "val"))
            .and_then(|name| name.to_lowercase().strip_prefix("heading ")?.parse().ok());
        let outlined = child(style, "pPr")
            .and_then(|properties| child(properties, "outlineLvl"))
            .and_then(outline_level);
        if let Some(level) = outlined.or(named) {
            own.insert(id, level);
        }
        if let Some(base) = child(style, "basedOn").and_then(|base| attribute(base, "val")) {
            based_on.insert(id, base);
        }
    }
    let mut levels: HashMap<String, usize> = HashMap::new();
    for id in own.keys().chain(based_on.keys()) {
        let mut current = *id;
        // 样式不会嵌套这么深，限次避免循环引用。
        for _ in 0..16 {
            if let Some(level) = own.get(current) {
                levels.insert((*id).into(), *level);
                break;
            }
            match based_on.get(current) {
                Some(base) => current = base,
                None => break,
            }
        }
    }
    levels
}

/// 编号标识到是否有序，只看第一级。
fn ordered_lists(xml: &str) -> HashMap<String, bool> {
    let Ok(document) = Document::parse(xml) else {
        return HashMap::new();
    };
    let formats: HashMap<_, _> = document
        .descendants()
        .filter(|node| is(*node, "abstractNum"))
        .filter_map(|list| {
            let format = attribute(child(child(list, "lvl")?, "numFmt")?, "val")?;
            Some((attribute(list, "abstractNumId")?, format != "bullet"))
        })
        .collect();
    document
        .descendants()
        .filter(|node| is(*node, "num"))
        .filter_map(|list| {
            let id = attribute(child(list, "abstractNumId")?, "val")?;
            Some((attribute(list, "numId")?.into(), *formats.get(id)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn outline(blocks: &[Value]) -> Vec<String> {
        blocks
            .iter()
            .map(|block| {
                let doc = json!({ "type": "doc", "content": [block] }).to_string();
                let text = crate::domain::entry_rich_text::entry_rich_text_to_plain_text(&doc);
                let level = block["attrs"]["level"].as_u64();
                match level {
                    Some(level) => format!("h{level} {text}"),
                    None => format!("{} {text}", block["type"].as_str().unwrap()),
                }
            })
            .collect()
    }

    #[test]
    fn markdown_keeps_structure_and_line_breaks() {
        let blocks = markdown(
            "---\ntags: 北境\n---\n# 艾琳\n第一行\n第二行有**重点**\n\n- 甲\n- 乙\n\n1. 丙\n\n> 引文\n\n见[[罗恩|老师]]和[[塞拉]]",
        );
        assert_eq!(
            outline(&blocks),
            [
                "paragraph tags: 北境",
                "h1 艾琳",
                "paragraph 第一行",
                "paragraph 第二行有重点",
                "bulletList 甲\n乙",
                "orderedList 丙",
                "blockquote 引文",
                "paragraph 见老师和塞拉",
            ]
        );
        assert_eq!(blocks[3]["content"][1]["marks"][0]["type"], "bold");
        assert_eq!(blocks[7]["content"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn plain_text_recognizes_common_headings() {
        let blocks = plain_text(
            "一、角色\r\n【艾琳】\r\n　　北方城墙的队长。\r\n\r\n（二）地点\r\n一、这一行是一句完整的话。",
        );
        assert_eq!(
            outline(&blocks),
            [
                "h1 角色",
                "h3 艾琳",
                "paragraph 北方城墙的队长。",
                "h2 地点",
                "paragraph 一、这一行是一句完整的话。",
            ]
        );
    }

    #[test]
    fn text_in_the_legacy_chinese_encoding_is_readable() {
        let bytes = encoding_rs::GB18030.encode("【艾琳】").0;
        let blocks = read_document(Path::new("设定.TXT"), &bytes).unwrap();
        assert_eq!(outline(&blocks), ["h3 艾琳"]);
        assert!(read_document(Path::new("设定.doc"), b"").is_err());
        assert!(read_document(Path::new("设定.docx"), b"not a zip").is_err());
    }

    #[test]
    fn word_headings_lists_and_tables_are_read() {
        let part = |body: &str| {
            format!(r#"<w:x xmlns:w="{WORD_NAMESPACE}" xmlns:mc="http://m">{body}</w:x>"#)
        };
        let paragraph = |style: &str, text: &str| {
            format!("<w:p><w:pPr>{style}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
        };
        let style = |id| format!(r#"<w:pStyle w:val="{id}"/>"#);
        let list = |id| format!(r#"<w:numPr><w:numId w:val="{id}"/></w:numPr>"#);
        let body = part(&format!(
            "<w:body>{}{}{}{}{}{}{}</w:body>",
            paragraph(&style("a1"), "角色"),
            paragraph(&style("own"), "艾琳"),
            "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>队长</w:t></w:r><w:del><w:r><w:delText>删掉</w:delText></w:r></w:del><w:r><mc:AlternateContent><mc:Fallback><w:r><w:t>重复</w:t></w:r></mc:Fallback></mc:AlternateContent></w:r></w:p>",
            paragraph(&list(1), "甲"),
            paragraph(&list(1), "乙"),
            paragraph(&list(2), "丙"),
            "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>阵营</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>守夜人</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
        ));
        let styles = part(
            r#"<w:style w:styleId="a1"><w:name w:val="heading 1"/></w:style>
               <w:style w:styleId="base"><w:name w:val="x"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
               <w:style w:styleId="own"><w:name w:val="人物名"/><w:basedOn w:val="base"/></w:style>"#,
        );
        let numbering = part(
            r#"<w:abstractNum w:abstractNumId="8"><w:lvl><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
               <w:abstractNum w:abstractNumId="9"><w:lvl><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>
               <w:num w:numId="1"><w:abstractNumId w:val="8"/></w:num>
               <w:num w:numId="2"><w:abstractNumId w:val="9"/></w:num>"#,
        );
        let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            ("word/document.xml", body),
            ("word/styles.xml", styles),
            ("word/numbering.xml", numbering),
        ] {
            package
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            package.write_all(text.as_bytes()).unwrap();
        }
        let bytes = package.finish().unwrap().into_inner();
        let blocks = read_document(Path::new("设定.docx"), &bytes).unwrap();
        assert_eq!(
            outline(&blocks),
            [
                "h1 角色",
                "h2 艾琳",
                "paragraph 队长",
                "bulletList 甲\n乙",
                "orderedList 丙",
                "paragraph 阵营：守夜人",
            ]
        );
        assert_eq!(blocks[2]["content"][0]["marks"][0]["type"], "bold");
    }
}
