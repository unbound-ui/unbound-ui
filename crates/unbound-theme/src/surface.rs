//! 全局表面材质体系核心领域模型（ADR-0085）。
//!
//! 本模块定义跨 `unbound-theme`、`unbound-widgets`、`unbound-app` 与 `unbound-ui` 四层共享的
//! 表面材质契约，使应用内部容器（卡片、侧栏面板、浮层弹窗）与窗口级后景（`WindowBackdropMaterial`）
//! 及自定义壁纸（`BackgroundSettings`）正交解耦：
//! - [`SurfaceRole`]：四层语义表面角色（`Card` / `Panel` / `Overlay` / `Dialog`）；
//! - [`SurfaceStyle`]：四档内置表面材质风格（`Acrylic` / `Solid` / `Translucent` / `Flat`）；
//! - [`OverlayElevationTier`]：五档浮层解析阴影海拔阶梯（`Tooltip` / `Menu` / `Island` / `Flyout` / `Modal`）；
//! - [`SurfaceOverride`]：局部控件材质覆写（仅允许锁定内置风格，严禁绕过无障碍降级闸门）；
//! - [`SurfaceRecipe`]：经主题、风格、角色与系统透明策略确定性解析后的物理材质配方。

use serde::{Deserialize, Serialize};

use crate::{AcrylicPreset, ThemeKind, Token};

/// 应用内部容器的四层语义表面角色（ADR-0085）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceRole {
    /// 常规内容卡片、设置卡片与分组容器（`Acrylic` 下采用透底薄纱 + 1px 顶部高光，0 常驻模糊 Pass）。
    #[default]
    Card,
    /// 侧栏、抽屉、工作台与浮岛等大面积结构面板（`Acrylic` 下启用 `Pane` 档应用内亚克力模糊）。
    Panel,
    /// 菜单、Popover、ComboBox、HoverCard、OSD 等瞬态浮层（`Acrylic` 下启用 `Transient` 档应用内亚克力模糊）。
    Overlay,
    /// 模态对话框与确认弹窗（浅色与深色主题下均解析为不透明高对比实底卡片，0 模糊 Pass，符合 Win11 Fluent 2 `ContentDialog`）。
    Dialog,
}

impl SurfaceRole {
    /// 全部四类语义表面角色，用于矩阵测试与遍历。
    pub const ALL: [Self; 4] = [Self::Card, Self::Panel, Self::Overlay, Self::Dialog];

    /// 角色稳定英文标识符。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Panel => "panel",
            Self::Overlay => "overlay",
            Self::Dialog => "dialog",
        }
    }
}

/// 四档内置表面材质风格（ADR-0085）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceStyle {
    /// 毛玻璃：`Overlay`/`Panel` 启用 ADR-0069 应用内实时亚克力模糊，`Card` 采用透底薄纱 + 1px 顶部微高光。
    #[default]
    Acrylic,
    /// 不透明纯色：全站零模糊不透明实色表面 + 1px 描边 + 标准海拔阴影。
    Solid,
    /// 半透明薄纱：保留通透透色感但不触发 GPU 模糊 Pass，无噪点、低功耗。
    Translucent,
    /// 极简扁平：不透明实色 + 细描边 + 阴影归零，纯靠明度阶梯与描边分层。
    Flat,
}

impl SurfaceStyle {
    /// 全部四档内置表面材质风格。
    pub const ALL: [Self; 4] = [Self::Acrylic, Self::Solid, Self::Translucent, Self::Flat];

    /// 风格稳定英文标识符。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Acrylic => "acrylic",
            Self::Solid => "solid",
            Self::Translucent => "translucent",
            Self::Flat => "flat",
        }
    }

    /// 该风格在正常系统透明策略下是否包含半透明或模糊透底效果。
    #[must_use]
    pub const fn uses_transparency(self) -> bool {
        matches!(self, Self::Acrylic | Self::Translucent)
    }
}

