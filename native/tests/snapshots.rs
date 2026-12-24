//! 截图供人工检查：`AMEYA_SHOTS=目录 cargo test -p ameya-nana --test snapshots -- --ignored`

mod support;

use std::path::PathBuf;

use ameya_core::studio::ThemePreference;
use support::Bench;

fn shot(bench: &mut Bench, theme: &str, name: &str) {
    let dir = PathBuf::from(std::env::var("AMEYA_SHOTS").expect("设置 AMEYA_SHOTS 为输出目录"));
    std::fs::create_dir_all(&dir).unwrap();
    bench.screenshot(&dir.join(format!("{theme}-{name}.png")));
}

fn library(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    bench.click("角色");
    shot(&mut bench, tag, "collection");
    bench.click("筛选和排序");
    bench.pick("艾琳");
    bench.pick("罗恩");
    bench.click("加标签");
    shot(&mut bench, tag, "collection-picked");
    bench.press("Escape", false);
    bench.press("Escape", false);
    bench.click("筛选和排序");
    bench.click("艾琳");
    shot(&mut bench, tag, "character");
    bench.focus("简介");
    shot(&mut bench, tag, "writing");
    bench.leave();
    bench.menu("属性");
    shot(&mut bench, tag, "details");
    bench.menu("添加关系");
    bench.revealed();
    shot(&mut bench, tag, "relation-form");
    bench.click("取消");
    bench.menu("记录变化");
    bench.revealed();
    shot(&mut bench, tag, "change-form");
    bench.click("问助手");
    shot(&mut bench, tag, "beside");
    bench.click("关闭面板");
    bench.open("物品", "月光金属");
    shot(&mut bench, tag, "entry");
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("由@");
    bench.mention_menu();
    shot(&mut bench, tag, "mention-menu");
    bench.press("Enter", false);
    shot(&mut bench, tag, "mention");
    bench.type_text("交给罗恩，运往银港商会");
    bench.press("Shift", false);
    shot(&mut bench, tag, "names");
    bench.press("Escape", false);
    bench.write("名称", "");
    bench.leave();
    shot(&mut bench, tag, "title-restored");
    bench.open("事件", "饥荒之夜");
    shot(&mut bench, tag, "event");
    bench.menu("属性");
    shot(&mut bench, tag, "event-details");
    let night = bench.library().events;
    let theft = night.iter().find(|item| item.title == "矿脉失窃").unwrap();
    bench.ui().moment.set(Some(theft.id.as_str().into()));
    bench.open("角色", "艾琳");
    shot(&mut bench, tag, "look-back");
    bench.ui().moment.set(Some("".into()));
    bench.click("规则");
    shot(&mut bench, tag, "rules");
    bench.click("新建");
    shot(&mut bench, tag, "axiom");
    bench.press("k", true);
    shot(&mut bench, tag, "recent");
    bench.type_text("城墙");
    shot(&mut bench, tag, "palette");
}

fn areas(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    for (key, name) in [("1", "audit"), ("2", "timeline"), ("3", "graph")] {
        bench.press(key, true);
        shot(&mut bench, tag, name);
    }
    bench.click("显示选项");
    bench.click("全部");
    shot(&mut bench, tag, "graph-all");
    bench.press("2", true);
    let ron = bench.library().characters;
    let ron = ron.iter().find(|item| item.name == "罗恩").unwrap();
    bench
        .ui()
        .timeline_who
        .set(Some(format!("character:{}", ron.id).into()));
    shot(&mut bench, tag, "timeline-ron");
    bench.click("北境纪事");
    shot(&mut bench, tag, "project-menu");
    bench.click("编辑当前项目…");
    shot(&mut bench, tag, "project-dialog");
    bench.click("取消");
    bench.open("角色", "罗恩");
    bench.menu("在图谱中查看");
    shot(&mut bench, tag, "graph-node");
    bench.press("4", true);
    shot(&mut bench, tag, "assistant-empty");
    bench.fill("问题", "罗恩会信任北境吗？");
    bench.click("发送");
    bench.wait("回答完成", |bench| bench.sees("存为词条"));
    shot(&mut bench, tag, "assistant");
    bench.click("任务记录");
    bench.click("罗恩会信任北境吗？");
    shot(&mut bench, tag, "jobs");
    bench.click("推演");
    shot(&mut bench, tag, "simulation");
    bench.click("设置");
    for (page, name) in [
        ("AI 服务", "providers"),
        ("提示词模板", "prompts"),
        ("向量索引", "index"),
        ("数据", "data"),
        ("外观", "appearance"),
    ] {
        bench.click(page);
        if name == "prompts" {
            bench.click("叙事模拟");
        }
        shot(&mut bench, tag, &format!("settings-{name}"));
    }
}

