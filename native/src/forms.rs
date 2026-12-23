//! 编辑表单与领域草稿之间的转换。表单只持有界面能编辑的字段，
//! 其余字段在保存时从原记录带回，避免覆盖。

use ameya_core::{
    ai::settings::{AiProviderKind, AiProviderSettingsDraft, AiProviderSettingsView},
    domain::{
        axiom::{Axiom, AxiomDraft},
        character::{Character, CharacterDraft},
        entry::{Entry, EntryDraft},
        entry_rich_text::{entry_rich_text_to_plain_text, normalize_entry_rich_text},
        event::{Event, EventDraft, EventParticipant, EventParticipantDraft},
        object_ref::FieldLink,
        relation::{EntityRef, Relation, RelationDraft},
    },
};
use nana_ui::runtime::rich::RichText;
use nana_ui::runtime::view::Store;

use crate::rich_convert::{rich_to_tiptap, tiptap_to_rich};

pub const DEFAULT_ENTRY_TYPE: &str = "设定";
pub const ENTRY_STATUSES: [(&str, &str); 2] = [(DEFAULT_ENTRY_STATUS, "草稿"), ("ready", "定稿")];
pub const DEFAULT_ENTRY_STATUS: &str = "draft";

#[derive(Debug, Clone, PartialEq, Store)]
pub struct Forms {
    pub entry: EntryForm,
    pub character: CharacterForm,
    pub event: EventForm,
    pub axiom: AxiomForm,
}

