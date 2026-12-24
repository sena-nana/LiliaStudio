//! 通过真实窗口（点击、键盘、无障碍树）验证用户的主要操作。

mod support;

use ameya_core::{domain::entry_rich_text::entry_rich_text_to_plain_text, studio::ThemePreference};
use ameya_nana::{
    palette::objects_found,
    ui::{objects, Area},
};
use nana_ui::{
    platform::{WindowEvent, WindowId},
    runtime::view::StorePath,
};
use nana_ui_devtools::headless::HeadlessFileDialog;
use support::{open_studio, Bench};

#[test]
fn leaving_a_passage_saves_it_and_keeps_untouched_fields() {
    let mut bench = Bench::sample();
    bench.open("角色", "艾琳");
    let before = bench
        .library()
        .characters
        .into_iter()
        .find(|item| item.name == "艾琳")
        .unwrap();
    assert!(!bench.ui().dirty());

    bench.write("动机", "弄清是谁偷走了矿脉");
    bench.leave();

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
    bench.click("从空白开始");
    bench.fill("名称", "雾港");
    bench.click("创建");
    assert_eq!(bench.ui().projects.get_untracked()[0].name, "雾港");

    bench.click("地点");
    bench.click("新建地点");
    // 新对象直接从名称写起，回车接着写第一段。
    bench.type_text("灯塔");
    bench.press("Enter", false);
    bench.type_text("照亮整个雾港。");
    bench.leave();
    let entries = bench.stored().entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(
        (
            entries[0].title.as_str(),
            entries[0].entry_type.as_str(),
            entry_rich_text_to_plain_text(&entries[0].summary)
        ),
        ("灯塔", "地点", "照亮整个雾港。".into())
    );
}

#[test]
fn an_emptied_name_comes_back_with_an_explanation() {
    let mut bench = Bench::sample();
    bench.open("地点", "北方城墙");
    bench.write("名称", "");
    bench.leave();
    bench.assert_sees("名称不能为空，已恢复为「北方城墙」。");
    assert_eq!(bench.ui().editing_title(), "北方城墙");
    assert!(!bench.ui().dirty());
    assert!(bench
        .stored()
        .entries
        .iter()
        .any(|item| item.title == "北方城墙"));
}

#[test]
fn moving_on_saves_without_asking() {
    let mut bench = Bench::sample();
    let titled = |bench: &Bench, title: &str| {
        bench
            .stored()
            .entries
            .iter()
            .any(|item| item.title == title)
    };
    bench.open("地点", "北方城墙");
    bench.write("名称", "北方长城");
    bench.click("时间线");
    assert!(!bench.dialog_open());
    assert!(titled(&bench, "北方长城"));

    bench.open("物品", "月光金属");
    bench.write("名称", "日光金属");
    bench.press("k", true);
    bench.type_text("塞拉");
    bench.press("Enter", false);
    assert_eq!(bench.ui().editing_title(), "塞拉");
    assert!(titled(&bench, "日光金属"));
}

#[test]
fn a_pause_in_typing_saves_and_keeps_the_caret_in_place() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    let motives = |bench: &Bench| {
        let stored = bench.stored().characters;
        let ron = stored.into_iter().find(|item| item.name == "罗恩");
        ron.unwrap().motivations
    };
    bench.write("动机", "弥补");
    bench.wait("自动保存", |bench| !bench.ui().dirty());
    assert_eq!(motives(&bench), "弥补");
    bench.type_text("过错");
    bench.leave();
    assert_eq!(motives(&bench), "弥补过错");
}

#[test]
fn a_half_written_name_waits_until_the_field_is_left() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.write("名称", "罗");
    std::thread::sleep(std::time::Duration::from_millis(1700));
    bench.settle();
    assert!(bench.ui().dirty());
    assert!(bench
        .stored()
        .characters
        .iter()
        .any(|item| item.name == "罗恩"));
}

#[test]
fn escape_abandons_what_was_just_typed() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    let before = bench.ui().forms.get_untracked();
    bench.write("动机", "写错了");
    // 停顿时已经存过一次，放弃后库里也要回到原来的内容。
    bench.wait("自动保存", |bench| !bench.ui().dirty());
    bench.press("Escape", false);
    assert_eq!(bench.ui().forms.get_untracked(), before);
    assert!(bench.ui().writing.get_untracked().is_none());
    assert!(!bench.ui().dirty());
    assert!(bench
        .stored()
        .characters
        .iter()
        .all(|item| item.motivations != "写错了"));
}

#[test]
fn a_nameless_draft_is_kept_only_when_something_was_written() {
    let mut bench = Bench::sample();
    let count = bench.stored().characters.len();
    bench.click("角色");
    bench.click("新建");
    bench.click("事件");
    assert_eq!(bench.stored().characters.len(), count);

    bench.click("角色");
    bench.click("新建");
    bench.write("简介", "雾港来的信使。");
    bench.click("事件");
    assert!(bench
        .stored()
        .characters
        .iter()
        .any(|item| item.name == "未命名角色" && item.summary == "雾港来的信使。"));
}

