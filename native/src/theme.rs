//! 应用主题。配色、圆角和控件外形与 LiliaCode 同系，视图只用语义角色和令牌取值。

use std::sync::{Arc, LazyLock};

use nana_ui::{
    icons_tabler as tabler,
    runtime::SemanticColorRole,
    theme::{
        AccentRamp, ButtonVariantDraft, ElevationRole, FieldChromeDraft, InputRecipeDraft,
        RadiusTier, ScrollbarMetrics, ScrollbarRecipeDraft, SemanticColor, SemanticColorMix,
        SemanticPalette, ShadowToken, ShapeRecipe, ThemeId, ThemeMetrics, ThemeTokens, ToastGlyphs,
        ToastIndicator, ToastRecipeDraft, TypographyTokens,
    },
    ButtonKind, CompiledTheme, ThemeAppearance,
};

static LIGHT: LazyLock<Arc<CompiledTheme>> = LazyLock::new(|| compile(ThemeAppearance::Light));
static DARK: LazyLock<Arc<CompiledTheme>> = LazyLock::new(|| compile(ThemeAppearance::Dark));

pub fn theme(appearance: ThemeAppearance) -> Arc<CompiledTheme> {
    Arc::clone(match appearance {
        ThemeAppearance::Light => &LIGHT,
        _ => &DARK,
    })
}

/// 单行动作两端全圆；承载内容的输入、菜单行用中等圆角，长文字不会顶到弧边。
const SHAPE: ShapeRecipe = ShapeRecipe {
    button: RadiusTier::Full,
    icon_button: RadiusTier::Full,
    tag: RadiusTier::Full,
    list_item: RadiusTier::Full,
    segmented: RadiusTier::Full,
    tab: RadiusTier::Full,
    field: RadiusTier::Md,
    select: RadiusTier::Md,
    menu_row: RadiusTier::Md,
    radio_row: RadiusTier::Md,
    tree_row: RadiusTier::Md,
};

fn metrics() -> ThemeMetrics {
    let base = ThemeMetrics::default();
    ThemeMetrics {
        radius_xs: 4.0,
        radius_sm: 8.0,
        radius_md: 12.0,
        radius_lg: 16.0,
        radius_xl: 20.0,
        radius_xxl: 24.0,
        compact_control_padding_x: 10.0,
        control_padding_x: 14.0,
        large_control_padding_x: 18.0,
        field_padding_x: 11.0,
        scrollbar: ScrollbarMetrics {
            thickness: 10.0,
            track_inset: 2.0,
            thumb_thickness: 5.0,
            thumb_active_thickness: 7.0,
            ..base.scrollbar
        },
        ..base
    }
}

/// 阅读用三档：`Heading` 是正文，`CardTitle` 是列表说明，`Display` 是对象名称。
/// 其余是界面文字，除标题栏外不小于 14。
pub fn typography() -> TypographyTokens {
    TypographyTokens {
        hint: 12.0,
        meta: 14.0,
        body: 14.0,
        section: 15.0,
        card_title: 15.0,
        heading: 16.0,
        title: 24.0,
        display: 28.0,
        line: 20.0,
        line_tall: 24.0,
        ..TypographyTokens::DEFAULT
    }
}

fn light_accent() -> AccentRamp {
    AccentRamp {
        base: SemanticColor::rgb8(31, 115, 99),
        strong: SemanticColor::rgb8(20, 79, 68),
        on_soft: SemanticColor::rgb8(22, 87, 74),
        text: SemanticColor::rgb8(255, 255, 255),
        soft_alpha: 0.12,
        soft_hover_alpha: 0.18,
        soft_pressed_alpha: 0.24,
        focus: SemanticColor::rgba8(31, 115, 99, 0.20),
    }
}

fn dark_accent() -> AccentRamp {
    AccentRamp {
        base: SemanticColor::rgb8(34, 122, 105),
        strong: SemanticColor::rgb8(26, 98, 84),
        on_soft: SemanticColor::rgb8(142, 213, 197),
        text: SemanticColor::rgb8(255, 255, 255),
        soft_alpha: 0.16,
        soft_hover_alpha: 0.22,
        soft_pressed_alpha: 0.26,
        focus: SemanticColor::rgba8(72, 174, 152, 0.24),
    }
}