impl Forms {
    /// 新事件排到时间线末尾，不与已有事件抢占同一位置。
    pub fn blank(next_sort_key: i64) -> Self {
        Self {
            entry: EntryForm {
                title: String::new(),
                entry_type: DEFAULT_ENTRY_TYPE.into(),
                status: DEFAULT_ENTRY_STATUS.into(),
                tags: String::new(),
                summary: String::new(),
                body: RichText::new(""),
            },
            character: CharacterForm::default(),
            event: EventForm {
                sort_key: next_sort_key as f64,
                importance: 3.0,
                ..EventForm::default()
            },
            axiom: AxiomForm {
                certainty: 1.0,
                ..AxiomForm::default()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Store)]
pub struct EntryForm {
    pub title: String,
    pub entry_type: String,
    pub status: String,
    pub tags: String,
    pub summary: String,
    pub body: RichText,
}

impl EntryForm {
    pub fn load(entry: &Entry) -> Self {
        Self {
            title: entry.title.clone(),
            entry_type: entry.entry_type.clone(),
            status: entry.status.clone(),
            tags: join_list(&entry.tags),
            summary: entry_rich_text_to_plain_text(&entry.summary),
            body: tiptap_to_rich(&entry.body),
        }
    }

    /// 富文本转换不保留未知节点，所以没有改动的正文和摘要保留原文。
    pub fn draft(&self, project_id: &str, original: Option<&Entry>) -> EntryDraft {
        let loaded = original.map(Self::load);
        let kept = |unchanged: fn(&Self, &Self) -> bool, stored: fn(&Entry) -> &String| {
            loaded
                .as_ref()
                .filter(|loaded| unchanged(self, loaded))
                .and(original)
                .map(|entry| stored(entry).clone())
        };
        EntryDraft {
            project_id: project_id.into(),
            entry_type: or_default(&self.entry_type, DEFAULT_ENTRY_TYPE),
            title: self.title.clone(),
            summary: kept(|a, b| a.summary == b.summary, |entry| &entry.summary)
                .unwrap_or_else(|| normalize_entry_rich_text(&self.summary)),
            body: kept(|a, b| a.body == b.body, |entry| &entry.body)
                .unwrap_or_else(|| rich_to_tiptap(&self.body)),
            tags: split_list(&self.tags),
            status: or_default(&self.status, DEFAULT_ENTRY_STATUS),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct CharacterForm {
    pub name: String,
    pub aliases: String,
    pub faction: String,
    pub links: Vec<FieldLink>,
    pub tags: String,
    pub summary: String,
    pub appearance: String,
    pub goals: String,
    pub motivations: String,
    pub fears: String,
}

impl CharacterForm {
    pub fn load(character: &Character, links: Vec<FieldLink>) -> Self {
        Self {
            links,
            name: character.name.clone(),
            aliases: join_list(&character.aliases),
            faction: character.faction.clone(),
            tags: join_list(&character.tags),
            summary: character.summary.clone(),
            appearance: character.appearance.clone(),
            goals: character.goals.clone(),
            motivations: character.motivations.clone(),
            fears: character.fears.clone(),
        }
    }

    pub fn draft(&self, project_id: &str) -> CharacterDraft {
        CharacterDraft {
            project_id: project_id.into(),
            name: self.name.clone(),
            aliases: split_list(&self.aliases),
            summary: self.summary.clone(),
            appearance: self.appearance.clone(),
            goals: self.goals.clone(),
            motivations: self.motivations.clone(),
            fears: self.fears.clone(),
            faction: self.faction.trim().into(),
            tags: split_list(&self.tags),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct EventForm {
    pub title: String,
    pub time_label: String,
    pub sort_key: f64,
    pub start_label: String,
    pub end_label: String,
    pub location: String,
    pub links: Vec<FieldLink>,
    pub importance: f64,
    pub tags: String,
    pub description: String,
    pub outcome: String,
    pub participants: Vec<ParticipantForm>,
}

#[derive(Debug, Clone, PartialEq, Store)]
pub struct ParticipantForm {
    pub entity: EntityRef,
    pub role: String,
}

impl EventForm {
    pub fn load(event: &Event, participants: &[EventParticipant], links: Vec<FieldLink>) -> Self {
        Self {
            links,
            title: event.title.clone(),
            time_label: event.time_label.clone(),
            sort_key: event.sort_key as f64,
            start_label: event.start_label.clone(),
            end_label: event.end_label.clone(),
            location: event.location.clone(),
            importance: event.importance as f64,
            tags: join_list(&event.tags),
            description: event.description.clone(),
            outcome: event.outcome.clone(),
            participants: participants
                .iter()
                .filter(|participant| participant.event_id == event.id)
                .map(|participant| ParticipantForm {
                    entity: EntityRef {
                        entity_type: participant.entity_type.clone(),
                        entity_id: participant.entity_id.clone(),
                    },
                    role: participant.role.clone(),
                })
                .collect(),
        }
    }

    pub fn draft(&self, project_id: &str) -> (EventDraft, Vec<EventParticipantDraft>) {
        let draft = EventDraft {
            project_id: project_id.into(),
            title: self.title.clone(),
            description: self.description.clone(),
            time_label: self.time_label.trim().into(),
            sort_key: self.sort_key.round() as i64,
            start_label: self.start_label.trim().into(),
            end_label: self.end_label.trim().into(),
            location: self.location.trim().into(),
            importance: self.importance.round().clamp(1.0, 5.0) as i64,
            outcome: self.outcome.clone(),
            tags: split_list(&self.tags),
        };
        let participants = self
            .participants
            .iter()
            .map(|participant| EventParticipantDraft {
                entity_type: participant.entity.entity_type.clone(),
                entity_id: participant.entity.entity_id.clone(),
                role: participant.role.trim().into(),
            })
            .collect();
        (draft, participants)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct AxiomForm {
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub scope_time: String,
    pub scope_location: String,
    pub links: Vec<FieldLink>,
    pub certainty: f64,
    pub natural_language: String,
    pub tags: String,
}

impl AxiomForm {
    pub fn load(axiom: &Axiom, links: Vec<FieldLink>) -> Self {
        Self {
            links,
            subject: axiom.subject.clone(),
            predicate: axiom.predicate.clone(),
            object: axiom.object.clone(),
            scope_time: axiom.scope_time.clone(),
            scope_location: axiom.scope_location.clone(),
            certainty: axiom.certainty,
            natural_language: axiom.natural_language.clone(),
            tags: join_list(&axiom.tags),
        }
    }

    pub fn draft(&self, project_id: &str, original: Option<&Axiom>) -> AxiomDraft {
        AxiomDraft {
            project_id: project_id.into(),
            subject: self.subject.clone(),
            predicate: self.predicate.trim().into(),
            object: self.object.trim().into(),
            scope_time: self.scope_time.trim().into(),
            scope_location: self.scope_location.trim().into(),
            certainty: self.certainty.clamp(0.0, 1.0),
            source_entity_type: original.and_then(|axiom| axiom.source_entity_type.clone()),
            source_entity_id: original.and_then(|axiom| axiom.source_entity_id.clone()),
            natural_language: self.natural_language.clone(),
            tags: split_list(&self.tags),
        }
    }
}

/// `outgoing` 表示关系从当前对象指向 `other`。
#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct RelationForm {
    pub id: Option<String>,
    pub other: Option<EntityRef>,
    pub outgoing: bool,
    pub relation_type: String,
    pub description: String,
    pub directed: bool,
    pub confidence: f64,
}

impl RelationForm {
    pub fn blank() -> Self {
        Self {
            outgoing: true,
            directed: true,
            confidence: 1.0,
            ..Self::default()
        }
    }

    pub fn load(relation: &Relation, current: &EntityRef) -> Self {
        let outgoing = relation.source == *current;
        Self {
            id: Some(relation.id.clone()),
            other: Some(if outgoing {
                relation.target.clone()
            } else {
                relation.source.clone()
            }),
            outgoing,
            relation_type: relation.relation_type.clone(),
            description: relation.description.clone(),
            directed: relation.directed,
            confidence: relation.confidence,
        }
    }

    pub fn draft(&self, project_id: &str, current: &EntityRef) -> Result<RelationDraft, String> {
        let other = self.other.clone().ok_or("请选择关联对象")?;
        let (source, target) = if self.outgoing {
            (current.clone(), other)
        } else {
            (other, current.clone())
        };
        Ok(RelationDraft {
            project_id: project_id.into(),
            source,
            target,
            relation_type: self.relation_type.clone(),
            description: self.description.trim().into(),
            confidence: self.confidence.clamp(0.0, 1.0),
            directed: self.directed,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct TraitForm {
    pub event_id: Option<String>,
    pub trait_name: String,
    pub delta: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct ProjectForm {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct TemplateForm {
    pub id: Option<String>,
    pub name: String,
    pub purpose: String,
    pub template: String,
    pub built_in: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct ProvidersForm {
    pub open_ai: ProviderForm,
    pub claude: ProviderForm,
    pub codex: ProviderForm,
}

impl ProvidersForm {
    pub fn load(views: &[AiProviderSettingsView]) -> Self {
        let form = |kind| {
            views
                .iter()
                .find(|view| view.kind == kind)
                .map(ProviderForm::load)
                .unwrap_or_default()
        };
        Self {
            open_ai: form(AiProviderKind::OpenAiCompatible),
            claude: form(AiProviderKind::ClaudeCli),
            codex: form(AiProviderKind::CodexCli),
        }
    }

    pub fn get(&self, kind: AiProviderKind) -> &ProviderForm {
        match kind {
            AiProviderKind::OpenAiCompatible => &self.open_ai,
            AiProviderKind::ClaudeCli => &self.claude,
            AiProviderKind::CodexCli => &self.codex,
        }
    }

    pub fn get_mut(&mut self, kind: AiProviderKind) -> &mut ProviderForm {
        match kind {
            AiProviderKind::OpenAiCompatible => &mut self.open_ai,
            AiProviderKind::ClaudeCli => &mut self.claude,
            AiProviderKind::CodexCli => &mut self.codex,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Store)]
pub struct ProviderForm {
    pub enabled: bool,
    pub base_url: String,
    /// 只在用户输入新密钥时有值；已保存的密钥从不回填。
    pub api_key: String,
    pub key_preview: Option<String>,
    pub chat_model: String,
    pub embedding_model: String,
    pub command_template: String,
}

impl ProviderForm {
    pub fn load(view: &AiProviderSettingsView) -> Self {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        Self {
            enabled: view.enabled,
            base_url: text(&view.base_url),
            api_key: String::new(),
            key_preview: view.has_api_key.then(|| text(&view.api_key_preview)),
            chat_model: text(&view.chat_model),
            embedding_model: text(&view.embedding_model),
            command_template: text(&view.command_template),
        }
    }

    pub fn draft(&self, kind: AiProviderKind, clear_api_key: bool) -> AiProviderSettingsDraft {
        let optional = |value: &str| {
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        AiProviderSettingsDraft {
            kind,
            base_url: optional(&self.base_url),
            api_key: optional(&self.api_key),
            clear_api_key,
            chat_model: optional(&self.chat_model),
            embedding_model: optional(&self.embedding_model),
            command_template: optional(&self.command_template),
            enabled: self.enabled,
        }
    }
}

fn or_default(value: &str, default: &str) -> String {
    let value = value.trim();
    if value.is_empty() { default } else { value }.into()
}

fn join_list(items: &[String]) -> String {
    items.join("、")
}

fn split_list(value: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for item in value.split(['、', ',', '，', ';', '；', '\n']) {
        let item = item.trim();
        if !item.is_empty() && !items.iter().any(|seen| seen == item) {
            items.push(item.into());
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(summary: &str, body: &str) -> Entry {
        Entry {
            id: "e1".into(),
            project_id: "p1".into(),
            entry_type: "地点".into(),
            title: "北方城墙".into(),
            summary: summary.into(),
            body: body.into(),
            tags: vec!["北境".into(), "防御".into()],
            status: "draft".into(),
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        }
    }

    #[test]
    fn untouched_rich_text_is_saved_byte_for_byte() {
        let body = r#"{"type":"doc","content":[{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"垛口"}]}]}]}]}"#;
        let original = entry("旧摘要", body);
        let mut form = EntryForm::load(&original);
        form.title = "新标题".into();
        let draft = form.draft("p1", Some(&original));
        assert_eq!(draft.body, body);
        assert_eq!(draft.summary, "旧摘要");
        form.body = RichText::new("重写");
        assert!(form.draft("p1", Some(&original)).body.contains("重写"));
    }

    #[test]
    fn lists_accept_chinese_and_ascii_separators() {
        assert_eq!(
            split_list("北境、 王庭,北境，；银港"),
            ["北境", "王庭", "银港"]
        );
    }

    #[test]
    fn incoming_relation_keeps_its_direction_when_edited() {
        let current = EntityRef {
            entity_type: "character".into(),
            entity_id: "c1".into(),
        };
        let relation = Relation {
            id: "r1".into(),
            project_id: "p1".into(),
            source: EntityRef::entry("e1".into()),
            target: current.clone(),
            relation_type: "约束".into(),
            description: String::new(),
            confidence: 0.5,
            directed: true,
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        };
        let draft = RelationForm::load(&relation, &current)
            .draft("p1", &current)
            .unwrap();
        assert_eq!(draft.source, relation.source);
        assert_eq!(draft.target, relation.target);
    }
}
