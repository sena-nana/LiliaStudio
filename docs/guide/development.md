# 开发指南

## 依赖

- Rust stable
- Windows、macOS：无额外依赖
- Linux：

```bash
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libdbus-1-dev libfontconfig1-dev pkg-config mesa-vulkan-drivers
```

NanaUI 以 git 依赖锁定到具体提交。升级时同时修改 `native/Cargo.toml` 里的 `nana-ui` 和 `nana-ui-devtools`，并确认 `winit` 版本与 NanaUI 一致。

## 运行与构建

```bash
cargo run -p ameya-nana
```

```bash
cargo build -p ameya-nana --release
```

## 测试

```bash
cargo test --workspace
```

- `tests/`：核心的集成测试，使用临时 SQLite 数据库。
- `native/tests/workbench.rs`：在离屏窗口里点击、输入、按键，验证用户的主要操作，并直接检查落盘结果。
- `native/tests/snapshots.rs`：生成截图供人工检查，默认不运行。

离屏测试需要 GPU 或软件 Vulkan；没有显卡的 Linux 环境安装 `mesa-vulkan-drivers` 即可。

改动界面后生成截图，并检查明暗两套主题：

```bash
AMEYA_SHOTS=/tmp/ameya-shots cargo test -p ameya-nana --test snapshots -- --ignored
```
