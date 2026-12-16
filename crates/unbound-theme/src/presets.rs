//! 双产品主题预设（`AssetManager` 与 `RenderWorkbench`）、10 套 OKLCH 品牌强调色与 12 档规范 UI 缩放阶梯（阶段 1 WP3）。
//!
//! 严格遵循 `unbound-theme` 的核心不变量：
//! * 所有预设最终生成标准的 512 槽 RGBA16F（4 KiB）颜色查找表 [`ThemeLut`]；
//! * 切换产品预设或切换 10 套 OKLCH 品牌强调色仅更新 4 KiB LUT，**0 字节图元重传、0 重新布局**。

use unbound_math::color::{Color, Oklch};

use crate::{Palette, ThemeKind, ThemeSet, Token};

/// 9 档 Win11 规范 UI 缩放步进（100% ~ 350%）。
pub const CANONICAL_SCALE_STEPS: [f32; 9] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5];

/// 将任意缩放因子吸附到最近的规范缩放档位（非有限输入安全回退至 `1.0`）。
#[must_use]
pub fn snap_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return 1.0;
    }
    let mut best = 1.0;
    let mut best_diff = f32::INFINITY;
    for step in CANONICAL_SCALE_STEPS {
        let diff = (scale - step).abs();
        if diff < best_diff {
            best_diff = diff;
            best = step;
        }
    }
    best
}

/// 按步进方向（`delta > 0` 放大一档，`delta < 0` 缩小一档，`delta == 0` 重置为 `1.0`）计算下一档 UI 缩放。
#[must_use]
pub fn step_ui_scale(current: f32, delta: i32) -> f32 {
    if delta == 0 {
        return 1.0;
    }
    let snapped = snap_ui_scale(current);
    let idx = CANONICAL_SCALE_STEPS
        .iter()
        .position(|&s| (s - snapped).abs() < 1e-4)
        .unwrap_or(0);
    let next_idx = (idx as i32 + delta.signum()).clamp(0, (CANONICAL_SCALE_STEPS.len() - 1) as i32);
    CANONICAL_SCALE_STEPS[next_idx as usize]
}

/// 宿主产品主题风格预设。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProductPreset {
    /// Windows 11 Fluent（WinUI 3）云母灰阶风格——`unbound-ui` 的**默认**风格。
    ///
    /// 卡片与控件填充是叠在云母背板上的白色薄纱（半透明令牌），
    /// 因此宿主应在窗口下方绘制「壁纸派生云母」背板，才能得到完整的层次感。
    #[default]
    Win11,
    /// Unbound 标准 Material 风格。
    Standard,
    /// 数字资产管理器深邃暗房灰阶风格（低干扰中性灰底，突出贴图与模型固有色彩）。
    AssetManager,
    /// 渲染调试启动器与调试面板高对比度工程冷灰风格。
    RenderWorkbench,
}

/// 10 套 OKLCH 品牌强调色预设。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccentBrand {
    #[default]
    Blue,
    Indigo,
    Violet,
    Emerald,
    Teal,
    Amber,
    Rose,
    Crimson,
    Cyan,
    Slate,
}

impl AccentBrand {
    /// 全部 10 套品牌强调色。
    pub const ALL: [Self; 10] = [
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Emerald,
        Self::Teal,
        Self::Amber,
        Self::Rose,
        Self::Crimson,
        Self::Cyan,
        Self::Slate,
    ];

    /// 品牌色在 OKLCH 空间中的基准色相角（度）与色度 `(hue_deg, chroma)`。
    #[must_use]
    pub const fn oklch_hue_chroma(self) -> (f32, f32) {
        match self {
            Self::Blue => (255.0, 0.17),
            Self::Indigo => (275.0, 0.18),
            Self::Violet => (298.0, 0.18),
            Self::Emerald => (155.0, 0.16),
            Self::Teal => (190.0, 0.14),
            Self::Amber => (75.0, 0.16),
            Self::Rose => (12.0, 0.18),
            Self::Crimson => (25.0, 0.19),
            Self::Cyan => (218.0, 0.15),
            Self::Slate => (250.0, 0.05),
        }
    }

