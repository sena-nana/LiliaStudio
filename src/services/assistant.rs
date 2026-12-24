//! 助手与推演的提示词装配：从项目资料挑选上下文，并填入提示词模板。

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::{
    ai::openai_compatible::ChatMessage,
    domain::relation::{EntityRef, Relation},
    services::{
        jobs::JobReference,
        library::load_project_snapshot,
        prompts::{
            list_prompt_templates, preview_prompt_template, PromptTemplate,
            PromptTemplatePreviewRequest, PromptTemplateVariableValue,
        },
        rag::{project_documents, ProjectDocument, VectorMatch},
        timeline::{sentence, Timeline},
    },
};

pub const SIMULATION_PURPOSE: &str = "simulation";

const ASSISTANT_SYSTEM_PROMPT: &str = "你是 Ameya 的项目资料问答助手。只能基于用户提供的项目上下文回答；如果上下文不足以支持结论，明确说明不确定，并指出还需要哪些资料。回答要简洁、可执行，并在相关结论后用 [编号] 引用上下文。";
const SIMULATION_SYSTEM_PROMPT: &str = "你是 Ameya 的叙事推演助手。严格遵守项目上下文中的世界规则和角色设定推演情景；上下文没有写明的前提要标为假设，并在相关推论后用 [编号] 引用上下文。";

const MAX_REFERENCES: usize = 12;
const NEIGHBOR_CENTERS: usize = 3;
const MAX_NEIGHBORS: usize = 6;
const MAX_SIMULATION_AXIOMS: usize = 20;
const DOCUMENT_CHARS: usize = 600;
const SNIPPET_CHARS: usize = 80;
const TITLE_MATCH_SCORE: f32 = 2.0;
const MIN_OVERLAP_SCORE: f32 = 0.15;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectContext {
    pub references: Vec<JobReference>,
    pub text: String,
}

pub struct ContextQuery<'a> {
    pub text: &'a str,
    pub target: Option<&'a EntityRef>,
    /// 只用到这个事件为止的资料；之后的事件、关系和规则都不给。
    pub as_of: Option<&'a str>,
    /// 推演必须遵守世界规则，因此规则不参与相关度筛选。
    pub include_axioms: bool,
    pub semantic: Vec<VectorMatch>,
}

pub fn build_project_context(
    connection: &Connection,
    project_id: &str,
    query: ContextQuery<'_>,
) -> rusqlite::Result<ProjectContext> {
    let snapshot = load_project_snapshot(connection, project_id)?;
    let timeline = Timeline::new(&snapshot);
    let mut documents = project_documents(connection, project_id)?;
    let mut relations = snapshot.relations.clone();
    relations.retain(|relation| timeline.holds(&relation.span, query.as_of));
    if query.as_of.is_some() {
        documents.retain(|document| match document.entity_type.as_str() {
            "event" => timeline.has_happened(&document.entity_id, query.as_of),
            "axiom" => snapshot
                .axioms
                .iter()
                .find(|rule| rule.id == document.entity_id)
                .is_none_or(|rule| timeline.holds(&rule.span, query.as_of)),
            _ => true,
        });
    }
    let selected = select_documents(&documents, &relations, &query);

    let mut context = ProjectContext::default();
    let moment = query.as_of.and_then(|id| {
        let position = timeline.position(id)?;
        Some(timeline.events()[position].title.clone())
    });
    if let Some(moment) = &moment {
        context.text.push_str(&format!(
            "以下资料截至事件「{moment}」，之后的事不在其中。\n\n"
        ));
    }
    let mut numbers = HashMap::new();
    for (document, score, source) in selected {
        let number = context.references.len() + 1;
        numbers.insert(
            (document.entity_type.as_str(), document.entity_id.as_str()),
            number,
        );
        context.text.push_str(&format!(
            "[{number}] {}「{}」\n{}\n",
            entity_type_label(&document.entity_type),
            document.title,
            truncate(&document.text, DOCUMENT_CHARS)
        ));
        let entity = EntityRef {
            entity_type: document.entity_type.clone(),
            entity_id: document.entity_id.clone(),
        };
        for happening in timeline.changes(&entity, query.as_of) {
            context.text.push_str(&format!(
                "「{}」里：{}\n",
                happening.event.title,
                sentence(happening.change)
            ));
        }
        context.text.push('\n');
        context.references.push(JobReference {
            entity_type: document.entity_type.clone(),
            entity_id: document.entity_id.clone(),
            title: document.title.clone(),
            snippet: truncate(&document.text.replace('\n', " "), SNIPPET_CHARS),
            source: source.into(),
            score,
        });
    }

    let mut relation_lines = String::new();
    for relation in &relations {
        let [source, target] = [&relation.source, &relation.target]
            .map(|end| numbers.get(&(end.entity_type.as_str(), end.entity_id.as_str())));
        if let (Some(source), Some(target)) = (source, target) {
            relation_lines.push_str(&format!("[{source}] {} [{target}]", relation.relation_type));
            if !relation.description.trim().is_empty() {
                relation_lines.push_str(&format!("：{}", relation.description.trim()));
            }
            relation_lines.push('\n');
        }
    }
    if !relation_lines.is_empty() {
        context.text.push_str("对象关系：\n");
        context.text.push_str(&relation_lines);
    }
    if context.references.is_empty() {
        context.text = "没有找到相关资料，请明确说明上下文不足。".into();
    }
    Ok(context)
}

