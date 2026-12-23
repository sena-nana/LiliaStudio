use std::sync::Arc;

use ameya_core::{ai::settings::AiProviderKind, studio::ThemePreference};
use nana_ui::{
    css,
    runtime::{
        view::{
            callout, column, computed, dynamic, each, group_row_on_line, list_item, row, segmented,
            segmented_option, settings_group, settings_row, status_badge, switch, when, widget,
            AnyView, IntoView, SettingsRowElExt, StorePath,
        },
        Activate, Icons, LengthSpec, SettingsGroup, StatusTone, TextInput,
    },
};

use super::{
    action, area_field, field, is, line_field, muted, page_header, primary, quiet, scroll, split,
    switcher, tab, time, Msg,
};
use crate::{
    app::Context,
    forms::{
        ProviderForm, ProviderFormStoreFields, ProvidersFormStoreFields, TemplateFormStoreFields,
    },
    ui::{entity_key, send, Kind, ProviderCheck, SettingsPage, Ui},
};

pub fn page(ui: Ui, context: Context) -> impl IntoView {
    let tabs = SettingsPage::ALL.map(|page| {
        let icon = match page {
            SettingsPage::Providers => Icons::Bot,
            SettingsPage::Prompts => Icons::File,
            SettingsPage::Index => Icons::Search,
            SettingsPage::Data => Icons::Folder,
            SettingsPage::Appearance => Icons::Appearance,
        };
        tab(page, icon, page.label())
    });
    column().css(css! { width: 100%; height: 100%; }).children((
        page_header(
            "设置",
            switcher("设置分类", tabs, ui.settings_page, move |page| {
                context.dispatch(Msg::OpenSettings(page));
            }),
        ),
        dynamic(ui.settings_page, move |page| match page {
            SettingsPage::Prompts => prompts(ui).into_any(),
            SettingsPage::Providers => content(providers(ui)),
            SettingsPage::Index => content(index(ui)),
            SettingsPage::Data => content(data(ui)),
            SettingsPage::Appearance => content(appearance(ui)),
        })
        .grow(),
    ))
}

fn content(children: impl IntoView) -> AnyView {
    scroll(
        column()
            .css(css! { gap: theme(space-page-tight); padding: theme(space-page-tight) theme(space-page) 32px theme(space-page); width: 100%; max-width: 760px; })
            .children(children),
    )
    .into_any()
}

// ---- AI 服务 ----

fn providers(ui: Ui) -> impl IntoView {
    column().css(css! { gap: theme(space-page-tight); width: 100%; }).children((
        muted("提问和推演时，检索到的资料片段会发送给所选服务。密钥保存在系统凭据中，不写入项目数据。"),
        provider(ui, AiProviderKind::OpenAiCompatible, ui.providers.open_ai()),
        provider(ui, AiProviderKind::ClaudeCli, ui.providers.claude()),
        provider(ui, AiProviderKind::CodexCli, ui.providers.codex()),
    ))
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
        let key = text_input_secure(form.api_key(), move || {
            form.key_preview().get().map_or_else(
                || "粘贴 API 密钥".into(),
                |key| format!("已保存 {key}，留空则不修改").into(),
            )
        });
        column()
            .css(css! { gap: theme(space-xl); width: 100%; })
            .children((
                line_field("接口地址", "https://api.openai.com/v1", form.base_url()),
                field(
                    "API 密钥",
                    row()
                        .css(css! { gap: theme(space-md); width: 100%; align-items: center; })
                        .children((
                            key,
                            quiet("清除", Msg::ClearProviderKey(kind))
                                .visible(move || form.key_preview().with(Option::is_some)),
                        )),
                ),
                super::pair(
                    line_field("对话模型", "模型名称", form.chat_model()),
                    line_field("向量模型", "用于语义检索，可选", form.embedding_model()),
                ),
            ))
            .into_any()
    } else {
        column()
            .css(css! { gap: theme(space-xl); width: 100%; })
            .children(
                line_field("命令", "留空使用默认命令", form.command_template())
                    .hint("默认以只读方式运行，问题经标准输入传入。命令行工具需要先在本机登录。"),
            )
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

    settings_group(
        Some(kind.label().to_string()),
        vec![
            group_row_on_line(settings_row("启用").control(switch("").model(form.enabled()))),
            group_row_on_line(
                column()
                    .css(css! { gap: theme(space-xl); width: 100%; padding: theme(space-xxl) 0; })
                    .children((
                        fields,
                        result,
                        row()
                            .css(css! { gap: theme(space-md); justify-content: flex-end; width: 100%; })
                            .children((
                                action("测试连接", Msg::TestProvider(kind)).disabled(move || {
                                    changed.get()
                                        || !form.enabled().get()
                                        || check.get() == Some(ProviderCheck::Running)
                                }),
                                primary("保存", Msg::SaveProvider(kind))
                                    .disabled(move || !changed.get()),
                            )),
                    )),
            ),
        ],
    )
}

