//! 无头运行真实应用：同一套状态机、布局和渲染，只替换数据目录与 AI 网关。
#![allow(dead_code)]

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use ameya_core::{
    ai::{
        gateway::{AiGateway, Embeddings},
        openai_compatible::ChatMessage,
        settings::{AiProviderKind, AiProviderSettingsDraft},
    },
    services::library::LibraryProjectSnapshot,
    studio::{Preferences, Studio, ThemePreference},
};
use ameya_nana::{
    app::{AmeyaApp, StudioSource},
    secrets::InMemorySecretStore,
    ui::Ui,
};
use nana_ui::runtime::LayoutBox;
use nana_ui::{
    host_desktop::RuntimeApplication,
    platform::{InputModifiers, KeyState, PointerPhase, WindowDescriptor, WindowEvent, WindowId},
};
use nana_ui_devtools::{
    agent::{AccessibilityDumpNode, Target},
    headless::{headless_geometry, HeadlessHost, HeadlessOptions},
    offscreen,
};

thread_local! {
    static DIR: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) };
}

pub struct EchoGateway;

impl AiGateway for EchoGateway {
    fn chat(
        &self,
        _: AiProviderKind,
        messages: Vec<ChatMessage>,
        _: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        if messages[0].content.contains("核对小说正文") {
            return Ok(review(&messages[1].content));
        }
        Ok("罗恩会**有条件地**信任北境：\n\n- 他欠艾琳一个人情\n- 粮道仍被王庭控制".into())
    }

    fn embed(&self, _: Vec<String>) -> Result<Embeddings, String> {
        Err("未配置向量模型".into())
    }

    fn embedding_model(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
}

/// 指出示例章节里埋入的两处矛盾、一条新设定，另外捏造一条依据。
fn review(prompt: &str) -> String {
    let source = |title: &str| {
        prompt
            .lines()
            .find(|line| line.starts_with('[') && line.ends_with(&format!("] {title}")))
            .and_then(|line| line[1..].split(']').next())
            .unwrap_or("0")
    };
    let conflict = |quote: &str, note: &str, title: &str, basis: &str| {
        format!(
            r#"{{"kind":"conflict","quote":"{quote}","note":"{note}","source":{},"basis":"{basis}"}}"#,
            source(title)
        )
    };
    let found = [
        conflict(
            "罗恩站在队伍前面，照常点名发令",
            "罗恩这时已经被停职，不能再指挥守夜人。",
            "罗恩",
            "被停职，拒绝作证。",
        ),
        conflict(
            "三艘粮船刚刚靠岸",
            "隆冬时银港封冻，粮船进不了港。",
            "银港 冬季状态 封冻三个月",
            "银港每年冬季封冻三个月，期间没有海运。",
        ),
        conflict("塞拉合上账册", "塞拉不识字。", "塞拉", "塞拉从不识字。"),
        r#"{"kind":"new","quote":"在灰鸦驿站换了马","type":"地点","name":"灰鸦驿站"}"#.into(),
    ];
    format!("[{}]", found.join(","))
}

pub fn open_studio(dir: &Path) -> Result<Studio, String> {
    Studio::open_with_gateway(
        dir.join("data"),
        dir.join("config"),
        Arc::new(InMemorySecretStore::default()),
        Arc::new(EchoGateway),
    )
}

pub struct TestSource;

impl StudioSource for TestSource {
    fn open() -> Result<Studio, String> {
        DIR.with(|dir| open_studio(&dir.borrow()))
    }
}

pub struct Bench {
    host: HeadlessHost<RuntimeApplication<AmeyaApp<TestSource>>>,
    pub dir: tempfile::TempDir,
    /// 后面的操作和检查针对哪扇窗口。
    pub window: WindowId,
}

impl Bench {
    pub fn empty() -> Self {
        Self::start(tempfile::tempdir().unwrap())
    }

    pub fn sample() -> Self {
        let dir = tempfile::tempdir().unwrap();
        open_studio(dir.path())
            .unwrap()
            .create_sample_project()
            .unwrap();
        Self::start(dir)
    }