/// 悬浮组件五档解析阴影海拔阶梯（方案 A · WinUI 3 原生标准）。
///
/// 取代控件层碎片化魔数阴影，为 `unbound-widgets` 与 `unbound-app` 提供统一的海拔深度真源：
/// - [`Self::Tooltip`]：`8.0dp`（`ToolTip`）；
/// - [`Self::Menu`]：`18.0dp`（`MenuFlyout`、`ContextMenu`、`Select`、`ComboBox`、`CommandBarFlyout`、`Notice`）；
/// - [`Self::Island`]：`20.0dp`（`FloatingSurface`、`CanvasToolbar`、`TaskHud`、`ScaleOsd`、`DragFeedbackHud`）；
/// - [`Self::Flyout`]：`24.0dp`（`Flyout`、`Popover`、`Popconfirm`、`TeachingTip`、`Tour`、`CommandPalette`、`TabActionsFlyout`、`WorkspaceSpacesFlyout`）；
/// - [`Self::Modal`]：`40.0dp`（`StandardModal`、`StandardAlertDialog`、`ContentDialog`、`drawer_left`、`drawer_right`）。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum OverlayElevationTier {
    /// 轻量提示浮层（`8.0dp`）。
    Tooltip,
    /// 菜单、下拉列表与通知卡片（`18.0dp`）。
    Menu,
    /// 悬浮工具岛、HUD 与 OSD（`20.0dp`）。
    Island,
    /// 标准锚定浮层、命令面板与引导提示（`24.0dp`）。
    #[default]
    Flyout,
    /// 模态对话框与停靠抽屉（`40.0dp`）。
    Modal,
}

impl OverlayElevationTier {
    /// 全部五档阴影海拔阶梯，按海拔从低到高排列。
    pub const ALL: [Self; 5] = [
        Self::Tooltip,
        Self::Menu,
        Self::Island,
        Self::Flyout,
        Self::Modal,
    ];

    /// 返回该阶梯对应的标准解析阴影模糊半径（逻辑像素 `dp`）。
    #[must_use]
    pub const fn shadow_radius(self) -> f32 {
        match self {
            Self::Tooltip => 8.0,
            Self::Menu => 18.0,
            Self::Island => 20.0,
            Self::Flyout => 24.0,
            Self::Modal => 40.0,
        }
    }

    /// 返回该阶梯的稳定英文标识符。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tooltip => "tooltip",
            Self::Menu => "menu",
            Self::Island => "island",
            Self::Flyout => "flyout",
            Self::Modal => "modal",
        }
    }
}

/// 经主题、风格、表面角色与只读系统透明策略解析后的开放物理材质配方（ADR-0085）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceRecipe {
    /// 前景底板填充语义令牌。
    pub fill_token: Token,
    /// 前景底板填充不透明度 `[0.0, 1.0]`。
    pub fill_opacity: f32,
    /// 边框描边语义令牌（[`Token::NONE`] 表示无描边）。
    pub border_token: Token,
    /// 边框宽度（逻辑像素）。
    pub border_width: f32,
    /// 可选顶部 1px 微高光描边语义令牌（[`Token::NONE`] 表示不绘制）。
    pub top_highlight_token: Token,
    /// 海拔阴影缩放倍率（`1.0` 为标准阴影，`0.0` 为 `Flat` 风格消除阴影）。
    pub shadow_scale: f32,
    /// 可选的应用内亚克力模糊预设（`Some` 触发 GPU Dual-Kawase 模糊 Pass，`None` 为 0 模糊 Pass）。
    pub acrylic_preset: Option<AcrylicPreset>,
    /// 可选的逻辑像素模糊半径覆写（`None` 时按 `acrylic_preset.default_blur()`）。
    pub blur_radius: Option<f32>,
}

