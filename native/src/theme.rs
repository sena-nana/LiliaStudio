//! 应用主题：NanaUI 内置配色，控件外形统一为胶囊。

use std::sync::{Arc, LazyLock};

use nana_ui::{
    theme::{RadiusTier, ShapeRecipe, ThemeDefinition, ThemeId, ToastRecipe},
    CompiledTheme, ThemeAppearance,
};

static LIGHT: LazyLock<Arc<CompiledTheme>> =
    LazyLock::new(|| capsule(ThemeDefinition::NANA_LIGHT, "ameya.light"));
static DARK: LazyLock<Arc<CompiledTheme>> =
    LazyLock::new(|| capsule(ThemeDefinition::NANA_DARK, "ameya.dark"));

fn capsule(base: ThemeDefinition, id: &'static str) -> Arc<CompiledTheme> {
    let theme = base
        .with_id(ThemeId::new(id))
        .with_shape(ShapeRecipe::uniform(RadiusTier::Full))
        .with_toast(ToastRecipe {
            control_radius: RadiusTier::Full,
            ..ToastRecipe::DEFAULT
        });
    Arc::new(theme.compile().expect("内置主题只改了外形"))
}

pub fn theme(appearance: ThemeAppearance) -> Arc<CompiledTheme> {
    Arc::clone(match appearance {
        ThemeAppearance::Light => &LIGHT,
        _ => &DARK,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_compile_and_differ() {
        let light = theme(ThemeAppearance::Light);
        let dark = theme(ThemeAppearance::Dark);
        assert_eq!(light.appearance(), ThemeAppearance::Light);
        assert_eq!(dark.appearance(), ThemeAppearance::Dark);
    }
}