#[test]
fn reading_a_character_shows_no_form_controls() {
    let mut bench = Bench::sample();
    bench.open("角色", "艾琳");
    assert!(bench.ui().writing.get_untracked().is_none());
    for control in ["阵营", "别名", "标签", "关联对象", "特质"] {
        assert!(
            !bench.nodes().iter().any(
                |node| node.label.as_deref() == Some(control) && node.role.starts_with("text-")
            ),
            "平时不应显示「{control}」"
        );
    }
    bench.menu("属性");
    bench.write("别名", "守夜人队长，雪枭");
    bench.leave();
    let stored = bench.stored().characters;
    let erin = stored.iter().find(|item| item.name == "艾琳").unwrap();
    assert_eq!(erin.aliases, ["守夜人队长", "雪枭"]);
}

#[test]
fn closing_the_window_saves_first() {
    let mut bench = Bench::sample();
    bench.open("地点", "北方城墙");
    bench.write("名称", "北方长城");
    bench
        .host()
        .runtime()
        .window_event(WindowEvent::CloseRequested {
            id: WindowId::PRIMARY,
        });
    bench.settle();
    assert!(!bench.dialog_open());
    assert!(bench
        .stored()
        .entries
        .iter()
        .any(|item| item.title == "北方长城"));
}

#[test]
fn deleting_can_be_undone_from_the_notice() {
    let mut bench = Bench::sample();
    bench.open("地点", "北方城墙");
    bench.menu("删除");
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
    bench.write("结果", "商会失去了信誉。");
    bench.leave();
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
    bench.open("物品", "月光金属");
    bench.menu("添加关系");
    bench.assert_sees("文中提到对方");
    bench.revealed();
    let save = bench
        .nodes()
        .into_iter()
        .find(|node| node.label.as_deref() == Some("保存关系"))
        .expect("没有保存按钮");
    assert!(save.bounds.y + save.bounds.height < 800.0);
    bench.click("采纳");
    assert_eq!(bench.stored().relations.len(), count + 1);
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
    bench.press("4", true);
    bench.fill("问题", "艾琳为什么追查矿脉？");
    bench.click("发送");
    bench.wait("回答完成", |bench| bench.sees("存为词条"));
    let job = bench.ui().jobs.get_untracked().remove(0);
    assert_eq!(job.status, "succeeded");
    assert!(job.references.iter().any(|item| item.title == "艾琳"));

    bench.click("存为词条");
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
    bench.press("4", true);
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
    bench.open("组织", "银港商会");
    let before = bench.stored().references.len();
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("常与@");
    bench.mention_menu();
    let caret = bench.caret();
    let row = bench
        .nodes()
        .into_iter()
        .filter(|node| node.role == "list-item" && node.bounds.x > 300.0)
        .map(|node| node.bounds)
        .find(|bounds| (240.0..280.0).contains(&bounds.width))
        .expect("菜单没有展开");
    assert!(
        (row.x - caret.x).abs() < 12.0 && (0.0..24.0).contains(&(row.y - caret.y - caret.height)),
        "菜单不在光标下方：{row:?} {caret:?}"
    );
    bench.type_text("艾");
    bench.press("Enter", false);
    bench.type_text("交涉。");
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

    bench.open("角色", "艾琳");
    bench.assert_sees("处提到艾琳");
    bench.write("名称", "艾琳娜");
    bench.leave();
    assert!(text(&bench).ends_with("常与艾琳娜交涉。"));
}

#[test]
fn a_character_passage_mentions_and_opens_an_object() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.write("目标", "@北方");
    bench.press("Enter", false);
    bench.leave();
    let stored = bench.stored();
    let ron = stored.characters.iter().find(|item| item.name == "罗恩");
    let ron = ron.unwrap();
    assert_eq!(entry_rich_text_to_plain_text(&ron.goals), "北方城墙");
    assert!(stored
        .references
        .iter()
        .any(|item| { item.source.entity_id == ron.id && item.target.entity_type == "entry" }));
    // 没在写的时候，点引用直接打开对象。
    bench.focus("目标");
    assert_eq!(bench.ui().editing_title(), "北方城墙");
}

#[test]
fn a_mention_without_a_match_creates_the_object() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.write("目标", "找到@沉船湾");
    bench.press("Enter", false);
    bench.leave();
    let stored = bench.stored();
    let bay = stored.entries.iter().find(|item| item.title == "沉船湾");
    let bay = bay.expect("应新建词条");
    assert_eq!(bay.status, "draft");
    assert!(stored
        .references
        .iter()
        .any(|item| item.target.entity_id == bay.id));
}

#[test]
fn clicking_a_candidate_inserts_it_and_keeps_typing_in_the_body() {
    let mut bench = Bench::sample();
    bench.open("物品", "月光金属");
    assert!(!bench.ui().dirty());
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("@罗");
    bench.mention_menu();
    bench.click("罗恩");
    bench.type_text("知情。");
    let body = bench.ui().forms.get_untracked().entry.body;
    assert_eq!(body.objects().len(), 2);
    assert!(body.text().ends_with("知情。"), "{}", body.text());
}

