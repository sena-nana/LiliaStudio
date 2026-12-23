//! 通过真实窗口（点击、键盘、无障碍树）验证用户的主要操作。

mod support;

use ameya_core::studio::ThemePreference;
use nana_ui::platform::{WindowEvent, WindowId};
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
