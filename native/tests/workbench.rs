//! 通过真实窗口（点击、键盘、无障碍树）验证用户的主要操作。

mod support;

use ameya_core::{domain::entry_rich_text::entry_rich_text_to_plain_text, studio::ThemePreference};
use nana_ui::{
    platform::{WindowEvent, WindowId},
    runtime::view::StorePath,
};
use nana_ui_devtools::headless::HeadlessFileDialog;
use support::Bench;

#[test]
fn opening_an_object_loads_its_draft_and_saving_keeps_untouched_fields() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("艾琳");
    let before = bench
        .library()
        .characters
        .into_iter()
        .find(|item| item.name == "艾琳")
        .unwrap();
    assert!(!bench.ui().dirty());

    bench.fill("动机", "弄清是谁偷走了矿脉");
    assert!(bench.ui().dirty());
    bench.press("s", true);

    assert!(!bench.ui().dirty());
    let after = bench
        .stored()
        .characters
        .into_iter()
        .find(|item| item.id == before.id)
        .unwrap();
    assert_eq!(after.motivations, "弄清是谁偷走了矿脉");
    assert_eq!(
        (
            after.name,
            after.faction,
            after.aliases,
            after.tags,
            after.goals,
            after.summary
        ),
        (
            before.name,
            before.faction,
            before.aliases,
            before.tags,
            before.goals,
            before.summary
        )
    );
}

#[test]
fn first_run_creates_a_project_and_an_object() {
    let mut bench = Bench::empty();
    bench.assert_sees("从一个项目开始");
    bench.click("新建项目");
    bench.fill("名称", "雾港");
    bench.click("创建");
    assert_eq!(bench.ui().projects.get_untracked()[0].name, "雾港");

    bench.click("新建词条");
    bench.fill("标题", "灯塔");
    bench.click("创建");
    assert_eq!(bench.stored().entries[0].title, "灯塔");
    bench.fill("类型", "地点");
    bench.click("保存");
    let entries = bench.stored().entries;
    assert_eq!((entries.len(), entries[0].entry_type.as_str()), (1, "地点"));
}

#[test]
fn invalid_draft_is_explained_and_not_saved() {
    let mut bench = Bench::sample();
    bench.click("北方城墙");
    bench.fill("标题", "");
    bench.click("保存");
    let error = bench
        .ui()
        .form_error
        .get_untracked()
        .expect("应显示校验错误");
    bench.assert_sees(&error);
    assert!(bench
        .stored()
        .entries
        .iter()
        .any(|item| item.title == "北方城墙"));
}

#[test]
fn leaving_unsaved_changes_asks_first() {
    let mut bench = Bench::sample();
    bench.click("北方城墙");
    bench.fill("标题", "北方长城");

    // 切换工作区不丢草稿，也不打断。
    bench.press("3", true);
    bench.press("1", true);
    assert_eq!(bench.ui().editing_title(), "北方长城");

    bench.click("月光金属");
    bench.assert_sees("有未保存的修改");
    bench.click("取消");
    assert_eq!(bench.ui().editing_title(), "北方长城");

    bench.click("月光金属");
    bench.click("保存并继续");
    assert_eq!(bench.ui().editing_title(), "月光金属");
    assert!(bench
        .stored()
        .entries
        .iter()
        .any(|item| item.title == "北方长城"));

    bench.fill("标题", "日光金属");
    bench.click("角色");
    bench.click("放弃修改");
    assert!(!bench.ui().dirty());
    assert!(bench
        .stored()
        .entries
        .iter()
        .any(|item| item.title == "月光金属"));
}

#[test]
fn closing_the_window_with_unsaved_changes_asks_first() {
    let mut bench = Bench::sample();
    bench.click("北方城墙");
    bench.fill("标题", "北方长城");
    bench
        .host()
        .runtime()
        .window_event(WindowEvent::CloseRequested {
            id: WindowId::PRIMARY,
        });
    bench.settle();
    bench.assert_sees("有未保存的修改");
    bench.click("取消");
    assert_eq!(bench.ui().editing_title(), "北方长城");
}

#[test]
fn deleting_can_be_undone_from_the_notice() {
    let mut bench = Bench::sample();
    bench.click("北方城墙");
    bench.click("更多操作");
    bench.click("删除");
    assert!(bench
        .stored()
        .entries
        .iter()
        .all(|item| item.title != "北方城墙"));
    bench.click("撤销");
    assert!(bench
        .stored()
        .entries
        .iter()
        .any(|item| item.title == "北方城墙"));
}

#[test]
fn editing_an_event_keeps_its_participants() {
    let mut bench = Bench::sample();
    bench.click("事件");
    bench.click("饥荒之夜");
    let count = bench.stored().participants.len();
    bench.fill("结果", "商会失去了信誉。");
    bench.click("保存");
    let stored = bench.stored();
    assert_eq!(stored.participants.len(), count);
    assert!(stored
        .events
        .iter()
        .any(|item| item.outcome == "商会失去了信誉。"));
}

