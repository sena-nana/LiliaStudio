//! Ameya 的业务核心：领域模型、SQLite 持久化、检索、审计、AI 任务。
//!
//! 界面只通过 [`studio::Studio`] 使用本 crate，这里不依赖任何窗口或 UI 框架。

pub mod ai;
pub mod db;
pub mod domain;
pub mod logic;
pub mod services;
pub mod studio;
pub mod vector;

pub mod test_support;
