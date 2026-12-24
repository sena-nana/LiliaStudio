//! 应用状态机：把界面消息翻译成 `Studio` 调用，再把结果写回界面信号。

use std::{
    collections::HashMap,
    marker::PhantomData,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use ameya_core::{
    ai::settings::AiProviderKind,
    domain::{
        chapter::Resolution,
        check_waiver::CheckWaiver,
        project::ProjectDraft,
        proposal::ProposalContent,
        relation::{EntityRef, EventSpan, RelationDraft},
    },
    services::{
        audit::{audit_snapshot, disputed_rumors},
        batch::{BatchChange, BatchUndo},
        documents::EXTENSIONS,
        extraction::extraction_chars,
        jobs::{AiJob, JobInput},
        prompts::PromptTemplateDraft,
        proposals::AcceptUndo,
    },
    studio::{ImportSource, Preferences, Studio, ThemePreference},
};
use nana_ui::{
    code_editor::{RichEditCommand, RichTextEditor},
    core::TITLE_BAR_HEIGHT,
    notices::{Notice, NoticeCenter, NoticeHost, NoticePlacement, NoticeSource},
    platform::{host::WindowCommand, SystemAppearance, WindowEvent, WindowId, WindowRole},
    runtime::{
        rich::{RichText, OBJECT_REPLACEMENT},
        view::{with_refs, NodeRef, StorePath},
        ActionDescriptor, ActionRegistry, AppContext, CapturedStroke, ContextPredicate,
        DesktopShell, DocumentId, Entity, FrameworkError, KeyBinding, KeyContext, KeyModifiers,
        Keymap, KeymapState, PanelInsets, PopoverAlignment, StableNodeId, Task, ToastTone,
        Workspace, WorkspaceMutation, CONTEXT_MODAL,
    },
    theme::space,
    widgets::{Breadcrumb, BreadcrumbItem, BreadcrumbTone},
    ApplicationState, ApplicationWindow, CompiledTheme, FileDialogKind, FileDialogRequest,
    FileFilter, InputPayload, RegionId, RoutedInput, RuntimeProgramContext, RuntimeProgramUpdate,
    ThemeAppearance, WindowDescriptor,
};

use crate::{
    forms::{
        ChangeForm, Forms, FormsStoreFields, NoteForm, ProjectForm, ProviderForm, ProvidersForm,
        RelationForm, TemplateForm,
    },
    message::{Confirmation, Msg},
    palette,
    rich_convert::{mention_object, rich_to_stored},
    runner::JobRunner,
    ui::{
        parse_entity, title_of, Area, AssistantTab, AuditTab, Editor, EditorKey, Finder, Kind,
        MiniTab, Panel, Paper, ProviderCheck, Selection, SettingsPage, Shelf, Ui, SUBJECT, TITLE,
    },
    views::{self, mentions::MENU_WIDTH},
};

pub(crate) type Context = RuntimeProgramContext<Msg>;

/// 停止输入这么久之后保存。
const AUTOSAVE: Duration = Duration::from_millis(1500);
/// 新出现的内容排好版所需的时间。
const LAYOUT: Duration = Duration::from_millis(50);
const RECENT_KEPT: usize = 40;
const JOB_POLL: Duration = Duration::from_millis(800);
const DIALOG_EXPORT: u64 = 1;
const DIALOG_IMPORT: u64 = 2;
const DIALOG_DOCUMENTS: u64 = 3;
const DIALOG_CHAPTERS: u64 = 4;
const EXTRACT: &str = "importExtract";
const CHECK: &str = "chapterCheck";
const NOTICE_LAYER: i32 = 2000;
const MINI: &str = "mini";

/// 决定应用打开哪一份数据；测试用它换成临时目录和假的 AI 网关。
pub trait StudioSource: 'static {
    fn open() -> Result<Studio, String>;
}

pub struct AmeyaApp<S> {
    ui: Ui,
    backend: Option<Backend>,
    registry: ActionRegistry,
    keymap: Keymap,
    keymap_state: KeymapState,
    notices: NoticeCenter<(), Msg>,
    surface: Option<Surface>,
    hosts: HashMap<WindowId, NoticeHost<(), Msg>>,
    mini: Option<WindowId>,
    opening_mini: bool,
    /// 正在处理的操作来自哪扇窗口，提示就显示在那里。
    at: WindowId,
    confirming: Option<Msg>,
    /// 进入设置前所在的页面，「返回」回到那里。
    before_settings: Area,
    system_dark: bool,
    poll_at: Option<Instant>,
    reveal_at: Option<Instant>,
    save_at: Option<Instant>,
    /// 自动保存失败后等用户再次输入，不反复重试。
    save_blocked: bool,
    serial: u64,
    started: Instant,
    source: PhantomData<S>,
}

#[derive(Clone)]
struct Backend {
    studio: Arc<Studio>,
    runner: Arc<JobRunner>,
}

struct Surface {
    shell: Entity<DesktopShell>,
    breadcrumb: Entity<Breadcrumb>,
}

impl<S: StudioSource> AmeyaApp<S> {
    pub fn ui(&self) -> Ui {
        self.ui
    }

    fn studio(&self) -> Result<&Studio, String> {
        self.backend
            .as_ref()
            .map(|backend| backend.studio.as_ref())
            .ok_or_else(|| "本地数据无法打开".into())
    }

    fn project_id(&self) -> Result<String, String> {
        self.ui
            .project_id
            .get_untracked()
            .ok_or_else(|| "请先新建或选择项目".into())
    }

    fn notify(&mut self, title: impl Into<String>, tone: ToastTone) {
        self.post(Notice::message(title, tone));
    }

    fn post(&mut self, notice: Notice<Msg>) {
        self.notices
            .message(NoticeSource::Window(self.at), notice, Instant::now());
    }

    // ---- 载入 ----

    fn load_projects(&self) -> Result<(), String> {
        let studio = self.studio()?;
        self.ui.projects.set(studio.projects()?);
        self.ui.archived_projects.set(studio.archived_projects()?);
        Ok(())
    }

    fn load_library(&self) -> Result<(), String> {
        let studio = self.studio()?;
        let library = match self.ui.project_id.get_untracked() {
            Some(project) => studio.snapshot(&project)?,
            None => Default::default(),
        };
        self.ui.set_issues(audit_snapshot(&library));
        self.ui.disputes.set(disputed_rumors(&library));
        self.ui.library.set(library);
        if self.ui.area.get_untracked() == Area::Audit {
            self.load_chapters()?;
        }
        Ok(())
    }

    /// 要逐条核对用过的资料，只在检查页和章节有变动时读取。
    fn load_chapters(&self) -> Result<(), String> {
        let chapters = match self.ui.project_id.get_untracked() {
            Some(project) => self.studio()?.chapters(&project)?,
            None => Vec::new(),
        };
        self.ui.chapters.set(chapters);
        Ok(())
    }

    fn load_proposals(&self) -> Result<(), String> {
        let proposals = match self.ui.project_id.get_untracked() {
            Some(project) => self.studio()?.proposals(&project)?,
            None => Vec::new(),
        };
        self.ui.proposals.set(proposals);
        Ok(())
    }

    fn enter_project(&mut self, id: Option<String>) -> Result<(), String> {
        self.ui.project_id.set(id);
        self.ui.filter.set(String::new());
        self.ui.graph_focus.set(None);
        self.ui.graph_center.set(None);
        self.ui.graph_moved.set(Default::default());
        self.ui.graph_viewport.set(None);
        self.ui.timeline_who.set(Some("".into()));
        self.ui.moment.set(Some("".into()));
        self.ui.ask_target.set(Some("".into()));
        self.ui.job_id.set(None);
        self.ui.index.set(None);
        self.ui.issue_open.set(None);
        self.edit(None);
        self.load_library()?;
        self.ui.enter_audit();
        self.ui.audit_tab.set(AuditTab::Problems);
        self.ui.proposal_open.set(None);
        self.ui.chapter_open.set(None);
        self.ui.finding.set(None);
        self.load_chapters()?;
        self.load_proposals()?;
        self.load_jobs()?;
        self.save_preferences()
    }

    fn save_preferences(&self) -> Result<(), String> {
        self.studio()?.save_preferences(&Preferences {
            theme: self.ui.theme.get_untracked(),
            last_project_id: self.ui.project_id.get_untracked(),
            recent: self.ui.recent.get_untracked(),
        })
    }

    fn load_everything(&mut self) -> Result<(), String> {
        let studio = self.studio()?;
        let preferences = studio.preferences();
        let templates = studio.prompt_templates()?;
        let providers = ProvidersForm::load(&studio.provider_settings()?);
        self.ui.theme.set(preferences.theme);
        self.ui.recent.set(preferences.recent);
        self.ui.templates.set(templates);
        self.ui.provider.set(
            AiProviderKind::ALL
                .into_iter()
                .find(|kind| providers.get(*kind).enabled)
                .map(|kind| kind.slug().into()),
        );
        self.ui.providers.set(providers.clone());
        self.ui.saved_providers.set(providers);
        self.load_projects()?;
        let project = self.ui.projects.with(|projects| {
            projects
                .iter()
                .find(|project| Some(&project.id) == preferences.last_project_id.as_ref())
                .or_else(|| projects.first())
                .map(|project| project.id.clone())
        });
        self.enter_project(project)
    }

    // ---- 编辑器 ----

    /// 载入选中对象的最新数据，并让界面换上新的编辑器。
    fn edit(&mut self, selection: Option<Selection>) {
        let forms = self
            .ui
            .library
            .with(|library| Ui::forms_for(library, selection.as_ref()));
        self.ui.clear_picked();
        self.serial += 1;
        let editor = selection
            .as_ref()
            .and_then(Selection::kind)
            .map(|kind| Editor {
                kind,
                serial: self.serial,
            });
        self.ui.saved.set(forms.clone());
        self.ui.forms.set(forms);
        self.ui.form_error.set(None);
        self.ui.writing.set(None);
        self.ui.fields.set(Vec::new());
        self.ui.passages.set(Vec::new());
        self.ui.details_open.set(matches!(
            &selection,
            Some(Selection::New(shelf)) if matches!(shelf.kind, Kind::Event | Kind::Axiom)
        ));
        self.ui.focus_next.set(
            selection
                .as_ref()
                .filter(|selection| selection.entity().is_none())
                .map(|_| TITLE),
        );
        self.save_at = None;
        self.save_blocked = false;
        self.ui.relation_open.set(false);
        self.ui.change_open.set(false);
        self.ui.selection.set(selection);
        self.refresh_passages();
        self.ui.editor.set(editor);
        self.load_suggestions();
        self.load_versions();
    }

    /// 有内容的段落才显示；一段都没有时留下第一段，好有地方写。
    fn refresh_passages(&self) {
        let Some(kind) = self.kind() else {
            return;
        };
        let writing = self
            .ui
            .writing
            .with_untracked(|writing| writing.as_ref().map(|writing| writing.field));
        let shown = self.ui.forms.with(|forms| {
            let passages = forms.passages(kind);
            let mut shown: Vec<_> = passages
                .iter()
                .filter(|(name, text)| !text.text().trim().is_empty() || writing == Some(name))
                .map(|(name, _)| *name)
                .collect();
            if shown.is_empty() {
                shown.extend(passages.first().map(|(name, _)| *name));
            }
            shown
        });
        if self.ui.passages.get_untracked() != shown {
            self.ui.passages.set(shown);
        }
    }

