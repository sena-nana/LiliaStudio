use std::sync::Arc;

use ameya_core::{
    ai::settings::AiProviderKind,
    services::jobs::{AiJob, JobInput},
};
use nana_ui::{
    css,
    runtime::{
        view::{
            callout, column, computed, dynamic, each, empty_state, list_item, row, segmented,
            segmented_option, status_badge, text_area, when, widget, AnyView, Computed, IntoView,
        },
        Activate, Icons, LengthSpec, NativeMarkdown, ScrollAxes, ScrollView, SearchDropdownEvent,
        SelectOption, StatusTone,
    },
};

use super::{
    action, area_field, body, centered, choice, is, muted, object_picker, page_header, primary,
    quiet, scroll, section, time, Msg,
};
use crate::{
    forms::ProvidersForm,
    ui::{job_status, job_type, parse_entity, send, AssistantTab, SettingsPage, Ui},
};

pub fn page(ui: Ui) -> impl IntoView {
    let tab = move |label: &'static str, value: AssistantTab| {
        segmented_option(label)
            .selected(is(ui.assistant_tab, value))
            .on_select(move || ui.assistant_tab.set(value))
    };
    let providers = computed(move || {
        ui.saved_providers.with(|saved: &ProvidersForm| {
            AiProviderKind::ALL
                .into_iter()
                .filter(|kind| saved.get(*kind).enabled)
                .map(|kind| SelectOption::new(kind.slug(), kind.label()))
                .collect::<Vec<_>>()
        })
    });
    let offline = move || providers.with(Vec::is_empty);
    column().css(css! { width: 100%; height: 100%; }).children((
        page_header(
            "助手",
            row()
                .css(css! { gap: 12px; align-items: center; })
                .children((
                    choice("AI 服务", providers, ui.provider).visible(move || !offline()),
                    segmented().label(Some(Arc::from("助手模式"))).children((
                        tab("对话", AssistantTab::Chat),
                        tab("推演", AssistantTab::Simulation),
                        tab("任务记录", AssistantTab::Jobs),
                    )),
                )),
        ),
        when(offline, || {
            row()
                .css(css! { padding: 12px 24px 0 24px; width: 100%; })
                .children(
                    callout(
                        Icons::About,
                        StatusTone::Info,
                        "还没有启用 AI 服务。启用后才能提问和推演，资料不会在此之前发送出去。",
                    )
                    .trailing(action("去设置", Msg::OpenSettings(SettingsPage::Providers))),
                )
        }),
        dynamic(ui.assistant_tab, move |tab| match tab {
            AssistantTab::Chat => chat(ui, providers).into_any(),
            AssistantTab::Simulation => simulation(ui, providers).into_any(),
            AssistantTab::Jobs => jobs(ui).into_any(),
        })
        .grow(),
    ))
}

type Providers = Computed<Vec<SelectOption>>;
type JobKey = (String, String, String, bool);

fn job_key(job: &AiJob) -> JobKey {
    (
        job.id.clone(),
        job.status.clone(),
        job.updated_at.clone(),
        job.cancel_requested_at.is_some(),
    )
}

/// 任务按更新时间倒序返回，这里统一改为按创建时间排列。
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

fn chat(ui: Ui, providers: Providers) -> impl IntoView {
    let turns = of_type(ui, "agentChat", false);
    column().css(css! { width: 100%; height: 100%; }).children((
        when(
            move || turns.with(Vec::is_empty),
            || {
                centered(
                    empty_state("向项目资料提问")
                        .message(Some(Arc::from(
                            "助手会先检索相关的词条、角色、事件和规则，再据此回答并列出引用。",
                        )))
                        .icon(Icons::Sparkles),
                )
            },
        ),
        when(
            move || turns.with(|turns| !turns.is_empty()),
            move || {
                widget(ScrollView::new(ScrollAxes::Vertical).follow_end(true))
                    .css(css! { flex-grow: 1; min-height: 0; width: 100%; height: 100%; })
                    .children(
                        column()
                            .css(css! { padding: 16px 24px; width: 100%; max-width: 860px; })
                            .children(each(turns, job_key, answer).gap(20)),
                    )
            },
        )
        .grow(),
        composer(ui, providers),
    ))
}

