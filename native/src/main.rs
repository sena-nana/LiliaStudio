#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use ameya_core::studio::Studio;
use ameya_nana::{
    app::{AmeyaApp, StudioSource},
    secrets::SystemCredentialStore,
};
use nana_ui::{
    ApplicationIdentity, DiagnosticsConfig, HostedRunError, NanaApplication, RuntimeApplication,
    WindowDescriptor,
};

struct LocalStudio;

impl StudioSource for LocalStudio {
    fn open() -> Result<Studio, String> {
        let (data, config) = NanaApplication::paths()
            .map(|paths| (paths.data().to_path_buf(), paths.config().to_path_buf()))
            .ok_or("无法确定本机应用数据目录")?;
        Studio::open(data, config, Arc::new(SystemCredentialStore))
    }
}

fn main() -> Result<(), HostedRunError> {
    NanaApplication::builder(ApplicationIdentity::new(
        "dev.ameya.studio",
        "Ameya",
        env!("CARGO_PKG_VERSION"),
    ))
    .diagnostics(DiagnosticsConfig::default())
    .run::<RuntimeApplication<AmeyaApp<LocalStudio>>>(
        WindowDescriptor::new("Ameya")
            .initial_size(1280.0, 800.0)
            .minimum_size(960.0, 640.0)
            .persist_key("main"),
    )
}
