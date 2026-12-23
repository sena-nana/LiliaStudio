//! 界面状态。所有字段都是 `Copy` 的信号句柄，视图读取，`app` 统一写入业务数据。

use std::{collections::BTreeMap, sync::Arc};

use ameya_core::{
    ai::settings::AiProviderKind,
    db::backup::Backup,
    domain::{
        event::Event,
        object_ref::{FieldLink, MENTION_FIELD},
        project::Project,
        relation::EntityRef,
    },
    services::{
        audit::AuditIssue,
        history::ObjectVersion,
        jobs::{AiJob, AiJobLog},
        library::LibraryProjectSnapshot,
        prompts::PromptTemplate,
        rag::RagIndexStatus,
        relation_workspace::RelationSuggestion,
    },
    studio::{DeletedObject, Diagnostics, ThemePreference},
};
use nana_ui::{
    icons_tabler as tabler,
    runtime::{
        view::{signal, store, NodeRef, Signal, Store, StorePath},
        Icon, StatusTone,
    },
    GraphViewport,
};

use crate::views::mentions::Mention;
use crate::{
    forms::{
        AxiomForm, CharacterForm, EntryForm, EventForm, Forms, ProjectForm, ProvidersForm,
        RelationForm, TemplateForm, TraitForm,
    },
    message::{Confirmation, Msg},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    Library,
    Graph,
    Timeline,
    Audit,
    Assistant,
    Settings,
}

impl Area {
    pub const MAIN: [Self; 5] = [
        Self::Library,
        Self::Graph,
        Self::Timeline,
        Self::Audit,
        Self::Assistant,
    ];
    /// 横跨全部资料的四个视角，侧栏顶部常驻。
    pub const LENSES: [Self; 4] = [Self::Graph, Self::Timeline, Self::Audit, Self::Assistant];

    pub fn label(self) -> &'static str {
        match self {
            Self::Library => "资料",
            Self::Graph => "图谱",
            Self::Timeline => "时间线",
            Self::Audit => "审计",
            Self::Assistant => "助手",
            Self::Settings => "设置",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Library => tabler::BOOK,
            Self::Graph => tabler::AFFILIATE,
            Self::Timeline => tabler::TIMELINE,
            Self::Audit => tabler::SHIELD_CHECK,
            Self::Assistant => tabler::SPARKLES,
            Self::Settings => tabler::SETTINGS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Entry,
    Character,
    Event,
    Axiom,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Entry, Self::Character, Self::Event, Self::Axiom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Entry => "词条",
            Self::Character => "角色",
            Self::Event => "事件",
            Self::Axiom => "规则",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Character => "character",
            Self::Event => "event",
            Self::Axiom => "axiom",
        }
    }

    pub fn of(entity: &EntityRef) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.slug() == entity.entity_type)
    }

    pub fn entity(self, id: &str) -> EntityRef {
        EntityRef {
            entity_type: self.slug().into(),
            entity_id: id.into(),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Entry => tabler::NOTEBOOK,
            Self::Character => tabler::USER,
            Self::Event => tabler::CALENDAR_EVENT,
            Self::Axiom => tabler::SCALE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    New(Kind),
    Existing(EntityRef),
}

impl Selection {
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::New(kind) => Some(*kind),
            Self::Existing(entity) => Kind::of(entity),
        }
    }

    pub fn entity(&self) -> Option<&EntityRef> {
        match self {
            Self::New(_) => None,
            Self::Existing(entity) => Some(entity),
        }
    }
}

/// 对象旁边可以停靠的内容，一次一个。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Relations,
    Growth,
    Assistant,
    History,
}

