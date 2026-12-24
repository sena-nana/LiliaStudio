//! 小窗：放在写作软件旁边，只查设定和记一笔。

use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            column, computed, dynamic, entity_ref, widget, AppTitleBarSlotsElExt, EntityRef,
            IntoView,
        },
        AppTitleBar, SemanticColorRole, Stack,
    },
};

use super::{centered, muted, note, search, switcher, tab};
use crate::ui::{MiniTab, Ui};

pub fn window(ui: Ui) -> (EntityRef<Stack>, impl IntoView) {
    let status = entity_ref();
    let ready = move || ui.project_id.with(Option::is_some);
    let shown = computed(move || ready().then(|| ui.mini_tab.get()));
    let view = widget(Stack::fill_column(0.0).surface(SemanticColorRole::Background)).children((
        widget(AppTitleBar::new("")).leading(switcher(
            "小窗",
            [
                tab(MiniTab::Search, tabler::SEARCH, "搜索"),
                tab(MiniTab::Note, tabler::PENCIL, "记一笔"),
            ],
            ui.mini_tab,
            move |tab| ui.mini_tab.set(tab),
        )),
        column()
            .css(css! { width: 100%; flex-grow: 1; min-height: 0; padding: theme(space-md) 0 0 0; })
            .children(dynamic(shown, move |shown| match shown {
                Some(MiniTab::Search) => search::compact(ui).into_any(),
                Some(MiniTab::Note) => note::compact(ui).into_any(),
                None => centered(muted("先在主窗口新建或选择项目")),
            })),
        column().entity_ref(status).css(css! {
            position: fixed; left: 0; top: 0; width: 100%; height: 100%;
        }),
    ));
    (status, view)
}
