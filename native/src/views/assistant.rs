//! 助手：对话、推演和任务记录；同一套对话也停靠在对象旁边。

use std::sync::Arc;

use ameya_core::{
    ai::settings::AiProviderKind,
    domain::relation::EntityRef,
    services::jobs::{AiJob, JobInput},
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, callout, column, computed, dynamic, each, row, settings_row, signal,
            status_badge, when, widget, AnyView, Computed, IntoView, SettingsRowElExt,
        },
        ActionMenu, Activate, FocusWithinChanged, IconButton, Icons, LengthSpec, NativeMarkdown,
        ScrollAxes, ScrollView, SearchDropdownEvent, SelectOption, SemanticColorRole, StatusTone,
        TextArea, TextSubmitted,
    },
    theme::{space, TypeRole},
    ButtonKind,
};

use super::{
    action, body, buttons, captioned, dock, fact, group, list_row, muted, object_picker,
    page_column, page_title, passage, picker, primary, quiet, raised, row_action, section, time,
    title, Msg, READING_LINE,
};
use crate::{
    theme::typography,
    ui::{job_status, job_type, parse_entity, send, title_of, AssistantTab, SettingsPage, Ui},
};

pub fn page(ui: Ui) -> impl IntoView {
    dynamic(ui.assistant_tab, move |tab| match tab {
        AssistantTab::Chat => chat(ui, None).into_any(),
        AssistantTab::Simulation => simulation(ui).into_any(),
        AssistantTab::Jobs => jobs(ui).into_any(),
    })
    .grow()
}

/// 停靠在对象旁边的对话，只显示围绕它的问答。
pub fn beside(ui: Ui, entity: EntityRef) -> impl IntoView {
    chat(ui, Some(entity))
}

type JobKey = (String, String, String, bool);

fn job_key(job: &AiJob) -> JobKey {
    (
        job.id.clone(),
        job.status.clone(),
        job.updated_at.clone(),
        job.cancel_requested_at.is_some(),
    )
}

fn providers(ui: Ui) -> Computed<Vec<SelectOption>> {
    computed(move || {
        ui.saved_providers.with(|saved| {
            AiProviderKind::ALL
                .into_iter()
                .filter(|kind| saved.get(*kind).enabled)
                .map(|kind| SelectOption::new(kind.slug(), kind.label()))
                .collect()
        })
    })
}

/// 没有可用服务时说明原因，并带用户去启用。
fn offline(ui: Ui) -> impl IntoView {
    let providers = providers(ui);
    when(
        move || providers.with(Vec::is_empty),
        || {
            callout(
                Icons::About,
                StatusTone::Info,
                "还没有启用 AI 服务，启用前不会发送任何资料。",
            )
            .trailing(action("去设置", Msg::OpenSettings(SettingsPage::Providers)))
        },
    )
}

/// 按创建时间排列某一类任务。
fn of_type(ui: Ui, slug: &'static str, newest_first: bool) -> Computed<Vec<AiJob>> {
    computed(move || {
        let mut jobs: Vec<AiJob> = ui.jobs.with(|jobs| {
            jobs.iter()
                .filter(|job| job.job_type == slug)
                .cloned()
                .collect()
        });
        jobs.sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
        if newest_first {
            jobs.reverse();
        }
        jobs
    })
}

// ---- 对话 ----