#[test]
fn deleting_a_relation_can_be_undone() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("艾琳");
    bench.click("关系");
    let count = bench.stored().relations.len();
    bench.click("删除关系");
    assert_eq!(bench.stored().relations.len(), count - 1);
    bench.click("撤销");
    assert_eq!(bench.stored().relations.len(), count);
}

#[test]
fn adopting_a_suggestion_creates_a_relation() {
    let mut bench = Bench::sample();
    let count = bench.stored().relations.len();
    bench.click("月光金属");
    bench.click("关系");
    bench.assert_sees("文中提到对方");
    bench.click("采纳");
    assert_eq!(bench.stored().relations.len(), count + 1);
    bench.assert_sees("关系 2");
}

#[test]
fn palette_finds_objects_by_content_and_toggles_with_the_shortcut() {
    let mut bench = Bench::sample();
    bench.press("k", true);
    assert!(bench.dialog_open());
    bench.type_text("塞拉");
    bench.press("Enter", false);
    assert_eq!(bench.ui().editing_title(), "塞拉");

    bench.press("k", true);
    assert!(bench.dialog_open());
    bench.press("k", true);
    assert!(!bench.dialog_open());
    bench.press("k", true);
    bench.press("Escape", false);
    assert!(!bench.dialog_open());
}

#[test]
fn asking_runs_in_the_background_and_the_answer_can_become_an_entry() {
    let mut bench = Bench::with_ai(ThemePreference::Light);
    bench.press("5", true);
    bench.fill("问题", "艾琳为什么追查矿脉？");
    bench.click("发送");
    bench.wait("回答完成", |bench| bench.sees("存为词条"));
    let job = bench.ui().jobs.get_untracked().remove(0);
    assert_eq!(job.status, "succeeded");
    assert!(job.references.iter().any(|item| item.title == "艾琳"));

    bench.click("存为词条");
    bench.click("创建");
    let entries = bench.stored().entries;
    let entry = entries
        .iter()
        .find(|item| item.title.contains("追查矿脉"))
        .unwrap();
    assert!(entry.body.contains("粮道仍被王庭控制"));
}

#[test]
fn without_an_ai_service_the_assistant_points_to_settings() {
    let mut bench = Bench::sample();
    bench.press("5", true);
    bench.click("去设置");
    bench.assert_sees("接口地址");
}

#[test]
fn export_and_import_round_trip_through_the_file_dialogs() {
    let mut bench = Bench::sample();
    let path = bench.dir.path().join("备份.json");
    bench.click("设置");
    bench.click("数据");
    bench
        .host()
        .set_file_dialog(HeadlessFileDialog::Select(vec![path.clone()]));
    bench.click("导出…");
    bench.wait("导出完成", |_| path.exists());
    let before = bench.stored();

    bench
        .host()
        .set_file_dialog(HeadlessFileDialog::Select(vec![path]));
    bench.click("导入…");
    bench.wait("导入完成", |bench| {
        bench.ui().projects.with(|projects| projects.len() == 2)
    });
    let after = bench.stored();
    assert_ne!(before.project_id, after.project_id);
    assert_eq!(
        (
            before.entries.len(),
            before.relations.len(),
            before.participants.len()
        ),
        (
            after.entries.len(),
            after.relations.len(),
            after.participants.len()
        )
    );
}

#[test]
fn archived_project_returns_with_undo() {
    let mut bench = Bench::sample();
    bench.click("北境纪事");
    bench.click("归档当前项目");
    bench.assert_sees("从一个项目开始");
    bench.click("撤销");
    assert_eq!(bench.library().characters.len(), 3);
}

#[test]
fn typing_at_inserts_a_mention_that_follows_renames() {
    let mut bench = Bench::sample();
    bench.click("银港商会");
    let before = bench.stored().references.len();
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("常与@");
    bench.press("Shift", false);
    let nodes = bench.nodes();
    let bounds = |name: &str| {
        nodes
            .iter()
            .filter(|node| {
                node.label
                    .as_deref()
                    .is_some_and(|label| label.starts_with(name))
            })
            .map(|node| &node.bounds)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap()
    };
    let (row, save) = (bounds("艾琳"), bounds("保存"));
    assert!(row.x > 300.0, "菜单没有艾琳：{row:?}");
    assert!(
        row.y + row.height <= save.y,
        "菜单被保存栏挡住：{row:?} {save:?}"
    );
    bench.type_text("艾");
    bench.press("Enter", false);
    bench.type_text("交涉。");
    assert!(bench.ui().dirty());
    bench.press("s", true);
    assert!(!bench.ui().dirty());

    let stored = bench.stored();
    assert_eq!(stored.references.len(), before + 1);
    let text = |bench: &Bench| {
        let stored = bench.stored();
        let guild = stored.entries.iter().find(|item| item.title == "银港商会");
        entry_rich_text_to_plain_text(&guild.unwrap().body)
    };
    assert!(text(&bench).ends_with("常与艾琳交涉。"), "{}", text(&bench));

    bench.click("角色");
    bench.click("艾琳");
    bench.assert_sees("被引用 1");
    bench.fill("姓名", "艾琳娜");
    bench.click("保存");
    assert!(text(&bench).ends_with("常与艾琳娜交涉。"));
}