fn light_palette(accent: AccentRamp) -> SemanticPalette {
    SemanticPalette {
        background: SemanticColor::rgb8(250, 248, 245),
        surface: SemanticColor::rgb8(240, 237, 231),
        subtle: SemanticColor::rgb8(233, 229, 221),
        raised: SemanticColor::rgb8(255, 255, 255),
        header: SemanticColor::rgb8(244, 241, 236),
        hover: SemanticColor::rgb8(229, 224, 215),
        active: SemanticColor::rgb8(221, 215, 204),
        selected: SemanticColor::rgb8(231, 226, 217),
        selected_hover: SemanticColor::rgb8(223, 217, 206),
        selected_pressed: SemanticColor::rgb8(214, 207, 194),
        border: SemanticColor::rgb8(211, 205, 195),
        border_soft: SemanticColor::rgb8(224, 219, 210),
        border_strong: SemanticColor::rgb8(184, 177, 165),
        text: SemanticColor::rgb8(31, 30, 27),
        muted: SemanticColor::rgb8(95, 91, 83),
        faint: SemanticColor::rgb8(135, 130, 121),
        accent: accent.base,
        accent_strong: accent.strong,
        accent_soft: accent.soft(),
        accent_soft_hover: accent.soft_hover(),
        accent_soft_pressed: accent.soft_pressed(),
        accent_on_soft: accent.on_soft,
        accent_text: accent.text,
        focus_surface: accent.focus,
        focus_border: SemanticColor::rgb8(148, 142, 132),
        focus_text: SemanticColor::rgb8(255, 255, 255),
        highlight: accent.base,
        highlight_hover: SemanticColor::rgb8(25, 97, 83),
        highlight_pressed: accent.strong,
        highlight_text: accent.text,
        success: SemanticColor::rgb8(31, 128, 70),
        warning: SemanticColor::rgb8(170, 114, 24),
        danger: SemanticColor::rgb8(194, 58, 58),
    }
}

fn dark_palette(accent: AccentRamp) -> SemanticPalette {
    SemanticPalette {
        background: SemanticColor::rgb8(20, 20, 18),
        surface: SemanticColor::rgb8(29, 28, 26),
        subtle: SemanticColor::rgb8(36, 35, 32),
        raised: SemanticColor::rgb8(36, 35, 32),
        header: SemanticColor::rgb8(27, 26, 24),
        hover: SemanticColor::rgb8(46, 45, 41),
        active: SemanticColor::rgb8(54, 52, 47),
        selected: SemanticColor::rgb8(47, 46, 42),
        selected_hover: SemanticColor::rgb8(56, 54, 49),
        selected_pressed: SemanticColor::rgb8(43, 42, 38),
        border: SemanticColor::rgb8(58, 56, 51),
        border_soft: SemanticColor::rgb8(52, 50, 46),
        border_strong: SemanticColor::rgb8(77, 74, 68),
        text: SemanticColor::rgb8(236, 234, 228),
        muted: SemanticColor::rgb8(164, 160, 150),
        faint: SemanticColor::rgb8(118, 114, 106),
        accent: accent.base,
        accent_strong: accent.strong,
        accent_soft: accent.soft(),
        accent_soft_hover: accent.soft_hover(),
        accent_soft_pressed: accent.soft_pressed(),
        accent_on_soft: accent.on_soft,
        accent_text: accent.text,
        focus_surface: accent.focus,
        focus_border: SemanticColor::rgb8(96, 93, 86),
        focus_text: SemanticColor::rgb8(255, 255, 255),
        highlight: accent.base,
        highlight_hover: SemanticColor::rgb8(43, 140, 121),
        highlight_pressed: accent.strong,
        highlight_text: accent.text,
        success: SemanticColor::rgb8(82, 184, 118),
        warning: SemanticColor::rgb8(218, 169, 92),
        danger: SemanticColor::rgb8(228, 114, 114),
    }
}