    pub fn with_ai(theme: ThemePreference) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let studio = open_studio(dir.path()).unwrap();
        studio.create_sample_project().unwrap();
        studio
            .save_provider_settings(AiProviderSettingsDraft {
                kind: AiProviderKind::ClaudeCli,
                base_url: None,
                api_key: None,
                clear_api_key: false,
                chat_model: None,
                embedding_model: None,
                command_template: None,
                enabled: true,
            })
            .unwrap();
        studio
            .save_preferences(&Preferences {
                theme,
                ..Preferences::default()
            })
            .unwrap();
        drop(studio);
        Self::start(dir)
    }

    fn start(dir: tempfile::TempDir) -> Self {
        DIR.with(|slot| *slot.borrow_mut() = dir.path().to_path_buf());
        let gpu = offscreen::optional()
            .expect("需要可用的图形适配器（CI 使用 lavapipe）")
            .gpu;
        let host = HeadlessHost::new(
            gpu,
            WindowDescriptor::new("Ameya"),
            headless_geometry((1280.0, 800.0), 2.0),
            HeadlessOptions::default(),
        )
        .unwrap();
        let mut bench = Self {
            host,
            dir,
            window: WindowId::PRIMARY,
        };
        bench.settle();
        bench
    }

    pub fn settle(&mut self) {
        self.host
            .turn_until_quiescent(Duration::from_millis(16), 24);
    }

    pub fn ui(&self) -> Ui {
        self.host.program().state.ui()
    }

    pub fn library(&self) -> LibraryProjectSnapshot {
        self.ui().library.get_untracked()
    }

    /// 绕开界面，直接读磁盘上的数据。
    pub fn stored(&self) -> LibraryProjectSnapshot {
        let studio = open_studio(self.dir.path()).unwrap();
        let project = self.ui().project_id.get_untracked().unwrap();
        studio.snapshot(&project).unwrap()
    }

    pub fn nodes(&self) -> Vec<AccessibilityDumpNode> {
        self.host.accessibility(self.window)
    }

    pub fn sees(&self, text: &str) -> bool {
        self.nodes().iter().any(|node| {
            [&node.label, &node.value]
                .into_iter()
                .flatten()
                .any(|value| value.contains(text))
        })
    }

    pub fn dialog_open(&self) -> bool {
        self.nodes().iter().any(|node| node.role == "dialog")
    }

    #[track_caller]
    pub fn assert_sees(&self, text: &str) {
        if !self.sees(text) {
            let seen: Vec<_> = self
                .nodes()
                .into_iter()
                .filter_map(|node| Some(format!("{}:{}", node.role, node.label.or(node.value)?)))
                .collect();
            panic!("界面上没有「{text}」，现有：{seen:#?}");
        }
    }

    /// 点击第一个名称相符的可交互控件；列表行的名称以标题开头，后面是附注。
    #[track_caller]
    pub fn click(&mut self, label: &str) {
        let point = self.center_of(label);
        self.host.click(self.window, point).unwrap();
        self.settle();
    }

    /// 点击最靠下的一个，例如最新一条通知里的操作。
    #[track_caller]
    pub fn click_last(&mut self, label: &str) {
        let point = self
            .nodes()
            .into_iter()
            .filter(|node| {
                matches!(node.role.as_str(), "button" | "option")
                    && node.label.as_deref() == Some(label)
            })
            .map(|node| {
                (
                    node.bounds.x + node.bounds.width / 2.0,
                    node.bounds.y + node.bounds.height / 2.0,
                )
            })
            .max_by(|left, right| left.1.total_cmp(&right.1))
            .expect("界面上有这个按钮");
        self.host.click(self.window, point).unwrap();
        self.settle();
    }