#[test]
fn clicking_a_candidate_inserts_it_and_keeps_typing_in_the_body() {
    let mut bench = Bench::sample();
    bench.click("月光金属");
    assert!(!bench.ui().dirty());
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("@罗");
    // type_text 不含松开按键，真实键盘有，菜单靠它滚进视野。
    bench.press("Shift", false);
    let label = bench
        .nodes()
        .into_iter()
        .filter_map(|node| node.label)
        .find(|label| label.starts_with("罗恩") && label.contains("角色"))
        .unwrap();
    bench.click(&label);
    bench.type_text("知情。");
    let body = bench.ui().forms.get_untracked().entry.body;
    assert_eq!(body.objects().len(), 2);
    assert!(body.text().ends_with("知情。"), "{}", body.text());
}

#[test]
fn escape_closes_the_mention_menu_and_keeps_the_text() {
    let mut bench = Bench::sample();
    bench.click("银港商会");
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("@艾");
    assert!(bench.ui().mention.get_untracked().is_some());
    bench.press("Escape", false);
    bench.press("Enter", false);
    let body = bench.ui().forms.get_untracked().entry.body;
    assert!(body.objects().is_empty());
    assert!(body.text().ends_with("@艾\n"), "{}", body.text());
}

#[test]
fn choosing_an_object_for_a_field_links_it_until_the_text_changes() {
    let mut bench = Bench::sample();
    let faction = |bench: &Bench, name: &str| {
        let stored = bench.stored();
        let item = stored
            .characters
            .into_iter()
            .find(|item| item.name == name)
            .unwrap();
        let link = stored
            .references
            .into_iter()
            .find(|link| link.field == "faction" && link.source.entity_id == item.id);
        (item.faction, link.is_some())
    };
    bench.click("角色");
    bench.click("罗恩");
    bench.fill("阵营", "银港");
    let candidate = bench
        .nodes()
        .into_iter()
        .filter_map(|node| node.label)
        .find(|label| label.starts_with("银港商会") && label.contains("词条"))
        .unwrap();
    bench.click(&candidate);
    bench.click("保存");
    assert_eq!(faction(&bench, "罗恩"), ("银港商会".into(), true));

    bench.click("打开 银港商会");
    bench.assert_sees("被引用 2");
    bench.fill("标题", "银港总商会");
    bench.click("保存");
    assert_eq!(faction(&bench, "罗恩"), ("银港总商会".into(), true));

    bench.click("罗恩");
    bench.fill("阵营", "独行");
    bench.click("保存");
    assert_eq!(faction(&bench, "罗恩"), ("独行".into(), false));
}

#[test]
fn audit_turns_matching_text_into_a_link() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("罗恩");
    bench.fill("阵营", "银港商会");
    bench.click("保存");
    let links = bench.stored().references.len();
    bench.click("审计");
    bench.assert_sees("阵营可以改为引用");
    bench.click("改为引用");
    assert_eq!(bench.stored().references.len(), links + 1);
    assert!(!bench.sees("阵营可以改为引用"));
}

#[test]
fn history_shows_what_changed_and_restores_it() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("罗恩");
    bench.click("更多操作");
    bench.click("修改历史");
    bench.assert_sees("还没有修改过。保存修改后，之前的内容会留在这里。");
    let original = bench.ui().forms.get_untracked().character.motivations;

    bench.fill("动机", "弥补过错");
    bench.click("保存");
    bench.assert_sees("改了动机");
    bench.click("最初的内容");
    bench.assert_sees(&original);

    // 恢复会替换正在编辑的内容，未保存时先询问。
    bench.fill("目标", "没保存");
    bench.click("恢复到这一版");
    bench.click("放弃修改");
    let form = bench.ui().forms.get_untracked().character;
    assert_eq!(form.motivations, original);
    assert_ne!(form.goals, "没保存");
    bench.assert_sees("恢复了旧版本");
    assert!(!bench.ui().dirty());
}

#[test]
fn a_daily_backup_restores_every_project() {
    // 示例项目建好后又打开了一次，因此已有当天的备份。
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("罗恩");
    bench.fill("姓名", "改坏了");
    bench.click("保存");
    bench.click("设置");
    bench.click("数据");
    bench.click("恢复");
    bench.click("恢复备份");
    bench.assert_sees("上次恢复之前的资料");
    assert!(bench
        .stored()
        .characters
        .iter()
        .any(|item| item.name == "罗恩"));
}

#[test]
fn deleting_a_trait_record_asks_first() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("艾琳");
    bench.click("成长");
    let records = bench.stored().growth.records.len();
    bench.click("删除成长记录");
    bench.click("取消");
    assert_eq!(bench.stored().growth.records.len(), records);
    bench.click("删除成长记录");
    bench.click("删除");
    assert_eq!(bench.stored().growth.records.len(), records - 1);
}