    /// 生成亮色模式下的 `(primary, hover, pressed, soft)` 线性颜色四元组。
    #[must_use]
    pub fn light_ramp(self) -> (Color, Color, Color, Color) {
        let (h, c) = self.oklch_hue_chroma();
        let primary = Oklch::new(0.56, c, h, 1.0).to_linear();
        let hover = Oklch::new(0.62, c, h, 1.0).to_linear();
        let pressed = Oklch::new(0.49, c, h, 1.0).to_linear();
        let soft = Oklch::new(0.94, (c * 0.25).min(0.05), h, 1.0).to_linear();
        (primary, hover, pressed, soft)
    }

    /// 生成暗色模式下的 `(primary, hover, pressed, soft)` 线性颜色四元组。
    #[must_use]
    pub fn dark_ramp(self) -> (Color, Color, Color, Color) {
        let (h, c) = self.oklch_hue_chroma();
        let primary = Oklch::new(0.68, c, h, 1.0).to_linear();
        let hover = Oklch::new(0.74, c, h, 1.0).to_linear();
        let pressed = Oklch::new(0.60, c, h, 1.0).to_linear();
        let soft = Oklch::new(0.28, (c * 0.45).min(0.08), h, 1.0).to_linear();
        (primary, hover, pressed, soft)
    }
}

