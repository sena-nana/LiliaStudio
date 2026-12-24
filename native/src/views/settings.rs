//! 设置：目录在侧栏，每页一列分组；模板在右侧面板里编辑。

use std::sync::Arc;

use ameya_core::{ai::settings::AiProviderKind, studio::ThemePreference};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            callout, column, computed, dynamic, each, row, segmented, segmented_option,
            settings_row, status_badge, switch, when, widget, AnyView, IntoView, SettingsPageElExt,
            SettingsRowElExt, StorePath,
        },
        Activate, Icons, LengthSpec, StatusTone, TextInput,
    },
    settings::{SettingsModel, SettingsState, SettingsTab},
    shell::{HintPlacement, SettingsPage as Frame},
    theme::space,
    ButtonKind,
};

use super::{
    action, buttons, captioned, fact, group, is, line_input, list_row, muted, passage, primary,
    property, quiet, row_action, scroll, text_property, time, Msg,
};
use crate::{
    forms::{
        ProviderForm, ProviderFormStoreFields, ProvidersFormStoreFields, TemplateFormStoreFields,
    },
    ui::{entity_key, send, Kind, ProviderCheck, SettingsPage, Ui},
};

/// 侧栏目录和页面共用的分区。
pub fn model() -> SettingsModel {
    SettingsModel::new(
        SettingsPage::Appearance.slug(),
        SettingsPage::ALL.map(|page| {
            let (icon, group) = match page {
                SettingsPage::Appearance => (tabler::PALETTE, "常规"),
                SettingsPage::Providers => (tabler::CPU, "AI"),
                SettingsPage::Prompts => (tabler::TEMPLATE, "AI"),
                SettingsPage::Index => (tabler::SEARCH, "AI"),
                SettingsPage::Data => (tabler::DATABASE, "项目"),
            };
            SettingsTab::new(page.slug(), page.label())
                .icon(icon)
                .group(group)
        }),
    )
    .expect("设置分区 id 唯一")
}

pub fn state(page: SettingsPage) -> SettingsState {
    let model = model();
    let mut state = SettingsState::new(&model);
    state.select(&model, &page.slug().into());
    state
}

pub fn page(ui: Ui) -> impl IntoView {
    let page = ui.settings_page;
    widget(Frame::new(model(), state(page.get_untracked())).content_max_width(808.0))
        .bind(move |frame| frame.state = state(page.get()))
        .content(dynamic(page, move |page| {
            column()
                .css(css! { gap: theme(space-page-tight); width: 100%; })
                .children(match page {
                    SettingsPage::Prompts => prompts(ui).into_any(),
                    SettingsPage::Providers => providers(ui).into_any(),
                    SettingsPage::Index => index(ui).into_any(),
                    SettingsPage::Data => data(ui).into_any(),
                    SettingsPage::Appearance => appearance(ui).into_any(),
                })
        }))
}

/// 一页开头的说明，和分组文字对齐。
fn intro(text: &'static str) -> impl IntoView {
    muted(text).css(css! { padding: 0 theme(space-xl); })
}

// ---- AI 服务 ----

fn providers(ui: Ui) -> impl IntoView {
    (
        intro("提问和推演时，检索到的资料片段会发送给所选服务。密钥保存在系统凭据中，不写入项目数据。"),
        provider(ui, AiProviderKind::OpenAiCompatible, ui.providers.open_ai()),
        provider(ui, AiProviderKind::ClaudeCli, ui.providers.claude()),
        provider(ui, AiProviderKind::CodexCli, ui.providers.codex()),
    )
}

fn provider(
    ui: Ui,
    kind: AiProviderKind,
    form: impl StorePath<Value = ProviderForm>,
) -> impl IntoView {
    let changed = computed(move || {
        form.with(|form| ui.saved_providers.with(|saved| saved.get(kind) != form))
    });
    let fields = if kind == AiProviderKind::OpenAiCompatible {
        let key = secure_input(form.api_key(), move || {
            form.key_preview().get().map_or_else(
                || "粘贴 API 密钥".into(),
                |key| format!("已保存 {key}，留空则不修改").into(),
            )
        });
        (
            text_property("接口地址", "https://api.openai.com/v1", form.base_url()),
            property(
                "API 密钥",
                row()
                    .css(css! { gap: theme(space-xs); width: 100%; align-items: center; })
                    .children((
                        column()
                            .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                            .children(key),
                        quiet("清除", Msg::ClearProviderKey(kind))
                            .visible(move || form.key_preview().with(Option::is_some)),
                    )),
            ),
            text_property("对话模型", "模型名称", form.chat_model()),
            text_property("嵌入模型", "用于语义检索，可选", form.embedding_model()),
        )
            .into_any()
    } else {
        property(
            "命令",
            line_input("命令", "留空使用默认命令", form.command_template()),
        )
        .hint(Some(Arc::from(
            "默认以只读方式运行，问题经标准输入传入。命令行工具需要先在本机登录。",
        )))
        .hint_placement(|| Some(HintPlacement::Help))
        .into_any()
    };
    let check = computed(move || {
        ui.provider_checks.with(|checks| {
            checks
                .iter()
                .find(|(checked, _)| *checked == kind)
                .map(|(_, check)| check.clone())
        })
    });
    let result = dynamic(check, |check: &Option<ProviderCheck>| match check {
        None => ().into_any(),
        Some(ProviderCheck::Running) => muted("正在测试连接…").into_any(),
        Some(ProviderCheck::Done(Ok(message))) => {
            callout(Icons::ShieldCheck, StatusTone::Success, message.clone()).into_any()
        }
        Some(ProviderCheck::Done(Err(message))) => {
            callout(Icons::AlertTriangle, StatusTone::Danger, message.clone()).into_any()
        }
    });
    column()
        .css(css! { gap: theme(space-md); width: 100%; })
        .children((
            group(
                kind.label(),
                (),
                (
                    settings_row("启用").control(switch("").model(form.enabled())),
                    fields,
                ),
            ),
            result,
            buttons().children((
                action("测试连接", Msg::TestProvider(kind)).disabled(move || {
                    changed.get()
                        || !form.enabled().get()
                        || check.get() == Some(ProviderCheck::Running)
                }),
                primary("保存", Msg::SaveProvider(kind)).disabled(move || !changed.get()),
            )),
        ))
}

