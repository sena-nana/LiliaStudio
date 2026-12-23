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
    bench.click("艾琳");
    shot(&mut bench, tag, "character");
    bench.click("关系");
    shot(&mut bench, tag, "relations");
    bench.click("添加关系");
    shot(&mut bench, tag, "relation-form");
    bench.click("成长");
    bench.click("添加变化");
    shot(&mut bench, tag, "growth");
    bench.click("问助手");
    shot(&mut bench, tag, "beside");
    bench.click("月光金属");
    bench.click("关系");
    shot(&mut bench, tag, "suggestions");
    bench.click("关闭面板");
    bench.focus("正文");
    bench.press("End", true);
    bench.type_text("由@");
    bench.press("Shift", false);
    shot(&mut bench, tag, "mention-menu");
    bench.press("Enter", false);
    shot(&mut bench, tag, "mention");
    bench.click("撤销修改");
    bench.click("北方城墙");
    bench.fill("标题", "北方长城");
    shot(&mut bench, tag, "entry");
    bench.click("事件");
    shot(&mut bench, tag, "leaving");
    bench.click("放弃修改");
    bench.click("饥荒之夜");
    shot(&mut bench, tag, "event");
    bench.click("规则");
    bench.click("新建规则");
    shot(&mut bench, tag, "axiom");
    bench.press("k", true);
    bench.type_text("城墙");
    shot(&mut bench, tag, "palette");
}

fn areas(theme: ThemePreference, tag: &str) {
    let mut bench = Bench::with_ai(theme);
    for (key, name) in [("2", "graph"), ("3", "timeline"), ("4", "audit")] {
        bench.press(key, true);
        shot(&mut bench, tag, name);
    }
    bench.click("北境纪事");
    shot(&mut bench, tag, "project-menu");
    bench.click("编辑当前项目…");
    shot(&mut bench, tag, "project-dialog");
    bench.click("取消");
    bench.click("罗恩");
    bench.click("更多操作");
    bench.click("在图谱中查看");
    shot(&mut bench, tag, "graph-node");
    bench.press("5", true);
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
    bench.click("矿脉失窃");
    shot(&mut bench, tag, "link-field");
    bench.click("罗恩");
    bench.fill("阵营", "银");
    shot(&mut bench, tag, "link-candidates");
    bench.fill("阵营", "银港商会");
    bench.click("保存");
    bench.click("审计");
    shot(&mut bench, tag, "link-audit");
    bench.click("罗恩");
    bench.fill("动机", "弥补过错");
    bench.click("保存");
    bench.click("更多操作");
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
