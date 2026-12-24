//! 界面状态。所有字段都是 `Copy` 的信号句柄，视图读取，`app` 统一写入业务数据。

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use ameya_core::{
    ai::settings::AiProviderKind,
    db::backup::Backup,
    domain::{
        event::Event,
        object_ref::{FieldLink, MENTION_FIELD},
        project::Project,
        proposal::Proposal,
        relation::EntityRef,
    },
    services::{
        audit::AuditIssue,
        chapters::ChapterReview,
        history::ObjectVersion,
        jobs::{AiJob, AiJobLog},
        library::LibraryProjectSnapshot,
        prompts::PromptTemplate,
        rag::RagIndexStatus,
        relation_workspace::RelationSuggestion,
        search::SearchResult,
        timeline::{Slot, Timeline},
    },
    studio::{Diagnostics, ThemePreference},
};
use nana_ui::{
    icons_tabler as tabler,
    runtime::{
        view::{signal, store, watch_effect, NodeRef, Signal, Store, StorePath},
        Icon, StableNodeId, StatusTone,
    },
    GraphViewport,
};

use crate::views::mentions::Mention;
use crate::{
    forms::{
        AxiomForm, ChangeForm, CharacterForm, EntryForm, EventForm, Forms, NoteForm, ProjectForm,
        ProvidersForm, RelationForm, TemplateForm, DEFAULT_ENTRY_TYPE, ENTRY_STATUSES,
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
    /// 横跨全部资料的四个视角，侧栏顶部常驻，依次对应 `Ctrl 1–4`。
    pub const LENSES: [Self; 4] = [Self::Audit, Self::Timeline, Self::Graph, Self::Assistant];

    pub fn label(self) -> &'static str {
        match self {
            Self::Library => "资料",
            Self::Graph => "图谱",
            Self::Timeline => "时间线",
            Self::Audit => "检查",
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
    New(Shelf),
    Existing(EntityRef),
}

/// 侧栏里的一类资料。词条按类型分开，类型由作者决定。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shelf {
    pub kind: Kind,
    /// 只有词条才有。
    pub entry_type: String,
}

impl Shelf {
    const ENTRY_TYPES: [&'static str; 4] = ["地点", "组织", "物品", DEFAULT_ENTRY_TYPE];

    pub fn of(kind: Kind) -> Self {
        let entry_type = match kind {
            Kind::Entry => DEFAULT_ENTRY_TYPE,
            _ => "",
        };
        Self {
            kind,
            entry_type: entry_type.into(),
        }
    }

    pub fn entry(entry_type: &str) -> Self {
        Self {
            kind: Kind::Entry,
            entry_type: entry_type.into(),
        }
    }

    pub fn label(&self) -> &str {
        match self.kind {
            Kind::Entry => &self.entry_type,
            kind => kind.label(),
        }
    }

    /// 除标签外，这类资料还能按哪个字段筛选。
    pub fn facet(&self) -> &'static str {
        match self.kind {
            Kind::Entry => "状态",
            Kind::Character => "阵营",
            Kind::Event => "地点",
            Kind::Axiom => "适用地点",
        }
    }

    pub fn icon(&self) -> Icon {
        match (self.kind, self.entry_type.as_str()) {
            (Kind::Entry, "地点") => tabler::MAP_PIN,
            (Kind::Entry, "组织") => tabler::USERS_GROUP,
            (Kind::Entry, "物品") => tabler::BOX,
            (kind, _) => kind.icon(),
        }
    }

    /// 常用类型始终列出，作者自己的类型排在「设定」之后。
    pub fn all(library: &LibraryProjectSnapshot) -> Vec<Self> {
        let mut types: Vec<&str> = Self::ENTRY_TYPES.to_vec();
        for entry in &library.entries {
            if !types.contains(&entry.entry_type.as_str()) {
                types.push(&entry.entry_type);
            }
        }
        std::iter::once(Self::of(Kind::Character))
            .chain(types.into_iter().map(Self::entry))
            .chain([Self::of(Kind::Event), Self::of(Kind::Axiom)])
            .collect()
    }

    pub fn containing(library: &LibraryProjectSnapshot, entity: &EntityRef) -> Option<Self> {
        let kind = Kind::of(entity)?;
        if kind != Kind::Entry {
            return Some(Self::of(kind));
        }
        library
            .entries
            .iter()
            .find(|entry| entry.id == entity.entity_id)
            .map(|entry| Self::entry(&entry.entry_type))
    }
}

impl Selection {
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::New(shelf) => Some(shelf.kind),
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
    Assistant,
    History,
}

/// 右侧停靠面板此刻显示的内容，由所在页面和选中项决定。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Docked {
    Object(Panel, EntityRef),
    Node(EntityRef),
    Job(String),
    /// 章节里的一处矛盾。
    Finding(String),
    Template,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditTab {
    Problems,
    Chapters,
    Proposals,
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

/// 需要再填一个词的批量修改。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Batch {
    Tag,
    EntryType,
}

/// 名称写完离开才保存，避免把写到一半的名称同步到各处引用。
pub const TITLE: &str = "名称";
pub const SUBJECT: &str = "主语";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorKey {
    /// 选中 `@` 菜单的当前行。
    Mention,
    /// 用 `@` 后面的文字新建对象。
    CreateMention,
    /// 写完名称。
    Finish,
    /// 记一笔时写完名称，接着写正文。
    NoteBody,
    Jot,
}

/// 小窗里显示哪一半。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MiniTab {
    Search,
    Note,
}