/// 局部控件表面材质覆写（ADR-0085）。
///
/// 供视频播放 HUD、拖拽/缩放过渡帧或特殊卡片局部锁定内置 [`SurfaceStyle`]，
/// 避免被全局风格切换破坏；所有覆写仍强制经过高对比度与系统透明策略无障碍降级闸门，
/// 不允许外部传入绕过闸门的自定义 [`SurfaceRecipe`]。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceOverride {
    /// 局部锁定为指定内置风格（忽略全局 [`SurfaceStyle`]，仍遵循高对比度与系统透明策略降级闸门）。
    Style(SurfaceStyle),
}

impl SurfaceRecipe {
    /// 按主题模式、全局风格、表面角色与只读系统透明策略确定性解析物理材质配方（ADR-0085）。
    ///
    /// - 当 `theme == ThemeKind::HighContrast` 或 `system_transparency_enabled == false` 时，
    ///   无损回退至 [`SurfaceStyle::Solid`] 纯色配方，确保无障碍可读性且不篡改用户保存的风格偏好；
    /// - `Acrylic` 下：`Overlay` / `Panel` 产出对应 [`AcrylicPreset`] 模糊请求，`Card` 保持 0 常驻模糊 Pass，
    ///   采用半透明透底薄纱 + 1px 顶部微高光描边；
    /// - `Solid` / `Translucent` / `Flat` 下全站 0 模糊 Pass，`Flat` 阴影倍率归零。
    #[must_use]
    pub const fn resolve(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
    ) -> Self {
        let effective_style =
            if matches!(theme, ThemeKind::HighContrast) || !system_transparency_enabled {
                SurfaceStyle::Solid
            } else {
                style
            };
        let is_light = matches!(theme, ThemeKind::Light);

        match (effective_style, role) {
            (SurfaceStyle::Acrylic, SurfaceRole::Overlay) => Self {
                fill_token: Token::ACRYLIC_TINT_TRANSIENT,
                // 浅色瞬态浮层大幅下调二次白纱不透明度以防洗白；暗色校准至 0.12（配合 Pass 2 防透脏内核与 0.48 透明下限），
                // 在透明云母上保留通透层次的同时防止彩色底图透脏（ADR-0127）。
                fill_opacity: if is_light { 0.08 } else { 0.12 },
                border_token: Token::FLYOUT_STROKE,
                border_width: 1.0,
                top_highlight_token: Token::SURFACE_TOP_HIGHLIGHT,
                shadow_scale: 1.0,
                acrylic_preset: Some(AcrylicPreset::Transient),
                blur_radius: Some(AcrylicPreset::Transient.default_blur()),
            },
            (SurfaceStyle::Acrylic, SurfaceRole::Panel) => Self {
                fill_token: Token::ACRYLIC_TINT_TRANSIENT,
                fill_opacity: if is_light { 0.36 } else { 0.32 },
                border_token: Token::FLYOUT_STROKE,
                border_width: 1.0,
                top_highlight_token: Token::SURFACE_TOP_HIGHLIGHT,
                shadow_scale: 1.0,
                acrylic_preset: Some(AcrylicPreset::Pane),
                blur_radius: Some(AcrylicPreset::Pane.default_blur()),
            },
            (SurfaceStyle::Acrylic, SurfaceRole::Card) => Self {
                fill_token: Token::CARD_BG,
                // 卡片透明度由 CARD_BG* / EXPANDER_CONTENT_BG 语义令牌独占控制，避免着色器二次衰减（ADR-0128）。
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Solid, SurfaceRole::Overlay) => Self {
                fill_token: Token::ACRYLIC_FALLBACK,
                fill_opacity: 1.0,
                border_token: Token::FLYOUT_STROKE,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Solid, SurfaceRole::Panel) => Self {
                fill_token: Token::SURFACE_RAISED,
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Solid, SurfaceRole::Card) => Self {
                // Win11 深色主题中 CARD_BG 为 5% 白薄纱，Solid 实底卡片必须使用全不透明的 SURFACE_RAISED。
                fill_token: Token::SURFACE_RAISED,
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Translucent, SurfaceRole::Overlay) => Self {
                fill_token: Token::ACRYLIC_FALLBACK,
                fill_opacity: if is_light { 0.84 } else { 0.82 },
                border_token: Token::FLYOUT_STROKE,
                border_width: 1.0,
                top_highlight_token: Token::SURFACE_TOP_HIGHLIGHT,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Translucent, SurfaceRole::Panel) => Self {
                fill_token: Token::SURFACE_RAISED,
                fill_opacity: if is_light { 0.80 } else { 0.76 },
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::SURFACE_TOP_HIGHLIGHT,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Translucent, SurfaceRole::Card) => Self {
                fill_token: Token::CARD_BG,
                // 卡片透明度由 CARD_BG* / EXPANDER_CONTENT_BG 语义令牌独占控制，避免着色器二次衰减（ADR-0128）。
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Flat, SurfaceRole::Overlay) => Self {
                fill_token: Token::ACRYLIC_FALLBACK,
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 0.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Flat, SurfaceRole::Panel) => Self {
                fill_token: Token::SURFACE_RAISED,
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 0.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Flat, SurfaceRole::Card) => Self {
                // Flat 扁平实底卡片同样使用全不透明的 SURFACE_RAISED，避免 Win11 CARD_BG 薄纱透底。
                fill_token: Token::SURFACE_RAISED,
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 0.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (
                SurfaceStyle::Acrylic | SurfaceStyle::Solid | SurfaceStyle::Translucent,
                SurfaceRole::Dialog,
            ) => Self {
                // 模态对话框在深色遮罩之上始终采用不透明高对比实底与零模糊，避免浅色瞬态亚克力洗白透底。
                fill_token: Token::ACRYLIC_FALLBACK,
                fill_opacity: 1.0,
                border_token: Token::FLYOUT_STROKE,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 1.0,
                acrylic_preset: None,
                blur_radius: None,
            },
            (SurfaceStyle::Flat, SurfaceRole::Dialog) => Self {
                fill_token: Token::ACRYLIC_FALLBACK,
                fill_opacity: 1.0,
                border_token: Token::CARD_BORDER,
                border_width: 1.0,
                top_highlight_token: Token::NONE,
                shadow_scale: 0.0,
                acrylic_preset: None,
                blur_radius: None,
            },
        }
    }

    /// 结合可选局部 [`SurfaceOverride`] 逃生舱解析物理材质配方。
    #[must_use]
    pub const fn resolve_with_override(
        theme: ThemeKind,
        global_style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        surface_override: Option<SurfaceOverride>,
    ) -> Self {
        match surface_override {
            Some(SurfaceOverride::Style(locked_style)) => {
                Self::resolve(theme, locked_style, role, system_transparency_enabled)
            }
            None => Self::resolve(theme, global_style, role, system_transparency_enabled),
        }
    }

    /// 返回实际生效的逻辑像素模糊半径；无需模糊时返回 `None`。
    #[must_use]
    pub const fn effective_blur_radius(self) -> Option<f32> {
        match (self.acrylic_preset, self.blur_radius) {
            (Some(_), Some(r)) => Some(r),
            (Some(preset), None) => Some(preset.default_blur()),
            (None, _) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_surface_style_is_acrylic() {
        assert_eq!(SurfaceStyle::default(), SurfaceStyle::Acrylic);
        assert_eq!(SurfaceRole::default(), SurfaceRole::Card);
    }

    #[test]
    fn acrylic_card_has_zero_blur_and_no_top_highlight_while_panel_and_overlay_blur() {
        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            let card =
                SurfaceRecipe::resolve(theme, SurfaceStyle::Acrylic, SurfaceRole::Card, true);
            assert_eq!(card.acrylic_preset, None);
            assert_eq!(card.effective_blur_radius(), None);
            assert_eq!(card.fill_opacity, 1.0);
            assert_eq!(card.top_highlight_token, Token::NONE);
            assert_eq!(card.shadow_scale, 1.0);

            let panel =
                SurfaceRecipe::resolve(theme, SurfaceStyle::Acrylic, SurfaceRole::Panel, true);
            assert_eq!(panel.acrylic_preset, Some(AcrylicPreset::Pane));
            assert_eq!(
                panel.effective_blur_radius(),
                Some(AcrylicPreset::Pane.default_blur())
            );
            assert!(panel.fill_opacity > 0.0 && panel.fill_opacity < 1.0);

            let overlay =
                SurfaceRecipe::resolve(theme, SurfaceStyle::Acrylic, SurfaceRole::Overlay, true);
            assert_eq!(overlay.acrylic_preset, Some(AcrylicPreset::Transient));
            assert_eq!(
                overlay.effective_blur_radius(),
                Some(AcrylicPreset::Transient.default_blur())
            );
            assert!(overlay.fill_opacity > 0.0 && overlay.fill_opacity < 1.0);
            let expected_overlay_opacity = if matches!(theme, ThemeKind::Light) {
                0.08
            } else {
                0.12
            };
            assert!((overlay.fill_opacity - expected_overlay_opacity).abs() < 1e-6);
        }
    }

    #[test]
    fn non_acrylic_styles_never_request_blur_and_flat_zeroes_shadow() {
        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            for role in SurfaceRole::ALL {
                let solid = SurfaceRecipe::resolve(theme, SurfaceStyle::Solid, role, true);
                assert_eq!(solid.acrylic_preset, None);
                assert_eq!(solid.fill_opacity, 1.0);
                assert_eq!(solid.shadow_scale, 1.0);
                assert_eq!(solid.top_highlight_token, Token::NONE);

                let translucent =
                    SurfaceRecipe::resolve(theme, SurfaceStyle::Translucent, role, true);
                assert_eq!(translucent.acrylic_preset, None);
                if matches!(role, SurfaceRole::Card | SurfaceRole::Dialog) {
                    assert_eq!(translucent.fill_opacity, 1.0);
                } else {
                    assert!(translucent.fill_opacity > 0.5 && translucent.fill_opacity < 1.0);
                }
                assert_eq!(translucent.shadow_scale, 1.0);

                let flat = SurfaceRecipe::resolve(theme, SurfaceStyle::Flat, role, true);
                assert_eq!(flat.acrylic_preset, None);
                assert_eq!(flat.fill_opacity, 1.0);
                assert_eq!(flat.shadow_scale, 0.0);
                assert_eq!(flat.top_highlight_token, Token::NONE);
            }
        }
    }

    #[test]
    fn high_contrast_and_system_transparency_off_always_degrade_to_solid() {
        for style in SurfaceStyle::ALL {
            for role in SurfaceRole::ALL {
                let hc = SurfaceRecipe::resolve(ThemeKind::HighContrast, style, role, true);
                let hc_solid = SurfaceRecipe::resolve(
                    ThemeKind::HighContrast,
                    SurfaceStyle::Solid,
                    role,
                    true,
                );
                assert_eq!(hc, hc_solid);
                assert_eq!(hc.fill_opacity, 1.0);
                assert_eq!(hc.acrylic_preset, None);

                for theme in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
                    let off = SurfaceRecipe::resolve(theme, style, role, false);
                    let expected = SurfaceRecipe::resolve(theme, SurfaceStyle::Solid, role, true);
                    assert_eq!(off, expected);
                    assert_eq!(off.fill_opacity, 1.0);
                    assert_eq!(off.acrylic_preset, None);
                }
            }
        }
    }