/// 右侧停靠面板此刻显示的内容，由所在页面和选中项决定。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Docked {
    Object(Panel, EntityRef),
    Node(EntityRef),
    Job(String),
    Template,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssistantTab {
    Chat,
    Simulation,
    Jobs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsPage {
    Providers,
    Prompts,
    Index,
    Data,
    Appearance,
}

impl SettingsPage {
    pub const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Providers,
        Self::Prompts,
        Self::Index,
        Self::Data,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Providers => "providers",
            Self::Prompts => "prompts",
            Self::Index => "index",
            Self::Data => "data",
            Self::Appearance => "appearance",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.slug() == slug)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Providers => "AI 服务",
            Self::Prompts => "提示词模板",
            Self::Index => "向量索引",
            Self::Data => "数据",
            Self::Appearance => "外观",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProviderCheck {
    Running,
    Done(Result<String, String>),
}

/// 当前编辑器：内容被整体替换时换一个序号，保存不换，避免打断输入焦点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Editor {
    pub kind: Kind,
    pub serial: u64,
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub area: Signal<Area>,
    pub kind: Signal<Kind>,
    pub fatal: Signal<Option<String>>,

    pub projects: Signal<Vec<Project>>,
    pub archived_projects: Signal<Vec<Project>>,
    pub project_id: Signal<Option<String>>,
    pub library: Signal<LibraryProjectSnapshot>,
    pub issues: Signal<Vec<AuditIssue>>,
    pub deleted: Signal<Vec<DeletedObject>>,

    /// 侧栏资料树里收起的分类。
    pub collapsed: Signal<Vec<Kind>>,
    pub filter: Signal<String>,
    pub selection: Signal<Option<Selection>>,
    pub editor: Signal<Option<Editor>>,
    pub panel: Signal<Option<Panel>>,
    pub forms: Store<Forms>,
    pub saved: Signal<Forms>,
    pub form_error: Signal<Option<String>>,

    pub body_editor: NodeRef,
    /// 对象页的滚动区和 `@` 菜单，菜单打开后要滚进视野。
    pub object_page: NodeRef,
    pub mention_menu: NodeRef,
    pub mention_unseen: Signal<bool>,
    pub mention: Signal<Option<Mention>>,
    /// 键盘在 `@` 菜单里确认了当前行，由 `app.rs` 插入后清除。
    pub mention_chosen: Signal<bool>,

    pub relation: Store<RelationForm>,
    pub relation_open: Signal<bool>,
    /// 当前对象的历史版本，从新到旧。
    pub versions: Signal<Vec<ObjectVersion>>,
    pub suggestions: Signal<Vec<RelationSuggestion>>,
    pub trait_form: Store<TraitForm>,
    pub trait_open: Signal<bool>,

    pub graph_kinds: Signal<Vec<Kind>>,
    pub graph_focus: Signal<Option<EntityRef>>,
    pub graph_nearby: Signal<bool>,
    pub graph_mentions: Signal<bool>,
    /// `None` 表示自动适应画布，用户平移或缩放后固定下来。
    pub graph_viewport: Signal<Option<GraphViewport>>,
    pub graph_moved: Signal<BTreeMap<String, (f32, f32)>>,
    pub timeline_who: Signal<Option<Arc<str>>>,

    pub assistant_tab: Signal<AssistantTab>,
    pub jobs: Signal<Vec<AiJob>>,
    pub job_id: Signal<Option<String>>,
    pub job_logs: Signal<Vec<AiJobLog>>,
    pub provider: Signal<Option<Arc<str>>>,
    pub template_id: Signal<Option<Arc<str>>>,
    pub ask_target: Signal<Option<Arc<str>>>,
    pub question: Signal<String>,
    pub scenario: Signal<String>,
    pub constraints: Signal<String>,

    pub settings_page: Signal<SettingsPage>,
    pub providers: Store<ProvidersForm>,
    pub saved_providers: Signal<ProvidersForm>,
    pub provider_checks: Signal<Vec<(AiProviderKind, ProviderCheck)>>,
    pub templates: Signal<Vec<PromptTemplate>>,
    pub template: Store<TemplateForm>,
    pub saved_template: Signal<TemplateForm>,
    pub index: Signal<Option<Result<RagIndexStatus, String>>>,
    pub backups: Signal<Vec<Backup>>,
    pub diagnostics: Signal<Option<Diagnostics>>,
    pub theme: Signal<ThemePreference>,

    pub project_form: Store<ProjectForm>,
    pub project_dialog: Signal<bool>,
    pub leaving: Signal<bool>,
    pub confirming: Signal<bool>,
    pub confirmation: Signal<Option<Confirmation>>,
}