/// 一处搜索，主窗口和小窗各有一处。
#[derive(Clone, Copy)]
pub struct Finder {
    pub query: Signal<String>,
    pub selected: Signal<usize>,
    pub input: NodeRef,
}

impl Finder {
    fn new() -> Self {
        Self {
            query: signal(String::new()),
            selected: signal(0),
            input: signal(None),
        }
    }

    pub fn clear(&self) {
        self.query.set(String::new());
        self.selected.set(0);
    }
}

/// 图谱从中心向外显示几层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    One,
    Two,
    All,
}

impl Reach {
    pub const ALL: [Self; 3] = [Self::One, Self::Two, Self::All];

    pub fn label(self) -> &'static str {
        match self {
            Self::One => "一层",
            Self::Two => "两层",
            Self::All => "全部",
        }
    }
}

/// 记一笔的两处输入。草稿只有一份，主窗口和小窗写的是同一份。
#[derive(Clone, Copy)]
pub struct Paper {
    pub title: NodeRef,
    pub body: NodeRef,
}

impl Paper {
    fn new() -> Self {
        Self {
            title: signal(None),
            body: signal(None),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Writing {
    pub field: &'static str,
    pub before: Forms,
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub area: Signal<Area>,
    pub shelf: Signal<Shelf>,
    pub fatal: Signal<Option<String>>,

    pub projects: Signal<Vec<Project>>,
    pub archived_projects: Signal<Vec<Project>>,
    pub project_id: Signal<Option<String>>,
    pub library: Signal<LibraryProjectSnapshot>,
    pub issues: Signal<Vec<AuditIssue>>,
    /// 检查页展开的问题；`keeping` 表示正在为它写保留的原因。
    pub issue_open: Signal<Option<String>>,
    pub keeping: Signal<bool>,
    pub keep_reason: Signal<String>,
    pub hints_open: Signal<bool>,
    pub kept_open: Signal<bool>,
    /// 与确定的规则说法不同的传闻，以及那条规则的说法。
    pub disputes: Signal<HashMap<String, String>>,
    pub audit_tab: Signal<AuditTab>,
    /// 等待确认的内容，按来源和原文顺序排列。
    pub proposals: Signal<Vec<Proposal>>,
    pub proposal_open: Signal<Option<String>>,
    /// 按先后排列的章节和检查结果。
    pub chapters: Signal<Vec<ChapterReview>>,
    pub chapter_open: Signal<Option<String>>,
    /// 右侧正在说明的一处。
    pub finding: Signal<Option<String>>,
    pub gone_open: Signal<bool>,
    pub chapter_dialog: Signal<bool>,
    /// 正在修改的章节；为空时是添加。
    pub chapter_edited: Signal<Option<String>>,
    pub chapter_name: Signal<String>,
    pub chapter_text: Signal<String>,
    pub import_dialog: Signal<bool>,
    pub import_text: Signal<String>,

    /// 最近打开的对象，从新到旧。
    pub recent: Signal<Vec<EntityRef>>,
    /// 清单的筛选和排序，空字符串表示不限或默认顺序。
    pub filter: Signal<String>,
    pub facet: Signal<Option<Arc<str>>>,
    pub tag: Signal<Option<Arc<str>>>,
    /// 角色现在的状况。
    pub condition: Signal<Option<Arc<str>>>,
    pub sort: Signal<Option<Arc<str>>>,
    /// 清单里用 `Ctrl` 选中的对象，以及正在填写的批量修改。
    pub picked: Signal<Vec<EntityRef>>,
    pub batch: Signal<Option<Batch>>,
    pub batch_text: Signal<String>,
    pub selection: Signal<Option<Selection>>,
    pub editor: Signal<Option<Editor>>,
    pub panel: Signal<Option<Panel>>,
    pub forms: Store<Forms>,
    pub saved: Signal<Forms>,
    pub form_error: Signal<Option<String>>,
    /// 档案里显示出来的段落：已有内容的，和刚从菜单添加的。
    pub passages: Signal<Vec<&'static str>>,
    pub details_open: Signal<bool>,
    /// 正在写的一处，以及开始写之前的内容；`Esc` 退回到那时。
    pub writing: Signal<Option<Writing>>,
    /// 当前这次输入刚把焦点带进某一处，按下的位置还不算在编辑。
    pub entering: Signal<bool>,
    /// 编辑器拦下的按键，由 `app.rs` 处理后清除。
    pub editor_key: Signal<Option<EditorKey>>,
    /// 当前档案里可以写字的各处，按字段名找到输入框。
    pub fields: Signal<Vec<(&'static str, StableNodeId)>>,
    /// 出现后应当获得焦点的字段。
    pub focus_next: Signal<Option<&'static str>>,

    /// 对象页的滚动区和 `@` 菜单。
    pub object_page: NodeRef,
    pub mention_menu: NodeRef,
    /// 正在输入 `@` 的那一段。
    pub mention_editor: NodeRef,
    /// 刚打开、还没滚进视野的内容，前一项是它所在的滚动区。
    pub unseen: Signal<Vec<(StableNodeId, StableNodeId)>>,
    /// 就地展开的表单。
    pub open_form: NodeRef,
    pub mention: Signal<Option<Mention>>,
    /// `@` 菜单在这一段里的位置，排好版才知道。
    pub mention_frame: NodeRef,
    pub mention_place: Signal<Option<(f32, f32)>>,

    pub relation: Store<RelationForm>,
    pub relation_open: Signal<bool>,
    /// 当前对象的历史版本，从新到旧。
    pub versions: Signal<Vec<ObjectVersion>>,
    pub suggestions: Signal<Vec<RelationSuggestion>>,
    pub change: Store<ChangeForm>,
    pub change_open: Signal<bool>,
    /// “截至”选中的事件，空字符串表示看现在。档案、图谱和提问共用。
    pub moment: Signal<Option<Arc<str>>>,

    pub graph_kinds: Signal<Vec<Kind>>,
    /// 选中的对象，在右侧面板里展开。
    pub graph_focus: Signal<Option<EntityRef>>,
    /// 画布的中心，没有指定时是最近打开的对象。
    pub graph_center: Signal<Option<EntityRef>>,
    pub graph_reach: Signal<Reach>,
    pub graph_options: Signal<bool>,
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

    pub searching: Signal<bool>,
    pub finder: Finder,
    pub mini_finder: Finder,
    /// 按意思找到的结果，以及它们对应的输入。
    pub semantic: Signal<(String, Vec<SearchResult>)>,
    pub noting: Signal<bool>,
    pub note: Store<NoteForm>,
    pub paper: Paper,
    pub mini_paper: Paper,
    pub mini_tab: Signal<MiniTab>,

    pub project_form: Store<ProjectForm>,
    pub project_dialog: Signal<bool>,
    pub confirming: Signal<bool>,
    pub confirmation: Signal<Option<Confirmation>>,
}

impl Ui {
    pub fn new() -> Self {
        let blank = Forms::blank(1);
        Self {
            area: signal(Area::Library),
            shelf: signal(Shelf::of(Kind::Character)),
            fatal: signal(None),
            projects: signal(Vec::new()),
            archived_projects: signal(Vec::new()),
            project_id: signal(None),
            library: signal(LibraryProjectSnapshot::default()),
            issues: signal(Vec::new()),
            issue_open: signal(None),
            keeping: signal(false),
            keep_reason: signal(String::new()),
            hints_open: signal(false),
            kept_open: signal(false),
            disputes: signal(HashMap::new()),
            audit_tab: signal(AuditTab::Problems),
            proposals: signal(Vec::new()),
            proposal_open: signal(None),
            chapters: signal(Vec::new()),
            chapter_open: signal(None),
            finding: signal(None),
            gone_open: signal(false),
            chapter_dialog: signal(false),
            chapter_edited: signal(None),
            chapter_name: signal(String::new()),
            chapter_text: signal(String::new()),
            import_dialog: signal(false),
            import_text: signal(String::new()),
            recent: signal(Vec::new()),
            filter: signal(String::new()),
            facet: signal(Some("".into())),
            tag: signal(Some("".into())),
            condition: signal(Some("".into())),
            sort: signal(Some("".into())),
            picked: signal(Vec::new()),
            batch: signal(None),
            batch_text: signal(String::new()),
            selection: signal(None),
            editor: signal(None),
            panel: signal(None),
            forms: store(blank.clone()),
            saved: signal(blank),
            form_error: signal(None),
            passages: signal(Vec::new()),
            details_open: signal(false),
            writing: signal(None),
            entering: signal(false),
            editor_key: signal(None),
            fields: signal(Vec::new()),
            focus_next: signal(None),
            object_page: signal(None),
            mention_menu: signal(None),
            mention_editor: signal(None),
            unseen: signal(Vec::new()),
            open_form: signal(None),
            mention: signal(None),
            mention_frame: signal(None),
            mention_place: signal(None),
            relation: store(RelationForm::blank()),
            relation_open: signal(false),
            versions: signal(Vec::new()),
            suggestions: signal(Vec::new()),
            change: store(ChangeForm::blank(&Kind::Character.entity(""))),
            change_open: signal(false),
            moment: signal(Some("".into())),
            graph_kinds: signal(Kind::ALL.to_vec()),
            graph_focus: signal(None),
            graph_center: signal(None),
            graph_reach: signal(Reach::One),
            graph_options: signal(false),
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
            searching: signal(false),
            finder: Finder::new(),
            mini_finder: Finder::new(),
            semantic: signal((String::new(), Vec::new())),
            noting: signal(false),
            note: store(NoteForm::blank(Shelf::of(Kind::Entry))),
            paper: Paper::new(),
            mini_paper: Paper::new(),
            mini_tab: signal(MiniTab::Search),
            project_form: store(ProjectForm::default()),
            project_dialog: signal(false),
            confirming: signal(false),
            confirmation: signal(None),
        }
    }

    /// 清单是否设了条件。
    pub fn refined(&self) -> bool {
        !self.filter.with(String::is_empty)
            || [self.facet, self.tag, self.condition, self.sort]
                .into_iter()
                .any(|value| !chosen(value).is_empty())
    }

    pub fn clear_refinement(&self) {
        self.filter.set(String::new());
        for value in [self.facet, self.tag, self.condition, self.sort] {
            value.set(Some("".into()));
        }
    }

    /// 建好并排好版后把 `node` 滚进 `page` 的可见范围。
    pub fn reveal(self, page: NodeRef, node: NodeRef) {
        watch_effect(move || {
            if let (Some(page), Some(node)) = (page.get(), node.get()) {
                self.unseen.update(|unseen| unseen.push((page, node)));
            }
        });
    }

    pub fn clear_picked(&self) {
        self.picked.set(Vec::new());
        self.batch.set(None);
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

    /// “截至”选中的事件；它被删除或移出先后时按现在算。
    pub fn as_of(&self) -> Option<String> {
        let chosen = self.moment.get().filter(|id| !id.is_empty())?;
        self.library.with(|library| {
            library
                .events
                .iter()
                .any(|event| *event.id == *chosen && !event.undated)
                .then(|| chosen.to_string())
        })
    }

    pub fn docked(&self) -> Option<Docked> {
        match self.area.get() {
            Area::Settings => (self.settings_page.get() == SettingsPage::Prompts
                && self.template_open())
            .then_some(Docked::Template),
            _ if self.project_id.with(Option::is_none) => None,
            Area::Library => Some(Docked::Object(self.panel.get()?, self.current()?)),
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
            Area::Audit if self.audit_tab.get() == AuditTab::Chapters => {
                let open = self.chapter_open.get()?;
                let finding = self.finding.get()?;
                self.chapters
                    .with(|chapters| {
                        chapters
                            .iter()
                            .filter(|review| review.chapter.id == open)
                            .flat_map(|review| &review.findings)
                            .any(|item| item.id == finding)
                    })
                    .then_some(Docked::Finding(finding))
            }
            _ => None,
        }
    }

    /// 正在看的这处之后、还没处理的下一处，到底后从头找。
    pub fn next_finding(&self) -> Option<String> {
        let open = self.chapter_open.get()?;
        let current = self.finding.get();
        self.chapters.with(|chapters| {
            let review = chapters.iter().find(|review| review.chapter.id == open)?;
            let at = review
                .findings
                .iter()
                .position(|finding| Some(&finding.id) == current.as_ref())
                .map_or(0, |at| at + 1);
            let waiting: Vec<_> = review.open().map(|finding| &finding.id).collect();
            let (before, after) = review.findings.split_at(at);
            after
                .iter()
                .chain(before)
                .map(|finding| &finding.id)
                .find(|id| waiting.contains(id))
                .cloned()
        })
    }

    /// 档案里正在写的名称，保存前也能在界面上辨认当前对象。
    pub fn editing_title(&self) -> String {
        let kind = self
            .selection
            .with(|selection| selection.as_ref().and_then(Selection::kind));
        kind.map_or_else(String::new, |kind| {
            self.forms.with(|forms| match kind {
                Kind::Axiom => statement(
                    &forms.axiom.subject,
                    &forms.axiom.predicate,
                    &forms.axiom.object,
                ),
                kind => forms.title(kind).into(),
            })
        })
    }

    /// 换上新的检查结果。展开的问题处理完了，就展开它后面的一个。
    pub fn set_issues(&self, issues: Vec<AuditIssue>) {
        let keys = |issues: &[AuditIssue]| -> Vec<String> {
            issues
                .iter()
                .filter(|issue| issue.actionable())
                .map(|issue| issue.key.clone())
                .collect()
        };
        let (before, after) = (self.issues.with_untracked(|old| keys(old)), keys(&issues));
        if let Some(open) = self.issue_open.get_untracked() {
            if !after.contains(&open) {
                let next = before
                    .iter()
                    .skip_while(|key| **key != open)
                    .find(|key| after.contains(key))
                    .or_else(|| after.first());
                self.issue_open.set(next.cloned());
                self.keeping.set(false);
            }
        }
        self.issues.set(issues);
    }

    /// 进入检查页：展开第一个问题，没有问题时展开建议。
    pub fn enter_audit(&self) {
        let first = self.issues.with_untracked(|issues| {
            issues
                .iter()
                .find(|issue| issue.actionable())
                .map(|issue| issue.key.clone())
        });
        if self.issue_open.with_untracked(Option::is_none) {
            self.hints_open.set(first.is_none());
            self.issue_open.set(first);
        }
        self.keeping.set(false);
    }

    pub fn forms_for(library: &LibraryProjectSnapshot, selection: Option<&Selection>) -> Forms {
        let mut forms = Forms::blank(next_sort_key(&library.events));
        if let Some(Selection::New(shelf)) = selection {
            if shelf.kind == Kind::Entry {
                forms.entry.entry_type.clone_from(&shelf.entry_type);
            }
        }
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
    pub shelf: Shelf,
    pub title: String,
    /// 摘要，没有时取正文第一句。
    pub summary: String,
    pub links: usize,
    /// 以下供筛选和排序使用，不展示。
    pub text: String,
    /// [`Shelf::facet`] 所指字段的内容。
    pub facet: String,
    pub tags: Vec<String>,
    /// 角色现在的状况。
    pub condition: String,
    pub updated_at: String,
}

/// 供筛选和排序的全文、字段、标签和最近修改时间。
type Sorting<'a> = (String, &'a str, &'a [String], &'a str);

pub fn objects(library: &LibraryProjectSnapshot) -> Vec<ObjectRow> {
    use ameya_core::domain::entry_rich_text::entry_rich_text_to_plain_text as plain;

    let row = |shelf: Shelf, id: &str, title: &str, summary: String, sorting: Sorting| {
        let (text, facet, tags, updated_at) = sorting;
        let kind = shelf.kind;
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
            shelf,
            summary,
            links: relations + participations + references,
            text: text.to_lowercase(),
            facet: facet.into(),
            tags: tags.to_vec(),
            condition: String::new(),
            updated_at: updated_at.into(),
        }
    };
    let sentence = |documents: &[&str]| {
        documents
            .iter()
            .map(|document| first_sentence(&plain(document)))
            .find(|sentence| !sentence.is_empty())
            .unwrap_or_default()
    };
    let timeline = Timeline::new(library);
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
            Shelf::entry(&entry.entry_type),
            &entry.id,
            &entry.title,
            sentence(&[&entry.summary, &entry.body]),
            (
                text,
                status_label(&entry.status),
                &entry.tags,
                &entry.updated_at,
            ),
        )
    }));
    rows.extend(library.characters.iter().map(|character| {
        let documents = [
            &character.summary,
            &character.motivations,
            &character.goals,
            &character.fears,
            &character.appearance,
            &character.voice,
        ];
        let text = format!(
            "{} {} {} {} {}",
            character.name,
            character.aliases.join(" "),
            character.faction,
            character.tags.join(" "),
            documents.map(|document| plain(document)).join(" ")
        );
        let mut row = row(
            Shelf::of(Kind::Character),
            &character.id,
            &character.name,
            sentence(&documents.map(String::as_str)),
            (
                text,
                &character.faction,
                &character.tags,
                &character.updated_at,
            ),
        );
        let state = timeline.state(&row.entity, None);
        row.condition = state
            .condition
            .map_or(String::new(), |now| now.change.value.trim().into());
        row
    }));
    rows.extend(library.events.iter().map(|event| {
        let text = format!(
            "{} {} {} {} {} {}",
            event.title,
            event.time_label,
            event.location,
            event.tags.join(" "),
            plain(&event.description),
            plain(&event.outcome)
        );
        row(
            Shelf::of(Kind::Event),
            &event.id,
            &event.title,
            sentence(&[&event.description, &event.outcome]),
            (text, &event.location, &event.tags, &event.updated_at),
        )
    }));
    rows.extend(library.axioms.iter().map(|axiom| {
        let statement = statement(&axiom.subject, &axiom.predicate, &axiom.object);
        let text = format!(
            "{statement} {} {} {} {}",
            plain(&axiom.natural_language),
            axiom.scope_time,
            axiom.scope_location,
            axiom.tags.join(" ")
        );
        row(
            Shelf::of(Kind::Axiom),
            &axiom.id,
            &statement,
            sentence(&[&axiom.natural_language]),
            (text, &axiom.scope_location, &axiom.tags, &axiom.updated_at),
        )
    }));
    rows
}