    #[test]
    fn surface_override_isolates_widget_from_global_style_changes_and_honors_a11y_gates() {
        for global_style in SurfaceStyle::ALL {
            let resolved_solid = SurfaceRecipe::resolve_with_override(
                ThemeKind::Dark,
                global_style,
                SurfaceRole::Overlay,
                true,
                Some(SurfaceOverride::Style(SurfaceStyle::Solid)),
            );
            assert_eq!(
                resolved_solid,
                SurfaceRecipe::resolve(
                    ThemeKind::Dark,
                    SurfaceStyle::Solid,
                    SurfaceRole::Overlay,
                    true
                )
            );

            let resolved_translucent = SurfaceRecipe::resolve_with_override(
                ThemeKind::Light,
                global_style,
                SurfaceRole::Panel,
                true,
                Some(SurfaceOverride::Style(SurfaceStyle::Translucent)),
            );
            assert_eq!(
                resolved_translucent,
                SurfaceRecipe::resolve(
                    ThemeKind::Light,
                    SurfaceStyle::Translucent,
                    SurfaceRole::Panel,
                    true
                )
            );

            // 高对比度与关闭系统透明效果时，即使局部锁定 Acrylic 也必须强制降级为 Solid。
            let hc_override = SurfaceRecipe::resolve_with_override(
                ThemeKind::HighContrast,
                global_style,
                SurfaceRole::Overlay,
                true,
                Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
            );
            assert_eq!(
                hc_override,
                SurfaceRecipe::resolve(
                    ThemeKind::HighContrast,
                    SurfaceStyle::Solid,
                    SurfaceRole::Overlay,
                    true
                )
            );
            assert_eq!(hc_override.top_highlight_token, Token::NONE);

            let no_trans_override = SurfaceRecipe::resolve_with_override(
                ThemeKind::Dark,
                global_style,
                SurfaceRole::Overlay,
                false,
                Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
            );
            assert_eq!(
                no_trans_override,
                SurfaceRecipe::resolve(
                    ThemeKind::Dark,
                    SurfaceStyle::Solid,
                    SurfaceRole::Overlay,
                    false
                )
            );
            assert_eq!(no_trans_override.top_highlight_token, Token::NONE);
        }
    }