fn links(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    bench.open("事件", "矿脉失窃");
    bench.menu("属性");
    shot(&mut bench, tag, "link-field");
    bench.open("角色", "罗恩");
    bench.menu("属性");
    bench.write("阵营", "银");
    shot(&mut bench, tag, "link-candidates");
    bench.write("阵营", "银港商会");
    bench.click("检查");
    bench.click("建议");
    shot(&mut bench, tag, "link-audit");
    bench.click("都保留");
    bench.type_text("账册是伪造的");
    shot(&mut bench, tag, "audit-keep");
    bench.press("Enter", false);
    bench.open("角色", "塞拉");
    bench.menu("删除");
    bench.click("检查");
    bench.click("有意保留");
    shot(&mut bench, tag, "audit-kept");
    bench.open("角色", "罗恩");
    bench.write("动机", "弥补过错");
    bench.leave();
    bench.click("修改历史");
    bench.click("最初的内容");
    shot(&mut bench, tag, "history");
    bench.click("图谱");
    bench.click("显示提到");
    shot(&mut bench, tag, "link-graph");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn links_light() {
    links(ThemePreference::Light, "light");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn links_dark() {
    links(ThemePreference::Dark, "dark");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn library_light() {
    library(ThemePreference::Light, "light");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn library_dark() {
    library(ThemePreference::Dark, "dark");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn areas_light() {
    areas(ThemePreference::Light, "light");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn areas_dark() {
    areas(ThemePreference::Dark, "dark");
}

fn imports(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    bench.click("北境纪事");
    bench.click("导入设定…");
    shot(&mut bench, tag, "import-dialog");
    bench.fill(
        "旧设定",
        "# 人物\n## 塞拉\n左手有烧伤。\n## 老塞拉\n账房的前任，十年前离开银港。\n## 维恩\n别名：渡鸦\n\n情报贩子，常在银港出没。\n\n- 只收现钱\n- 从不在白天见人\n### 动机\n替妹妹还债。\n# 地点\n## 北湾\n冬季封冻的渔港。",
    );
    bench.click_last("导入");
    shot(&mut bench, tag, "proposals");
    bench.click("维恩");
    shot(&mut bench, tag, "proposal-open");
    bench.click("维恩");
    bench.click("塞拉");
    shot(&mut bench, tag, "proposal-merge");
    bench.click("用 AI 识别");
    shot(&mut bench, tag, "extract-confirm");
    bench.click("取消");
    bench.click("加入 3 项");
    shot(&mut bench, tag, "accepted");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn imports_light() {
    imports(ThemePreference::Light, "light");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn imports_dark() {
    imports(ThemePreference::Dark, "dark");
}

fn chapters(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    bench.click("检查");
    shot(&mut bench, tag, "audit-tabs");
    bench.click("章节");
    shot(&mut bench, tag, "chapters");
    bench.click("添加章节");
    shot(&mut bench, tag, "chapter-add");
    bench.fill(
        "正文",
        "第二章 账册\n塞拉翻开账册。\n第三章 冻港\n海面结了冰。",
    );
    bench.click_last("添加");
    bench.click("第一章 封港之前");
    shot(&mut bench, tag, "chapter-unchecked");
    bench.click_last("检查");
    shot(&mut bench, tag, "chapter-confirm");
    bench.click("发送并检查");
    bench.wait("检查结束", |bench| bench.sees("改正文"));
    shot(&mut bench, tag, "chapter-finding");
    bench.click("都保留");
    shot(&mut bench, tag, "chapter-keep");
    bench.fill("保留的原因", "他在违抗命令");
    bench.click("保留");
    bench.click("改正文");
    shot(&mut bench, tag, "chapter-settled");
    bench.click_in("有矛盾的一段", (240.0, 15.0));
    bench.click("重新处理");
    bench.click("改设定");
    bench.write("目标", "重新掌管城墙");
    bench.click("检查");
    shot(&mut bench, tag, "chapter-outdated");
    bench.ui().chapter_open.set(None);
    shot(&mut bench, tag, "chapters-checked");
    bench.press("k", true);
    bench.type_text("灰鸦");
    shot(&mut bench, tag, "search-chapter");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn chapters_light() {
    chapters(ThemePreference::Light, "light");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn chapters_dark() {
    chapters(ThemePreference::Dark, "dark");
}

fn lookups(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    bench.click("角色");
    bench.press("k", true);
    bench.press("ArrowUp", false);
    bench.revealed();
    shot(&mut bench, tag, "search-last");
    bench.type_text("商会");
    shot(&mut bench, tag, "search");
    bench.press("Escape", false);
    bench.press("n", true);
    shot(&mut bench, tag, "note-blank");
    bench.type_text("守夜人队长");
    bench.press("Enter", false);
    bench.type_text("从小怕黑，只对@罗");
    bench.mention_menu();
    shot(&mut bench, tag, "note-mention");
    bench.press("Enter", false);
    bench.type_text("提起过。");
    shot(&mut bench, tag, "note-known");
    bench.press("Escape", false);
    bench.open_mini();
    bench.type_text("的");
    bench.press("ArrowUp", false);
    bench.revealed();
    shot(&mut bench, tag, "mini-search");
    bench.press("n", true);
    shot(&mut bench, tag, "mini-note");
    bench.click("追加到简介");
    shot(&mut bench, tag, "mini-noted");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn lookups_light() {
    lookups(ThemePreference::Light, "light");
}

#[test]
#[ignore = "生成供人工检查的截图"]
fn lookups_dark() {
    lookups(ThemePreference::Dark, "dark");
}