#[test]
fn escape_closes_the_mention_menu_and_keeps_the_text() {
    let mut bench = Bench::sample();
    bench.open("组织", "银港商会");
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
    bench.open("角色", "罗恩");
    bench.menu("属性");
    bench.write("阵营", "银港");
    bench.click("银港商会");
    bench.leave();
    assert_eq!(faction(&bench, "罗恩"), ("银港商会".into(), true));

    bench.click("打开 银港商会");
    bench.assert_sees("另有 1 处提到银港商会");
    bench.write("名称", "银港总商会");
    bench.leave();
    assert_eq!(faction(&bench, "罗恩"), ("银港总商会".into(), true));

    bench.open("角色", "罗恩");
    bench.menu("属性");
    bench.write("阵营", "独行");
    bench.leave();
    assert_eq!(faction(&bench, "罗恩"), ("独行".into(), false));
}

#[test]
fn audit_turns_matching_text_into_a_link() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.menu("属性");
    bench.write("阵营", "银港商会");
    bench.leave();
    let links = bench.stored().references.len();
    bench.click("检查");
    assert!(!bench.sees("阵营可以改为引用"), "建议先收着");
    bench.click("建议");
    bench.assert_sees("阵营可以改为引用");
    bench.click("改为引用");
    assert_eq!(bench.stored().references.len(), links + 1);
    assert!(!bench.sees("阵营可以改为引用"));
}

#[test]
fn a_conflict_is_settled_without_leaving_the_audit() {
    let mut bench = Bench::sample();
    let certain = |bench: &Bench, object: &str| {
        let rules = bench.stored().axioms;
        rules
            .iter()
            .find(|rule| rule.object == object)
            .unwrap()
            .certainty
            == 1.0
    };
    // 规则的档案开着，处理完再回去看到的是新的说法。
    bench.open("规则", "银港 冬季状态 全年通航");
    bench.click("检查");
    bench.click("以封冻三个月为准");
    assert!(certain(&bench, "封冻三个月") && !certain(&bench, "全年通航"));
    bench.assert_sees("没有要处理的问题。");
    bench.open("规则", "银港 冬季状态 全年通航");
    bench.assert_sees("只是传闻，与确定的“银港 冬季状态 封冻三个月”说法不同。");
    bench.click("撤销");
    assert!(certain(&bench, "全年通航"));
    assert!(!bench.sees("只是传闻，与确定的“银港 冬季状态 封冻三个月”说法不同。"));
}

#[test]
fn a_rule_is_either_certain_or_a_rumor() {
    let mut bench = Bench::sample();
    bench.open("规则", "银港 冬季状态 全年通航");
    bench.menu("属性");
    bench.click("确定度");
    bench.click("传闻");
    bench.leave();
    bench.assert_sees("只是传闻，与确定的“银港 冬季状态 封冻三个月”说法不同。");
    let rumors = bench.stored().axioms;
    assert_eq!(rumors.iter().filter(|rule| rule.certainty < 1.0).count(), 1);
}

#[test]
fn keeping_both_needs_a_reason_and_can_be_taken_back() {
    let mut bench = Bench::sample();
    bench.click("检查");
    bench.click("都保留");
    bench.press("Enter", false);
    assert!(bench.stored().waivers.is_empty());
    bench.press("Escape", false);
    bench.click("都保留");
    bench.type_text("账册是伪造的");
    bench.press("Enter", false);
    assert_eq!(bench.stored().waivers[0].reason, "账册是伪造的");
    bench.assert_sees("没有要处理的问题。");
    bench.click("有意保留");
    bench.assert_sees("账册是伪造的");
    bench.click("重新提醒");
    assert!(bench.stored().waivers.is_empty());
    assert!(!bench.sees("没有要处理的问题。"));
}

#[test]
fn settling_one_issue_opens_the_next() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.menu("删除");
    bench.click("检查");
    bench.assert_sees("以全年通航为准");
    assert!(!bench.sees("去掉引用"));
    bench.click("以全年通航为准");
    let relations = bench.stored().relations.len();
    bench.click("去掉引用");
    assert_eq!(bench.stored().relations.len(), relations - 1);
    bench.assert_sees("没有要处理的问题。");
    bench.click_last("撤销");
    assert_eq!(bench.stored().relations.len(), relations);
    bench.click("「罗恩」已经删除，还有地方用到");
    bench.click("恢复「罗恩」");
    assert!(bench
        .stored()
        .characters
        .iter()
        .any(|item| item.name == "罗恩"));
}