pub fn build_assistant_messages(
    connection: &Connection,
    question: &str,
    template_id: Option<&str>,
    target_title: Option<&str>,
    context: &ProjectContext,
) -> rusqlite::Result<Vec<ChatMessage>> {
    let template = match template_id {
        Some(id) => find_template(connection, |template| template.id == id)?,
        None => None,
    };
    let prompt = match template {
        Some(template) => render(
            &template.template,
            &[
                ("project_context", context.text.as_str()),
                ("target_entity", target_title.unwrap_or("未指定")),
                ("question", question),
                ("scenario", question),
                ("constraints", "无"),
            ],
        ),
        None => {
            let target = target_title
                .map(|title| format!("\n\n聚焦对象：{title}"))
                .unwrap_or_default();
            format!("问题：{question}{target}\n\n项目上下文：\n{}", context.text)
        }
    };
    Ok(messages(ASSISTANT_SYSTEM_PROMPT, prompt))
}

pub fn build_simulation_messages(
    connection: &Connection,
    scenario: &str,
    constraints: &str,
    context: &ProjectContext,
) -> rusqlite::Result<Vec<ChatMessage>> {
    // 用户自定义的推演模板优先于内置模板。
    let template = find_template(connection, |template| {
        template.purpose == SIMULATION_PURPOSE && !template.built_in
    })?
    .or(find_template(connection, |template| {
        template.purpose == SIMULATION_PURPOSE
    })?)
    .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let constraints = match constraints.trim() {
        "" => "无额外约束",
        constraints => constraints,
    };
    let prompt = render(
        &template.template,
        &[
            ("project_context", context.text.as_str()),
            ("scenario", scenario),
            ("constraints", constraints),
            ("question", scenario),
            ("target_entity", "未指定"),
        ],
    );
    Ok(messages(SIMULATION_SYSTEM_PROMPT, prompt))
}

pub fn entity_type_label(entity_type: &str) -> &'static str {
    match entity_type {
        "entry" => "词条",
        "character" => "角色",
        "event" => "事件",
        "axiom" => "规则",
        _ => "对象",
    }
}