    /// 点击搜索结果。底下的清单里可能有同名的一行，对话框排在后面。
    #[track_caller]
    pub fn click_result(&mut self, label: &str) {
        let nodes = self.nodes();
        let row = nodes
            .iter()
            .rfind(|node| node.role == "list-item" && node.label.as_deref() == Some(label))
            .expect("搜索结果里有这一行");
        let point = (
            row.bounds.x + row.bounds.width / 2.0,
            row.bounds.y + row.bounds.height / 2.0,
        );
        self.host.click(self.window, point).unwrap();
        self.settle();
    }

    /// 按住 `Ctrl` 点击。
    #[track_caller]
    pub fn pick(&mut self, label: &str) {
        let point = self.center_of(label);
        let ctrl = InputModifiers {
            control: true,
            ..InputModifiers::default()
        };
        for (phase, button, held) in [
            (PointerPhase::Move, -1, 0),
            (PointerPhase::Down, 0, 1),
            (PointerPhase::Up, 0, 0),
        ] {
            self.host
                .mouse(self.window, phase, point, button, held, ctrl)
                .unwrap();
        }
        self.settle();
    }

    #[track_caller]
    fn center_of(&self, label: &str) -> (f32, f32) {
        let nodes = self.nodes();
        let interactive = |node: &&AccessibilityDumpNode| {
            !matches!(node.role.as_str(), "text" | "generic" | "text-input") && !node.disabled
        };
        let named = |test: &dyn Fn(&str) -> bool| {
            nodes
                .iter()
                .filter(interactive)
                .find(|node| node.label.as_deref().is_some_and(test))
                .map(|node| &node.bounds)
        };
        let Some(bounds) = named(&|name| name == label)
            .or_else(|| named(&|name| name.starts_with(&format!("{label} "))))
        else {
            let names: Vec<_> = nodes
                .iter()
                .filter(interactive)
                .map(|node| (&node.role, &node.label))
                .collect();
            panic!("没有可点击的「{label}」，现有：{names:?}");
        };
        (
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
        )
    }