#[test]
fn history_shows_what_changed_and_restores_it() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("罗恩");
    bench.click("修改历史");
    bench.assert_sees("还没有修改过。保存修改后，之前的内容会留在这里。");
    let original = bench.ui().forms.get_untracked().character.motivations;

    bench.write("动机", "弥补过错");
    bench.leave();
    bench.assert_sees("改了动机");
    bench.click("最初的内容");
    bench.assert_sees(original.text());

    // 恢复之前先保存正在写的内容，因此随时能找回来。
    bench.write("目标", "刚写的目标");
    bench.click("恢复到这一版");
    let form = bench.ui().forms.get_untracked().character;
    assert_eq!(form.motivations.text(), original.text());
    assert_ne!(form.goals.text(), "刚写的目标");
    bench.assert_sees("改了动机、目标");
    bench.assert_sees("恢复了旧版本");
    assert!(!bench.ui().dirty());
}

#[test]
fn a_daily_backup_restores_every_project() {
    // 示例项目建好后又打开了一次，因此已有当天的备份。
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("罗恩");
    bench.write("名称", "改坏了");
    bench.leave();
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
fn a_recorded_change_shows_in_the_state_and_can_be_undone() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.assert_sees("被停职");
    bench.menu("记录变化");
    bench
        .ui()
        .change
        .update(|form| form.event = Some(event_id(&bench, "饥荒之夜")));
    bench.fill("变成什么状况", "重获信任");
    bench.click("保存变化");
    bench.assert_sees("重获信任");
    let recorded = bench.stored().changes.len();

    bench.open("事件", "饥荒之夜");
    bench.click("删除变化");
    assert_eq!(bench.stored().changes.len(), recorded - 1);
    bench.click("撤销");
    assert_eq!(bench.stored().changes.len(), recorded);
}

fn event_id(bench: &Bench, title: &str) -> String {
    let events = bench.library().events;
    events
        .into_iter()
        .find(|event| event.title == title)
        .unwrap()
        .id
}

fn look_at(bench: &mut Bench, event: &str) {
    let id = event_id(bench, event);
    bench.ui().moment.set(Some(id.as_str().into()));
    bench.settle();
}

#[test]
fn looking_back_shows_that_time_and_is_read_only() {
    let mut bench = Bench::sample();
    bench.open("角色", "艾琳");
    bench.assert_sees("在银港。");
    bench.assert_sees("添加关系");
    look_at(&mut bench, "矿脉失窃");
    bench.assert_sees("正在看「矿脉失窃」之后的艾琳");
    bench.assert_sees("守夜人的代理指挥。");
    for gone in ["在银港。", "添加关系", "记录变化"] {
        assert!(!bench.sees(gone), "{gone}");
    }
    bench.click("回到现在");
    bench.assert_sees("在银港。");
    bench.click("守夜人的代理指挥，");
    assert_eq!(
        bench.ui().current().unwrap().entity_id,
        event_id(&bench, "矿脉失窃")
    );
}

fn order(bench: &Bench) -> Vec<String> {
    let library = bench.stored();
    ameya_core::services::timeline::Timeline::new(&library)
        .events()
        .iter()
        .map(|event| event.title.clone())
        .collect()
}

#[test]
fn the_timeline_follows_one_person_and_reorders_from_the_keyboard() {
    let mut bench = Bench::sample();
    bench.press("2", true);
    let before = order(&bench);
    assert_eq!(bench.rows(), before);
    bench.tab_to(&before[0]);
    bench.alt("ArrowDown");
    let after = order(&bench);
    assert_eq!((&after[0], &after[1]), (&before[1], &before[0]));
    bench.tab_to(&before[0]);
    bench.alt("ArrowUp");
    assert_eq!(order(&bench), before);

    let erin = bench.library().characters;
    let ron = erin.iter().find(|item| item.name == "罗恩").unwrap();
    bench
        .ui()
        .timeline_who
        .set(Some(format!("character:{}", ron.id).into()));
    bench.settle();
    assert!(bench.rows().len() < before.len());
    bench.assert_sees("被停职");
}

#[test]
fn an_event_can_leave_the_order() {
    let mut bench = Bench::sample();
    bench.open("事件", "饥荒之夜");
    bench.menu("属性");
    bench.click("先后");
    bench.click("还没排时间");
    assert!(!order(&bench).contains(&"饥荒之夜".into()));
    bench.open("角色", "艾琳");
    assert!(!bench.sees("在银港。"));
    bench.press("2", true);
    bench.assert_sees("还没排时间");
}

#[test]
fn characters_are_found_by_what_happened_to_them() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.click("筛选和排序");
    bench.click("状况");
    bench.click("被停职");
    assert_eq!(bench.rows(), ["罗恩"]);
}