fn secure_input(
    value: impl nana_ui::runtime::view::Writable<String>,
    placeholder: impl Fn() -> Arc<str> + Send + 'static,
) -> impl IntoView {
    widget(TextInput::new("").secure(true))
        .label(Some(Arc::from("API 密钥")))
        .placeholder(placeholder)
        .model(value)
        .width(Some(LengthSpec::Fill))
}

// ---- 提示词模板 ----

fn prompts(ui: Ui) -> impl IntoView {
    let form = ui.template;
    let list = each(
        ui.templates,
        |item| (item.id.clone(), item.updated_at.clone(), item.name.clone()),
        move |item| {
            let id = item.id.clone();
            list_row(item.name.clone())
                .note(item.purpose.clone())
                .detail(if item.built_in { "内置" } else { "" })
                .selected(move || form.id().with(|open| open.as_ref() == Some(&id)))
                .on_cx(send::<_, Activate>(Msg::SelectTemplate(item.id)))
        },
    )
    .gap(space::XXS);
    (
        intro("模板决定资料和问题怎样交给 AI。提问时在输入区选用。"),
        captioned(
            move || format!("模板 {}", ui.templates.with(Vec::len)),
            row_action("恢复内置", Msg::ResetTemplates).kind(ButtonKind::Ghost),
            column()
                .css(css! { gap: theme(space-sm); width: 100%; })
                .children((
                    list,
                    action("新建模板", Msg::NewTemplate).css(css! { width: 100%; }),
                )),
        ),
    )
}

/// 右侧面板里的模板编辑器，操作固定在底部。
pub fn template_editor(ui: Ui) -> impl IntoView {
    let form = ui.template;
    let saved = move || form.id().with(Option::is_some);
    column().css(css! { width: 100%; height: 100%; }).children((
        scroll(
            column()
                .css(css! { gap: theme(space-xl); padding: theme(space-xs) theme(space-xxxl) theme(space-xxxl) theme(space-xxxl); width: 100%; })
                .children((
                    captioned("名称", (), line_input("名称", "模板名称", form.name())),
                    captioned("用途", (), line_input("用途", "什么时候用它", form.purpose())),
                    passage(
                        "内容",
                        "用 {{question}} 和 {{project_context}} 引用问题与资料",
                        12,
                        form.template(),
                    ),
                    group(
                        "可用变量",
                        (),
                        [
                            ("{{question}}", "问题"),
                            ("{{project_context}}", "检索到的资料"),
                            ("{{target_entity}}", "选中的对象"),
                            ("{{scenario}}", "推演情境"),
                            ("{{constraints}}", "推演约束"),
                        ]
                        .map(|(name, meaning)| fact(name, meaning.into()))
                        .into_iter()
                        .collect::<Vec<_>>(),
                    ),
                )),
        ),
        buttons()
            .css(css! { flex-shrink: 0; padding: theme(space-xl) theme(space-xxxl); })
            .children((
                quiet("删除", Msg::DeleteTemplate)
                    .visible(move || saved() && !form.built_in().get()),
                action("复制", Msg::CopyTemplate).visible(saved),
                primary("保存", Msg::SaveTemplate)
                    .disabled(move || saved() && !ui.template_dirty()),
            )),
    ))
}

// ---- 向量索引 ----