fn status_label(status: &str) -> &str {
    ENTRY_STATUSES
        .iter()
        .find(|(slug, _)| *slug == status)
        .map_or(status, |(_, label)| label)
}

/// 按名称排序的取值；默认顺序是最近修改在前，事件则按时间线。
pub const SORT_TITLE: &str = "title";
pub const SORT_RECENT: &str = "recent";

/// 一类资料的清单，已按当前条件筛选和排序。
pub fn listed(ui: Ui, rows: &[ObjectRow]) -> Vec<ObjectRow> {
    let text = ui.filter.get().trim().to_lowercase();
    let (facet, tag, condition) = (chosen(ui.facet), chosen(ui.tag), chosen(ui.condition));
    let mut rows: Vec<_> = rows
        .iter()
        .filter(|row| row.text.contains(&text))
        .filter(|row| facet.is_empty() || *row.facet == *facet)
        .filter(|row| condition.is_empty() || *row.condition == *condition)
        .filter(|row| tag.is_empty() || row.tags.iter().any(|item| **item == *tag))
        .cloned()
        .collect();
    match &*chosen(ui.sort) {
        SORT_TITLE => rows.sort_by(|left, right| left.title.cmp(&right.title)),
        SORT_RECENT => rows.sort_by(|left, right| right.updated_at.cmp(&left.updated_at)),
        _ => {}
    }
    rows
}