    fn kind(&self) -> Option<Kind> {
        self.ui
            .selection
            .with_untracked(|selection| selection.as_ref().and_then(Selection::kind))
    }

    fn load_suggestions(&self) {
        let selection = self.ui.selection.get_untracked();
        let suggestions = match (
            selection.as_ref().and_then(Selection::entity),
            self.studio(),
        ) {
            (Some(entity), Ok(studio)) => self
                .project_id()
                .and_then(|project| studio.relation_suggestions(&project, entity))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        self.ui.suggestions.set(suggestions);
    }

    fn load_versions(&self) {
        let versions = match (self.current_entity(), self.studio()) {
            (Ok(entity), Ok(studio)) => studio.versions(&entity).unwrap_or_default(),
            _ => Vec::new(),
        };
        self.ui.versions.set(versions);
    }

    fn open(&mut self, entity: EntityRef) -> Result<(), String> {
        let shelf = self
            .ui
            .library
            .with(|library| Shelf::containing(library, &entity))
            .ok_or("对象不存在，可能已被删除")?;
        if self
            .ui
            .library
            .with(|library| title_of(library, &entity))
            .is_none()
        {
            return Err("对象不存在，可能已被删除".into());
        }
        self.show(shelf);
        self.ui.recent.update(|recent| {
            recent.retain(|item| *item != entity);
            recent.insert(0, entity.clone());
            recent.truncate(RECENT_KEPT);
        });
        self.edit(Some(Selection::Existing(entity)));
        self.save_preferences()
    }

    fn show(&self, shelf: Shelf) {
        self.ui.area.set(Area::Library);
        if self.ui.shelf.get_untracked() != shelf {
            self.ui.shelf.set(shelf);
            self.ui.clear_refinement();
        }
    }

    // ---- 保存 ----

    /// 写入当前内容，不改动正在输入的文字。
    fn save(&mut self) -> Result<(), String> {
        let Some(selection) = self.ui.selection.get_untracked() else {
            return Ok(());
        };
        let Some(kind) = selection.kind() else {
            return Ok(());
        };
        self.save_at = None;
        let result = self.write_draft(kind, selection.entity());
        self.save_blocked = result.is_err();
        if let Err(error) = &result {
            self.ui.form_error.set(Some(format!("没能保存：{error}")));
        }
        let entity = kind.entity(&result?);
        self.ui.saved.set(self.ui.forms.get_untracked());
        self.load_library()?;
        if let Some(shelf) = self
            .ui
            .library
            .with(|library| Shelf::containing(library, &entity))
        {
            self.ui.shelf.set_if_changed(shelf);
        }
        self.ui.selection.set(Some(Selection::Existing(entity)));
        self.load_suggestions();
        self.load_versions();
        Ok(())
    }

    /// 离开字段：保存，并把标签、数值这类内容换成存下来的写法。
    fn written(&mut self, field: &str) -> Result<(), String> {
        let Some(kind) = self.kind() else {
            return Ok(());
        };
        self.fold_title(kind);
        if self.ui.forms.with(|forms| forms.title(kind).is_empty()) {
            let saved = self.ui.saved.with(|saved| saved.title(kind).to_string());
            if saved.is_empty() {
                // 新对象还没有名称，等写了名称或离开时再保存。
                return Ok(());
            }
            self.ui
                .form_error
                .set(Some(format!("名称不能为空，已恢复为「{saved}」。")));
            self.ui.forms.update(|forms| forms.set_title(kind, saved));
        } else if self.ui.dirty() {
            self.ui.form_error.set(None);
        }
        if self.ui.dirty() {
            self.save()?;
        }
        let selection = self.ui.selection.get_untracked();
        let mut forms = self
            .ui
            .library
            .with(|library| Ui::forms_for(library, selection.as_ref()));
        if selection.as_ref().and_then(Selection::entity).is_some() {
            // 富文本往返转换可能合并相邻样式，沿用编辑器里的值以保住光标。
            self.ui.forms.with(|written| forms.keep_passages(written));
            self.ui.saved.set(forms.clone());
            self.ui.forms.set(forms.clone());
            self.ui.writing.update(|writing| {
                if let Some(writing) = writing.as_mut().filter(|writing| writing.field != field) {
                    writing.before = forms;
                }
            });
        }
        self.refresh_passages();
        Ok(())
    }

    /// 粘贴的名称可能带换行。
    fn fold_title(&self, kind: Kind) {
        let title = self.ui.forms.with(|forms| forms.title(kind).to_string());
        if title.contains('\n') {
            let folded = title.split_whitespace().collect::<Vec<_>>().join(" ");
            self.ui.forms.update(|forms| forms.set_title(kind, folded));
        }
    }

    /// 换掉当前内容之前先保存；没写名称的新对象用「未命名」保住已经写下的内容。
    fn settle(&mut self) -> Result<(), String> {
        let (Some(kind), true) = (self.kind(), self.ui.dirty()) else {
            return Ok(());
        };
        let untitled = self.ui.forms.with(|forms| forms.title(kind).is_empty());
        if untitled && self.current_entity().is_err() {
            let title = views::untitled(&self.ui.shelf.get_untracked());
            self.ui.forms.update(|forms| forms.set_title(kind, title));
        }
        self.written("")
    }

    /// 名称写到一半不保存，否则半截名称会同步到所有引用它的地方。
    fn autosaves(&self) -> bool {
        let naming = self.ui.writing.with_untracked(|writing| {
            writing
                .as_ref()
                .is_some_and(|writing| [TITLE, SUBJECT].contains(&writing.field))
        });
        !naming
            && !self.save_blocked
            && self.ui.dirty()
            && self
                .kind()
                .is_some_and(|kind| self.ui.forms.with(|forms| !forms.title(kind).is_empty()))
    }

    fn autosave(&mut self) -> Result<(), String> {
        self.save_at = None;
        if self.autosaves() {
            self.save()?;
        }
        Ok(())
    }

    /// 放弃这一次输入，回到开始写之前。
    fn abandon(&mut self, cx: &mut AppContext, document: DocumentId) -> Result<(), FrameworkError> {
        if let Some(writing) = self.ui.writing.get_untracked() {
            self.ui.forms.set(writing.before);
            cx.clear_focus(document)?;
        }
        Ok(())
    }

    fn editor_key(
        &mut self,
        key: EditorKey,
        cx: &mut AppContext,
        document: DocumentId,
        context: &Context,
        update: &mut RuntimeProgramUpdate,
    ) -> Result<(), String> {
        let framework = |error: FrameworkError| format!("界面更新失败：{error}");
        match key {
            EditorKey::Mention => match views::mentions::chosen(self.ui) {
                Some(target) => self.insert_mention(&target, cx),
                None => self.create_mention(cx),
            },
            EditorKey::CreateMention => self.create_mention(cx),
            EditorKey::NoteBody => focus(self.paper().body, cx).map_err(framework),
            EditorKey::Jot => {
                let target = views::note::existing(self.ui).map(|(entity, _)| entity);
                if self.ui.note.get_untracked().can_join(target.is_some()) {
                    self.handle(Msg::Jot(target), cx, context, update);
                }
                Ok(())
            }
            EditorKey::Finish => {
                // 名称写完，还没有内容时接着写第一段。
                let next = self.kind().and_then(|kind| {
                    self.ui.forms.with(|forms| {
                        forms
                            .passages(kind)
                            .first()
                            .filter(|(_, text)| text.is_empty())
                            .map(|(name, _)| *name)
                    })
                });
                match next {
                    Some(field) => self.focus_field(field, cx),
                    None => cx.clear_focus(document).map(drop),
                }
                .map_err(framework)
            }
        }
    }

    fn field_node(&self, field: &str) -> Option<StableNodeId> {
        self.ui.fields.with_untracked(|fields| {
            fields
                .iter()
                .find(|(name, _)| *name == field)
                .map(|(_, id)| *id)
        })
    }

    fn focus_field(&self, field: &'static str, cx: &mut AppContext) -> Result<(), FrameworkError> {
        let found = self.field_node(field);
        let document = found.and_then(|id| cx.world().document_of(id));
        match found.zip(document) {
            Some((id, document)) => {
                cx.focus_node(document, id)?;
            }
            None => self.ui.focus_next.set(Some(field)),
        }
        Ok(())
    }

    fn write_draft(&self, kind: Kind, entity: Option<&EntityRef>) -> Result<String, String> {
        let studio = self.studio()?;
        let project = self.project_id()?;
        let id = entity.map(|entity| entity.entity_id.as_str());
        let forms = self.ui.forms.get_untracked();
        self.ui.library.with(|library| match kind {
            Kind::Entry => {
                let original = library
                    .entries
                    .iter()
                    .find(|item| Some(item.id.as_str()) == id);
                studio
                    .save_entry(id, forms.entry.draft(&project, original))
                    .map(|saved| saved.id)
            }
            Kind::Character => {
                let original = library
                    .characters
                    .iter()
                    .find(|item| Some(item.id.as_str()) == id);
                studio
                    .save_character(
                        id,
                        forms.character.draft(&project, original),
                        &forms.character.links,
                    )
                    .map(|saved| saved.id)
            }
            Kind::Event => {
                let original = library
                    .events
                    .iter()
                    .find(|item| Some(item.id.as_str()) == id);
                let (draft, participants) = forms.event.draft(&project, original);
                studio
                    .save_event(id, draft, participants, &forms.event.links)
                    .map(|saved| saved.id)
            }
            Kind::Axiom => {
                let original = library
                    .axioms
                    .iter()
                    .find(|item| Some(item.id.as_str()) == id);
                studio
                    .save_axiom(
                        id,
                        forms.axiom.draft(&project, original),
                        &forms.axiom.links,
                    )
                    .map(|saved| saved.id)
            }
        })
    }

    /// 新内容要等下一次布局才有位置，所以由稍后的唤醒来放置和滚动。
    fn reveal(
        &self,
        windows: &mut HashMap<WindowId, ApplicationWindow>,
    ) -> Result<(), FrameworkError> {
        if let Some(window) = windows.get(&self.at) {
            self.place_mention_menu(window.document.context());
        }
        let unseen = self.ui.unseen.get_untracked();
        self.ui.unseen.set(Vec::new());
        for window in windows.values_mut() {
            let cx = window.document.context_mut();
            for (page, node) in &unseen {
                // 两扇窗口的节点编号会重复，在这扇窗口的滚动区里才算数。
                let here = cx.world().is_mounted(*node)
                    && page != node
                    && cx.world().is_descendant_or_self(*node, *page);
                if here {
                    cx.scroll_into_view(Entity::from_stable_id(*page), *node, 0.0)?;
                }
            }
        }
        Ok(())
    }

    fn mention_unplaced(&self) -> bool {
        self.ui.mention.with_untracked(Option::is_some)
            && self.ui.mention_place.with_untracked(Option::is_none)
    }

    /// 菜单从光标下方展开，继续输入时不跟着移动。
    fn place_mention_menu(&self, cx: &AppContext) {
        if !self.mention_unplaced() {
            return;
        }
        let place = self.ui.mention_frame.get_untracked().and_then(|id| {
            let world = cx.world();
            let frame = world.node_viewport_bounds(id)?;
            let caret = cx.focused_text_cursor_area(world.document_of(id)?)?;
            let left = (caret.x - frame.x).min(frame.width - MENU_WIDTH).max(0.0);
            Some((left, caret.y + caret.height - frame.y))
        });
        self.ui.mention_place.set(Some(place.unwrap_or_default()));
    }

    fn insert_mention(&self, target: &EntityRef, cx: &mut AppContext) -> Result<(), String> {
        let failed = |error: FrameworkError| format!("插入引用失败：{error}");
        let title = self.ui.library.with(|library| title_of(library, target));
        let (Some(id), Some(mention), Some(title)) = (
            self.ui.mention_editor.get_untracked(),
            self.ui.mention.get_untracked(),
            title,
        ) else {
            return Ok(());
        };
        let editor = Entity::<RichTextEditor>::from_stable_id(id);
        let object = mention_object(target, &title);
        self.ui.mention.set(None);
        RichTextEditor::edit(
            cx,
            editor,
            RichEditCommand::Select(mention.start..mention.end),
        )
        .map_err(failed)?;
        RichTextEditor::edit(cx, editor, RichEditCommand::InsertObject(object)).map_err(failed)?;
        if let Some(document) = cx.world().document_of(id) {
            cx.focus_node(document, id).map_err(failed)?;
        }
        Ok(())
    }

    /// 从后往前替换，前面的位置不受影响；光标留在原来的文字旁。
    fn link_names(&self, field: &str, cx: &mut AppContext) -> Result<(), String> {
        let failed = |error: FrameworkError| format!("插入引用失败：{error}");
        let Some(id) = self.field_node(field) else {
            return Ok(());
        };
        let editor = Entity::<RichTextEditor>::from_stable_id(id);
        let (found, mut caret) = cx
            .read(editor, |view| {
                let names = views::mentions::linkable(self.ui);
                (names.find(&view.value), view.selection().1)
            })
            .map_err(failed)?;
        for name in found.into_iter().rev() {
            let object = mention_object(&name.target, &name.title);
            if caret >= name.range.end {
                caret = caret - name.range.len() + OBJECT_REPLACEMENT.len_utf8();
            }
            RichTextEditor::edit(cx, editor, RichEditCommand::Select(name.range))
                .map_err(failed)?;
            RichTextEditor::edit(cx, editor, RichEditCommand::InsertObject(object))
                .map_err(failed)?;
        }
        RichTextEditor::edit(cx, editor, RichEditCommand::Select(caret..caret)).map_err(failed)?;
        if let Some(document) = cx.world().document_of(id) {
            cx.focus_node(document, id).map_err(failed)?;
        }
        Ok(())
    }

    /// 没有合适的对象时，直接用 `@` 后面的文字新建一个。
    fn create_mention(&mut self, cx: &mut AppContext) -> Result<(), String> {
        let Some(mention) = self.ui.mention.get_untracked() else {
            return Ok(());
        };
        let mut form = Forms::blank(0).entry;
        form.title = mention.typed;
        let created = self
            .studio()?
            .save_entry(None, form.draft(&self.project_id()?, None))?;
        self.load_library()?;
        self.insert_mention(&Kind::Entry.entity(&created.id), cx)
    }

    fn delete(&mut self) -> Result<(), String> {
        let selection = self.ui.selection.get_untracked();
        let Some(entity) = selection.as_ref().and_then(Selection::entity).cloned() else {
            self.edit(None);
            return Ok(());
        };
        let title = self
            .ui
            .library
            .with(|library| title_of(library, &entity))
            .unwrap_or_default();
        self.studio()?.delete_object(&entity)?;
        self.load_library()?;
        self.edit(None);
        self.post(
            Notice::message(format!("已删除「{title}」"), ToastTone::Info)
                .action("撤销", Msg::RestoreObject(entity)),
        );
        Ok(())
    }

    fn batch(&mut self, change: BatchChange) -> Result<(), String> {
        let picked = self.ui.picked.get_untracked();
        let undo = self.studio()?.change_objects(&picked, change)?;
        self.ui.clear_picked();
        if undo.is_empty() {
            self.notify("选中的对象已经是这样", ToastTone::Info);
            return Ok(());
        }
        self.load_library()?;
        let count = undo.len();
        let text = match &undo {
            BatchUndo::RemoveTag(tag, _) => format!("已给 {count} 项加上标签「{tag}」"),
            BatchUndo::SetEntryTypes(_) => format!("已改 {count} 项的类型"),
            BatchUndo::Restore(_) => format!("已删除 {count} 项"),
            BatchUndo::SetCertainties(_) => format!("已把 {count} 条规则改为传闻"),
            BatchUndo::Reattach { .. } => format!("已去掉 {count} 处引用"),
        };
        self.post(Notice::message(text, ToastTone::Info).action("撤销", Msg::UndoBatch(undo)));
        Ok(())
    }

    /// 处理检查页的一个问题。
    fn resolve(&mut self, entity: EntityRef, change: BatchChange) -> Result<(), String> {
        let text = match &change {
            BatchChange::Doubt => "已把另一条改为传闻",
            _ => "已去掉引用",
        };
        let undo = self.studio()?.change_objects(&[entity], change)?;
        self.load_library()?;
        self.edit(self.ui.selection.get_untracked());
        self.post(Notice::message(text, ToastTone::Success).action("撤销", Msg::UndoBatch(undo)));
        Ok(())
    }

    fn keep_issue(&mut self, key: String, reason: String) -> Result<(), String> {
        let fingerprint = self.ui.issues.with_untracked(|issues| {
            issues
                .iter()
                .find(|issue| issue.key == key)
                .and_then(|issue| issue.fingerprint.clone())
        });
        let Some(fingerprint) = fingerprint else {
            return Ok(());
        };
        self.studio()?.keep_issue(
            &self.project_id()?,
            CheckWaiver {
                issue_key: key.clone(),
                fingerprint,
                reason,
            },
        )?;
        self.load_library()?;
        self.post(
            Notice::message("已保留，相关内容改动后会重新提醒", ToastTone::Success)
                .action("撤销", Msg::UnkeepIssue(key)),
        );
        Ok(())
    }

    fn undo_batch(&mut self, undo: &BatchUndo) -> Result<(), String> {
        self.studio()?.undo_change(undo)?;
        self.load_library()?;
        // 打开着的档案可能就在其中，重新读取才不会把撤销掉的内容写回去。
        if let Some(entity) = self.ui.current() {
            self.edit(Some(Selection::Existing(entity)));
        }
        self.notify("已撤销", ToastTone::Success);
        Ok(())
    }

    // ---- 导入与待确认 ----

    fn import_settings(&mut self, source: ImportSource) -> Result<(), String> {
        let project = self.ui.project_id.get_untracked();
        let report = self.studio()?.import_settings(project.as_deref(), source)?;
        self.ui.import_dialog.set(false);
        self.ui.import_text.set(String::new());
        if project.is_none() {
            self.load_projects()?;
            self.enter_project(Some(report.project_id))?;
        } else {
            self.load_proposals()?;
        }
        self.ui.proposal_open.set(None);
        self.ui.audit_tab.set(AuditTab::Proposals);
        self.ui.area.set(Area::Audit);
        if report.repeated > 0 {
            self.notify(
                format!("另有 {} 条已经在待确认里", report.repeated),
                ToastTone::Info,
            );
        }
        Ok(())
    }

    fn accept_proposals(&mut self) -> Result<(), String> {
        let ids: Vec<_> = self.ui.proposals.with_untracked(|proposals| {
            proposals
                .iter()
                .filter(|proposal| proposal.content.selected)
                .map(|proposal| proposal.id.clone())
                .collect()
        });
        let undo = self.studio()?.accept_proposals(&ids)?;
        self.reload_after_import()?;
        let text = match (undo.created.len(), undo.merged.len()) {
            (created, 0) => format!("已加入 {created} 项"),
            (0, merged) => format!("已补充 {merged} 项"),
            (created, merged) => format!("已加入 {created} 项，补充 {merged} 项"),
        };
        self.post(Notice::message(text, ToastTone::Success).action("撤销", Msg::UndoAccept(undo)));
        Ok(())
    }

    fn undo_accept(&mut self, undo: &AcceptUndo) -> Result<(), String> {
        self.studio()?.undo_accept(undo)?;
        self.reload_after_import()?;
        self.ui.audit_tab.set(AuditTab::Proposals);
        self.notify("已撤销，内容回到待确认", ToastTone::Success);
        Ok(())
    }

    /// 打开着的档案可能也有改动，重新读取。
    fn reload_after_import(&mut self) -> Result<(), String> {
        self.load_library()?;
        self.load_proposals()?;
        let selection = self.ui.selection.get_untracked().filter(|selection| {
            selection.entity().is_none_or(|entity| {
                self.ui
                    .library
                    .with_untracked(|library| title_of(library, entity).is_some())
            })
        });
        self.edit(selection);
        Ok(())
    }

    fn suggest_provider(&mut self) {
        self.post(
            Notice::message("还没有启用 AI 服务", ToastTone::Info)
                .action("去设置", Msg::OpenSettings(SettingsPage::Providers)),
        );
    }

    fn ask_extract(&mut self, source: String, proposals: Vec<String>) -> Result<(), String> {
        let Ok(provider) = self.chosen_provider() else {
            self.suggest_provider();
            return Ok(());
        };
        let chosen: Vec<_> = self.ui.proposals.with_untracked(|pending| {
            pending
                .iter()
                .filter(|proposal| proposals.contains(&proposal.id))
                .cloned()
                .collect()
        });
        let chars = extraction_chars(&chosen);
        if chars == 0 {
            return Err("这一组都已经改过，不需要识别".into());
        }
        let confirmation = Confirmation {
            title: "用 AI 识别类型和字段",
            detail: format!(
                "会把「{source}」的 {chars} 字发送给 {}。结果仍要由你确认，改过的条目不会变。",
                provider.label()
            )
            .into(),
            action: "发送并识别",
            danger: false,
        };
        self.confirm(
            confirmation,
            Msg::Extract {
                provider,
                source,
                proposals,
            },
        );
        Ok(())
    }

    // ---- 章节 ----

    fn edit_chapter(&self, id: Option<String>) -> Result<(), String> {
        self.project_id()?;
        let name = id.as_ref().and_then(|id| {
            self.ui.chapters.with_untracked(|chapters| {
                let review = chapters.iter().find(|review| review.chapter.id == *id)?;
                Some(review.chapter.title.clone())
            })
        });
        self.ui.chapter_name.set(name.unwrap_or_default());
        self.ui.chapter_text.set(String::new());
        self.ui.chapter_edited.set(id);
        self.ui.chapter_dialog.set(true);
        Ok(())
    }

    fn save_chapter(&mut self, source: Option<ImportSource>) -> Result<(), String> {
        let studio = self.studio()?;
        let Some(id) = self.ui.chapter_edited.get_untracked() else {
            let added = studio.add_chapters(&self.project_id()?, source.ok_or("请先粘贴正文")?)?;
            self.ui.chapter_dialog.set(false);
            self.load_chapters()?;
            self.show_chapters();
            // 拆成几章时先看清单，核对各章的名称和时间。
            self.ui
                .chapter_open
                .set(added.first().filter(|_| added.len() == 1).cloned());
            self.ui.finding.set(None);
            return Ok(());
        };
        studio.rename_chapter(&id, &self.ui.chapter_name.get_untracked())?;
        let replaced = source
            .map(|source| studio.replace_chapter(&id, source))
            .transpose()?;
        self.ui.chapter_dialog.set(false);
        self.load_chapters()?;
        if let Some(body) = replaced {
            self.post(
                Notice::message("已换上新的正文", ToastTone::Success)
                    .action("撤销", Msg::SetChapterBody { id, body }),
            );
        }
        Ok(())
    }

    fn show_chapters(&self) {
        self.ui.audit_tab.set(AuditTab::Chapters);
        self.ui.area.set(Area::Audit);
    }

    fn open_chapter(&self, id: String) -> Result<(), String> {
        self.load_chapters()?;
        self.show_chapters();
        self.ui.chapter_open.set(Some(id));
        self.show_first_finding();
        Ok(())
    }

    fn show_first_finding(&self) {
        self.ui.keeping.set(false);
        self.ui.finding.set(None);
        self.ui
            .finding
            .set(nana_ui::runtime::view::untrack(|| self.ui.next_finding()));
    }

    fn ask_check(&mut self, id: String) -> Result<(), String> {
        let Ok(provider) = self.chosen_provider() else {
            self.suggest_provider();
            return Ok(());
        };
        let studio = self.studio()?;
        let scope = studio.chapter_scope(&id)?;
        let more = if studio.searches_by_meaning() {
            "，另外可能补上几条意思相近的资料"
        } else {
            ""
        };
        let title = self
            .ui
            .chapters
            .with_untracked(|chapters| {
                let review = chapters.iter().find(|review| review.chapter.id == id)?;
                Some(review.chapter.title.clone())
            })
            .ok_or("这一章已被删除")?;
        let confirmation = Confirmation {
            title: "用 AI 检查这一章",
            detail: format!(
                "会把「{title}」的 {} 字正文和 {} 条资料发送给 {}{more}。",
                scope.chars,
                scope.sources,
                provider.label()
            )
            .into(),
            action: "发送并检查",
            danger: false,
        };
        self.confirm(
            confirmation,
            Msg::CheckChapter {
                provider,
                chapter: id,
                title,
            },
        );
        Ok(())
    }

    fn settle_finding(
        &mut self,
        id: &str,
        resolution: Resolution,
        reason: &str,
    ) -> Result<(), String> {
        self.studio()?.settle_finding(id, resolution, reason)?;
        self.ui.keeping.set(false);
        self.load_chapters()?;
        match resolution {
            Resolution::Setting => {
                let entity = self.ui.chapters.with_untracked(|chapters| {
                    chapters
                        .iter()
                        .flat_map(|review| &review.findings)
                        .find(|finding| finding.id == id)
                        .map(|finding| finding.entity.clone())
                });
                self.open(entity.ok_or("这处矛盾已经不在了")?)
            }
            // 处理完接着看下一处，都处理完时留在这里。
            Resolution::Text | Resolution::Kept => {
                if let Some(next) = nana_ui::runtime::view::untrack(|| self.ui.next_finding()) {
                    self.ui.finding.set(Some(next));
                }
                Ok(())
            }
            Resolution::Open => Ok(()),
        }
    }

    // ---- 关系与成长 ----

    fn current_entity(&self) -> Result<EntityRef, String> {
        self.ui
            .selection
            .with(|selection| selection.as_ref().and_then(Selection::entity).cloned())
            .ok_or_else(|| "请先保存当前对象".into())
    }

    fn save_relation(&mut self) -> Result<(), String> {
        let current = self.current_entity()?;
        let form = self.ui.relation.get_untracked();
        let draft = form.draft(&self.project_id()?, &current)?;
        self.studio()?.save_relation(form.id.as_deref(), draft)?;
        self.ui.relation_open.set(false);
        self.load_library()?;
        self.load_suggestions();
        Ok(())
    }

    fn accept_suggestion(&mut self, index: usize) -> Result<(), String> {
        let Some(suggestion) = self.ui.suggestions.with(|items| items.get(index).cloned()) else {
            return Ok(());
        };
        self.studio()?.save_relation(
            None,
            RelationDraft {
                project_id: self.project_id()?,
                source: suggestion.source,
                target: suggestion.target,
                relation_type: suggestion.relation_type,
                description: suggestion.description,
                confidence: suggestion.confidence,
                directed: suggestion.directed,
                span: EventSpan::default(),
            },
        )?;
        self.load_library()?;
        self.load_suggestions();
        Ok(())
    }

    fn edit_change(&mut self, id: Option<&str>) -> Result<(), String> {
        let current = self.current_entity()?;
        let form = match id {
            Some(id) => self
                .ui
                .library
                .with(|library| {
                    let change = library.changes.iter().find(|change| change.id == id)?;
                    Some(ChangeForm::load(change))
                })
                .ok_or("这条变化不存在，可能已被删除")?,
            None => ChangeForm::blank(&current),
        };
        self.ui.change.set(form);
        self.ui.change_open.set(true);
        Ok(())
    }

    fn save_change(&mut self) -> Result<(), String> {
        let change = self.ui.change.get_untracked().change()?;
        self.studio()?.save_change(change)?;
        self.ui.change_open.set(false);
        self.load_library()?;
        self.load_versions();
        Ok(())
    }

    fn delete_change(&mut self, id: &str) -> Result<(), String> {
        let undo = self.studio()?.delete_change(id)?;
        self.ui.change_open.set(false);
        self.load_library()?;
        self.load_versions();
        if let Some(undo) = undo {
            self.post(
                Notice::message("已删除变化", ToastTone::Info)
                    .action("撤销", Msg::UndoEdit(Box::new(undo))),
            );
        }
        Ok(())
    }

    // ---- AI 任务 ----

    fn load_jobs(&mut self) -> Result<(), String> {
        let studio = self.studio()?;
        let jobs = match self.ui.project_id.get_untracked() {
            Some(project) => studio.jobs(&project)?,
            None => Vec::new(),
        };
        let logs = match self.ui.job_id.get_untracked() {
            Some(job) => studio.job_logs(&job)?,
            None => Vec::new(),
        };
        let watching = match self.ui.area.get_untracked() {
            Area::Assistant => true,
            Area::Library => self.ui.panel.get_untracked() == Some(Panel::Assistant),
            _ => false,
        };
        let finished = self.ui.jobs.with(|old| newly_finished(old, &jobs));
        // 识别结果一批一批写入，边识别边更新。
        if jobs
            .iter()
            .filter(|job| job.is_active())
            .chain(&finished)
            .any(|job| [EXTRACT, CHECK].contains(&job.job_type.as_str()))
        {
            self.load_proposals()?;
        }
        self.poll_at = jobs
            .iter()
            .any(AiJob::is_active)
            .then(|| Instant::now() + JOB_POLL);
        self.ui.jobs.set(jobs);
        self.ui.job_logs.set(logs);
        for job in finished {
            self.announce(&job, watching)?;
        }
        Ok(())
    }

    fn announce(&mut self, job: &AiJob, watching: bool) -> Result<(), String> {
        let input = job.input()?;
        if input == JobInput::EmbeddingIndex {
            self.load_index();
        } else if watching {
            return Ok(());
        }
        if let JobInput::ChapterCheck { chapter, .. } = input {
            self.load_chapters()?;
            let open = self
                .ui
                .chapter_open
                .with_untracked(|open| open.as_ref() == Some(&chapter));
            if open {
                self.show_first_finding();
            }
            if job.status == "succeeded" {
                let notice = Notice::message(job.output_text.clone(), ToastTone::Success);
                self.post(if open {
                    notice
                } else {
                    notice.action("查看", Msg::OpenChapter(chapter))
                });
                return Ok(());
            }
        }
        if job.job_type == EXTRACT && job.status == "succeeded" {
            self.notify(job.output_text.clone(), ToastTone::Success);
            return Ok(());
        }
        let (text, tone) = if job.status == "succeeded" {
            ("已完成", ToastTone::Success)
        } else {
            ("失败", ToastTone::Danger)
        };
        self.post(
            Notice::message(
                format!("{}{text}", crate::ui::job_type(&job.job_type)),
                tone,
            )
            .action("查看", Msg::SelectJob(job.id.clone())),
        );
        Ok(())
    }

    fn submit(&mut self, provider: AiProviderKind, input: JobInput) -> Result<(), String> {
        let project = self.project_id()?;
        let job = self.studio()?.submit_job(&project, provider, input)?;
        self.run(job)
    }

    fn run(&mut self, job: AiJob) -> Result<(), String> {
        if let Some(backend) = &self.backend {
            backend.runner.run(job.id)?;
        }
        self.load_jobs()
    }

    fn chosen_provider(&self) -> Result<AiProviderKind, String> {
        self.ui
            .provider
            .get_untracked()
            .and_then(|slug| AiProviderKind::from_slug(&slug))
            .ok_or_else(|| "请先在设置中启用一个 AI 服务".into())
    }

    fn ask(&mut self) -> Result<(), String> {
        let question = self.ui.question.get_untracked();
        if question.trim().is_empty() {
            return Err("请先写下问题".into());
        }
        let chosen = |value: Option<Arc<str>>| value.filter(|value| !value.is_empty());
        // 在对象旁边提问时，问题总是围绕这个对象。
        let target = if self.ui.area.get_untracked() == Area::Library {
            self.ui.current()
        } else {
            chosen(self.ui.ask_target.get_untracked()).and_then(|key| parse_entity(&key))
        };
        self.submit(
            self.chosen_provider()?,
            JobInput::AgentChat {
                question,
                template_id: chosen(self.ui.template_id.get_untracked()).map(|id| id.to_string()),
                target,
                as_of: self.ui.as_of(),
            },
        )?;
        self.ui.question.set(String::new());
        Ok(())
    }

    fn simulate(&mut self) -> Result<(), String> {
        let scenario = self.ui.scenario.get_untracked();
        if scenario.trim().is_empty() {
            return Err("请先描述推演的情境".into());
        }
        self.submit(
            self.chosen_provider()?,
            JobInput::Simulation {
                scenario,
                constraints: self.ui.constraints.get_untracked(),
            },
        )
    }

    fn save_answer(&mut self, job_id: &str) -> Result<(), String> {
        let Some(job) = self
            .ui
            .jobs
            .with(|jobs| jobs.iter().find(|job| job.id == job_id).cloned())
        else {
            return Err("任务记录不存在".into());
        };
        let shelf = Shelf::of(Kind::Entry);
        self.show(shelf.clone());
        self.edit(Some(Selection::New(shelf)));
        let title: String = job.input_summary.chars().take(40).collect();
        self.ui.forms.entry().update(|entry| {
            entry.title = title;
            entry.body = RichText::new(job.output_text);
        });
        self.save()?;
        self.open(self.current_entity()?)
    }

    // ---- 设置 ----

    fn open_settings(&mut self, page: SettingsPage) -> Result<(), String> {
        let area = self.ui.area.get_untracked();
        if area != Area::Settings {
            self.before_settings = area;
        }
        self.ui.area.set(Area::Settings);
        self.ui.settings_page.set(page);
        match page {
            SettingsPage::Index => self.load_index(),
            SettingsPage::Data => {
                let studio = self.studio()?;
                self.ui.diagnostics.set(Some(studio.diagnostics()?));
                self.ui.backups.set(studio.backups()?);
                self.load_projects()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn load_index(&self) {
        let status = match (self.studio(), self.ui.project_id.get_untracked()) {
            (Ok(studio), Some(project)) => Some(studio.index_status(&project)),
            _ => None,
        };
        self.ui.index.set(status);
    }

    fn save_provider(&mut self, kind: AiProviderKind, clear_key: bool) -> Result<(), String> {
        let form = self.ui.providers.get_untracked().get(kind).clone();
        // 清除密钥不应顺带保存其他尚未确认的修改。
        let draft = if clear_key {
            self.ui
                .saved_providers
                .with(|saved| saved.get(kind).draft(kind, true))
        } else {
            form.draft(kind, false)
        };
        let views = self.studio()?.save_provider_settings(draft)?;
        let saved = views
            .iter()
            .find(|view| view.kind == kind)
            .map(ProviderForm::load)
            .unwrap_or_default();
        self.ui
            .saved_providers
            .update(|all| *all.get_mut(kind) = saved.clone());
        self.ui.providers.update(|all| {
            let target = all.get_mut(kind);
            if clear_key {
                target.key_preview = None;
                target.api_key = String::new();
            } else {
                *target = saved;
            }
        });
        self.ui
            .provider_checks
            .update(|checks| checks.retain(|(checked, _)| *checked != kind));
        self.ui.provider.update(|current| {
            let enabled = |slug: &str| {
                AiProviderKind::from_slug(slug)
                    .is_some_and(|kind| self.ui.saved_providers.with(|all| all.get(kind).enabled))
            };
            if !current.as_deref().is_some_and(enabled) {
                *current = AiProviderKind::ALL
                    .into_iter()
                    .find(|kind| enabled(kind.slug()))
                    .map(|kind| kind.slug().into());
            }
        });
        Ok(())
    }

    fn test_provider(&mut self, kind: AiProviderKind, context: &Context) -> Result<(), String> {
        let studio = self
            .backend
            .as_ref()
            .ok_or("本地数据无法打开")?
            .studio
            .clone();
        self.set_check(kind, ProviderCheck::Running);
        context
            .run_task(Task::new(async move {
                Msg::ProviderTested(kind, studio.test_provider(kind))
            }))
            .map_err(|error| format!("无法开始测试：{error}"))
    }

    fn set_check(&self, kind: AiProviderKind, check: ProviderCheck) {
        self.ui.provider_checks.update(|checks| {
            checks.retain(|(checked, _)| *checked != kind);
            checks.push((kind, check));
        });
    }

    fn select_template(&self, id: Option<&str>) {
        let form = self.ui.templates.with(|templates| {
            templates
                .iter()
                .find(|template| Some(template.id.as_str()) == id)
                .map(|template| TemplateForm {
                    id: Some(template.id.clone()),
                    name: template.name.clone(),
                    purpose: template.purpose.clone(),
                    template: template.template.clone(),
                    built_in: template.built_in,
                })
        });
        let form = form.unwrap_or_default();
        self.ui.saved_template.set(form.clone());
        self.ui.template.set(form);
    }

    fn save_template(&mut self) -> Result<(), String> {
        let form = self.ui.template.get_untracked();
        let studio = self.studio()?;
        let saved = studio.save_prompt_template(PromptTemplateDraft {
            id: form.id,
            name: form.name,
            purpose: form.purpose,
            template: form.template,
        })?;
        self.ui.templates.set(studio.prompt_templates()?);
        self.select_template(Some(&saved.id));
        Ok(())
    }

    // ---- 命令面板 ----

    // ---- 搜索与记一笔 ----

    fn overlaid(&self) -> bool {
        !self.in_mini() && (self.ui.searching.get_untracked() || self.ui.noting.get_untracked())
    }

    fn in_mini(&self) -> bool {
        self.mini == Some(self.at)
    }

    fn finder(&self) -> Finder {
        if self.in_mini() {
            self.ui.mini_finder
        } else {
            self.ui.finder
        }
    }

    fn paper(&self) -> Paper {
        if self.in_mini() {
            self.ui.mini_paper
        } else {
            self.ui.paper
        }
    }

    fn toggle_search(&self) {
        let open = !self.ui.searching.get_untracked();
        if open {
            self.ui.finder.clear();
            self.ui.noting.set(false);
        }
        self.ui.searching.set(open);
    }

    fn toggle_note(&mut self) -> Result<(), String> {
        self.project_id()?;
        let open = !self.ui.noting.get_untracked();
        if open {
            self.ui.searching.set(false);
            // 从一类资料里开始记，多半就是这一类。
            let shelf = self.ui.shelf.get_untracked();
            if self.ui.note.get_untracked().is_blank()
                && self.ui.area.get_untracked() == Area::Library
                && shelf.kind != Kind::Axiom
            {
                self.ui.note.set(NoteForm::blank(shelf));
            }
        }
        self.ui.noting.set(open);
        Ok(())
    }

    fn write_note(&mut self, target: Option<EntityRef>) -> Result<AcceptUndo, String> {
        let note = self.ui.note.get_untracked();
        let undo = self.studio()?.write_note(
            &self.project_id()?,
            ProposalContent {
                entity_type: note.shelf.kind.slug().into(),
                entry_type: note.shelf.entry_type.clone(),
                name: note.title.trim().into(),
                body: rich_to_stored(&note.body),
                merge: target,
                ..ProposalContent::default()
            },
        )?;
        self.ui.note.set(NoteForm::blank(note.shelf));
        Ok(undo)
    }

    fn jot(&mut self, target: Option<EntityRef>, cx: &mut AppContext) -> Result<(), String> {
        let name = self.ui.note.get_untracked().title.trim().to_string();
        let title = target.as_ref().and_then(|entity| {
            self.ui
                .library
                .with_untracked(|library| title_of(library, entity))
        });
        let undo = self.write_note(target)?;
        self.reload_touched(&undo)?;
        let text = match title {
            Some(title) if undo.merged.is_empty() => format!("「{title}」里已经有这些内容"),
            Some(title) => format!("已补充「{title}」"),
            None => format!("已记下「{name}」"),
        };
        if undo.created.is_empty() && undo.merged.is_empty() {
            self.notify(text, ToastTone::Info);
        } else {
            self.post(
                Notice::message(text, ToastTone::Success).action("撤销", Msg::UndoNote(undo)),
            );
        }
        if self.in_mini() {
            focus(self.ui.mini_paper.title, cx)
                .map_err(|error| format!("界面更新失败：{error}"))?;
        } else {
            self.ui.noting.set(false);
        }
        Ok(())
    }

    /// 只有打开着的档案被改到时才重新读取，否则停在原处。
    fn reload_touched(&mut self, undo: &AcceptUndo) -> Result<(), String> {
        self.load_library()?;
        let Some(current) = self.ui.current() else {
            return Ok(());
        };
        if undo.created.contains(&current) {
            self.edit(None);
        } else if undo.merged.iter().any(|edit| edit.entity == current) {
            self.edit(Some(Selection::Existing(current)));
        }
        Ok(())
    }

    /// 记到一半的内容在离开项目前存下来。
    fn keep_note(&mut self) -> Result<(), String> {
        if self.ui.note.get_untracked().is_blank() {
            return Ok(());
        }
        self.ui.note.update(|note| {
            if note.title.trim().is_empty() {
                note.title = views::untitled(&note.shelf);
            }
        });
        self.write_note(None)?;
        self.load_library()
    }

    fn open_mini(&mut self, context: &Context, update: &mut RuntimeProgramUpdate) {
        if let Some(id) = self.mini {
            let shown = RuntimeProgramUpdate::present(id);
            update.window_commands.extend(shown.window_commands);
            return;
        }
        if std::mem::replace(&mut self.opening_mini, true) {
            return;
        }
        let request = context.windows().create_window(
            WindowDescriptor {
                always_on_top: true,
                role: WindowRole::Tool,
                ..WindowDescriptor::new("Ameya 小窗")
            }
            .tag(MINI)
            .initial_size(400.0, 560.0)
            .minimum_size(320.0, 400.0)
            .persist_key(MINI),
        );
        let _ = context.run_task(Task::new(async move {
            let opened = request.await.map(|_| ());
            Msg::MiniOpened(opened.map_err(|error| error.to_string()))
        }));
    }

    /// 语义检索是关键词结果的补充，没有索引时不发起请求，也不打扰用户。
    fn search_semantic(&self, query: String, context: &Context) {
        let (Some(backend), Some(project)) = (&self.backend, self.ui.project_id.get_untracked())
        else {
            return;
        };
        let indexed = backend
            .studio
            .index_status(&project)
            .is_ok_and(|status| status.embedding_count > 0);
        if !indexed || query.trim().chars().count() < 2 {
            return;
        }
        let studio = backend.studio.clone();
        // 队列满时放弃这一次检索，下一次输入会重新触发。
        let _ = context.run_task(Task::new(async move {
            let results = studio.semantic_search(&project, &query);
            Msg::SemanticResults { query, results }
        }));
    }

    // ---- 消息 ----

    fn handle(
        &mut self,
        message: Msg,
        cx: &mut AppContext,
        context: &Context,
        update: &mut RuntimeProgramUpdate,
    ) {
        if message.leaves_editor() && !self.stays(&message) {
            if let Err(error) = self.settle() {
                self.post(
                    Notice::message(format!("没能保存：{error}"), ToastTone::Danger)
                        .action("放弃修改", Msg::Revert),
                );
                return;
            }
        }
        if message.leaves_project() {
            if let Err(error) = self.keep_note() {
                self.post(
                    Notice::message(
                        format!("没能存下记到一半的内容：{error}"),
                        ToastTone::Danger,
                    )
                    .action("丢弃", Msg::DropNote),
                );
                return;
            }
        }
        let discards = message.leaves_template() && self.ui.template_dirty();
        let confirmation = if discards {
            Some(Confirmation::DISCARD_TEMPLATE)
        } else {
            message.confirmation()
        };
        if let Some(confirmation) = confirmation {
            self.confirm(confirmation, message);
            return;
        }
        self.finish(message, cx, context, update);
    }

    /// 目标就是正在编辑的内容，不算离开。
    fn stays(&self, message: &Msg) -> bool {
        self.ui.selection.with(|selection| match message {
            Msg::Open(entity) => selection.as_ref().and_then(Selection::entity) == Some(entity),
            _ => false,
        })
    }

    fn confirm(&mut self, confirmation: Confirmation, message: Msg) {
        self.ui.confirmation.set(Some(confirmation));
        self.ui.confirming.set(true);
        self.confirming = Some(message);
    }

    fn finish(
        &mut self,
        message: Msg,
        cx: &mut AppContext,
        context: &Context,
        update: &mut RuntimeProgramUpdate,
    ) {
        if let Err(error) = self.perform(message, cx, context, update) {
            self.notify(error, ToastTone::Danger);
        }
    }

    fn perform(
        &mut self,
        message: Msg,
        cx: &mut AppContext,
        context: &Context,
        update: &mut RuntimeProgramUpdate,
    ) -> Result<(), String> {
        let stays = self.stays(&message);
        match message {
            Msg::Go(Area::Settings) => self.open_settings(self.ui.settings_page.get_untracked())?,
            Msg::Go(area) => {
                if area == Area::Graph {
                    self.ui.graph_center.set(None);
                    self.ui.graph_moved.set(Default::default());
                    self.ui.graph_viewport.set(None);
                }
                if area == Area::Audit {
                    self.load_chapters()?;
                    self.ui.enter_audit();
                }
                self.ui.area.set(area);
            }
            Msg::ShowShelf(shelf) => {
                self.show(shelf);
                self.edit(None);
            }
            Msg::TogglePanel(panel) => self
                .ui
                .panel
                .update(|open| *open = (*open != Some(panel)).then_some(panel)),
            Msg::ClosePanel => self.close_panel(),
            Msg::ToggleSidebar => self
                .toggle_sidebar(cx)
                .map_err(|error| format!("侧栏切换失败：{error}"))?,

            Msg::Open(_) if stays => self.ui.area.set(Area::Library),
            Msg::Open(entity) => self.open(entity)?,
            Msg::New(shelf) => {
                self.project_id()?;
                self.show(shelf.clone());
                self.edit(Some(Selection::New(shelf)));
            }
            Msg::InsertMention(target) => self.insert_mention(&target, cx)?,
            Msg::CreateMention => self.create_mention(cx)?,
            Msg::LinkNames(field) => self.link_names(field, cx)?,
            // 原因写在名称下方，不重复弹通知。
            Msg::Save => drop(self.written("")),
            Msg::Written(field) => drop(self.written(field)),
            Msg::Revert => {
                let selection = self
                    .ui
                    .selection
                    .get_untracked()
                    .filter(|selection| selection.entity().is_some());
                self.edit(selection);
            }
            Msg::AddPassage(field) => {
                self.ui.passages.update(|shown| {
                    if !shown.contains(&field) {
                        shown.push(field);
                    }
                });
                self.focus_field(field, cx)
                    .map_err(|error| format!("无法定位到{field}：{error}"))?;
            }
            Msg::ToggleDetails => self.ui.details_open.update(|open| *open = !*open),
            Msg::Delete => self.delete()?,
            Msg::RestoreObject(entity) => {
                self.studio()?.restore_object(&entity)?;
                self.load_library()?;
                self.notify("已恢复", ToastTone::Success);
            }
            Msg::Batch(change) => self.batch(change)?,
            Msg::UndoBatch(undo) => self.undo_batch(&undo)?,
            Msg::Resolve(entity, change) => self.resolve(entity, change)?,

            Msg::OpenImport => self.ui.import_dialog.set(true),
            Msg::CloseImport => self.ui.import_dialog.set(false),
            Msg::PickDocuments => update.window_commands.push(WindowCommand::OpenFileDialog {
                id: context.window_id(),
                request: FileDialogRequest::new(DIALOG_DOCUMENTS, FileDialogKind::OpenFiles)
                    .title("选择旧设定")
                    .filters([FileFilter::new("Markdown、文本和 Word", EXTENSIONS)]),
            }),
            Msg::ImportSettings(source) => self.import_settings(source)?,
            Msg::SelectProposals { ids, selected } => {
                self.studio()?.select_proposals(&ids, selected)?;
                self.load_proposals()?;
            }
            Msg::RenameProposal { id, name } => {
                let renamed = self.studio()?.rename_proposal(&id, &name);
                self.load_proposals()?;
                renamed?;
            }
            Msg::ClassifyProposal(id, shelf) => {
                let kind = shelf.kind.slug();
                self.studio()?
                    .classify_proposal(&id, kind, &shelf.entry_type)?;
                self.load_proposals()?;
            }
            Msg::MergeProposal(id, target) => {
                self.studio()?.merge_proposal(&id, target)?;
                self.load_proposals()?;
            }
            Msg::DismissProposals(ids) => {
                self.studio()?.dismiss_proposals(&ids)?;
                self.load_proposals()?;
                self.post(
                    Notice::message(format!("已移除 {} 条", ids.len()), ToastTone::Info)
                        .action("撤销", Msg::RestoreProposals(ids)),
                );
            }
            Msg::RestoreProposals(ids) => {
                self.studio()?.restore_proposals(&ids)?;
                self.load_proposals()?;
            }
            Msg::AcceptProposals => self.accept_proposals()?,
            Msg::UndoAccept(undo) => self.undo_accept(&undo)?,
            Msg::AskExtract { source, proposals } => self.ask_extract(source, proposals)?,
            Msg::Extract {
                provider,
                source,
                proposals,
            } => self.submit(provider, JobInput::ImportExtract { source, proposals })?,

            Msg::EditChapter(id) => self.edit_chapter(id)?,
            Msg::CloseChapterDialog => self.ui.chapter_dialog.set(false),
            Msg::PickChapters => {
                let kind = if self.ui.chapter_edited.with_untracked(Option::is_some) {
                    FileDialogKind::OpenFile
                } else {
                    FileDialogKind::OpenFiles
                };
                update.window_commands.push(WindowCommand::OpenFileDialog {
                    id: context.window_id(),
                    request: FileDialogRequest::new(DIALOG_CHAPTERS, kind)
                        .title("选择正文")
                        .filters([FileFilter::new("Markdown、文本和 Word", EXTENSIONS)]),
                });
            }
            Msg::SaveChapter(source) => self.save_chapter(source)?,
            Msg::SetChapterBody { id, body } => {
                self.studio()?.set_chapter_body(&id, body)?;
                self.load_chapters()?;
            }
            Msg::OpenChapter(id) => self.open_chapter(id)?,
            Msg::CloseChapter => {
                self.ui.chapter_open.set(None);
                self.ui.finding.set(None);
            }
            Msg::PlaceChapter { id, event } => {
                self.studio()?.place_chapter(&id, event)?;
                self.load_chapters()?;
            }
            Msg::ArrangeChapter { id, before } => {
                self.studio()?.arrange_chapter(&id, before.as_deref())?;
                self.load_chapters()?;
            }
            Msg::DeleteChapter(id) => {
                self.studio()?.delete_chapter(&id)?;
                self.ui.chapter_open.set(None);
                self.load_chapters()?;
                self.post(
                    Notice::message("已删除这一章", ToastTone::Info)
                        .action("撤销", Msg::RestoreChapter(id)),
                );
            }
            Msg::RestoreChapter(id) => {
                self.studio()?.restore_chapter(&id)?;
                self.load_chapters()?;
            }
            Msg::AskCheck(id) => self.ask_check(id)?,
            Msg::CheckChapter {
                provider,
                chapter,
                title,
            } => self.submit(provider, JobInput::ChapterCheck { chapter, title })?,
            Msg::ShowFinding(id) => {
                self.ui.keeping.set(false);
                self.ui.finding.set(Some(id));
            }
            Msg::SettleFinding {
                id,
                resolution,
                reason,
            } => self.settle_finding(&id, resolution, &reason)?,

            Msg::KeepIssue { key, reason } => self.keep_issue(key, reason)?,
            Msg::UnkeepIssue(key) => {
                self.studio()?.unkeep_issue(&self.project_id()?, &key)?;
                self.load_library()?;
            }
            Msg::RestoreVersion(id) => {
                let entity = self.studio()?.restore_version(&id)?;
                self.load_library()?;
                self.edit(Some(Selection::Existing(entity)));
                self.notify("已恢复到这一版", ToastTone::Success);
            }
            Msg::RestoreBackup(name) => {
                self.studio()?.restore_backup(&name)?;
                self.load_everything()?;
                self.open_settings(SettingsPage::Data)?;
                self.notify("已恢复备份", ToastTone::Success);
            }

            Msg::Confirm(accepted) => {
                self.ui.confirming.set(false);
                if let Some(target) = self.confirming.take().filter(|_| accepted) {
                    self.finish(target, cx, context, update);
                }
            }

            Msg::SelectProject(id) => self.enter_project(Some(id))?,
            Msg::CreateSample => {
                let project = self.studio()?.create_sample_project()?;
                self.load_projects()?;
                self.enter_project(Some(project.id))?;
                self.ui.area.set(Area::Library);
            }
            Msg::EditProject { create } => {
                let current = (!create).then(|| self.project_id()).transpose()?;
                let form = self.ui.projects.with(|projects| {
                    projects
                        .iter()
                        .find(|project| Some(&project.id) == current.as_ref())
                        .map(|project| ProjectForm {
                            id: Some(project.id.clone()),
                            name: project.name.clone(),
                            description: project.description.clone(),
                        })
                });
                self.ui.project_form.set(form.unwrap_or_default());
                self.ui.project_dialog.set(true);
            }
            Msg::CloseProjectDialog => self.ui.project_dialog.set(false),
            Msg::SaveProject => {
                let form = self.ui.project_form.get_untracked();
                let project = self.studio()?.save_project(
                    form.id.as_deref(),
                    ProjectDraft {
                        name: form.name,
                        description: form.description,
                    },
                )?;
                self.ui.project_dialog.set(false);
                self.load_projects()?;
                if form.id.is_none() {
                    self.handle(Msg::SelectProject(project.id), cx, context, update);
                }
            }
            Msg::ArchiveProject => {
                let id = self.project_id()?;
                self.studio()?.archive_project(&id)?;
                self.load_projects()?;
                let next = self
                    .ui
                    .projects
                    .with(|projects| projects.first().map(|project| project.id.clone()));
                self.enter_project(next)?;
                self.post(
                    Notice::message("项目已归档", ToastTone::Info)
                        .action("撤销", Msg::UnarchiveProject(id)),
                );
            }
            Msg::UnarchiveProject(id) => {
                self.studio()?.unarchive_project(&id)?;
                self.load_projects()?;
                self.enter_project(Some(id))?;
            }

            Msg::EditRelation(id) => {
                let current = self.current_entity()?;
                let form = match id {
                    Some(id) => self
                        .ui
                        .library
                        .with(|library| {
                            library
                                .relations
                                .iter()
                                .find(|relation| relation.id == id)
                                .map(|relation| RelationForm::load(relation, &current))
                        })
                        .ok_or("关系不存在，可能已被删除")?,
                    None => RelationForm::blank(),
                };
                self.ui.relation.set(form);
                self.ui.relation_open.set(true);
            }
            Msg::CloseRelation => self.ui.relation_open.set(false),
            Msg::SaveRelation => self.save_relation()?,
            Msg::LinkFields(links) => {
                let project = self.project_id()?;
                self.studio()?.link_fields(&project, &links)?;
                self.load_library()?;
                self.edit(self.ui.selection.get_untracked());
                self.notify(format!("已改为引用 {} 处", links.len()), ToastTone::Success);
            }
            Msg::DeleteRelation(id) => {
                self.studio()?.delete_relation(&id)?;
                self.ui.relation_open.set(false);
                self.load_library()?;
                self.load_suggestions();
                self.post(
                    Notice::message("已删除关系", ToastTone::Info)
                        .action("撤销", Msg::RestoreRelation(id)),
                );
            }
            Msg::RestoreRelation(id) => {
                self.studio()?.restore_relation(&id)?;
                self.load_library()?;
                self.load_suggestions();
            }
            Msg::AcceptSuggestion(index) => self.accept_suggestion(index)?,
            Msg::EditChange(id) => self.edit_change(id.as_deref())?,
            Msg::CloseChange => self.ui.change_open.set(false),
            Msg::SaveChange => self.save_change()?,
            Msg::DeleteChange(id) => self.delete_change(&id)?,
            Msg::UndoEdit(edit) => {
                self.studio()?.undo_edit(&edit)?;
                self.load_library()?;
                self.load_versions();
            }
            Msg::Arrange(event, slot) => {
                self.studio()?.arrange_event(&event, &slot)?;
                self.load_library()?;
                self.load_versions();
            }

            Msg::Ask => self.ask()?,
            Msg::AskAbout(entity)
                if self.ui.area.get_untracked() == Area::Library
                    && self.ui.current().as_ref() == Some(&entity) =>
            {
                self.ui.panel.set(Some(Panel::Assistant));
            }
            Msg::AskAbout(entity) => {
                self.ui
                    .ask_target
                    .set(Some(crate::ui::entity_key(&entity).into()));
                self.ui.assistant_tab.set(AssistantTab::Chat);
                self.ui.area.set(Area::Assistant);
            }
            Msg::ShowInGraph(entity) => {
                self.ui.graph_center.set(Some(entity.clone()));
                self.ui.graph_moved.set(Default::default());
                self.ui.graph_focus.set(Some(entity));
                self.ui.graph_viewport.set(None);
                self.ui.area.set(Area::Graph);
            }
            Msg::Simulate => self.simulate()?,
            Msg::RetryJob(id) => {
                let job = self.studio()?.retry_job(&id)?;
                self.run(job)?;
            }
            Msg::CancelJob(id) => {
                self.studio()?.cancel_job(&id)?;
                self.load_jobs()?;
            }
            Msg::SelectJob(id) => {
                self.ui.job_id.set(Some(id));
                self.ui.assistant_tab.set(AssistantTab::Jobs);
                self.ui.area.set(Area::Assistant);
                self.load_jobs()?;
            }
            Msg::JobsChanged => self.load_jobs()?,
            Msg::SaveAnswer(id) => self.save_answer(&id)?,

            Msg::OpenSettings(page) => self.open_settings(page)?,
            Msg::LeaveSettings => self.ui.area.set(self.before_settings),
            Msg::SaveProvider(kind) => self.save_provider(kind, false)?,
            Msg::ClearProviderKey(kind) => self.save_provider(kind, true)?,
            Msg::TestProvider(kind) => self.test_provider(kind, context)?,
            Msg::ProviderTested(kind, result) => self.set_check(kind, ProviderCheck::Done(result)),
            Msg::SelectTemplate(id) => self.select_template(Some(&id)),
            Msg::NewTemplate => {
                let form = TemplateForm {
                    name: "新模板".into(),
                    ..TemplateForm::default()
                };
                self.ui.saved_template.set(form.clone());
                self.ui.template.set(form);
            }
            Msg::CopyTemplate => {
                if let Some(id) = self.ui.template.get_untracked().id {
                    let studio = self.studio()?;
                    let copy = studio.copy_prompt_template(&id)?;
                    self.ui.templates.set(studio.prompt_templates()?);
                    self.select_template(Some(&copy.id));
                }
            }
            Msg::SaveTemplate => self.save_template()?,
            Msg::DeleteTemplate => {
                if let Some(id) = self.ui.template.get_untracked().id {
                    let studio = self.studio()?;
                    studio.delete_prompt_template(&id)?;
                    self.ui.templates.set(studio.prompt_templates()?);
                    if self.ui.template_id.get_untracked().as_deref() == Some(id.as_str()) {
                        self.ui.template_id.set(Some("".into()));
                    }
                }
                self.select_template(None);
            }
            Msg::ResetTemplates => {
                let templates = self.studio()?.reset_prompt_templates()?;
                self.ui.templates.set(templates);
                self.ui.template_id.set(Some("".into()));
                self.select_template(None);
            }
            Msg::RebuildIndex => {
                self.submit(AiProviderKind::OpenAiCompatible, JobInput::EmbeddingIndex)?
            }
            Msg::Export => {
                self.project_id()?;
                let name = self.ui.projects.with(|projects| {
                    projects
                        .iter()
                        .find(|project| Some(&project.id) == self.ui.project_id.get().as_ref())
                        .map(|project| project.name.clone())
                        .unwrap_or_default()
                });
                update.window_commands.push(WindowCommand::OpenFileDialog {
                    id: context.window_id(),
                    request: FileDialogRequest::new(DIALOG_EXPORT, FileDialogKind::SaveFile)
                        .title("导出项目")
                        .filters([archive_filter()])
                        .file_name(format!("{}.ameya.json", file_stem(&name)))
                        .enforce_extension(true),
                });
            }
            Msg::ExportTo(path) => {
                self.studio()?.export_project(&self.project_id()?, &path)?;
                self.post(
                    Notice::message("项目已导出", ToastTone::Success)
                        .description(path.display().to_string()),
                );
            }
            Msg::Import => update.window_commands.push(WindowCommand::OpenFileDialog {
                id: context.window_id(),
                request: FileDialogRequest::new(DIALOG_IMPORT, FileDialogKind::OpenFile)
                    .title("导入项目")
                    .filters([archive_filter()]),
            }),
            Msg::ImportFrom(path) => {
                let project = self.studio()?.import_project(&path)?;
                self.load_projects()?;
                self.enter_project(Some(project.id))?;
                self.ui.area.set(Area::Library);
                self.notify(format!("已导入「{}」", project.name), ToastTone::Success);
            }
            Msg::SetTheme(theme) => {
                self.ui.theme.set(theme);
                self.save_preferences()?;
            }

            Msg::ToggleSearch => self.toggle_search(),
            Msg::Search(query) => self.search_semantic(query, context),
            Msg::SemanticResults { query, results } => {
                if let Ok(results) = results {
                    self.ui.semantic.set((query, results));
                }
            }
            Msg::FocusSearch => {
                focus(self.finder().input, cx).map_err(|error| format!("界面更新失败：{error}"))?
            }
            Msg::Choose(target) => {
                self.ui.searching.set(false);
                if let Some(message) = palette::message(&target) {
                    self.handle(message, cx, context, update);
                }
            }

            Msg::ToggleNote => self.toggle_note()?,
            Msg::Jot(target) => self.jot(target, cx)?,
            Msg::DropNote => self
                .ui
                .note
                .update(|note| *note = NoteForm::blank(note.shelf.clone())),
            Msg::UndoNote(undo) => {
                self.studio()?.undo_accept(&undo)?;
                self.reload_touched(&undo)?;
                self.notify("已撤销", ToastTone::Success);
            }
            Msg::OpenMini => self.open_mini(context, update),
            Msg::MiniOpened(opened) => {
                self.opening_mini = false;
                opened.map_err(|error| format!("小窗打不开：{error}"))?;
            }

            // 窗口在 `update` 里已经认出来了。
            Msg::At(_, message) => self.perform(*message, cx, context, update)?,

            Msg::CloseWindow => update.window_commands.extend(self.close_all()),
        }
        Ok(())
    }

    fn close_panel(&self) {
        match self.ui.area.get_untracked() {
            Area::Library => self.ui.panel.set(None),
            Area::Graph => {
                self.ui.graph_focus.set(None);
            }
            Area::Assistant => self.ui.job_id.set(None),
            Area::Settings => self.select_template(None),
            Area::Audit => self.ui.finding.set(None),
            Area::Timeline => {}
        }
    }

    /// 标题栏路径和右侧面板的开合跟随界面状态。
    fn sync_shell(&self, cx: &mut AppContext) -> Result<(), FrameworkError> {
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let path = views::path(self.ui);
        let last = path.len().saturating_sub(1);
        let items = path
            .into_iter()
            .enumerate()
            .map(|(index, step)| {
                BreadcrumbItem::new(step.label)
                    .tone(if index == last {
                        BreadcrumbTone::Current
                    } else {
                        BreadcrumbTone::Parent
                    })
                    .interactive(step.target.is_some())
            })
            .collect();
        Breadcrumb::set_items(cx, surface.breadcrumb, items)?;

        let Some(workspace) = cx.read(surface.shell, |shell| shell.workspace)? else {
            return Ok(());
        };
        let workspace = Entity::<Workspace>::from_stable_id(workspace);
        let open = self.ui.docked().is_some();
        let shown = cx.read(workspace, |view| {
            view.model
                .layout()
                .region(&RegionId::Inspector)
                .is_some_and(|region| !region.hidden_value())
        })?;
        if shown != open {
            let now = self.started.elapsed();
            cx.update_component(workspace, |view, _| {
                view.apply(
                    WorkspaceMutation::SetRegionVisible(RegionId::Inspector, open),
                    now,
                );
            })?;
        }
        Ok(())
    }

    fn sync(&mut self, windows: &mut HashMap<WindowId, ApplicationWindow>, context: &Context) {
        if let Some(window) = windows.get_mut(&context.window_id()) {
            self.sync_window(window.document.context_mut(), context);
        }
    }

    fn sync_window(&mut self, cx: &mut AppContext, context: &Context) {
        if context.window_id() == WindowId::PRIMARY {
            if let Err(error) = self.sync_shell(cx) {
                self.notify(format!("界面更新失败：{error}"), ToastTone::Danger);
            }
        }
        self.sync_notices(cx, context);
    }

    /// 两扇窗口看的是同一份状态，开着小窗时一起重画。
    fn redraw(&self, id: WindowId) -> RuntimeProgramUpdate {
        if self.mini.is_some() {
            RuntimeProgramUpdate::redraw_all()
        } else {
            RuntimeProgramUpdate::redraw(id)
        }
    }

    /// 关闭主窗口就是退出，小窗跟着关。
    fn close_all(&self) -> Vec<WindowCommand> {
        self.mini
            .into_iter()
            .chain([WindowId::PRIMARY])
            .map(WindowCommand::Close)
            .collect()
    }

    fn toggle_sidebar(&self, cx: &mut AppContext) -> Result<(), FrameworkError> {
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let Some(workspace) = cx.read(surface.shell, |shell| shell.workspace)? else {
            return Ok(());
        };
        let now = self.started.elapsed();
        cx.update_component(Entity::<Workspace>::from_stable_id(workspace), |view, _| {
            view.apply(WorkspaceMutation::ToggleRegion(RegionId::Resources), now);
        })?;
        Ok(())
    }

    fn sync_notices(&mut self, cx: &mut AppContext, context: &Context) {
        for (source, action) in self.notices.drain() {
            context.dispatch(match source {
                NoticeSource::Window(id) => Msg::At(id, Box::new(action)),
                _ => action,
            });
        }
        let id = context.window_id();
        if let Some(host) = self.hosts.get_mut(&id) {
            let (width, height) = context.content_geometry().logical_size;
            self.notices.sync(
                cx,
                host,
                id,
                width,
                height,
                NoticePlacement {
                    align: PopoverAlignment::Center,
                    max_width: 420.0,
                    insets: PanelInsets {
                        top: TITLE_BAR_HEIGHT + space::MD,
                        right: space::XXXL,
                        bottom: space::XXXL,
                        left: space::XXXL,
                    },
                    max_height: (height * 0.6).max(120.0),
                },
            );
        }
    }

    fn appearance(&self) -> ThemeAppearance {
        let dark = match self.ui.theme.get_untracked() {
            ThemePreference::System => self.system_dark,
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
        };
        if dark {
            ThemeAppearance::Dark
        } else {
            ThemeAppearance::Light
        }
    }
}

impl<S: StudioSource> ApplicationState for AmeyaApp<S> {
    type Message = Msg;
    type Error = FrameworkError;

    fn initialize(context: &Context) -> Result<Self, FrameworkError> {
        let mut app = Self {
            ui: Ui::new(),
            backend: None,
            registry: registry(),
            keymap: keymap(),
            keymap_state: KeymapState::default(),
            notices: NoticeCenter::default(),
            surface: None,
            hosts: HashMap::new(),
            mini: None,
            opening_mini: false,
            at: WindowId::PRIMARY,
            confirming: None,
            before_settings: Area::Library,
            system_dark: context.system_appearance() == Some(SystemAppearance::Dark),
            poll_at: None,
            reveal_at: None,
            save_at: None,
            save_blocked: false,
            serial: 0,
            started: Instant::now(),
            source: PhantomData,
        };
        app.notices.set_visible(vec![WindowId::PRIMARY], None);
        let opened = S::open().and_then(|studio| {
            let studio = Arc::new(studio);
            let changed = context.clone();
            let runner = JobRunner::start(studio.clone(), move || {
                changed.dispatch(Msg::JobsChanged);
            })?;
            app.backend = Some(Backend {
                studio,
                runner: Arc::new(runner),
            });
            app.load_everything()
        });
        if let Err(error) = opened {
            app.ui.fatal.set(Some(error));
        }
        Ok(app)
    }

    fn build(
        &mut self,
        window: &mut ApplicationWindow,
        context: &Context,
    ) -> Result<(), FrameworkError> {
        let document = window.document.document();
        let cx = window.document.context_mut();
        let ui = self.ui;
        let id = context.window_id();
        let mini = context.window_tag() == Some(MINI);
        let status: StableNodeId = if mini {
            let (_, status) = cx.mount_view_root(document, move || {
                let (status, view) = views::mini::window(ui);
                with_refs(view, status)
            })?;
            self.mini = Some(id);
            status.stable_id()
        } else {
            let (_, (shell, breadcrumb, status)) = cx.mount_view_root(document, move || {
                let refs = views::Refs::new();
                with_refs(
                    views::shell(ui, refs),
                    (refs.shell, refs.breadcrumb, refs.status),
                )
            })?;
            self.surface = Some(Surface { shell, breadcrumb });
            status.stable_id()
        };
        self.hosts
            .insert(id, NoticeHost::mount(cx, document, status, NOTICE_LAYER)?);
        self.notices
            .set_visible(self.hosts.keys().copied().collect(), None);
        for (action, _, _, message) in shortcuts() {
            if mini {
                // 小窗里只有搜索和记一笔。
                let tab = match message {
                    Msg::ToggleSearch => MiniTab::Search,
                    Msg::ToggleNote => MiniTab::Note,
                    _ => continue,
                };
                cx.bind_action_handler(action, move |_| {
                    ui.mini_tab.set(tab);
                    Ok(())
                })?;
                continue;
            }
            let context = context.clone();
            cx.bind_action_handler(action, move |_| {
                context.dispatch(message.clone());
                Ok(())
            })?;
        }
        Ok(())
    }

    fn window_closed(&mut self, id: WindowId) {
        self.hosts.remove(&id);
        if self.mini == Some(id) {
            self.mini = None;
            self.at = WindowId::PRIMARY;
            self.notices.set_visible(vec![WindowId::PRIMARY], None);
        }
    }

    fn update(
        &mut self,
        message: Msg,
        windows: &mut HashMap<WindowId, ApplicationWindow>,
        context: &Context,
    ) -> RuntimeProgramUpdate {
        let (id, message) = match message {
            Msg::At(id, message) if windows.contains_key(&id) => (id, *message),
            Msg::At(_, message) => (WindowId::PRIMARY, *message),
            message => (context.window_id(), message),
        };
        let mut update = RuntimeProgramUpdate::default();
        let id = if self.mini == Some(id) && matches!(message, Msg::Choose(_)) {
            // 小窗里选中的对象在主窗口打开。
            update = RuntimeProgramUpdate::present(WindowId::PRIMARY);
            WindowId::PRIMARY
        } else {
            id
        };
        if let Some(window) = windows.get_mut(&id) {
            self.at = id;
            self.handle(message, window.document.context_mut(), context, &mut update);
        }
        self.sync(windows, context);
        update.merge(self.redraw(id))
    }

    fn input_event(
        &mut self,
        id: WindowId,
        input: RoutedInput<'_>,
        windows: &mut HashMap<WindowId, ApplicationWindow>,
        context: &Context,
    ) -> Result<RuntimeProgramUpdate, FrameworkError> {
        self.at = id;
        let Some(window) = windows.get_mut(&id) else {
            return Ok(RuntimeProgramUpdate::default());
        };
        let document = window.document.document();
        let cx = window.document.context_mut();
        self.ui.entering.set_if_changed(false);
        if let InputPayload::Key(key) = &input.event.payload {
            self.save_blocked = false;
            if self.save_at.is_some() {
                self.save_at = Some(Instant::now() + AUTOSAVE);
            }
            let escape = key.is_pressed() && key.logical.0.as_ref() == "Escape";
            if escape && !input.disposition.handled && !self.in_mini() {
                if self.ui.writing.with_untracked(Option::is_some) {
                    self.abandon(cx, document)?;
                    return Ok(self.redraw(id));
                }
                if self.ui.area.get_untracked() == Area::Audit && self.ui.keeping.get_untracked() {
                    self.ui.keeping.set(false);
                    return Ok(self.redraw(id));
                }
                if self.ui.batch.with_untracked(Option::is_some) {
                    self.ui.batch.set(None);
                    return Ok(self.redraw(id));
                }
                if !self.ui.picked.with_untracked(Vec::is_empty) {
                    self.ui.clear_picked();
                    return Ok(self.redraw(id));
                }
            }
        }
        if let Some(key) = self.ui.editor_key.get_untracked() {
            self.ui.editor_key.set(None);
            let mut update = self.redraw(id);
            if let Err(error) = self.editor_key(key, cx, document, context, &mut update) {
                self.notify(error, ToastTone::Danger);
            }
            return Ok(update);
        }
        let keys = cx.document_key_context(document, KeyContext::new(["ameya"]));
        let matched = match &input.event.payload {
            // 打开的对话框会拦下全部按键，这里让同一快捷键仍能关掉它。
            InputPayload::Key(key) if self.overlaid() => cx.dispatch_keymap_key(
                &self.keymap,
                &mut self.keymap_state,
                &self.registry,
                key,
                &keys,
            ),
            _ => cx.dispatch_routed_key(
                &self.keymap,
                &mut self.keymap_state,
                &self.registry,
                input.event,
                input.disposition,
                &keys,
            ),
        };
        Ok(if matched.is_ok_and(|matched| matched.consumed()) {
            self.redraw(id)
        } else if self.mini.is_some() {
            RuntimeProgramUpdate::redraw_all()
        } else {
            RuntimeProgramUpdate::default()
        })
    }

    fn window_event(&mut self, event: &WindowEvent, context: &Context) -> RuntimeProgramUpdate {
        match event {
            WindowEvent::AppearanceChanged { appearance, .. } => {
                self.system_dark = *appearance == SystemAppearance::Dark;
                return RuntimeProgramUpdate::redraw_all();
            }
            WindowEvent::FileDialogCompleted { result, .. } => {
                if let Some(error) = &result.error {
                    self.notify(format!("无法打开文件对话框：{error:?}"), ToastTone::Danger);
                    return RuntimeProgramUpdate::redraw_all();
                }
                if let Some(message) = dialog_message(result.id, &result.paths) {
                    context.dispatch(message);
                }
            }
            WindowEvent::FileDialogRejected { .. } => {
                self.notify("已有一个文件对话框打开", ToastTone::Warning);
                return RuntimeProgramUpdate::redraw_all();
            }
            _ => {}
        }
        RuntimeProgramUpdate::default()
    }

    fn close_requested(
        &mut self,
        id: WindowId,
        _: &mut HashMap<WindowId, ApplicationWindow>,
        context: &Context,
    ) -> RuntimeProgramUpdate {
        let commands = if id != WindowId::PRIMARY {
            vec![WindowCommand::Close(id)]
        } else if self.ui.dirty() || !self.ui.note.get_untracked().is_blank() {
            context.dispatch(Msg::CloseWindow);
            return RuntimeProgramUpdate::default();
        } else {
            self.close_all()
        };
        RuntimeProgramUpdate {
            window_commands: commands,
            ..RuntimeProgramUpdate::default()
        }
    }

    fn theme(&self) -> Arc<CompiledTheme> {
        crate::theme::theme(self.appearance())
    }

    fn next_wakeup(&self) -> Option<Instant> {
        [self.poll_at, self.save_at, self.reveal_at]
            .into_iter()
            .flatten()
            .min()
    }

    fn wake(
        &mut self,
        now: Instant,
        windows: &mut HashMap<WindowId, ApplicationWindow>,
        context: &Context,
    ) -> RuntimeProgramUpdate {
        if self.reveal_at.is_some_and(|at| at <= now) {
            self.reveal_at = None;
            if let Err(error) = self.reveal(windows) {
                self.notify(format!("界面更新失败：{error}"), ToastTone::Danger);
            }
            return RuntimeProgramUpdate::redraw_all();
        }
        if self.poll_at.is_some_and(|at| at <= now) {
            self.poll_at = None;
            context.dispatch(Msg::JobsChanged);
        }
        if self.save_at.is_some_and(|at| at <= now) {
            // 原因写在名称下方，不重复弹通知。
            let _ = self.autosave();
            return RuntimeProgramUpdate::redraw_all();
        }
        RuntimeProgramUpdate::default()
    }

    fn prepare(&mut self, window: &mut ApplicationWindow, context: &Context) {
        if self.save_at.is_none() && self.autosaves() {
            self.save_at = Some(Instant::now() + AUTOSAVE);
        }
        let unseen = !self.ui.unseen.with_untracked(Vec::is_empty) || self.mention_unplaced();
        if self.reveal_at.is_none() && unseen {
            self.reveal_at = Some(Instant::now() + LAYOUT);
        }
        self.sync_window(window.document.context_mut(), context);
    }
}

fn focus(node: NodeRef, cx: &mut AppContext) -> Result<(), FrameworkError> {
    if let Some(id) = node.get_untracked() {
        if let Some(document) = cx.world().document_of(id) {
            cx.focus_node(document, id)?;
        }
    }
    Ok(())
}

fn newly_finished(old: &[AiJob], new: &[AiJob]) -> Vec<AiJob> {
    new.iter()
        .filter(|job| !job.is_active() && job.status != "cancelled")
        .filter(|job| old.iter().any(|seen| seen.id == job.id && seen.is_active()))
        .cloned()
        .collect()
}

fn dialog_message(id: u64, paths: &[PathBuf]) -> Option<Msg> {
    let path = paths.first()?.clone();
    Some(match id {
        DIALOG_EXPORT => Msg::ExportTo(path),
        DIALOG_DOCUMENTS => Msg::ImportSettings(ImportSource::Files(paths.to_vec())),
        DIALOG_CHAPTERS => Msg::SaveChapter(Some(ImportSource::Files(paths.to_vec()))),
        _ => Msg::ImportFrom(path),
    })
}

fn archive_filter() -> FileFilter {
    FileFilter::new("Ameya 项目归档", ["json"])
}

fn file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if stem.is_empty() {
        "项目".into()
    } else {
        stem
    }
}

fn shortcuts() -> Vec<(&'static str, &'static str, &'static str, Msg)> {
    vec![
        ("search.toggle", "搜索与命令", "k", Msg::ToggleSearch),
        ("note.toggle", "记一笔", "n", Msg::ToggleNote),
        ("editor.save", "保存", "s", Msg::Save),
        ("sidebar.toggle", "切换侧栏", "b", Msg::ToggleSidebar),
        ("go.audit", "检查", "1", Msg::Go(Area::Audit)),
        ("go.timeline", "时间线", "2", Msg::Go(Area::Timeline)),
        ("go.graph", "图谱", "3", Msg::Go(Area::Graph)),
        ("go.assistant", "助手", "4", Msg::Go(Area::Assistant)),
    ]
}

fn registry() -> ActionRegistry {
    let mut registry = ActionRegistry::new();
    for (action, label, ..) in shortcuts() {
        registry
            .register(ActionDescriptor::labeled(action, label))
            .expect("快捷键动作 id 唯一");
    }
    registry
}

fn keymap() -> Keymap {
    Keymap::new(shortcuts().into_iter().map(|(action, _, key, _)| {
        let binding = KeyBinding::new(action, CapturedStroke::new(key, KeyModifiers::primary()));
        if ["search.toggle", "note.toggle"].contains(&action) {
            binding
        } else {
            binding.when(ContextPredicate::always().none_of([CONTEXT_MODAL]))
        }
    }))
}