fn composer(ui: Ui, providers: Providers) -> impl IntoView {
    let templates = computed(move || {
        ui.templates.with(|templates| {
            let mut options = vec![SelectOption::new("", "不使用模板")];
            options.extend(
                templates
                    .iter()
                    .map(|item| SelectOption::new(item.id.clone(), item.name.clone())),
            );
            options
        })
    });
    let target = move || ui.ask_target.get().filter(|key| !key.is_empty());
    column()
        .css(css! {
            gap: 8px; width: 100%; padding: 12px 24px 16px 24px; flex-shrink: 0;
            border-top: 1px solid var(--nana-border-soft);
        })
        .children((
            text_area()
                .label(Some(Arc::from("问题")))
                .placeholder("例如：罗恩在围城战之后还会信任北境吗？")
                .model(ui.question)
                .submit_on_enter(true)
                .on_cx(send::<_, nana_ui::runtime::TextSubmitted>(Msg::Ask))
                .width(Some(LengthSpec::Fill))
                .height(Some(LengthSpec::Px(72.0))),
            row()
                .css(css! { gap: 8px; align-items: center; width: 100%; })
                .children((
                    object_picker(ui, "围绕某个对象", |_, _| true, target).on(
                        move |event: &SearchDropdownEvent| {
                            if let SearchDropdownEvent::Select(key) = event {
                                ui.ask_target.set(Some(key.clone()));
                            }
                        },
                    ),
                    nana_ui::runtime::view::button("清除对象")
                        .kind(nana_ui::ButtonKind::Ghost)
                        .on(move |_: &Activate| ui.ask_target.set(Some("".into())))
                        .visible(move || target().is_some()),
                    choice("提示词模板", templates, ui.template_id),
                    column().css(css! { flex-grow: 1; }),
                    primary("发送", Msg::Ask).disabled(move || {
                        providers.with(Vec::is_empty)
                            || ui.question.with(|question| question.trim().is_empty())
                    }),
                )),
        ))
}

fn answer(job: AiJob) -> impl IntoView {
    let question = match job.input() {
        Ok(JobInput::AgentChat { question, .. }) => question,
        _ => job.input_summary.clone(),
    };
    column().css(css! { gap: 10px; width: 100%; }).children((
        row()
            .css(css! {
                width: 100%; padding: 10px 14px;
                background: var(--nana-subtle); border-radius: 8px;
            })
            .children(body(question)),
        outcome(job),
    ))
}

/// 任务的当前结果：进行中显示状态，完成显示正文、引用和后续操作。
fn outcome(job: AiJob) -> AnyView {
    if job.is_active() {
        let (label, tone) = job_status(&job.status);
        let stopping = job.cancel_requested_at.is_some();
        return row()
            .css(css! { gap: 8px; align-items: center; })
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
            Some(action(item.title.clone(), Msg::Open(entity)))
        })
        .collect();
    let cited = (!references.is_empty()).then(|| {
        row()
            .css(css! { gap: 6px; flex-wrap: wrap; align-items: center; width: 100%; })
            .children((muted("引用"), references))
    });
    let index = job.job_type == "embeddingIndex";
    let tools = (!index).then(|| {
        row().css(css! { gap: 4px; }).children((
            quiet("存为词条", Msg::SaveAnswer(job.id.clone())),
            quiet("重新生成", Msg::RetryJob(job.id.clone())),
        ))
    });
    column()
        .css(css! { gap: 10px; width: 100%; })
        .children((widget(markdown(&job.output_text)), cited, tools))
        .into_any()
}