fn chat(ui: Ui, about: Option<EntityRef>) -> impl IntoView {
    let all = of_type(ui, "agentChat", false);
    let scoped = about.is_some();
    let turns = computed({
        let about = about.clone();
        move || {
            all.with(|jobs| {
                jobs.iter()
                    .filter(|job| about.is_none() || target(job) == about)
                    .cloned()
                    .collect::<Vec<_>>()
            })
        }
    });
    let prompt = computed(move || {
        about
            .as_ref()
            .and_then(|entity| ui.library.with(|library| title_of(library, entity)))
            .map_or_else(
                || "向项目资料提问".to_string(),
                |name| format!("想了解「{name}」的什么？"),
            )
    });
    column().css(css! { width: 100%; height: 100%; }).children((
        dynamic(move || turns.with(Vec::is_empty), move |empty| {
            if *empty {
                column()
                    .css(css! { width: 100%; height: 100%; align-items: center; justify-content: center; gap: theme(space-md); padding: theme(space-page); })
                    .children((
                        title(move || prompt.get()),
                        muted("助手先检索相关资料，再据此回答并给出引用。"),
                    ))
                    .into_any()
            } else {
                widget(ScrollView::new(ScrollAxes::Vertical).follow_end(true))
                    .css(css! { width: 100%; height: 100%; })
                    .children(
                        column()
                            .css(css! { width: 100%; align-items: center; padding: theme(space-page); })
                            .children(
                                column()
                                    .css(css! { width: 100%; max-width: 760px; })
                                    .children(each(turns, job_key, turn).gap(space::PAGE)),
                            ),
                    )
                    .into_any()
            }
        })
        .grow(),
        composer(ui, scoped),
    ))
}

fn target(job: &AiJob) -> Option<EntityRef> {
    match job.input() {
        Ok(JobInput::AgentChat { target, .. }) => target,
        _ => None,
    }
}

/// 输入卡：上面写问题，下面选范围和服务，右端发送。
fn composer(ui: Ui, scoped: bool) -> impl IntoView {
    let providers = providers(ui);
    let templates = move || {
        ui.templates.with(|templates| {
            let mut options = vec![SelectOption::new("", "不使用模板")];
            options.extend(
                templates
                    .iter()
                    .map(|item| SelectOption::new(item.id.clone(), item.name.clone())),
            );
            options
        })
    };
    let focused = signal(false);
    let input = widget(
        TextArea::new("")
            .bare(true)
            .auto_grow(2, 8)
            .submit_on_enter(true),
    )
    .label(Some(Arc::from("问题")))
    .placeholder("问点什么，Enter 发送，Shift Enter 换行")
    .model(ui.question)
    .on_cx(send::<_, TextSubmitted>(Msg::Ask))
    .width(Some(LengthSpec::Fill))
    .css(css! { padding: theme(space-xs) theme(space-md); });
    let about = (!scoped).then(|| {
        let target = move || ui.ask_target.get().filter(|key| !key.is_empty());
        row()
            .css(css! { gap: theme(space-xxs); align-items: center; flex-shrink: 0; })
            .children((
                column().css(css! { width: 168px; }).children(
                    object_picker(ui, "围绕某个对象", |_, _| true, target).on(
                        move |event: &SearchDropdownEvent| {
                            if let SearchDropdownEvent::Select(key) = event {
                                ui.ask_target.set(Some(key.clone()));
                            }
                        },
                    ),
                ),
                widget(IconButton::tool(Icons::Close, "不限对象"))
                    .on(move |_: &Activate| ui.ask_target.set(Some("".into())))
                    .visible(move || target().is_some()),
            ))
    });
    let service = when(
        move || providers.with(|options| !options.is_empty()),
        move || picker("AI 服务", tabler::CPU, move || providers.get(), ui.provider),
    );
    let card = raised((
        input,
        row()
            .css(css! { gap: theme(space-xs); align-items: flex-end; width: 100%; })
            .children((
                row()
                    .css(css! { gap: theme(space-xs); align-items: center; flex-wrap: wrap; flex-grow: 1; flex-shrink: 1; flex-basis: 0; min-width: 0; })
                    .children((
                        about,
                        super::as_of(ui),
                        picker("提示词模板", tabler::TEMPLATE, templates, ui.template_id),
                        service,
                    )),
                widget(
                    IconButton::new(tabler::ARROW_UP, "发送")
                        .round(true)
                        .kind(ButtonKind::Primary)
                        .with_tooltip("发送"),
                )
                .on_cx(send::<_, Activate>(Msg::Ask))
                .disabled(move || {
                    providers.with(Vec::is_empty)
                        || ui.question.with(|question| question.trim().is_empty())
                }),
            )),
    ))
    .on(move |event: &FocusWithinChanged| focused.set(event.focused))
    .bind(move |card| {
        card.style.set_border(Some(if focused.get() {
            SemanticColorRole::BorderStrong
        } else {
            SemanticColorRole::BorderSoft
        }));
    });
    dock(
        column()
            .css(css! { width: 100%; max-width: 760px; gap: theme(space-md); })
            .children((offline(ui), card)),
    )
}