impl ThemeSet {
    /// 根据宿主产品预设与 OKLCH 品牌强调色生成完整 3 主题（Light / Dark / HighContrast）调色板集合。
    #[must_use]
    pub fn for_product(preset: ProductPreset, accent: AccentBrand) -> Self {
        let base = Self::standard();
        // Win11、AssetManager 与 RenderWorkbench 统一以 Win11 Fluent 2 调色板与强调色阶梯为底
        // （Mica 透底 + 5% 白薄纱卡片 + 6% 白薄纱控件 + 暗色高明度强调色配深色前景），
        // 仅显式选择 Standard 时沿用 Material 底板。
        let uses_win11_base = matches!(
            preset,
            ProductPreset::Win11 | ProductPreset::AssetManager | ProductPreset::RenderWorkbench
        );
        let (seed_light, seed_dark) = if uses_win11_base {
            (crate::win11::light(), crate::win11::dark())
        } else {
            (
                base.palette(ThemeKind::Light).clone(),
                base.palette(ThemeKind::Dark).clone(),
            )
        };

        let mut light_entries: Vec<(Token, Color)> = crate::TOKENS
            .iter()
            .map(|&t| (t, seed_light.color(t)))
            .collect();
        let mut dark_entries: Vec<(Token, Color)> = crate::TOKENS
            .iter()
            .map(|&t| (t, seed_dark.color(t)))
            .collect();

        let set_tok = |list: &mut Vec<(Token, Color)>, tok: Token, col: Color| {
            if let Some(slot) = list.iter_mut().find(|(t, _)| *t == tok) {
                slot.1 = col;
            }
        };

        let (lp, lh, lpr, lsoft, lon) = if uses_win11_base {
            crate::win11::accent_ramp(accent, false)
        } else {
            let (p, h, pr, soft) = accent.light_ramp();
            (p, h, pr, soft, Color::WHITE)
        };
        let (dp, dh, dpr, dsoft, don) = if uses_win11_base {
            crate::win11::accent_ramp(accent, true)
        } else {
            let (p, h, pr, soft) = accent.dark_ramp();
            (p, h, pr, soft, Color::WHITE)
        };

        // Win11 体系默认蓝就是 WinUI 自己的强调色阶梯：种子调色板里已是
        // `#005FB8`（浅）/ `#60CDFF`（深），再套 OKLCH 近似反而会让
        // 复选框、开关与滑块偏离原生像素。仅品牌色才需要重算强调色。
        let native_accent = uses_win11_base && accent == crate::AccentBrand::Blue;
        for (entries, (p, h, pr, soft, on)) in [
            (&mut light_entries, (lp, lh, lpr, lsoft, lon)),
            (&mut dark_entries, (dp, dh, dpr, dsoft, don)),
        ] {
            if native_accent {
                continue;
            }
            set_tok(entries, Token::PRIMARY, p);
            set_tok(entries, Token::PRIMARY_HOVER, h);
            set_tok(entries, Token::PRIMARY_PRESSED, pr);
            set_tok(entries, Token::PRIMARY_SOFT, soft);
            set_tok(entries, Token::SELECTION, p.with_alpha(0.22));
            set_tok(entries, Token::INDETERMINATE_FILL, p);
            set_tok(entries, Token::PREEDIT_UNDERLINE, p);
            set_tok(entries, Token::ICON_ACCENT, p);
            set_tok(entries, Token::ICON_ACCENT_SOFT, p.with_alpha(0.26));
            if uses_win11_base {
                set_tok(entries, Token::ON_PRIMARY, on);
            }
        }

        // 10 套品牌色板：每格填入对应品牌的主强调色，供「颜色网格」逐格上色。
        for (idx, brand) in crate::AccentBrand::ALL.iter().enumerate() {
            let light = if uses_win11_base {
                crate::win11::accent_ramp(*brand, false).0
            } else {
                brand.light_ramp().0
            };
            let dark = if uses_win11_base {
                crate::win11::accent_ramp(*brand, true).0
            } else {
                brand.dark_ramp().0
            };
            set_tok(&mut light_entries, Token::accent_swatch(idx), light);
            set_tok(&mut dark_entries, Token::accent_swatch(idx), dark);
        }

        // 高对比主题也要有品牌色板：高对比抹掉一切半透明，
        // 若色板留空，「颜色网格」控件在高对比下会画出十个空格子。
        let mut high_contrast_entries: Vec<(Token, Color)> = crate::TOKENS
            .iter()
            .map(|&t| (t, base.palette(ThemeKind::HighContrast).color(t)))
            .collect();
        for (idx, brand) in crate::AccentBrand::ALL.iter().enumerate() {
            let ramp = if uses_win11_base {
                crate::win11::accent_ramp(*brand, false).0
            } else {
                brand.light_ramp().0
            };
            set_tok(&mut high_contrast_entries, Token::accent_swatch(idx), ramp);
        }

        // Win11 底板已提供完整的 Mica 透底（`HEADER_BG` / `NAV_BG` 透明）、
        // 5% 白薄纱卡片（`CARD_BG`）、6% 白薄纱控件（`CONTROL_FILL`）与 `WORKSPACE_*` 语义令牌；
        // 专业预设仅按场景微调画布/下沉背景，不再以不透明实色覆写卡片与导航栏。
        match preset {
            ProductPreset::Win11 | ProductPreset::Standard => {}
            ProductPreset::AssetManager => {
                // 资产管理场景保留纯中性暗房画布背板，消除偏色对贴图/材质审视的干扰。
                set_tok(
                    &mut dark_entries,
                    Token::SURFACE_SUNKEN,
                    Color::from_srgb8(18, 18, 20, 255),
                );
                set_tok(
                    &mut dark_entries,
                    Token::CANVAS_BACKDROP,
                    Color::from_srgb8(15, 15, 17, 255),
                );
            }
            ProductPreset::RenderWorkbench => {
                // 渲染工作台保留深邃冷灰画布背板与下沉区，同时完整继承 Win11 三层薄纱壳层。
                set_tok(
                    &mut dark_entries,
                    Token::SURFACE_SUNKEN,
                    Color::from_srgb8(18, 19, 23, 255),
                );
                set_tok(
                    &mut dark_entries,
                    Token::CANVAS_BACKDROP,
                    Color::from_srgb8(16, 17, 21, 255),
                );
            }
        }

        Self::from_palettes(
            Palette::new(ThemeKind::Light, &light_entries),
            Palette::new(ThemeKind::Dark, &dark_entries),
            Palette::new(ThemeKind::HighContrast, &high_contrast_entries),
        )
    }

    fn apply_accent_ramp_to_palette(
        palette: &Palette,
        ramp: (Color, Color, Color, Color, Color),
    ) -> Palette {
        let mut entries: Vec<(Token, Color)> = crate::TOKENS
            .iter()
            .map(|&t| (t, palette.color(t)))
            .collect();
        let set_tok = |list: &mut Vec<(Token, Color)>, tok: Token, col: Color| {
            if let Some(slot) = list.iter_mut().find(|(t, _)| *t == tok) {
                slot.1 = col;
            }
        };
        let (p, h, pr, soft, on) = ramp;
        set_tok(&mut entries, Token::PRIMARY, p);
        set_tok(&mut entries, Token::ON_PRIMARY, on);
        set_tok(&mut entries, Token::PRIMARY_HOVER, h);
        set_tok(&mut entries, Token::PRIMARY_PRESSED, pr);
        set_tok(&mut entries, Token::PRIMARY_SOFT, soft);
        set_tok(&mut entries, Token::ACCENT, p);
        set_tok(&mut entries, Token::ON_ACCENT, on);
        set_tok(&mut entries, Token::ACCENT_SOFT, soft);
        set_tok(&mut entries, Token::SELECTION, p.with_alpha(0.22));
        set_tok(&mut entries, Token::INDETERMINATE_FILL, p);
        set_tok(&mut entries, Token::PREEDIT_UNDERLINE, p);
        set_tok(&mut entries, Token::ICON_ACCENT, p);
        set_tok(&mut entries, Token::ICON_ACCENT_SOFT, p.with_alpha(0.26));
        Palette::new(palette.kind(), &entries)
    }