    /// 点这个节点里离左上角 `offset` 的位置。
    pub fn click_in(&mut self, label: &str, offset: (f32, f32)) {
        let bounds = self
            .nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("没有「{label}」"))
            .bounds;
        self.host
            .click(self.window, (bounds.x + offset.0, bounds.y + offset.1))
            .unwrap();
        self.settle();
    }

    /// 清单里各行的名称，从上到下。
    pub fn rows(&self) -> Vec<String> {
        let library = self.library();
        let titles: Vec<_> = (library.entries.into_iter().map(|item| item.title))
            .chain(library.characters.into_iter().map(|item| item.name))
            .chain(library.events.into_iter().map(|item| item.title))
            .collect();
        let mut rows: Vec<_> = self
            .nodes()
            .into_iter()
            .filter(|node| node.role == "list-item" && node.bounds.x > 300.0)
            .filter_map(|node| Some((node.bounds.y, node.label?)))
            .filter(|(_, label)| titles.contains(label))
            .collect();
        rows.sort_by(|left, right| left.0.total_cmp(&right.0));
        rows.into_iter().map(|(_, label)| label).collect()
    }

    #[track_caller]
    pub fn fill(&mut self, label: &str, value: &str) {
        let node = self
            .nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some(label) && node.role.starts_with("text-"))
            .unwrap_or_else(|| panic!("没有名为「{label}」的输入框"));
        let target = Target {
            node: Some(node.id),
            ..Target::default()
        };
        self.host.set_value(self.window, &target, value).unwrap();
        self.settle();
    }

    #[track_caller]
    pub fn focus(&mut self, label: &str) {
        let bounds = self
            .nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some(label) && node.role.starts_with("text-"))
            .unwrap_or_else(|| panic!("没有名为「{label}」的输入框"))
            .bounds;
        self.host
            .click(self.window, (bounds.x + 40.0, bounds.y + 20.0))
            .unwrap();
        self.settle();
    }

    /// 从侧栏的一类资料里打开一个对象。
    #[track_caller]
    pub fn open(&mut self, shelf: &str, title: &str) {
        self.click(shelf);
        self.click(title);
    }

    /// 像用户一样点进一处、全选、重写，焦点留在原处。
    #[track_caller]
    pub fn write(&mut self, label: &str, value: &str) {
        self.focus(label);
        self.press("a", true);
        self.press("Backspace", false);
        if !value.is_empty() {
            self.type_text(value);
        }
        self.press("Shift", false);
    }

    /// 点页面空白处，让焦点离开输入框。
    pub fn leave(&mut self) {
        self.host.click(self.window, (262.0, 780.0)).unwrap();
        self.settle();
    }

    #[track_caller]
    pub fn menu(&mut self, item: &str) {
        self.click("更多操作");
        self.click(item);
    }

    pub fn press(&mut self, key: &str, ctrl: bool) {
        self.stroke(
            key,
            InputModifiers {
                control: ctrl,
                ..InputModifiers::default()
            },
        );
    }

    pub fn alt(&mut self, key: &str) {
        self.stroke(
            key,
            InputModifiers {
                alt: true,
                ..InputModifiers::default()
            },
        );
    }

    /// 按 `Tab` 直到焦点落在这一行。
    #[track_caller]
    pub fn tab_to(&mut self, label: &str) {
        for _ in 0..80 {
            if self
                .nodes()
                .iter()
                .any(|node| node.focused && node.label.as_deref() == Some(label))
            {
                return;
            }
            self.press("Tab", false);
        }
        panic!("用 Tab 到不了「{label}」");
    }

    fn stroke(&mut self, key: &str, modifiers: InputModifiers) {
        for state in [KeyState::Pressed, KeyState::Released] {
            self.host
                .key(self.window, (key, key), state, false, modifiers, None)
                .unwrap();
        }
        self.settle();
    }

    pub fn type_text(&mut self, text: &str) {
        self.host.type_text(self.window, text).unwrap();
        self.settle();
    }

    #[track_caller]
    pub fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "等待超时：{what}");
            std::thread::sleep(Duration::from_millis(20));
            self.settle();
        }
    }

    /// 光标在窗口里的位置。
    pub fn caret(&mut self) -> LayoutBox {
        let window = self.window;
        self.host
            .runtime()
            .with_document_mut(window, |document| {
                let id = document.document();
                document.context_mut().focused_text_cursor_area(id)
            })
            .unwrap()
            .flatten()
            .expect("没有正在输入的地方")
    }

    /// 等 `@` 菜单在光标下方展开。
    pub fn mention_menu(&mut self) {
        self.wait("`@` 菜单展开", |bench| {
            bench.ui().mention_place.get_untracked().is_some()
        });
        self.revealed();
    }

    /// 等刚展开的表单滚进视野。
    pub fn revealed(&mut self) {
        self.wait("表单滚进视野", |bench| {
            bench.ui().unseen.get_untracked().is_empty()
        });
        self.settle();
    }

    /// 从搜索里打开小窗，并切换到它。
    pub fn open_mini(&mut self) {
        self.press("k", true);
        self.type_text("打开小窗");
        self.press("Enter", false);
        let deadline = Instant::now() + Duration::from_secs(10);
        self.window = loop {
            if let Some(window) = self.mini() {
                break window;
            }
            assert!(Instant::now() < deadline, "小窗没有打开");
            std::thread::sleep(Duration::from_millis(20));
            self.settle();
        };
        self.settle();
    }

    pub fn close(&mut self) {
        let id = self.window;
        self.host
            .runtime()
            .window_event(WindowEvent::CloseRequested { id });
        self.settle();
    }

    pub fn mini(&mut self) -> Option<WindowId> {
        self.host.runtime().window_by_tag("mini")
    }

    pub fn screenshot(&mut self, path: &Path) {
        self.host
            .screenshot_png(self.window, [0.0, 0.0, 0.0, 1.0], path)
            .unwrap();
    }

    pub fn host(&mut self) -> &mut HeadlessHost<RuntimeApplication<AmeyaApp<TestSource>>> {
        &mut self.host
    }
}