#[test]
fn a_list_narrows_and_sorts_until_another_shelf_opens() {
    let mut bench = Bench::sample();
    bench.click("角色");
    let all = bench.rows();
    assert!(all.len() > 1, "{all:?}");
    let faction = |bench: &Bench, name: &str| {
        let library = bench.library();
        let found = library.characters.iter().find(|item| item.name == name);
        found.unwrap().faction.clone()
    };
    let wanted = faction(&bench, "罗恩");
    bench.click("筛选和排序");
    bench.click("阵营");
    bench.click(&wanted);
    let shown = bench.rows();
    assert!(shown.contains(&"罗恩".into()) && shown.len() < all.len());
    assert!(shown.iter().all(|name| faction(&bench, name) == wanted));

    // 打开一个对象再回来，条件还在。
    bench.click("罗恩");
    bench.click("角色");
    assert_eq!(bench.rows(), shown);

    bench.click("筛选和排序");
    assert_eq!(bench.rows().len(), all.len());
    bench.click("筛选和排序");
    bench.click("排序");
    bench.click("名称");
    let mut sorted = all.clone();
    sorted.sort();
    assert_eq!(bench.rows(), sorted);
    bench.click("事件");
    assert!(!bench.ui().refined());
}

#[test]
fn picked_objects_change_together_and_undo_together() {
    let mut bench = Bench::sample();
    bench.click("角色");
    bench.pick("艾琳");
    bench.pick("罗恩");
    assert!(bench.ui().editor.get_untracked().is_none());
    bench.assert_sees("已选 2 项");
    let tagged = |bench: &Bench| {
        let stored = bench.stored();
        let tagged = |tags: &[String]| tags.iter().any(|tag| tag == "主角");
        stored
            .characters
            .iter()
            .filter(|item| tagged(&item.tags))
            .count()
    };
    bench.click("加标签");
    bench.type_text("主角");
    bench.press("Enter", false);
    assert_eq!(tagged(&bench), 2);
    bench.assert_sees("已给 2 项加上标签「主角」");
    assert!(bench.ui().picked.get_untracked().is_empty());

    // 撤销时打开着其中一个：档案跟着更新，之后的保存不会把标签写回去。
    bench.click("艾琳");
    bench.click("撤销");
    assert_eq!(tagged(&bench), 0);
    bench.write("动机", "撤销之后写的");
    bench.leave();
    assert_eq!(tagged(&bench), 0);

    bench.click("地点");
    let places = bench.rows();
    bench.pick(&places[0]);
    bench.click("改类型");
    bench.type_text("组织");
    bench.press("Enter", false);
    assert!(!bench.rows().contains(&places[0]));
    bench.click("撤销");
    assert_eq!(bench.rows().len(), places.len());

    bench.pick(&places[0]);
    bench.press("Escape", false);
    assert!(bench.ui().picked.get_untracked().is_empty());
    bench.pick(&places[0]);
    bench.click("删除");
    assert!(!bench.rows().contains(&places[0]));
    bench.click("撤销");
    assert_eq!(bench.rows().len(), places.len());
}

#[test]
fn pasted_names_become_mentions_after_one_confirmation() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.write("目标", "带艾琳回银港商会，再见艾琳。罗恩独自离开");
    bench.assert_sees("发现 3 个可引用的名称：艾琳、银港商会");
    bench.click("转为引用");
    assert!(!bench.sees("可引用的名称"));
    bench.type_text("了。");
    let goals = bench.ui().forms.get_untracked().character.goals;
    assert_eq!(goals.objects().len(), 3);
    bench.leave();
    let stored = bench.stored();
    let ron = stored.characters.iter().find(|item| item.name == "罗恩");
    let ron = ron.unwrap();
    assert_eq!(
        entry_rich_text_to_plain_text(&ron.goals),
        "带艾琳回银港商会，再见艾琳。罗恩独自离开了。"
    );
    let targets = stored
        .references
        .iter()
        .filter(|item| item.source.entity_id == ron.id && item.field == "mention")
        .count();
    assert!(targets >= 2);
}

const OLD_NOTES: &str = "# 人物\n## 塞拉\n左手有烧伤。\n## 老塞拉\n账房的前任。\n## 维恩\n别名：渡鸦\n\n情报贩子，常在银港出没。\n# 北湾\n冬季封冻的渔港。";

fn paste_notes(bench: &mut Bench) {
    bench.press("k", true);
    bench.type_text("导入设定");
    bench.press("Enter", false);
    bench.fill("旧设定", OLD_NOTES);
    bench.click_last("导入");
    bench.assert_sees("待确认 4 条");
}

#[test]
fn old_settings_are_confirmed_before_they_join_the_library() {
    let mut bench = Bench::sample();
    let before = bench.stored();
    paste_notes(&mut bench);
    assert_eq!(bench.stored(), before);
    bench.assert_sees("补充到已有的「塞拉」");
    bench.assert_sees("可能和已有的「塞拉」重复");
    bench.assert_sees("加入 3 项");

    bench.click("加入「北湾」");
    bench.assert_sees("加入 2 项");
    bench.click("加入 2 项");
    bench.assert_sees("已加入 1 项，补充 1 项");
    let after = bench.stored();
    assert_eq!(after.characters.len(), before.characters.len() + 1);
    assert_eq!(after.entries, before.entries);

    bench.click("撤销");
    bench.assert_sees("待确认 4 条");
    assert_eq!(bench.stored().characters.len(), before.characters.len());
}