fn index(ui: Ui) -> impl IntoView {
    dynamic(ui.index, |status| -> AnyView {
        let status = match status {
            None => return intro("先选择一个项目。").into_any(),
            Some(Err(error)) => {
                return callout(Icons::AlertTriangle, StatusTone::Danger, error.clone()).into_any()
            }
            Some(Ok(status)) => status,
        };
        let outdated = status.missing_embedding_count + status.stale_embedding_count;
        let ready = outdated == 0 && status.chunk_count > 0;
        let unconfigured = status.model.is_empty();
        let (label, tone) = if unconfigured {
            ("未启用", StatusTone::Neutral)
        } else if ready {
            ("可用", StatusTone::Success)
        } else {
            ("需要更新", StatusTone::Warning)
        };
        let model = if unconfigured {
            "未设置"
        } else {
            &status.model
        };
        let reason = (!status.message.is_empty()).then(|| Arc::<str>::from(&*status.message));
        column()
            .css(css! { gap: theme(space-page-tight); width: 100%; })
            .children((
                intro("索引让搜索和助手按含义查找资料。没有索引时仍可按关键词检索。"),
                column()
                    .css(css! { gap: theme(space-md); width: 100%; })
                    .children((
                        group(
                            "当前项目",
                            (),
                            (
                                settings_row("状态")
                                    .hint(reason)
                                    .control(status_badge(label).tone(tone)),
                                fact("嵌入模型", model.to_string()),
                                fact(
                                    "已索引片段",
                                    format!("{} / {}", status.embedding_count, status.chunk_count),
                                ),
                                fact("待更新片段", outdated.to_string()),
                            ),
                        ),
                        buttons().children(
                            primary("更新索引", Msg::RebuildIndex).disabled(unconfigured),
                        ),
                    )),
            ))
            .into_any()
    })
}

// ---- 数据 ----

fn data(ui: Ui) -> impl IntoView {
    (
        group(
            "备份",
            (),
            (
                settings_row("导出当前项目")
                    .hint(Some(Arc::from("保存为包含全部资料与关系的归档文件")))
                    .control(
                        row_action("导出…", Msg::Export)
                            .disabled(move || ui.project_id.with(Option::is_none)),
                    ),
                settings_row("导入项目")
                    .hint(Some(Arc::from("归档会作为新项目导入，不会覆盖现有项目")))
                    .control(row_action("导入…", Msg::Import)),
            ),
        ),
        when(
            move || !ui.backups.with(Vec::is_empty),
            move || {
                group(
                    "自动备份",
                    muted("每天首次打开时备份，保留 7 天"),
                    each(ui.backups, Clone::clone, |backup| {
                        let title = if backup.before_restore {
                            "上次恢复之前的资料".into()
                        } else {
                            backup.name.clone()
                        };
                        restorable(title, String::new(), Msg::RestoreBackup(backup.name))
                    }),
                )
            },
        ),
        group(
            "回收站",
            (),
            (
                when(
                    move || ui.library.with(|library| library.deleted.is_empty()),
                    || muted("当前项目没有删除的对象。").css(css! { padding: theme(space-md) 0; }),
                ),
                each(
                    computed(move || ui.library.with(|library| library.deleted.clone())),
                    |item| (entity_key(&item.entity), item.deleted_at.clone()),
                    |item| {
                        let kind = Kind::of(&item.entity).map(Kind::label).unwrap_or_default();
                        restorable(
                            item.title,
                            format!("{kind} · 删除于 {}", time(&item.deleted_at)),
                            Msg::RestoreObject(item.entity),
                        )
                    },
                ),
            ),
        ),
        group(
            "已归档项目",
            (),
            (
                when(
                    move || ui.archived_projects.with(Vec::is_empty),
                    || muted("没有归档的项目。").css(css! { padding: theme(space-md) 0; }),
                ),
                each(
                    ui.archived_projects,
                    |project| (project.id.clone(), project.updated_at.clone()),
                    |project| {
                        restorable(
                            project.name,
                            project.description,
                            Msg::UnarchiveProject(project.id),
                        )
                    },
                ),
            ),
        ),
        dynamic(ui.diagnostics, |diagnostics| {
            diagnostics.as_ref().map(|diagnostics| {
                let size = diagnostics.database_bytes as f64 / 1_048_576.0;
                group(
                    "本地数据",
                    (),
                    (
                        fact("位置", diagnostics.data_dir.clone()),
                        fact("数据库大小", format!("{size:.1} MB")),
                        fact("结构版本", diagnostics.schema_version.to_string()),
                        fact("应用版本", env!("CARGO_PKG_VERSION").to_string()),
                    ),
                )
            })
        }),
    )
}

fn restorable(title: String, note: String, message: Msg) -> impl IntoView {
    settings_row(Arc::<str>::from(title))
        .hint((!note.is_empty()).then(|| Arc::from(note)))
        .control(row_action("恢复", message))
}

// ---- 外观 ----

fn appearance(ui: Ui) -> impl IntoView {
    let option = move |label: &'static str, theme: ThemePreference| {
        segmented_option(label).selected(is(ui.theme, theme)).on_cx(
            move |_, _: &nana_ui::runtime::SegmentedOptionChosen, cx| {
                cx.dispatch_program_all(Msg::SetTheme(theme));
            },
        )
    };
    group(
        "界面",
        (),
        settings_row("主题").control(segmented().label(Some(Arc::from("主题"))).children((
            option("跟随系统", ThemePreference::System),
            option("浅色", ThemePreference::Light),
            option("深色", ThemePreference::Dark),
        ))),
    )
}
