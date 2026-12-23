use std::path::PathBuf;

use ameya_core::{
    ai::settings::AiProviderKind,
    domain::{object_ref::ObjectRef, relation::EntityRef},
    services::search::SearchResult,
    studio::ThemePreference,
};
use nana_ui::runtime::CommandPaletteEvent;

use crate::ui::{Area, Kind, Panel, SettingsPage};

#[derive(Debug, Clone)]
pub enum Msg {
    Go(Area),
    ShowKind(Kind),
    ToggleKind(Kind),
    ToggleSidebar,
    TogglePanel(Panel),
    ClosePanel,

    Open(EntityRef),
    New(Kind),
    Save,
    Revert,
    Delete,
    RestoreObject(EntityRef),
    RestoreVersion(String),
    RestoreBackup(String),

    /// 用这个对象替换正文里正在输入的 `@名称`。
    InsertMention(EntityRef),

    /// 把字段里已有的文字改为引用。
    LinkFields(Vec<ObjectRef>),

    /// 离开未保存的编辑时，对话框给出的选择。
    Leave(LeaveChoice),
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

    EditTrait(bool),
    SaveTrait,
    DeleteTrait(String),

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

    TogglePalette,
    Palette(CommandPaletteEvent),
    SemanticResults {
        query: String,
        results: Result<Vec<SearchResult>, String>,
    },

    CloseWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveChoice {
    Save,
    Discard,
    Stay,
}

impl Msg {
    /// 会替换当前编辑内容的操作，有未保存修改时必须先问用户。
    pub fn leaves_editor(&self) -> bool {
        matches!(
            self,
            Self::ShowKind(_)
                | Self::Open(_)
                | Self::New(_)
                | Self::SelectProject(_)
                | Self::CreateSample
                | Self::ArchiveProject
                | Self::UnarchiveProject(_)
                | Self::ImportFrom(_)
                | Self::SaveAnswer(_)
                | Self::LinkFields(_)
                | Self::RestoreVersion(_)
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
            Self::DeleteTrait(_) => ("删除成长记录", "这条特质变化会从角色成长中移除。", "删除"),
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
            detail,
            action,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirmation {
    pub title: &'static str,
    pub detail: &'static str,
    pub action: &'static str,
}

impl Confirmation {
    pub const DISCARD_TEMPLATE: Self = Self {
        title: "放弃模板修改",
        detail: "模板的修改还没有保存，继续后会丢失。",
        action: "放弃修改",
    };
}