impl Ui {
    pub fn new() -> Self {
        let blank = Forms::blank(1);
        Self {
            area: signal(Area::Library),
            kind: signal(Kind::Entry),
            fatal: signal(None),
            projects: signal(Vec::new()),
            archived_projects: signal(Vec::new()),
            project_id: signal(None),
            library: signal(LibraryProjectSnapshot::default()),
            issues: signal(Vec::new()),
            deleted: signal(Vec::new()),
            collapsed: signal(Vec::new()),
            filter: signal(String::new()),
            selection: signal(None),
            editor: signal(None),
            panel: signal(None),
            forms: store(blank.clone()),
            saved: signal(blank),
            form_error: signal(None),
            body_editor: signal(None),
            object_page: signal(None),
            mention_menu: signal(None),
            mention_unseen: signal(false),
            mention: signal(None),
            mention_chosen: signal(false),
            relation: store(RelationForm::blank()),
            relation_open: signal(false),
            versions: signal(Vec::new()),
            suggestions: signal(Vec::new()),
            trait_form: store(TraitForm::default()),
            trait_open: signal(false),
            graph_kinds: signal(Kind::ALL.to_vec()),
            graph_focus: signal(None),
            graph_nearby: signal(false),
            graph_mentions: signal(false),
            graph_viewport: signal(None),
            graph_moved: signal(BTreeMap::new()),
            timeline_who: signal(Some("".into())),
            assistant_tab: signal(AssistantTab::Chat),
            jobs: signal(Vec::new()),
            job_id: signal(None),
            job_logs: signal(Vec::new()),
            provider: signal(None),
            template_id: signal(Some("".into())),
            ask_target: signal(Some("".into())),
            question: signal(String::new()),
            scenario: signal(String::new()),
            constraints: signal(String::new()),
            settings_page: signal(SettingsPage::Appearance),
            providers: store(ProvidersForm::default()),
            saved_providers: signal(ProvidersForm::default()),
            provider_checks: signal(Vec::new()),
            templates: signal(Vec::new()),
            template: store(TemplateForm::default()),
            saved_template: signal(TemplateForm::default()),
            index: signal(None),
            backups: signal(Vec::new()),
            diagnostics: signal(None),
            theme: signal(ThemePreference::System),
            project_form: store(ProjectForm::default()),
            project_dialog: signal(false),
            leaving: signal(false),
            confirming: signal(false),
            confirmation: signal(None),
        }
    }

    pub fn dirty(&self) -> bool {
        self.editor.with(Option::is_some)
            && self
                .forms
                .with(|forms| self.saved.with(|saved| forms != saved))
    }

    pub fn template_open(&self) -> bool {
        self.template
            .with(|form| form.id.is_some() || !form.name.is_empty())
    }

    pub fn template_dirty(&self) -> bool {
        self.template_open()
            && self
                .template
                .with(|form| self.saved_template.with(|saved| form != saved))
    }

    /// 已保存的当前对象。
    pub fn current(&self) -> Option<EntityRef> {
        self.selection
            .with(|selection| selection.as_ref().and_then(Selection::entity).cloned())
    }

    pub fn docked(&self) -> Option<Docked> {
        match self.area.get() {
            Area::Settings => (self.settings_page.get() == SettingsPage::Prompts
                && self.template_open())
            .then_some(Docked::Template),
            _ if self.project_id.with(Option::is_none) => None,
            Area::Library => {
                let (panel, entity) = (self.panel.get()?, self.current()?);
                let growth = panel == Panel::Growth;
                (!growth || Kind::of(&entity) == Some(Kind::Character))
                    .then_some(Docked::Object(panel, entity))
            }
            Area::Graph => {
                let entity = self.graph_focus.get()?;
                self.library.with(|library| title_of(library, &entity))?;
                Some(Docked::Node(entity))
            }
            Area::Assistant if self.assistant_tab.get() == AssistantTab::Jobs => {
                let id = self.job_id.get()?;
                self.jobs
                    .with(|jobs| jobs.iter().any(|job| job.id == id))
                    .then_some(Docked::Job(id))
            }
            _ => None,
        }
    }