/// 一轮问答：问题在右侧气泡里，回答直接铺在内容列上。
fn turn(job: AiJob) -> impl IntoView {
    let question = match job.input() {
        Ok(JobInput::AgentChat { question, .. }) => question,
        _ => job.input_summary.clone(),
    };
    column()
        .css(css! { gap: theme(space-xxxl); width: 100%; })
        .children((
        row()
            .css(css! { width: 100%; justify-content: flex-end; })
            .children(
            column()
                .css(css! {
                    width: fit-content; max-width: 80%; background: var(--nana-subtle); border-radius: theme(radius-lg);
                    padding: theme(space-lg) theme(space-xxl);
                })
                .children(body(question).css(css! { width: fit-content; })),
        ),
        outcome(job),
    ))
}

/// 任务的当前结果：进行中显示状态，完成显示正文、引用和后续操作。
fn outcome(job: AiJob) -> AnyView {
    if job.is_active() {
        let (label, tone) = job_status(&job.status);
        let stopping = job.cancel_requested_at.is_some();
        return row()
            .css(css! { gap: theme(space-md); align-items: center; })
            .children((
                status_badge(if stopping { "正在取消" } else { label }).tone(tone),
                quiet("取消", Msg::CancelJob(job.id)).disabled(stopping),
            ))
            .into_any();
    }
    if job.status != "succeeded" {
        let message = job
            .error_message
            .unwrap_or_else(|| job_status(&job.status).0.to_string());
        return callout(Icons::AlertTriangle, StatusTone::Warning, message)
            .trailing(action("重试", Msg::RetryJob(job.id)))
            .into_any();
    }
    let references: Vec<_> = job
        .references
        .iter()
        .filter_map(|item| {
            let entity = parse_entity(&format!("{}:{}", item.entity_type, item.entity_id))?;
            Some(
                action_menu_item(Arc::<str>::from(item.title.as_str()))
                    .on_cx(send::<_, Activate>(Msg::Open(entity))),
            )
        })
        .collect();
    let cited = (!references.is_empty()).then(|| {
        widget(
            ActionMenu::new()
                .picker_trigger(Some(tabler::LINK), format!("引用 {}", references.len()))
                .trigger_kind(ButtonKind::Ghost),
        )
        .children(references)
    });
    let tools = matches!(job.job_type.as_str(), "agentChat" | "simulation").then(|| {
        row()
            .css(css! { gap: theme(space-xs); align-items: center; })
            .children((
                cited,
                row_action("存为词条", Msg::SaveAnswer(job.id.clone())).kind(ButtonKind::Ghost),
                row_action("重新生成", Msg::RetryJob(job.id.clone())).kind(ButtonKind::Ghost),
            ))
    });
    column()
        .css(css! { gap: theme(space-md); width: 100%; })
        .children((widget(markdown(&job.output_text)), tools))
        .into_any()
}

fn markdown(source: &str) -> NativeMarkdown {
    let mut view = NativeMarkdown::from_source(source);
    Arc::make_mut(&mut view.style.layout).width = Some(LengthSpec::Fill);
    view.text_size(typography().size(TypeRole::Heading))
        .line_height(READING_LINE)
}

// ---- 推演 ----