fn text_input_secure(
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
            list_item(item.name.clone())
                .note(item.purpose.clone())
                .detail(if item.built_in { "内置" } else { "" })
                .selected(move || form.id().with(|open| open.as_ref() == Some(&id)))
                .on_cx(send::<_, Activate>(Msg::SelectTemplate(item.id)))
        },
    )
    .gap(2);
    let editing = computed(move || {
        form.id().with(Option::is_some) || form.name().with(|name| !name.is_empty())
    });
    split(
            column()
                .css(css! {
                    width: 300px; flex-shrink: 0; height: 100%; padding: theme(space-xl) theme(space-md); gap: theme(space-md);
                })
                .children((
                    row().css(css! { gap: theme(space-md); padding: 0 theme(space-md); }).children((
                        action("新建模板", Msg::NewTemplate),
                        quiet("恢复内置", Msg::ResetTemplates),
                    )),
                    scroll(list),
                )),
            (
                when(
                    move || !editing.get(),
                    || {
                        super::centered(muted(
                            "选择一个模板查看内容。在助手里提问时可以选用这些模板。",
                        ))
                    },
                ),
                when(move || editing.get(), move || template_editor(ui)).grow(),
            ),
    )
}

fn template_editor(ui: Ui) -> impl IntoView {
    let form = ui.template;
    let saved = move || form.id().with(Option::is_some);
    scroll(
        column()
            .css(css! { gap: theme(space-xxl); padding: theme(space-xxxl) theme(space-page) theme(space-page) theme(space-page); width: 100%; max-width: 760px; })
            .children((
                line_field("名称", "模板名称", form.name()),
                line_field("用途", "什么时候用它", form.purpose()),
                area_field("内容", "用 {{question}} 和 {{project_context}} 引用问题与资料", 260.0, form.template())
                    .hint("可用变量：{{question}} 问题，{{project_context}} 检索到的资料，{{target_entity}} 选中的对象，{{scenario}} 推演情境，{{constraints}} 推演约束"),
                row()
                    .css(css! { gap: theme(space-md); width: 100%; justify-content: flex-end; })
                    .children((
                        quiet("删除", Msg::DeleteTemplate)
                            .visible(move || saved() && !form.built_in().get()),
                        action("复制", Msg::CopyTemplate).visible(saved),
                        primary("保存", Msg::SaveTemplate),
                    )),
            )),
    )
}

// ---- 向量索引 ----