    /// 编辑器里正在写的标题，保存前也能在界面上辨认当前对象。
    pub fn editing_title(&self) -> String {
        let forms = self.forms;
        use crate::forms::{
            AxiomFormStoreFields, CharacterFormStoreFields, EntryFormStoreFields,
            EventFormStoreFields, FormsStoreFields,
        };
        match self
            .selection
            .with(|s| s.as_ref().and_then(Selection::kind))
        {
            Some(Kind::Entry) => forms.entry().title().get(),
            Some(Kind::Character) => forms.character().name().get(),
            Some(Kind::Event) => forms.event().title().get(),
            Some(Kind::Axiom) => forms.axiom().subject().get(),
            None => String::new(),
        }
    }

    pub fn forms_for(library: &LibraryProjectSnapshot, selection: Option<&Selection>) -> Forms {
        let mut forms = Forms::blank(next_sort_key(&library.events));
        if let Some(Selection::Existing(entity)) = selection {
            let id = &entity.entity_id;
            match Kind::of(entity) {
                Some(Kind::Entry) => {
                    if let Some(entry) = library.entries.iter().find(|item| item.id == *id) {
                        forms.entry = EntryForm::load(entry);
                    }
                }
                Some(Kind::Character) => {
                    if let Some(item) = library.characters.iter().find(|item| item.id == *id) {
                        forms.character = CharacterForm::load(item, field_links(library, entity));
                    }
                }
                Some(Kind::Event) => {
                    if let Some(event) = library.events.iter().find(|item| item.id == *id) {
                        forms.event = EventForm::load(
                            event,
                            &library.participants,
                            field_links(library, entity),
                        );
                    }
                }
                Some(Kind::Axiom) => {
                    if let Some(axiom) = library.axioms.iter().find(|item| item.id == *id) {
                        forms.axiom = AxiomForm::load(axiom, field_links(library, entity));
                    }
                }
                None => {}
            }
        }
        forms
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

fn field_links(library: &LibraryProjectSnapshot, source: &EntityRef) -> Vec<FieldLink> {
    library
        .references
        .iter()
        .filter(|item| item.source == *source && item.field != MENTION_FIELD)
        .map(|item| FieldLink {
            field: item.field.clone(),
            target: item.target.clone(),
        })
        .collect()
}

fn next_sort_key(events: &[Event]) -> i64 {
    events.iter().map(|event| event.sort_key).max().unwrap_or(0) + 1
}

/// 列表、图谱、选择器共用的对象摘要。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectRow {
    pub entity: EntityRef,
    pub kind: Kind,
    pub title: String,
    pub note: String,
    pub links: usize,
    /// 供筛选使用的全文，不展示。
    pub text: String,
}

pub fn objects(library: &LibraryProjectSnapshot) -> Vec<ObjectRow> {
    use ameya_core::domain::entry_rich_text::entry_rich_text_to_plain_text as plain;

    let row = |kind: Kind, id: &str, title: &str, note: &str, text: String| {
        let entity = kind.entity(id);
        let relations = library
            .relations
            .iter()
            .filter(|relation| relation.source == entity || relation.target == entity)
            .count();
        let participations = library
            .participants
            .iter()
            .filter(|item| {
                (item.entity_type == entity.entity_type && item.entity_id == id)
                    || (kind == Kind::Event && item.event_id == id)
            })
            .count();
        let references = library
            .references
            .iter()
            .filter(|item| item.source == entity || item.target == entity)
            .count();
        ObjectRow {
            entity,
            kind,
            title: title.into(),
            note: note.into(),
            links: relations + participations + references,
            text: text.to_lowercase(),
        }
    };
    let mut rows = Vec::new();
    rows.extend(library.entries.iter().map(|entry| {
        let text = format!(
            "{} {} {} {} {}",
            entry.title,
            entry.entry_type,
            entry.tags.join(" "),
            plain(&entry.summary),
            plain(&entry.body)
        );
        row(
            Kind::Entry,
            &entry.id,
            &entry.title,
            &entry.entry_type,
            text,
        )
    }));
    rows.extend(library.characters.iter().map(|character| {
        let text = [
            &character.name,
            &character.aliases.join(" "),
            &character.faction,
            &character.tags.join(" "),
            &character.summary,
            &character.appearance,
            &character.goals,
            &character.motivations,
            &character.fears,
        ]
        .map(String::as_str)
        .join(" ");
        row(
            Kind::Character,
            &character.id,
            &character.name,
            &character.faction,
            text,
        )
    }));
    rows.extend(library.events.iter().map(|event| {
        let text = format!(
            "{} {} {} {} {} {}",
            event.title,
            event.time_label,
            event.location,
            event.tags.join(" "),
            event.description,
            event.outcome
        );
        row(
            Kind::Event,
            &event.id,
            &event.title,
            &event.time_label,
            text,
        )
    }));
    rows.extend(library.axioms.iter().map(|axiom| {
        let statement = format!("{} {} {}", axiom.subject, axiom.predicate, axiom.object);
        let text = format!(
            "{statement} {} {} {} {}",
            axiom.natural_language,
            axiom.scope_time,
            axiom.scope_location,
            axiom.tags.join(" ")
        );
        row(
            Kind::Axiom,
            &axiom.id,
            statement.trim(),
            &axiom.scope_time,
            text,
        )
    }));
    rows
}

/// 名称或别名包含 `query` 的对象，名称以它开头的排在前面。规则没有名称，当前对象不列出。
/// `query` 须为小写。
pub fn matching(ui: Ui, query: &str) -> Vec<ObjectRow> {
    let current = ui.current();
    ui.library.with(|library| {
        let alias = |entity: &EntityRef| {
            library.characters.iter().any(|character| {
                character.id == entity.entity_id
                    && character
                        .aliases
                        .iter()
                        .any(|alias| alias.to_lowercase().contains(query))
            })
        };
        let mut found: Vec<_> = objects(library)
            .into_iter()
            .filter(|row| row.kind != Kind::Axiom && Some(&row.entity) != current.as_ref())
            .filter(|row| row.title.to_lowercase().contains(query) || alias(&row.entity))
            .collect();
        found.sort_by_key(|row| !row.title.to_lowercase().starts_with(query));
        found
    })
}

pub fn title_of(library: &LibraryProjectSnapshot, entity: &EntityRef) -> Option<String> {
    let id = &entity.entity_id;
    match Kind::of(entity)? {
        Kind::Entry => find(&library.entries, |item| item.id == *id, |item| &item.title),
        Kind::Character => find(
            &library.characters,
            |item| item.id == *id,
            |item| &item.name,
        ),
        Kind::Event => find(&library.events, |item| item.id == *id, |item| &item.title),
        Kind::Axiom => library
            .axioms
            .iter()
            .find(|item| item.id == *id)
            .map(|item| format!("{} {} {}", item.subject, item.predicate, item.object)),
    }
}

fn find<T>(items: &[T], matches: impl Fn(&T) -> bool, title: fn(&T) -> &String) -> Option<String> {
    items
        .iter()
        .find(|item| matches(item))
        .map(|item| title(item).clone())
}

pub fn entity_key(entity: &EntityRef) -> String {
    format!("{}:{}", entity.entity_type, entity.entity_id)
}

pub fn parse_entity(key: &str) -> Option<EntityRef> {
    let (entity_type, entity_id) = key.split_once(':')?;
    Some(EntityRef {
        entity_type: entity_type.into(),
        entity_id: entity_id.into(),
    })
}

pub fn job_status(status: &str) -> (&'static str, StatusTone) {
    match status {
        "queued" => ("排队中", StatusTone::Info),
        "running" => ("运行中", StatusTone::Info),
        "succeeded" => ("已完成", StatusTone::Success),
        "failed" => ("失败", StatusTone::Danger),
        "cancelled" => ("已取消", StatusTone::Neutral),
        _ => ("未知", StatusTone::Neutral),
    }
}

pub fn job_type(slug: &str) -> &'static str {
    match slug {
        "agentChat" => "提问",
        "simulation" => "推演",
        "embeddingIndex" => "向量索引",
        _ => "任务",
    }
}

/// 视图事件统一转成应用消息。
pub fn send<C: nana_ui::runtime::View, E>(
    message: Msg,
) -> impl FnMut(&mut C, &E, &mut nana_ui::runtime::ViewContext<'_, C>) + Send + 'static {
    move |_, _, cx| cx.dispatch_program_all(message.clone())
}