#[test]
fn a_pending_item_can_be_corrected_before_joining() {
    let mut bench = Bench::sample();
    paste_notes(&mut bench);
    bench.click("北湾");
    bench.assert_sees("冬季封冻的渔港。");
    bench.click("类型");
    bench.click_last("地点");
    bench.focus("名称");
    bench.fill("名称", "北湾渔港");
    bench.press("Enter", false);
    bench.assert_sees("加入「北湾渔港」");
    bench.click("加入 3 项");
    let stored = bench.stored();
    let bay = stored
        .entries
        .iter()
        .find(|entry| entry.title == "北湾渔港");
    assert_eq!(bay.unwrap().entry_type, "地点");

    // 全部处理完之前可以整组移除，也能撤销。
    bench.click("移除这一组");
    assert!(!bench.sees("待确认"));
    bench.click_last("撤销");
    bench.click("待确认");
    bench.assert_sees("待确认 1 条");
}

#[test]
fn without_a_project_importing_a_file_creates_one() {
    let mut bench = Bench::empty();
    let path = bench.dir.path().join("南境设定.md");
    std::fs::write(&path, OLD_NOTES).unwrap();
    bench.click("导入已有设定");
    bench
        .host()
        .set_file_dialog(HeadlessFileDialog::Select(vec![path]));
    bench.click("选择文件…");
    bench.wait("读完文件", |bench| bench.sees("待确认 4 条"));
    let projects = bench.ui().projects.get_untracked();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "南境设定");
    bench.assert_sees("加入 4 项");
}

#[test]
fn recognition_says_what_will_be_sent_and_failures_can_be_retried() {
    let mut bench = Bench::sample();
    paste_notes(&mut bench);
    bench.click("用 AI 识别");
    bench.assert_sees("还没有启用 AI 服务");

    let mut bench = Bench::with_ai(ThemePreference::Light);
    paste_notes(&mut bench);
    bench.click("用 AI 识别");
    bench.assert_sees("用 AI 识别类型和字段");
    bench.click("取消");
    assert!(bench.ui().jobs.with(|jobs| jobs.is_empty()));
    bench.click("用 AI 识别");
    bench.click("发送并识别");
    // 固定回答不是要求的格式，内容保持原样。
    bench.wait("识别结束", |bench| bench.sees("识别设定失败"));
    bench.assert_sees("待确认 4 条");
}

fn preview_reads(bench: &Bench, text: &str) -> bool {
    bench.nodes().iter().any(|node| {
        node.role == "text"
            && node
                .label
                .as_deref()
                .is_some_and(|label| label.contains(text))
    })
}

#[test]
fn search_reads_an_object_without_leaving_the_page() {
    let mut bench = Bench::sample();
    bench.open("角色", "罗恩");
    bench.press("k", true);
    bench.type_text("城墙");
    let found = |bench: &Bench| bench.ui().finder.selected.get_untracked();
    let wall = summary(&bench, "北方城墙");
    assert!(preview_reads(&bench, &wall));
    bench.press("ArrowDown", false);
    assert_eq!(found(&bench), 1);
    assert!(!preview_reads(&bench, &wall));
    bench.press("ArrowUp", false);
    assert!(preview_reads(&bench, &wall));
    bench.press("Escape", false);
    assert!(!bench.dialog_open());
    assert_eq!(bench.ui().editing_title(), "罗恩");
}

#[test]
fn a_clicked_result_is_read_first_and_opened_on_the_second_click() {
    let mut bench = Bench::sample();
    bench.press("k", true);
    bench.type_text("城墙");
    let second = palette_rows(&bench).remove(1);
    bench.click_result(&second);
    assert!(bench.dialog_open());
    assert_eq!(bench.ui().finder.selected.get_untracked(), 1);
    // 点过之后还能接着用方向键。
    bench.press("ArrowUp", false);
    assert_eq!(bench.ui().finder.selected.get_untracked(), 0);
    bench.press("ArrowDown", false);
    bench.click_result(&second);
    assert!(!bench.dialog_open());
    assert_eq!(bench.ui().editing_title(), second);
}

#[test]
fn the_selected_result_stays_in_view() {
    let mut bench = Bench::sample();
    bench.press("k", true);
    bench.press("ArrowUp", false);
    let last = bench.ui().finder.selected.get_untracked();
    assert!(last > 15, "列表比对话框长");
    bench.revealed();
    let nodes = bench.nodes();
    let dialog = nodes.iter().find(|node| node.role == "dialog").unwrap();
    let row = nodes.iter().rfind(|node| node.role == "list-item").unwrap();
    assert!(
        row.bounds.y + row.bounds.height <= dialog.bounds.y + dialog.bounds.height,
        "{:?} {:?}",
        row.bounds,
        dialog.bounds
    );
}

fn palette_rows(bench: &Bench) -> Vec<String> {
    let query = bench.ui().finder.query.get_untracked();
    objects_found(&query, &[], &objects(&bench.library()), &[])
        .into_iter()
        .map(|found| found.label)
        .collect()
}