fn compile(appearance: ThemeAppearance) -> Arc<CompiledTheme> {
    let light = appearance == ThemeAppearance::Light;
    let (palette, accent, id) = if light {
        let accent = light_accent();
        (light_palette(accent), accent, "ameya.light")
    } else {
        let accent = dark_accent();
        (dark_palette(accent), accent, "ameya.dark")
    };
    let metrics = metrics();
    let mut tokens = ThemeTokens::new(palette, metrics);
    tokens.metrics = metrics;
    let mut theme = tokens
        .definition(appearance)
        .with_id(ThemeId::new(id))
        .with_shape(SHAPE);
    theme.tokens.foundation.accent = accent;
    theme.typography = typography();
    theme.components.button = theme
        .components
        .button
        .with(
            ButtonKind::Primary,
            filled(
                SemanticColorRole::AccentText,
                SemanticColorRole::Accent,
                SemanticColorRole::HighlightHover,
                SemanticColorRole::HighlightPressed,
            ),
        )
        .with(
            ButtonKind::Subtle,
            filled(
                SemanticColorRole::Text,
                SemanticColorRole::Active,
                SemanticColorRole::SelectedHover,
                SemanticColorRole::SelectedPressed,
            ),
        )
        .with(
            ButtonKind::Selected,
            filled(
                SemanticColorRole::AccentOnSoft,
                SemanticColorRole::AccentSoft,
                SemanticColorRole::AccentSoftHover,
                SemanticColorRole::AccentSoftPressed,
            ),
        );
    theme.effects.surface = if light {
        shadow(SemanticColor::rgba8(28, 25, 21, 0.09), 4.0, 18.0)
    } else {
        shadow(SemanticColor::rgba(0.0, 0.0, 0.0, 0.42), 6.0, 22.0)
    };
    let theme = theme
        .with_recipe_fields(InputRecipeDraft {
            field: FieldChromeDraft {
                focus_border: Some(SemanticColorRole::BorderStrong),
                ..Default::default()
            },
            ..Default::default()
        })
        .with_recipe_fields(scrollbar(light))
        .with_recipe_fields(ToastRecipeDraft {
            radius: Some(RadiusTier::Xl),
            control_radius: Some(RadiusTier::Full),
            background: Some(SemanticColorRole::Raised),
            border: Some(Some(SemanticColorRole::BorderSoft)),
            elevation: Some(Some(ElevationRole::Surface)),
            action_kind: Some(ButtonKind::Subtle),
            indicator: Some(ToastIndicator::Glyph {
                size: 18.0,
                glyphs: ToastGlyphs {
                    info: tabler::INFO_CIRCLE,
                    success: tabler::CIRCLE_CHECK,
                    warning: tabler::ALERT_TRIANGLE,
                    danger: tabler::ALERT_CIRCLE,
                },
            }),
            ..Default::default()
        })
        .bump();
    Arc::new(theme.compile().expect("内置主题有效"))
}

fn filled(
    foreground: SemanticColorRole,
    background: SemanticColorRole,
    hovered: SemanticColorRole,
    pressed: SemanticColorRole,
) -> ButtonVariantDraft {
    ButtonVariantDraft {
        foreground: Some(foreground),
        background: Some(Some(background)),
        border: Some(None),
        hovered_background: Some(hovered),
        pressed_background: Some(pressed),
    }
}

fn shadow(color: SemanticColor, offset_y: f32, blur_radius: f32) -> ShadowToken {
    ShadowToken {
        color,
        offset_x: 0.0,
        offset_y,
        blur_radius,
        spread_radius: -2.0,
        inset: false,
    }
}

fn scrollbar(light: bool) -> ScrollbarRecipeDraft {
    let (rest, hot, active) = if light {
        (0.40, 0.72, SemanticColorRole::AccentStrong)
    } else {
        (0.55, 0.78, SemanticColorRole::Accent)
    };
    ScrollbarRecipeDraft {
        thumb: Some(SemanticColorMix::alpha(SemanticColorRole::Muted, rest)),
        thumb_hot: Some(SemanticColorMix::alpha(SemanticColorRole::Accent, hot)),
        thumb_active: Some(SemanticColorMix::role(active)),
        track: Some(None),
        track_border: Some(None),
        thumb_border: Some(None),
        thumb_border_hot: Some(None),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: SemanticColor) -> f32 {
        let linear = |channel: f32| {
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(front: SemanticColor, back: SemanticColor) -> f32 {
        let (a, b) = (luminance(front), luminance(back));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn over(front: SemanticColor, back: SemanticColor) -> SemanticColor {
        let mix = |front_channel: f32, back_channel: f32| {
            front_channel * front.a + back_channel * (1.0 - front.a)
        };
        SemanticColor::rgba(
            mix(front.r, back.r),
            mix(front.g, back.g),
            mix(front.b, back.b),
            1.0,
        )
    }

    #[test]
    fn both_themes_compile_and_stay_readable() {
        for (appearance, palette) in [
            (ThemeAppearance::Light, light_palette(light_accent())),
            (ThemeAppearance::Dark, dark_palette(dark_accent())),
        ] {
            assert_eq!(theme(appearance).appearance(), appearance);
            for (name, front, back) in [
                ("正文/窗口", palette.text, palette.background),
                ("正文/侧栏", palette.text, palette.surface),
                ("正文/分组底", palette.text, palette.subtle),
                ("正文/浮层", palette.text, palette.raised),
                ("正文/选中", palette.text, palette.selected),
                ("次要/窗口", palette.muted, palette.background),
                ("次要/侧栏", palette.muted, palette.surface),
                ("次要/分组底", palette.muted, palette.subtle),
                ("主按钮", palette.accent_text, palette.accent),
                (
                    "强调选中",
                    palette.accent_on_soft,
                    over(palette.accent_soft, palette.background),
                ),
            ] {
                let ratio = contrast(front, back);
                assert!(ratio >= 4.5, "{appearance:?} {name} 对比度 {ratio:.2}");
            }
        }
    }
}