pub fn chosen(value: Signal<Option<Arc<str>>>) -> Arc<str> {
    value.get().unwrap_or_default()
}

pub fn first_sentence(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let end = line
        .char_indices()
        .find(|(_, c)| "。！？!?".contains(*c))
        .map_or(line.len(), |(at, c)| at + c.len_utf8());
    line[..end].into()
}

/// 紧跟在 `previous` 之后的位置，没有 `previous` 时是最早。
pub fn slot_after(library: &LibraryProjectSnapshot, event: &str, previous: Option<&str>) -> Slot {
    let timeline = Timeline::new(library);
    let next = previous
        .and_then(|previous| timeline.position(previous))
        .map_or(0, |position| position + 1);
    timeline.events()[next..]
        .iter()
        .find(|item| item.id != event)
        .map_or(Slot::Last, |item| Slot::Before(item.id.clone()))
}

/// 规则写成的一句话。
pub fn statement(subject: &str, predicate: &str, object: &str) -> String {
    [subject, predicate, object]
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 名称或别名包含 `query` 的对象，名称以它开头的排在前面。规则没有名称，`own` 是正在写的对象，都不列出。
/// `query` 须为小写。
pub fn matching(ui: Ui, query: &str, own: Option<&EntityRef>) -> Vec<ObjectRow> {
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
            .filter(|row| row.kind != Kind::Axiom && Some(&row.entity) != own)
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
            .map(|item| statement(&item.subject, &item.predicate, &item.object)),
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
        "importExtract" => "识别设定",
        "chapterCheck" => "检查章节",
        _ => "任务",
    }
}

/// 视图事件统一转成应用消息。
pub fn send<C: nana_ui::runtime::View, E>(
    message: Msg,
) -> impl FnMut(&mut C, &E, &mut nana_ui::runtime::ViewContext<'_, C>) + Send + 'static {
    move |_, _, cx| cx.dispatch_program_all(message.clone())
}

#[cfg(test)]
mod tests {
    use super::first_sentence;

    #[test]
    fn a_list_row_shows_only_the_first_sentence() {
        assert_eq!(first_sentence("\n银港的账房。后来失踪。"), "银港的账房。");
        assert_eq!(first_sentence("没有句号\n第二行"), "没有句号");
        assert_eq!(first_sentence(" \n"), "");
    }
}