    /// 在当前主题集上注入操作系统主题强调色，透传至聚焦下划线、主强调与选中指示相关令牌。
    ///
    /// 高对比度调色板保持原样，不破坏无障碍对比度约定。
    #[must_use]
    pub fn with_system_accent(self, accent_color: Color) -> Self {
        let light = Self::apply_accent_ramp_to_palette(
            self.palette(ThemeKind::Light),
            crate::win11::accent_ramp_from_color(accent_color, false),
        );
        let dark = Self::apply_accent_ramp_to_palette(
            self.palette(ThemeKind::Dark),
            crate::win11::accent_ramp_from_color(accent_color, true),
        );
        let high_contrast = self.palette(ThemeKind::HighContrast).clone();
        Self::from_palettes(light, dark, high_contrast)
    }

    /// 使用 Windows 11 原生 `AccentPalette` 主槽位（深色 `Light2`、浅色 `Dark1`）并按 WinUI 3
    /// `AccentFillColorSecondary/Tertiary`（90%/80% 混合基准底板）派生悬停/按压阶梯注入当前主题集；
    /// 高对比度调色板保持原样。
    #[must_use]
    pub fn with_win11_accent_palette(
        self,
        accent_palette: crate::win11::Win11AccentPalette,
    ) -> Self {
        let light = Self::apply_accent_ramp_to_palette(
            self.palette(ThemeKind::Light),
            crate::win11::accent_ramp_from_palette(accent_palette, false),
        );
        let dark = Self::apply_accent_ramp_to_palette(
            self.palette(ThemeKind::Dark),
            crate::win11::accent_ramp_from_palette(accent_palette, true),
        );
        let high_contrast = self.palette(ThemeKind::HighContrast).clone();
        Self::from_palettes(light, dark, high_contrast)
    }

    /// 根据宿主产品预设、品牌强调色与可选系统强调色生成完整 3 主题调色板集合。
    ///
    /// 当 `system_accent` 为 `Some(color)` 时，基于产品预设进一步透传系统强调色至
    /// 主强调色、文本输入焦点下划线与选中指示令牌。
    #[must_use]
    pub fn for_product_with_system_accent(
        preset: ProductPreset,
        accent: AccentBrand,
        system_accent: Option<Color>,
    ) -> Self {
        let base = Self::for_product(preset, accent);
        match system_accent {
            Some(color) => base.with_system_accent(color),
            None => base,
        }
    }