fn index(ui: Ui) -> impl IntoView {
    dynamic(ui.index, |status| match status {
        None => muted("先选择一个项目。").into_any(),
        Some(Err(error)) => {
            callout(Icons::AlertTriangle, StatusTone::Danger, error.clone()).into_any()
        }
        Some(Ok(status)) => {
            let ready = status.missing_embedding_count == 0
                && status.stale_embedding_count == 0
                && status.chunk_count > 0;
            let value = |label: &'static str, value: String| {
                group_row_on_line(settings_row(label).control(muted(value)))
            };
            let model = if status.model.is_empty() {
                "未设置"
            } else {
                &status.model
            };
            column()
                .css(css! { gap: theme(space-xxxl); width: 100%; })
                .children((
                    muted("索引让搜索和助手按含义查找资料。没有索引时仍可按关键词检索。"),
                    settings_group(
                        None,
                        vec![
                            group_row_on_line(settings_row("状态").control(
                                status_badge(Arc::<str>::from(status.message.as_str())).tone(
                                    if ready {
                                        StatusTone::Success
                                    } else {
                                        StatusTone::Warning
                                    },
                                ),
                            )),
                            value("向量模型", model.to_string()),
                            value(
                                "已索引片段",
                                format!("{} / {}", status.embedding_count, status.chunk_count),
                            ),
                            value(
                                "需要更新",
                                (status.missing_embedding_count + status.stale_embedding_count)
                                    .to_string(),
                            ),
                        ],
                    ),
                    row()
                        .css(css! { gap: theme(space-md); })
                        .children(primary("更新索引", Msg::RebuildIndex).disabled(!ready)),
                ))
                .into_any()
        }
    })
}

// ---- 数据 ----

fn data(ui: Ui) -> impl IntoView {
    column()
        .css(css! { gap: theme(space-page-tight); width: 100%; })
        .children((
            settings_group(
                Some("备份".into()),
                vec![
                    group_row_on_line(
                        settings_row("导出当前项目")
                            .hint(Some(Arc::from("保存为包含全部资料与关系的归档文件")))
                            .control(
                                action("导出…", Msg::Export)
                                    .disabled(move || ui.project_id.with(Option::is_none)),
                            ),
                    ),
                    group_row_on_line(
                        settings_row("导入项目")
                            .hint(Some(Arc::from("归档会作为新项目导入，不会覆盖现有项目")))
                            .control(action("导入…", Msg::Import)),
                    ),
                ],
            ),
            restorable_group(
                "回收站",
                "当前项目没有删除的对象。",
                move || ui.deleted.with(Vec::is_empty),
                each(
                    ui.deleted,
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
            restorable_group(
                "已归档项目",
                "没有归档的项目。",
                move || ui.archived_projects.with(Vec::is_empty),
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
            dynamic(ui.diagnostics, |diagnostics| {
                diagnostics.as_ref().map(|diagnostics| {
                    let value = |label: &'static str, value: String| {
                        group_row_on_line(settings_row(label).control(muted(value)))
                    };
                    settings_group(
                        Some("本地数据".into()),
                        vec![
                            value("位置", diagnostics.data_dir.clone()),
                            value(
                                "数据库大小",
                                format!(
                                    "{:.1} MB",
                                    diagnostics.database_bytes as f64 / 1_048_576.0
                                ),
                            ),
                            value("结构版本", diagnostics.schema_version.to_string()),
                            value("应用版本", env!("CARGO_PKG_VERSION").to_string()),
                        ],
                    )
                })
            }),
        ))
}

fn restorable(title: String, note: String, message: Msg) -> impl IntoView {
    settings_row(Arc::<str>::from(title))
        .hint((!note.is_empty()).then(|| Arc::from(note)))
        .divided(true)
        .control(action("恢复", message))
}

fn restorable_group(
    title: &'static str,
    empty_text: &'static str,
    empty: impl Fn() -> bool + Send + 'static,
    rows: impl IntoView,
) -> impl IntoView {
    settings_group(
        Some(title.into()),
        vec![group_row_on_line(widget(SettingsGroup::new()).children((
            when(empty, move || settings_row(empty_text)),
            rows,
        )))],
    )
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
    settings_group(
        None,
        vec![group_row_on_line(settings_row("主题").control(
            segmented().label(Some(Arc::from("主题"))).children((
                option("跟随系统", ThemePreference::System),
                option("浅色", ThemePreference::Light),
                option("深色", ThemePreference::Dark),
            )),
        ))],
    )
}
