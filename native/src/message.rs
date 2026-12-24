use std::{borrow::Cow, path::PathBuf};

use ameya_core::{
    ai::settings::AiProviderKind,
    domain::{chapter::Resolution, object_ref::ObjectRef, relation::EntityRef},
    services::{
        batch::{BatchChange, BatchUndo},
        history::ObjectEdit,
        proposals::AcceptUndo,
        search::SearchResult,
        timeline::Slot,
    },
    studio::{ImportSource, ThemePreference},
};
use nana_ui::platform::WindowId;

use crate::{
    palette::Target,
    ui::{Area, Panel, SettingsPage, Shelf},
};

#[derive(Debug, Clone)]
pub enum Msg {
    Go(Area),
    ShowShelf(Shelf),
    ToggleSidebar,
    TogglePanel(Panel),
    ClosePanel,

    Open(EntityRef),
    New(Shelf),
    Save,
    /// 焦点离开了一个字段。
    Written(&'static str),
    /// 放弃没能保存的内容。
    Revert,
    AddPassage(&'static str),
    ToggleDetails,
    Delete,
    RestoreObject(EntityRef),
    /// 修改清单里选中的全部对象。
    Batch(BatchChange),
    UndoBatch(BatchUndo),
    /// 在检查页处理一个问题，后一项是要做的修改。
    Resolve(EntityRef, BatchChange),
    /// 添加章节，或者修改已有的一章。
    EditChapter(Option<String>),
    CloseChapterDialog,
    PickChapters,
    /// 修改已有的一章时，正文为空表示不换。
    SaveChapter(Option<ImportSource>),
    SetChapterBody {
        id: String,
        body: String,
    },
    OpenChapter(String),
    CloseChapter,
    PlaceChapter {
        id: String,
        event: Option<String>,
    },
    ArrangeChapter {
        id: String,
        before: Option<String>,
    },
    DeleteChapter(String),
    RestoreChapter(String),
    /// 说明要发送什么，确认后才检查。
    AskCheck(String),
    CheckChapter {
        provider: AiProviderKind,
        chapter: String,
        title: String,
    },
    ShowFinding(String),
    SettleFinding {
        id: String,
        resolution: Resolution,
        reason: String,
    },
    KeepIssue {
        key: String,
        reason: String,
    },
    UnkeepIssue(String),
    RestoreVersion(String),
    RestoreBackup(String),

    /// 用这个对象替换正在输入的 `@名称`。
    InsertMention(EntityRef),
    CreateMention,
    /// 把这一段里已有对象的名称都改为引用。
    LinkNames(&'static str),

    OpenImport,
    CloseImport,
    PickDocuments,
    ImportSettings(ImportSource),
    /// 勾选或取消勾选待确认的内容。
    SelectProposals {
        ids: Vec<String>,
        selected: bool,
    },
    RenameProposal {
        id: String,
        name: String,
    },
    ClassifyProposal(String, Shelf),
    /// 补充到已有对象，或者单独新建。
    MergeProposal(String, Option<EntityRef>),
    DismissProposals(Vec<String>),
    RestoreProposals(Vec<String>),
    AcceptProposals,
    UndoAccept(AcceptUndo),
    /// 说明要发送什么，确认后才识别。
    AskExtract {
        source: String,
        proposals: Vec<String>,
    },
    Extract {
        provider: AiProviderKind,
        source: String,
        proposals: Vec<String>,
    },

    /// 把字段里已有的文字改为引用。
    LinkFields(Vec<ObjectRef>),

    Confirm(bool),

    SelectProject(String),
    CreateSample,
    EditProject {
        create: bool,
    },
    CloseProjectDialog,
    SaveProject,
    ArchiveProject,
    UnarchiveProject(String),

    EditRelation(Option<String>),
    CloseRelation,
    SaveRelation,
    DeleteRelation(String),
    RestoreRelation(String),
    AcceptSuggestion(usize),

    /// 填写一条变化，有编号时修改已有的。
    EditChange(Option<String>),
    CloseChange,
    SaveChange,
    DeleteChange(String),
    UndoEdit(Box<ObjectEdit>),
    /// 调整事件的先后。
    Arrange(String, Slot),

    Ask,
    AskAbout(EntityRef),
    ShowInGraph(EntityRef),
    Simulate,
    RetryJob(String),
    CancelJob(String),
    SelectJob(String),
    JobsChanged,
    SaveAnswer(String),

    OpenSettings(SettingsPage),
    LeaveSettings,
    SaveProvider(AiProviderKind),
    ClearProviderKey(AiProviderKind),
    TestProvider(AiProviderKind),
    ProviderTested(AiProviderKind, Result<String, String>),
    SelectTemplate(String),
    NewTemplate,
    CopyTemplate,
    SaveTemplate,
    DeleteTemplate,
    ResetTemplates,
    RebuildIndex,
    Export,
    ExportTo(PathBuf),
    Import,
    ImportFrom(PathBuf),
    SetTheme(ThemePreference),

    ToggleSearch,
    /// 输入变了，补上按意思找到的结果。
    Search(String),
    FocusSearch,
    Choose(Target),
    SemanticResults {
        query: String,
        results: Result<Vec<SearchResult>, String>,
    },

    ToggleNote,
    /// 写入正在记的内容，补充到已有对象或者新建。
    Jot(Option<EntityRef>),
    DropNote,
    UndoNote(AcceptUndo),
    OpenMini,
    MiniOpened(Result<(), String>),
    /// 提示里的操作，在提示所在的窗口里执行。
    At(WindowId, Box<Msg>),

    CloseWindow,
}

impl Msg {
    /// 会替换当前编辑内容的操作，执行前先保存。
    pub fn leaves_editor(&self) -> bool {
        matches!(
            self,
            Self::ShowShelf(_)
                | Self::Open(_)
                | Self::New(_)
                | Self::SelectProject(_)
                | Self::CreateSample
                | Self::ArchiveProject
                | Self::UnarchiveProject(_)
                | Self::ImportFrom(_)
                | Self::SaveAnswer(_)
                | Self::LinkFields(_)
                | Self::UndoBatch(_)
                | Self::ImportSettings(_)
                | Self::AcceptProposals
                | Self::UndoAccept(_)
                | Self::Jot(_)
                | Self::UndoNote(_)
                | Self::Resolve(..)
                | Self::SettleFinding { .. }
                | Self::RestoreVersion(_)
                | Self::RestoreBackup(_)
                | Self::CloseWindow
        )
    }

    /// 会换掉当前项目的操作，执行前先把记到一半的内容存进原来的项目。
    pub fn leaves_project(&self) -> bool {
        matches!(
            self,
            Self::SelectProject(_)
                | Self::CreateSample
                | Self::ArchiveProject
                | Self::UnarchiveProject(_)
                | Self::ImportFrom(_)
                | Self::RestoreBackup(_)
                | Self::CloseWindow
        )
    }

    /// 执行后无法撤销的操作，需要二次确认。
    pub fn confirmation(&self) -> Option<Confirmation> {
        let (title, detail, action) = match self {
            Self::DeleteTemplate => ("删除模板", "自定义模板删除后无法恢复。", "删除"),
            Self::ResetTemplates => (
                "恢复内置模板",
                "内置模板会恢复为出厂内容，自定义模板不受影响。",
                "恢复",
            ),
            Self::ClearProviderKey(_) => (
                "清除密钥",
                "密钥会从系统凭据中删除，需要重新填写才能使用。",
                "清除",
            ),
            Self::RestoreBackup(_) => (
                "用备份替换现在的资料",
                "全部项目会回到备份时的内容。现在的资料会另存一份，仍可以恢复回来。",
                "恢复备份",
            ),
            _ => return None,
        };
        Some(Confirmation {
            title,
            detail: detail.into(),
            action,
            danger: true,
        })
    }

    /// 会换掉右侧正在编辑的模板的操作。
    pub fn leaves_template(&self) -> bool {
        matches!(
            self,
            Self::ClosePanel | Self::SelectTemplate(_) | Self::NewTemplate | Self::CopyTemplate
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    pub title: &'static str,
    pub detail: Cow<'static, str>,
    pub action: &'static str,
    pub danger: bool,
}

impl Confirmation {
    pub const DISCARD_TEMPLATE: Self = Self {
        title: "放弃模板修改",
        detail: Cow::Borrowed("模板的修改还没有保存，继续后会丢失。"),
        action: "放弃修改",
        danger: true,
    };
}