    /// 根据宿主产品预设、品牌强调色与可选 Win11 原生 `AccentPalette` 生成完整 3 主题调色板集合。
    #[must_use]
    pub fn for_product_with_win11_accent_palette(
        preset: ProductPreset,
        accent: AccentBrand,
        accent_palette: Option<crate::win11::Win11AccentPalette>,
    ) -> Self {
        let base = Self::for_product(preset, accent);
        match accent_palette {
            Some(pal) => base.with_win11_accent_palette(pal),
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeLut;

    #[test]
    fn canonical_scale_steps_snap_and_step_cleanly() {
        assert_eq!(CANONICAL_SCALE_STEPS.len(), 9);
        assert_eq!(CANONICAL_SCALE_STEPS[0], 1.0);
        assert_eq!(CANONICAL_SCALE_STEPS[8], 3.5);
        assert_eq!(snap_ui_scale(0.25), 1.0);
        assert_eq!(snap_ui_scale(0.75), 1.0);
        assert_eq!(snap_ui_scale(1.02), 1.0);
        assert_eq!(snap_ui_scale(1.48), 1.5);
        assert_eq!(snap_ui_scale(2.48), 2.5);
        assert_eq!(snap_ui_scale(4.0), 3.5);
        assert_eq!(step_ui_scale(1.0, 1), 1.25);
        assert_eq!(step_ui_scale(1.0, -1), 1.0);
        assert_eq!(step_ui_scale(2.0, 1), 2.25);
        assert_eq!(step_ui_scale(2.5, 1), 3.0);
        assert_eq!(step_ui_scale(3.0, 1), 3.5);
        assert_eq!(step_ui_scale(3.5, 1), 3.5);
        assert_eq!(step_ui_scale(1.5, 0), 1.0);
    }

    #[test]
    fn all_ten_oklch_accents_and_product_presets_produce_valid_4kib_luts() {
        // 外壳容器槽位刻意保持透明：Win11 的标题栏与导航窗格本身就是云母，
        // 再铺一层不透明底色会让层次凭空多出一层。状态栏也正是靠
        // 「无填充 + 顶部分隔线」还原 Win11 观感。
        const TRANSPARENT_BY_DESIGN: [Token; 2] = [Token::HEADER_BG, Token::NAV_BG];
        for preset in [
            ProductPreset::Win11,
            ProductPreset::Standard,
            ProductPreset::AssetManager,
            ProductPreset::RenderWorkbench,
        ] {
            for accent in AccentBrand::ALL {
                let set = ThemeSet::for_product(preset, accent);
                for kind in ThemeKind::ALL {
                    let lut = ThemeLut::from_palette(set.palette(kind));
                    assert_eq!(lut.bytes().len(), 4096);
                    for token in crate::TOKENS {
                        let c = lut.color(token);
                        assert!(c.is_finite());
                        if TRANSPARENT_BY_DESIGN.contains(&token) {
                            continue;
                        }
                        if kind == ThemeKind::HighContrast && token == Token::SURFACE_TOP_HIGHLIGHT
                        {
                            assert_eq!(
                                c.a, 0.0,
                                "SURFACE_TOP_HIGHLIGHT must be transparent in HighContrast"
                            );
                            continue;
                        }
                        assert!(c.a > 0.0, "token {:?} transparent in {:?}", token, kind);
                    }
                }
            }
        }
    }

    #[test]
    fn asset_manager_interaction_tokens_match_win11_neutral_veils() {
        let win11_dark = crate::win11::dark();
        let win11_light = crate::win11::light();
        let standard = ThemeSet::standard();
        let interaction_tokens = [
            Token::NAV_SELECTED,
            Token::NAV_HOVER,
            Token::HOVER,
            Token::PRESSED,
        ];

        for accent in AccentBrand::ALL {
            let asset_set = ThemeSet::for_product(ProductPreset::AssetManager, accent);
            let dark = asset_set.palette(ThemeKind::Dark);
            let light = asset_set.palette(ThemeKind::Light);
            for token in interaction_tokens {
                assert_eq!(
                    dark.color(token),
                    win11_dark.color(token),
                    "AssetManager dark {token:?} must match win11::dark() for accent {accent:?}"
                );
                assert_eq!(
                    light.color(token),
                    win11_light.color(token),
                    "AssetManager light {token:?} must match win11::light() for accent {accent:?}"
                );
            }
            // 确保 AssetManager 暗色选中底不再沿用 Material 亮蓝 `#223454`
            assert_ne!(
                dark.color(Token::NAV_SELECTED),
                Color::from_srgb8(34, 52, 84, 255)
            );
            // 确保 AssetManager 完整继承 Win11 Mica 透底导航栏、半透明白薄纱卡片与控件填充
            assert_eq!(
                dark.color(Token::NAV_BG),
                win11_dark.color(Token::NAV_BG),
                "AssetManager dark NAV_BG must inherit Win11 transparent Mica for accent {accent:?}"
            );
            assert_eq!(dark.color(Token::NAV_BG).a, 0.0);
            assert_eq!(
                dark.color(Token::CARD_BG),
                win11_dark.color(Token::CARD_BG),
                "AssetManager dark CARD_BG must inherit Win11 white veil for accent {accent:?}"
            );
            assert!(dark.color(Token::CARD_BG).a > 0.0 && dark.color(Token::CARD_BG).a < 1.0);
            assert_eq!(
                dark.color(Token::CONTROL_FILL),
                win11_dark.color(Token::CONTROL_FILL),
                "AssetManager dark CONTROL_FILL must inherit Win11 white veil for accent {accent:?}"
            );
            assert_eq!(
                dark.color(Token::WORKSPACE_SURFACE),
                win11_dark.color(Token::WORKSPACE_SURFACE),
                "AssetManager dark WORKSPACE_SURFACE must match win11::dark() for accent {accent:?}"
            );
        }

        // 确保 RenderWorkbench 同样基于 Win11 透明薄纱底板，不再使用不透明暗色卡片或 Material 蓝选中底
        let rw = ThemeSet::for_product(ProductPreset::RenderWorkbench, AccentBrand::Blue);
        let rw_dark = rw.palette(ThemeKind::Dark);
        assert_eq!(rw_dark.color(Token::NAV_BG).a, 0.0);
        assert_eq!(
            rw_dark.color(Token::CARD_BG),
            win11_dark.color(Token::CARD_BG)
        );
        assert_eq!(
            rw_dark.color(Token::NAV_SELECTED),
            win11_dark.color(Token::NAV_SELECTED)
        );
        assert_eq!(
            rw_dark.color(Token::ON_PRIMARY),
            win11_dark.color(Token::ON_PRIMARY)
        );

        // 确保 ProductPreset::Win11 与 ProductPreset::Standard 既有基准令牌不被改动
        let win11_default = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
        assert_eq!(
            win11_default
                .palette(ThemeKind::Dark)
                .color(Token::NAV_SELECTED),
            win11_dark.color(Token::NAV_SELECTED)
        );
        let std_default = ThemeSet::for_product(ProductPreset::Standard, AccentBrand::Blue);
        assert_eq!(
            std_default
                .palette(ThemeKind::Dark)
                .color(Token::NAV_SELECTED),
            standard.palette(ThemeKind::Dark).color(Token::NAV_SELECTED)
        );
    }

    #[test]
    fn with_system_accent_propagates_to_focus_selection_and_primary_tokens() {
        let base = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
        let custom_accent = Color::from_srgb8(0xE8, 0x5D, 0x75, 255);
        let themed = ThemeSet::for_product_with_system_accent(
            ProductPreset::Win11,
            AccentBrand::Blue,
            Some(custom_accent),
        );

        let base_dark = base.palette(ThemeKind::Dark);
        let themed_dark = themed.palette(ThemeKind::Dark);
        let themed_light = themed.palette(ThemeKind::Light);

        // 主强调色（驱动文本输入焦点下划线与选中指示条）已从默认亮蓝切换为系统强调色派生值
        assert_ne!(
            themed_dark.color(Token::PRIMARY),
            base_dark.color(Token::PRIMARY)
        );
        assert_eq!(
            themed_dark.color(Token::PREEDIT_UNDERLINE),
            themed_dark.color(Token::PRIMARY)
        );
        assert_eq!(
            themed_dark.color(Token::INDETERMINATE_FILL),
            themed_dark.color(Token::PRIMARY)
        );
        // Win11 双层高对比度焦点令牌严禁被系统强调色覆写。
        assert_eq!(
            themed_dark.color(Token::FOCUS_RING),
            Color::from_srgb8(255, 255, 255, 255)
        );
        assert_eq!(
            themed_dark.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(0, 0, 0, 0xB3)
        );
        assert_eq!(
            themed_light.color(Token::FOCUS_RING),
            Color::from_srgb8(0, 0, 0, 0xE4)
        );
        assert_eq!(
            themed_light.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(255, 255, 255, 0xB3)
        );
        assert!(themed_dark.color(Token::SELECTION).a > 0.15);
        assert!(themed_light.color(Token::PRIMARY).is_finite());

        // 高对比度调色板保持不受系统强调色覆写
        assert_eq!(
            themed.palette(ThemeKind::HighContrast),
            base.palette(ThemeKind::HighContrast)
        );

        // 生成 4 KiB LUT 合法
        let lut = ThemeLut::from_palette(themed_dark);
        assert_eq!(lut.bytes().len(), 4096);
    }

    #[test]
    fn with_win11_accent_palette_binds_exact_light2_and_dark1_slots() {
        let pal = crate::win11::Win11AccentPalette {
            light3: Color::from_srgb8(0xF5, 0xC6, 0xFF, 255),
            light2: Color::from_srgb8(0xDB, 0x9A, 0xE5, 255),
            light1: Color::from_srgb8(0xC7, 0x7A, 0xD4, 255),
            base: Color::from_srgb8(0x9A, 0x4C, 0xA8, 255),
            dark1: Color::from_srgb8(0x7B, 0x38, 0x87, 255),
            dark2: Color::from_srgb8(0x61, 0x2B, 0x6B, 255),
            dark3: Color::from_srgb8(0x47, 0x1E, 0x4F, 255),
        };
        let base = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
        let themed = ThemeSet::for_product_with_win11_accent_palette(
            ProductPreset::Win11,
            AccentBrand::Blue,
            Some(pal),
        );
        let dark = themed.palette(ThemeKind::Dark);
        let light = themed.palette(ThemeKind::Light);
        assert_eq!(dark.color(Token::PRIMARY), pal.light2);
        assert!(
            dark.color(Token::PRIMARY).luminance() > dark.color(Token::PRIMARY_HOVER).luminance()
                && dark.color(Token::PRIMARY_HOVER).luminance()
                    > dark.color(Token::PRIMARY_PRESSED).luminance(),
            "dark AccentButton must darken monotonically: rest={}, hover={}, pressed={}",
            dark.color(Token::PRIMARY).luminance(),
            dark.color(Token::PRIMARY_HOVER).luminance(),
            dark.color(Token::PRIMARY_PRESSED).luminance(),
        );
        assert_eq!(light.color(Token::PRIMARY), pal.dark1);
        assert!(
            light.color(Token::PRIMARY).luminance() < light.color(Token::PRIMARY_HOVER).luminance()
                && light.color(Token::PRIMARY_HOVER).luminance()
                    < light.color(Token::PRIMARY_PRESSED).luminance(),
            "light AccentButton must brighten monotonically: rest={}, hover={}, pressed={}",
            light.color(Token::PRIMARY).luminance(),
            light.color(Token::PRIMARY_HOVER).luminance(),
            light.color(Token::PRIMARY_PRESSED).luminance(),
        );
        assert_eq!(
            themed.palette(ThemeKind::HighContrast),
            base.palette(ThemeKind::HighContrast)
        );
        // Win11 AccentPalette 注入同样不得覆写双层黑白焦点令牌。
        assert_eq!(
            dark.color(Token::FOCUS_RING),
            Color::from_srgb8(255, 255, 255, 255)
        );
        assert_eq!(
            dark.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(0, 0, 0, 0xB3)
        );
        assert_eq!(
            light.color(Token::FOCUS_RING),
            Color::from_srgb8(0, 0, 0, 0xE4)
        );
        assert_eq!(
            light.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(255, 255, 255, 0xB3)
        );
    }

    #[test]
    fn all_product_presets_and_brands_preserve_high_visibility_focus_tokens() {
        for preset in [
            ProductPreset::Win11,
            ProductPreset::Standard,
            ProductPreset::AssetManager,
            ProductPreset::RenderWorkbench,
        ] {
            for brand in AccentBrand::ALL {
                let set = ThemeSet::for_product(preset, brand);
                let dark = set.palette(ThemeKind::Dark);
                let light = set.palette(ThemeKind::Light);
                let hc = set.palette(ThemeKind::HighContrast);
                assert_eq!(
                    dark.color(Token::FOCUS_RING),
                    Color::from_srgb8(255, 255, 255, 255),
                    "dark FOCUS_RING must stay white for {preset:?}/{brand:?}"
                );
                assert_eq!(
                    dark.color(Token::FOCUS_RING_INNER),
                    Color::from_srgb8(0, 0, 0, 0xB3),
                    "dark FOCUS_RING_INNER must stay 70% black for {preset:?}/{brand:?}"
                );
                assert_eq!(
                    light.color(Token::FOCUS_RING),
                    Color::from_srgb8(0, 0, 0, 0xE4),
                    "light FOCUS_RING must stay #E4000000 for {preset:?}/{brand:?}"
                );
                assert_eq!(
                    light.color(Token::FOCUS_RING_INNER),
                    Color::from_srgb8(255, 255, 255, 0xB3),
                    "light FOCUS_RING_INNER must stay #B3FFFFFF for {preset:?}/{brand:?}"
                );
                assert_eq!(hc.color(Token::FOCUS_RING).a, 1.0);
                assert_eq!(hc.color(Token::FOCUS_RING_INNER), Color::BLACK);
            }
        }
    }
}