#[test]
fn a_note_becomes_an_object_without_leaving_the_page() {
    let mut bench = Bench::sample();
    bench.open("地点", "北方城墙");
    bench.press("n", true);
    bench.type_text("灯塔");
    bench.press("Enter", false);
    bench.type_text("由@罗恩");
    bench.mention_menu();
    bench.press("Enter", false);
    bench.type_text("看守，听命于@塞拉");
    bench.mention_menu();
    // `Esc` 先收起菜单，纸还在。
    bench.press("Escape", false);
    assert!(bench.dialog_open());
    bench.press("Enter", true);
    assert!(!bench.dialog_open());
    assert_eq!(bench.ui().editing_title(), "北方城墙");
    let stored = bench.stored();
    let entry = stored.entries.iter().find(|item| item.title == "灯塔");
    let entry = entry.expect("记下了灯塔");
    assert_eq!(entry.entry_type, "地点");
    let ron = stored
        .characters
        .iter()
        .find(|item| item.name == "罗恩")
        .unwrap();
    assert!(stored
        .references
        .iter()
        .any(|item| item.source.entity_id == entry.id && item.target.entity_id == ron.id));

    bench.click_last("撤销");
    assert!(!titled(&bench, "灯塔"));
    assert_eq!(bench.ui().editing_title(), "北方城墙");
}

#[test]
fn a_note_about_a_known_alias_is_added_to_that_object() {
    let mut bench = Bench::sample();
    bench.open("角色", "艾琳");
    bench.press("n", true);
    bench.type_text("守夜人队长");
    bench.assert_sees("已有「艾琳」");
    // 没有内容时没有可追加的。
    bench.press("Enter", true);
    assert!(bench.dialog_open());
    bench.press("Enter", false);
    bench.type_text("怕黑。");
    bench.click("追加到简介");
    let erin = |bench: &Bench| {
        let characters = bench.stored().characters;
        let erin = characters.into_iter().find(|item| item.name == "艾琳");
        erin.unwrap().summary
    };
    assert!(erin(&bench).contains("怕黑。"));
    bench.assert_sees("怕黑。");
    bench.click_last("撤销");
    assert!(!erin(&bench).contains("怕黑。"));
}

#[test]
fn a_half_written_note_is_kept_until_it_is_finished_or_the_project_changes() {
    let mut bench = Bench::sample();
    bench.press("n", true);
    bench.type_text("灯塔");
    bench.press("Escape", false);
    assert!(!bench.dialog_open());
    bench.press("n", true);
    assert_eq!(bench.ui().note.get_untracked().title, "灯塔");
    bench.press("Escape", false);
    let project = bench.ui().project_id.get_untracked().unwrap();
    bench.click("北境纪事");
    bench.click("归档当前项目");
    let library = open_studio(bench.dir.path())
        .unwrap()
        .snapshot(&project)
        .unwrap();
    assert!(objects(&library).iter().any(|row| row.title == "灯塔"));
    assert!(bench.ui().note.get_untracked().is_blank());
}

#[test]
fn the_mini_window_searches_and_takes_notes_beside_the_main_one() {
    let mut bench = Bench::sample();
    let main = bench.window;
    bench.open_mini();
    assert_ne!(bench.window, main);
    bench.type_text("塞拉");
    let sera = summary(&bench, "塞拉");
    assert!(preview_reads(&bench, &sera));
    bench.press("Enter", false);
    assert_eq!(bench.ui().editing_title(), "塞拉");

    bench.press("n", true);
    bench.type_text("灯塔");
    bench.press("Enter", false);
    bench.type_text("北@罗恩");
    bench.mention_menu();
    bench.press("Enter", false);
    bench.press("Enter", true);
    bench.assert_sees("已记下「灯塔」");
    assert!(titled(&bench, "灯塔"));
    // 接着记下一条，不用再点。
    bench.type_text("渡口");
    assert_eq!(bench.ui().note.get_untracked().title, "渡口");
    bench.click_last("撤销");
    assert!(!titled(&bench, "灯塔"));

    bench.close();
    assert!(bench.mini().is_none());
    assert_eq!(bench.ui().note.get_untracked().title, "渡口");
    bench.window = main;
    bench.click("时间线");
    bench.open_mini();
}

#[test]
fn quitting_keeps_a_half_written_note_and_closes_the_mini_window() {
    let mut bench = Bench::sample();
    let main = bench.window;
    bench.open_mini();
    bench.press("n", true);
    bench.type_text("灯塔");
    bench.window = main;
    bench.close();
    assert!(bench.mini().is_none());
    assert!(bench.ui().note.get_untracked().is_blank());
    let stored = bench.stored();
    assert!(
        stored.entries.iter().any(|item| item.title == "灯塔")
            || stored.characters.iter().any(|item| item.name == "灯塔")
    );
}

fn titled(bench: &Bench, title: &str) -> bool {
    objects(&bench.stored())
        .iter()
        .any(|row| row.title == title)
}

