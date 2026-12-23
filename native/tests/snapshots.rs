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
    bench.click("艾琳");
    shot(&mut bench, tag, "character");
    bench.click("关系");
    shot(&mut bench, tag, "relations");
    bench.click("添加关系");
    shot(&mut bench, tag, "relation-form");
    bench.click("成长");
    shot(&mut bench, tag, "growth");
    bench.click("词条");
    bench.click("月光金属");
    bench.click("关系");
    shot(&mut bench, tag, "suggestions");
    bench.click("北方城墙");
    bench.click("档案");
    bench.fill("标题", "北方长城");
    shot(&mut bench, tag, "entry");
    bench.click("事件");
    shot(&mut bench, tag, "leaving");
    bench.click("放弃修改");
    bench.click("饥荒之夜");
    shot(&mut bench, tag, "event");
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
    bench.press("5", true);
    bench.fill("问题", "罗恩会信任北境吗？");
    bench.click("发送");
    bench.wait("回答完成", |bench| bench.sees("存为词条"));
    shot(&mut bench, tag, "assistant");
    bench.click("任务记录");
    shot(&mut bench, tag, "jobs");
    bench.click("推演");
    shot(&mut bench, tag, "simulation");
    bench.click("设置");
    shot(&mut bench, tag, "settings-providers");
    for (page, name) in [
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