fn simulation(ui: Ui) -> impl IntoView {
    let runs = of_type(ui, "simulation", true);
    let providers = providers(ui);
    page_column((
        column()
            .css(css! { gap: theme(space-xs); width: 100%; })
            .children((
                title("推演"),
                muted("描述一个假设，助手依据角色、规则和时间线推演后果，不会修改资料。"),
            )),
        offline(ui),
        column()
            .css(css! { gap: theme(space-xl); width: 100%; })
            .children((
                passage("情境", "例如：如果罗恩拒绝出兵救援…", 3, ui.scenario),
                passage(
                    "约束",
                    "可选，例如：不能违反法术规则；只看三个月内",
                    2,
                    ui.constraints,
                ),
                buttons().children(primary("开始推演", Msg::Simulate).disabled(move || {
                    providers.with(Vec::is_empty)
                        || ui.scenario.with(|scenario| scenario.trim().is_empty())
                })),
            )),
        when(
            move || runs.with(|runs| !runs.is_empty()),
            move || {
                captioned(
                    "推演结果",
                    (),
                    each(runs, job_key, |job: AiJob| {
                        column()
                            .css(css! { gap: theme(space-md); width: 100%; padding: theme(space-xs) theme(space-xl); })
                            .children((
                                section(job.input_summary.clone()),
                                muted(time(&job.created_at)),
                                outcome(job),
                            ))
                    })
                    .gap(space::PAGE),
                )
            },
        ),
    ))
}

// ---- 任务记录 ----

fn jobs(ui: Ui) -> impl IntoView {
    page_column((
        page_title("任务记录", ()),
        when(
            move || ui.jobs.with(Vec::is_empty),
            || muted("还没有任务。提问、推演和建立索引都会记录在这里。"),
        ),
        each(ui.jobs, job_key, move |job: AiJob| {
            let id = job.id.clone();
            list_row(job.input_summary.clone())
                .note(format!(
                    "{} · {}",
                    job_type(&job.job_type),
                    time(&job.updated_at)
                ))
                .detail(job_status(&job.status).0)
                .selected(move || ui.job_id.with(|open| open.as_ref() == Some(&id)))
                .on_cx(send::<_, Activate>(Msg::SelectJob(job.id)))
        })
        .gap(space::XXS),
    ))
}

/// 右侧面板里的任务详情。
pub fn job(ui: Ui, id: String) -> impl IntoView {
    let current = computed(move || {
        ui.jobs
            .with(|jobs| jobs.iter().find(|job| job.id == id).cloned())
    });
    dynamic(current, move |job: &Option<AiJob>| {
        let job = job.clone()?;
        let (label, tone) = job_status(&job.status);
        let provider = AiProviderKind::from_slug(&job.provider_kind)
            .map_or(job.provider_kind.clone(), |kind| kind.label().to_string());
        Some(
            column()
                .css(css! { gap: theme(space-xxxl); width: 100%; })
                .children((
                    section(job.input_summary.clone()).css(css! { padding: 0 theme(space-xl); }),
                    group(
                        "概况",
                        (),
                        (
                            settings_row("状态").control(status_badge(label).tone(tone)),
                            fact("类型", job_type(&job.job_type).into()),
                            fact("服务", provider),
                            fact("更新时间", time(&job.updated_at)),
                        ),
                    ),
                    captioned(
                        "结果",
                        (),
                        column()
                            .css(css! { padding: 0 theme(space-xl); width: 100%; })
                            .children(outcome(job)),
                    ),
                    captioned(
                        "运行日志",
                        (),
                        column()
                            .css(css! { padding: 0 theme(space-xl); width: 100%; })
                            .children(
                                each(
                                    ui.job_logs,
                                    |log| log.id.clone(),
                                    |log| {
                                        muted(format!("{}  {}", time(&log.created_at), log.message))
                                    },
                                )
                                .gap(space::XS),
                            ),
                    ),
                )),
        )
    })
}