fn summary(bench: &Bench, title: &str) -> String {
    let rows = objects(&bench.stored());
    let row = rows.into_iter().find(|row| row.title == title);
    row.unwrap().summary
}

// ---- 章节 ----

const SUSPENDED: &str = "罗恩这时已经被停职，不能再指挥守夜人。";
const FROZEN: &str = "隆冬时银港封冻，粮船进不了港。";

fn checked_chapter(theme: ThemePreference) -> Bench {
    let mut bench = Bench::with_ai(theme);
    bench.click("检查");
    bench.click("章节");
    bench.click("第一章 封港之前");
    bench.click_last("检查");
    bench.click("发送并检查");
    bench.wait("检查结束", |bench| bench.sees(SUSPENDED));
    bench
}

#[test]
fn a_chapter_check_explains_one_conflict_at_a_time() {
    let mut bench = Bench::with_ai(ThemePreference::Light);
    bench.click("检查");
    bench.click("章节");
    bench.assert_sees("还没检查。");
    bench.click("第一章 封港之前");
    bench.click_last("检查");
    let sending = bench.ui().confirmation.get_untracked().unwrap().detail;
    assert!(sending.contains("字正文和"), "{sending}");
    bench.click("取消");
    assert!(bench.ui().jobs.with(Vec::is_empty));
    bench.click_last("检查");
    bench.click("发送并检查");
    bench.wait("检查结束", |bench| bench.sees(SUSPENDED));

    bench.assert_sees("「罗恩」里写着：被停职，拒绝作证。");
    assert!(!bench.sees(FROZEN), "一次只说明一处");
    assert!(!bench.sees("塞拉不识字"), "捏造的依据不显示");
    bench.click("下一处");
    bench.assert_sees(FROZEN);
    // 点正文里的原句切换过去。
    bench.click_in("有矛盾的一段", (240.0, 15.0));
    bench.assert_sees(SUSPENDED);

    bench.click("都保留");
    bench.fill("保留的原因", "他在违抗命令");
    bench.click("保留");
    bench.assert_sees(FROZEN);
    bench.click("改正文");
    bench.assert_sees("你决定改正文。");
    assert!(!bench.sees("下一处"));
    bench.click("北境纪事");
    bench.press("Escape", false);
    bench.click("关闭面板");
    assert!(!bench.sees("你决定改正文。"));

    bench.click_last("检查");
    bench.press("Escape", false);
    bench.ui().chapter_open.set(None);
    bench.settle();
    bench.assert_sees("矛盾都处理过了。");
    bench.click("待确认");
    bench.assert_sees("灰鸦驿站");
}

#[test]
fn changing_the_setting_marks_the_chapter() {
    let mut bench = checked_chapter(ThemePreference::Light);
    bench.click("改设定");
    assert_eq!(bench.ui().area.get_untracked(), Area::Library);
    bench.write("目标", "重新掌管城墙");
    bench.click("检查");
    bench.assert_sees("设定已变：「罗恩」在检查后改过，建议重新检查。");
    bench.assert_sees("你决定改设定。");
}

#[test]
fn chapters_are_split_replaced_and_deleted() {
    let mut bench = checked_chapter(ThemePreference::Light);
    let body = bench.ui().chapters.get_untracked()[0].chapter.body.clone();
    bench.click("更多操作");
    bench.click("改名或替换正文…");
    bench.fill("名称", "第一章 码头");
    bench.fill("正文", &body.replace("三艘粮船刚刚靠岸", "码头空无一人"));
    bench.click("保存");
    bench.assert_sees("第一章 码头");
    bench.assert_sees("结果可能过时");
    bench.click("已不在正文中");
    bench.assert_sees("“三艘粮船刚刚靠岸”");
    bench.click("撤销");
    assert!(!bench.sees("已不在正文中"));

    bench.click("更多操作");
    bench.click("删除这一章");
    assert!(bench.ui().chapters.with(Vec::is_empty));
    bench.click("撤销");
    bench.click("添加章节");
    bench.fill(
        "正文",
        "第二章 账册\n塞拉翻开账册。\n第三章 冻港\n海面结了冰。",
    );
    bench.click_last("添加");
    for title in ["第一章 码头", "第二章 账册", "第三章 冻港"] {
        bench.assert_sees(title);
    }
    bench.click("第三章 冻港");
    bench.assert_sees("海面结了冰。");
    let chapters = bench.ui().chapters.get_untracked();
    assert!(chapters[0].chapter.event_id.is_some());
    assert_eq!(chapters[2].chapter.event_id, chapters[0].chapter.event_id);
}

#[test]
fn search_reads_chapters_too() {
    let mut bench = Bench::sample();
    bench.press("k", true);
    bench.type_text("灰鸦驿站");
    assert!(preview_reads(&bench, "在灰鸦驿站换了马"));
    bench.press("Enter", false);
    assert_eq!(bench.ui().area.get_untracked(), Area::Audit);
    bench.assert_sees("第二天傍晚赶到银港");
}