fn markdown(source: &str) -> NativeMarkdown {
    let mut view = NativeMarkdown::from_source(source);
    Arc::make_mut(&mut view.style.layout).width = Some(LengthSpec::Fill);
    view
}

// ---- 推演 ----

fn simulation(ui: Ui, providers: Providers) -> impl IntoView {
    let runs = of_type(ui, "simulation", true);
    scroll(
        column()
            .css(css! { gap: 16px; padding: 16px 24px 24px 24px; width: 100%; max-width: 860px; })
            .children((
                muted("描述一个假设，助手会依据项目里的角色、规则和时间线推演后果，不会修改资料。"),
                area_field("情境", "例如：如果罗恩拒绝出兵救援…", 84.0, ui.scenario),
                area_field(
                    "约束",
                    "可选，例如：不能违反法术规则；只看三个月内",
                    56.0,
                    ui.constraints,
                ),
                row()
                    .css(css! { justify-content: flex-end; width: 100%; })
                    .children(primary("开始推演", Msg::Simulate).disabled(move || {
                        providers.with(Vec::is_empty)
                            || ui.scenario.with(|scenario| scenario.trim().is_empty())
                    })),
                each(runs, job_key, |job: AiJob| {
                    column()
                        .css(css! {
                            gap: 10px; width: 100%; padding-top: 16px;
                            border-top: 1px solid var(--nana-border-soft);
                        })
                        .children((
                            section(job.input_summary.clone()),
                            muted(time(&job.created_at)),
                            outcome(job),
                        ))
                })
                .gap(16),
            )),
    )
}

// ---- 任务记录 ----

fn jobs(ui: Ui) -> impl IntoView {
    let selected = computed(move || {
        let id = ui.job_id.get();
        ui.jobs.with(|jobs| {
            jobs.iter()
                .find(|job| Some(&job.id) == id.as_ref())
                .cloned()
        })
    });
    let list = each(ui.jobs, job_key, move |job: AiJob| {
        let id = job.id.clone();
        list_item(job.input_summary.clone())
            .note(format!(
                "{} · {}",
                job_type(&job.job_type),
                time(&job.updated_at)
            ))
            .detail(job_status(&job.status).0)
            .selected(move || ui.job_id.with(|open| open.as_ref() == Some(&id)))
            .on_cx(send::<_, Activate>(Msg::SelectJob(job.id)))
    })
    .gap(2);
    row()
        .css(css! { width: 100%; height: 100%; min-height: 0; })
        .children((
            column()
                .css(css! {
                    width: 340px; flex-shrink: 0; height: 100%; padding: 8px;
                    border-right: 1px solid var(--nana-border-soft);
                })
                .children((
                    when(
                        move || ui.jobs.with(Vec::is_empty),
                        || muted("还没有任务。提问、推演和建立索引都会记录在这里。"),
                    ),
                    scroll(list),
                )),
            column()
                .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; height: 100%; })
                .children(
                    dynamic(selected, move |job: &Option<AiJob>| match job {
                        None => centered(muted("选择一条任务查看结果和运行日志。")),
                        Some(job) => job_detail(ui, job.clone()).into_any(),
                    })
                    .grow(),
                ),
        ))
}

fn job_detail(ui: Ui, job: AiJob) -> impl IntoView {
    let (label, tone) = job_status(&job.status);
    let provider = AiProviderKind::from_slug(&job.provider_kind)
        .map_or(job.provider_kind.clone(), |kind| kind.label().to_string());
    scroll(
        column()
            .css(css! { gap: 12px; padding: 16px 24px; width: 100%; max-width: 860px; })
            .children((
                row()
                    .css(css! { gap: 8px; align-items: center; })
                    .children((status_badge(label).tone(tone), muted(provider))),
                section(job.input_summary.clone()),
                outcome(job),
                section("运行日志"),
                each(
                    ui.job_logs,
                    |log| log.id.clone(),
                    |log| muted(format!("{}  {}", time(&log.created_at), log.message)),
                )
                .gap(4),
            )),
    )
}