    #[test]
    fn top_highlight_activates_only_for_acrylic_and_translucent_overlay_or_panel() {
        for theme in ThemeKind::ALL {
            for style in SurfaceStyle::ALL {
                for role in SurfaceRole::ALL {
                    for system_transparency in [true, false] {
                        let recipe =
                            SurfaceRecipe::resolve(theme, style, role, system_transparency);
                        let should_highlight = system_transparency
                            && !matches!(theme, ThemeKind::HighContrast)
                            && matches!(style, SurfaceStyle::Acrylic | SurfaceStyle::Translucent)
                            && matches!(role, SurfaceRole::Overlay | SurfaceRole::Panel);
                        let expected = if should_highlight {
                            Token::SURFACE_TOP_HIGHLIGHT
                        } else {
                            Token::NONE
                        };
                        assert_eq!(
                            recipe.top_highlight_token, expected,
                            "mismatch for theme={theme:?}, style={style:?}, role={role:?}, trans={system_transparency}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn overlay_elevation_tier_maps_five_canonical_shadow_radii_in_order() {
        let expected = [
            (OverlayElevationTier::Tooltip, 8.0, "tooltip"),
            (OverlayElevationTier::Menu, 18.0, "menu"),
            (OverlayElevationTier::Island, 20.0, "island"),
            (OverlayElevationTier::Flyout, 24.0, "flyout"),
            (OverlayElevationTier::Modal, 40.0, "modal"),
        ];
        assert_eq!(OverlayElevationTier::ALL.len(), expected.len());
        assert_eq!(
            OverlayElevationTier::default(),
            OverlayElevationTier::Flyout
        );

        let mut prev_radius = 0.0_f32;
        for (idx, (tier, radius, name)) in expected.into_iter().enumerate() {
            assert_eq!(OverlayElevationTier::ALL[idx], tier);
            assert_eq!(tier.shadow_radius(), radius);
            assert_eq!(tier.name(), name);
            assert!(tier.shadow_radius() > prev_radius);
            prev_radius = tier.shadow_radius();

            let json = serde_json::to_string(&tier).expect("serialize OverlayElevationTier");
            let back: OverlayElevationTier =
                serde_json::from_str(&json).expect("deserialize OverlayElevationTier");
            assert_eq!(back, tier);
        }
    }

    #[test]
    fn dark_acrylic_overlay_calibrates_fill_opacity_while_preserving_light_and_fallbacks() {
        let dark_overlay = SurfaceRecipe::resolve(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(dark_overlay.fill_token, Token::ACRYLIC_TINT_TRANSIENT);
        assert_eq!(dark_overlay.acrylic_preset, Some(AcrylicPreset::Transient));
        assert!(
            (dark_overlay.fill_opacity - 0.12).abs() < 1e-6
                && dark_overlay.fill_opacity > 0.08
                && dark_overlay.fill_opacity < 0.20,
            "dark acrylic overlay fill_opacity should stay calibrated at 0.12 for translucent mica parity: {}",
            dark_overlay.fill_opacity
        );

        let light_overlay = SurfaceRecipe::resolve(
            ThemeKind::Light,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(light_overlay.fill_opacity, 0.08);
        assert_eq!(light_overlay.acrylic_preset, Some(AcrylicPreset::Transient));

        for style in SurfaceStyle::ALL {
            let hc =
                SurfaceRecipe::resolve(ThemeKind::HighContrast, style, SurfaceRole::Overlay, true);
            assert_eq!(hc.fill_opacity, 1.0);
            assert_eq!(hc.acrylic_preset, None);

            let no_trans =
                SurfaceRecipe::resolve(ThemeKind::Dark, style, SurfaceRole::Overlay, false);
            assert_eq!(no_trans.fill_opacity, 1.0);
            assert_eq!(no_trans.acrylic_preset, None);
        }
    }

    #[test]
    fn dialog_role_resolves_to_opaque_zero_blur_while_overlay_remains_unchanged() {
        for theme in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
            for style in SurfaceStyle::ALL {
                for trans in [true, false] {
                    let dialog = SurfaceRecipe::resolve(theme, style, SurfaceRole::Dialog, trans);
                    assert_eq!(dialog.fill_token, Token::ACRYLIC_FALLBACK);
                    assert_eq!(dialog.fill_opacity, 1.0);
                    assert_eq!(dialog.acrylic_preset, None);
                    assert_eq!(dialog.effective_blur_radius(), None);
                    assert_eq!(dialog.border_width, 1.0);
                    assert_eq!(dialog.top_highlight_token, Token::NONE);
                }
            }
        }

        // 确保 SurfaceRole::Overlay 面向菜单/Flyout/Popover 的既有配方零回归。
        let light_overlay = SurfaceRecipe::resolve(
            ThemeKind::Light,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(light_overlay.fill_token, Token::ACRYLIC_TINT_TRANSIENT);
        assert_eq!(light_overlay.fill_opacity, 0.08);
        assert_eq!(light_overlay.acrylic_preset, Some(AcrylicPreset::Transient));

        let dark_overlay = SurfaceRecipe::resolve(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(dark_overlay.fill_token, Token::ACRYLIC_TINT_TRANSIENT);
        assert_eq!(dark_overlay.fill_opacity, 0.12);
        assert_eq!(dark_overlay.acrylic_preset, Some(AcrylicPreset::Transient));
    }

    #[test]
    fn surface_style_serde_roundtrip() {
        for style in SurfaceStyle::ALL {
            let json = serde_json::to_string(&style).expect("serialize SurfaceStyle");
            let back: SurfaceStyle = serde_json::from_str(&json).expect("deserialize SurfaceStyle");
            assert_eq!(back, style);
        }
    }
}