fn select_documents<'a>(
    documents: &'a [ProjectDocument],
    relations: &[Relation],
    query: &ContextQuery<'_>,
) -> Vec<(&'a ProjectDocument, f32, &'static str)> {
    let query_grams = grams(query.text);
    let folded_query = query.text.to_lowercase();
    let mut candidates: Vec<_> = documents
        .iter()
        .filter_map(|document| {
            if query.target.is_some_and(|target| {
                target.entity_type == document.entity_type && target.entity_id == document.entity_id
            }) {
                return Some((document, f32::MAX, "target"));
            }
            let semantic = query
                .semantic
                .iter()
                .filter(|item| {
                    item.source_type == document.entity_type && item.source_id == document.entity_id
                })
                .map(|item| item.score)
                .fold(0.0_f32, f32::max);
            let keyword = keyword_score(document, &folded_query, &query_grams);
            if semantic > keyword {
                Some((document, semantic, "semantic"))
            } else if keyword >= MIN_OVERLAP_SCORE {
                Some((document, keyword, "keyword"))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|left, right| right.1.total_cmp(&left.1));
    candidates.truncate(MAX_REFERENCES);
    append_neighbors(documents, relations, &mut candidates);

    if query.include_axioms {
        let missing: Vec<_> = documents
            .iter()
            .filter(|document| {
                document.entity_type == "axiom"
                    && !candidates.iter().any(|(selected, ..)| {
                        selected.entity_type == "axiom" && selected.entity_id == document.entity_id
                    })
            })
            .take(MAX_SIMULATION_AXIOMS)
            .map(|document| (document, 0.0, "rule"))
            .collect();
        candidates.extend(missing);
    }
    for candidate in &mut candidates {
        candidate.1 = candidate.1.min(TITLE_MATCH_SCORE + 1.0);
    }
    candidates
}

/// 最相关对象的直接关联对象即使没有命中关键词，也是理解它们所必需的资料。
fn append_neighbors<'a>(
    documents: &'a [ProjectDocument],
    relations: &[Relation],
    candidates: &mut Vec<(&'a ProjectDocument, f32, &'static str)>,
) {
    let is = |document: &ProjectDocument, end: &EntityRef| {
        document.entity_type == end.entity_type && document.entity_id == end.entity_id
    };
    let centers: Vec<_> = candidates
        .iter()
        .take(NEIGHBOR_CENTERS)
        .map(|(document, ..)| *document)
        .collect();
    let mut remaining = MAX_NEIGHBORS;
    for relation in relations {
        for (end, other) in [
            (&relation.source, &relation.target),
            (&relation.target, &relation.source),
        ] {
            if remaining == 0 {
                return;
            }
            if centers.iter().any(|center| is(center, end))
                && !candidates.iter().any(|(document, ..)| is(document, other))
            {
                if let Some(neighbor) = documents.iter().find(|document| is(document, other)) {
                    candidates.push((neighbor, 0.0, "relation"));
                    remaining -= 1;
                }
            }
        }
    }
}

fn keyword_score(document: &ProjectDocument, query: &str, query_grams: &HashSet<String>) -> f32 {
    let named = std::iter::once(&document.title)
        .chain(&document.aliases)
        .map(|name| name.trim().to_lowercase())
        .any(|name| !name.is_empty() && query.contains(&name));
    let overlap = if query_grams.is_empty() {
        0.0
    } else {
        let document_grams = grams(&document.text);
        query_grams.intersection(&document_grams).count() as f32 / query_grams.len() as f32
    };
    if named {
        TITLE_MATCH_SCORE + overlap
    } else {
        overlap
    }
}

/// 中文没有空格分词，按相邻两字切分；英文和数字按单词切分。
fn grams(text: &str) -> HashSet<String> {
    let folded = text.to_lowercase();
    let mut grams = HashSet::new();
    for word in folded.split(|ch: char| !ch.is_alphanumeric()) {
        if word.is_ascii() {
            if word.len() > 1 {
                grams.insert(word.to_string());
            }
            continue;
        }
        let chars: Vec<char> = word.chars().collect();
        grams.extend(chars.windows(2).map(|pair| pair.iter().collect::<String>()));
    }
    grams
}

fn truncate(text: &str, limit: usize) -> String {
    let mut truncated: String = text.chars().take(limit).collect();
    if text.chars().nth(limit).is_some() {
        truncated.push('…');
    }
    truncated
}

fn find_template(
    connection: &Connection,
    predicate: impl Fn(&PromptTemplate) -> bool,
) -> rusqlite::Result<Option<PromptTemplate>> {
    Ok(list_prompt_templates(connection)?
        .into_iter()
        .find(predicate))
}

fn render(template: &str, values: &[(&str, &str)]) -> String {
    preview_prompt_template(PromptTemplatePreviewRequest {
        template: template.into(),
        values: values
            .iter()
            .map(|(name, value)| PromptTemplateVariableValue {
                name: (*name).into(),
                value: (*value).into(),
            })
            .collect(),
    })
    .prompt
}

fn messages(system: &str, prompt: String) -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            role: "system".into(),
            content: system.into(),
        },
        ChatMessage {
            role: "user".into(),
            content: prompt,
        },
    ]
}
