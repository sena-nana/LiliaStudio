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
    shot(&mut bench, tag, "growth");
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
