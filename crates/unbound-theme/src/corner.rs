//! 全局圆角语义体系核心领域模型。
//!
//! 本模块定义跨 `unbound-theme`、`unbound-widgets`、`unbound-app` 与 `unbound-platform` 共享的
//! 圆角契约，将圆角曲率预设、全局圆角尺度、窗口级圆角档位与控件语义角色正交解耦：
//! - [`CornerPreset`]：五档圆角曲率预设（`Sharp` / `CssRound` / `XiaomiAlive` / `IosSquircle` / `Custom`）；
//! - [`CornerRadiusScale`]：四档全局圆角半径尺度（`None` / `Compact` / `Standard` / `Generous`）；
//! - [`WindowCornerTier`]：映射至平台原生窗口圆角的档位（`DoNotRound` / `RoundSmall` / `Round`）；
//! - [`CornerSettings`]：可序列化的用户级全局圆角偏好；
//! - [`CornerRole`] / [`CornerOverride`] / [`CornerContext`] / [`ResolvedCorner`]：语义角色解析与局部覆写逃生舱。

use serde::{Deserialize, Serialize};
use unbound_math::corner::{
    CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND, CORNER_N_XIAOMI, canonicalize_corner_n,
    corner_n_to_css_k,
};

/// 全局圆角曲率预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CornerPreset {
    /// 纯直角风格（所有非豁免圆角半径归零，窗口圆角关闭）。
    Sharp,
    /// 标准 CSS 圆弧（超椭圆指数 $n = 2.0$）。
    #[default]
    CssRound,
    /// 小米原研哉 Alive 超椭圆曲率（$n = 3.0$）。
    XiaomiAlive,
    /// iOS Squircle 连续曲率（$n = 4.5$）。
    IosSquircle,
    /// 用户自定义超椭圆指数（读取 [`CornerSettings::custom_n`]）。
    Custom,
}

impl CornerPreset {
    /// 全部五档圆角曲率预设，用于设置页遍历与矩阵测试。
    pub const ALL: [Self; 5] = [
        Self::Sharp,
        Self::CssRound,
        Self::XiaomiAlive,
        Self::IosSquircle,
        Self::Custom,
    ];

    /// 返回预设稳定英文标识符。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sharp => "sharp",
            Self::CssRound => "css_round",
            Self::XiaomiAlive => "xiaomi_alive",
            Self::IosSquircle => "ios_squircle",
            Self::Custom => "custom",
        }
    }

    /// 返回该预设对应的固定超椭圆指数提示；`Sharp` 与 `Custom` 无固定曲率，返回 `None`。
    #[must_use]
    pub const fn n_hint(self) -> Option<f32> {
        match self {
            Self::Sharp | Self::Custom => None,
            Self::CssRound => Some(CORNER_N_ROUND),
            Self::XiaomiAlive => Some(CORNER_N_XIAOMI),
            Self::IosSquircle => Some(CORNER_N_IOS_SQUIRCLE),
        }
    }
}

/// 全局圆角半径缩放尺度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CornerRadiusScale {
    /// 无圆角（倍率 `0.0`）。
    None,
    /// 紧凑圆角（倍率 `0.75`）。
    Compact,
    /// 标准圆角（倍率 `1.0`）。
    #[default]
    Standard,
    /// 宽松圆角（倍率 `1.5`）。
    Generous,
}

impl CornerRadiusScale {
    /// 全部四档圆角半径尺度。
    pub const ALL: [Self; 4] = [Self::None, Self::Compact, Self::Standard, Self::Generous];

    /// 返回尺度稳定英文标识符。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Generous => "generous",
        }
    }

    /// 返回该尺度对应的逻辑半径缩放倍率。
    #[must_use]
    pub const fn multiplier(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Compact => 0.75,
            Self::Standard => 1.0,
            Self::Generous => 1.5,
        }
    }
}

/// 原生顶层窗口圆角档位（与平台 `WindowCornerPreference` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WindowCornerTier {
    /// 禁用窗口系统圆角（直角）。
    DoNotRound,
    /// 小圆角窗口（对应 Win11 `DWMWCP_ROUNDSMALL`）。
    RoundSmall,
    /// 标准圆角窗口（对应 Win11 `DWMWCP_ROUND`）。
    #[default]
    Round,
}

/// 用户级全局圆角偏好设置。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CornerSettings {
    /// 圆角曲率预设。
    pub preset: CornerPreset,
    /// 全局圆角半径缩放尺度。
    pub radius_scale: CornerRadiusScale,
    /// 当 `preset == CornerPreset::Custom` 时使用的自定义超椭圆指数（默认 `3.0`）。
    pub custom_n: f32,
}

impl Default for CornerSettings {
    fn default() -> Self {
        Self {
            preset: CornerPreset::CssRound,
            radius_scale: CornerRadiusScale::Standard,
            custom_n: CORNER_N_XIAOMI,
        }
    }
}

impl CornerSettings {
    /// 当前设置是否等效于纯直角（`Sharp` 预设或 `None` 尺度）。
    #[must_use]
    pub const fn is_sharp(self) -> bool {
        matches!(self.preset, CornerPreset::Sharp)
            || matches!(self.radius_scale, CornerRadiusScale::None)
    }

    /// 解析经 6-bit 规范化后的实际生效超椭圆指数 $n$，保证 CPU 与 GPU 一致。
    #[must_use]
    pub fn effective_n(self) -> f32 {
        let raw = match self.preset {
            CornerPreset::Sharp | CornerPreset::CssRound => CORNER_N_ROUND,
            CornerPreset::XiaomiAlive => CORNER_N_XIAOMI,
            CornerPreset::IosSquircle => CORNER_N_IOS_SQUIRCLE,
            CornerPreset::Custom => self.custom_n,
        };
        canonicalize_corner_n(raw)
    }

    /// 解析实际生效的圆角半径缩放倍率；纯直角模式下强制为 `0.0`。
    #[must_use]
    pub const fn effective_radius_scale(self) -> f32 {
        if self.is_sharp() {
            0.0
        } else {
            self.radius_scale.multiplier()
        }
    }

    /// 返回当前生效超椭圆指数对应的 CSS `corner-shape` 参数 $K = \log_2 n$。
    #[must_use]
    pub fn css_k(self) -> f32 {
        corner_n_to_css_k(self.effective_n())
    }

    /// 将当前全局圆角设置映射为原生窗口圆角档位。
    ///
    /// - `Sharp` 或 `CornerRadiusScale::None` → [`WindowCornerTier::DoNotRound`]；
    /// - `CornerRadiusScale::Compact` → [`WindowCornerTier::RoundSmall`]；
    /// - 其余档位 → [`WindowCornerTier::Round`]。
    #[must_use]
    pub const fn window_corner_tier(self) -> WindowCornerTier {
        if self.is_sharp() {
            WindowCornerTier::DoNotRound
        } else {
            match self.radius_scale {
                CornerRadiusScale::None => WindowCornerTier::DoNotRound,
                CornerRadiusScale::Compact => WindowCornerTier::RoundSmall,
                CornerRadiusScale::Standard | CornerRadiusScale::Generous => {
                    WindowCornerTier::Round
                }
            }
        }
    }
}

/// 语义圆角角色，替代散落各处的硬编码像素半径常量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CornerRole {
    /// 常规控件（按钮、输入框、下拉框，基准 `4px`）。
    #[default]
    Control,
    /// 卡片与分组容器（基准 `4px`）。
    Card,
    /// 导航选中项（基准 `4px`）。
    Nav,
    /// 胶囊容器与大型标签（基准 `8px`）。
    Capsule,
    /// 列表/网格选中态高亮框（基准 `4px`）。
    ItemSelected,
    /// 浮层容器（菜单、气泡、Popover，基准 `8px`）。
    Overlay,
    /// 模态对话框与抽屉（基准 `8px`）。
    Dialog,
    /// 微型徽标与计数标签（基准 `4px`）。
    Badge,
    /// 工具提示浮层（基准 `4px`）。
    Tooltip,
    /// 全圆胶囊 / 圆形（如开关轨道、头像圆环，基准 `9999px`，默认豁免全局缩放与超椭圆）。
    Pill,
}

impl CornerRole {
    /// 全部十类语义圆角角色。
    pub const ALL: [Self; 10] = [
        Self::Control,
        Self::Card,
        Self::Nav,
        Self::Capsule,
        Self::ItemSelected,
        Self::Overlay,
        Self::Dialog,
        Self::Badge,
        Self::Tooltip,
        Self::Pill,
    ];

    /// 返回 100% 标准尺度下的基准逻辑圆角半径（像素）。
    #[must_use]
    pub const fn base_radius(self) -> f32 {
        match self {
            Self::Control
            | Self::Card
            | Self::Nav
            | Self::ItemSelected
            | Self::Badge
            | Self::Tooltip => 4.0,
            Self::Capsule | Self::Overlay | Self::Dialog => 8.0,
            Self::Pill => 9999.0,
        }
    }

    /// 该角色是否默认豁免全局圆角缩放与超椭圆曲率替换（目前仅 [`Self::Pill`] 豁免）。
    #[must_use]
    pub const fn is_exempt(self) -> bool {
        matches!(self, Self::Pill)
    }
}

/// 局部控件圆角覆写逃生舱。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum CornerOverride {
    /// 继承控件默认语义角色与全局 [`CornerSettings`]。
    #[default]
    Inherit,
    /// 豁免全局圆角缩放与超椭圆曲率，保留基准圆角半径与标准 $L_2$ 圆弧。
    Exempt,
    /// 显式切换为指定的语义圆角角色。
    Role(CornerRole),
    /// 显式锁定四角圆角半径与可选超椭圆指数（`None` 时沿用全局 `effective_n`）。
    Custom {
        /// 四角独立圆角半径（`[TL, TR, BR, BL]`）。
        radii: [f32; 4],
        /// 可选超椭圆指数覆写。
        corner_n: Option<f32>,
    },
}

/// 经 [`CornerContext`] 解析后的确定性圆角绘制参数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedCorner {
    /// 解析后的四角逻辑圆角半径（`[TL, TR, BR, BL]`）。
    pub radii: [f32; 4],
    /// 解析后的超椭圆指数（已规范化至 6-bit 精度）。
    pub corner_n: f32,
    /// 是否处于全局圆角豁免态。
    pub exempt: bool,
}

/// 圆角解析上下文，将全局 [`CornerSettings`] 应用到语义角色或原始半径上。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CornerContext {
    /// 当前生效的全局圆角偏好。
    pub settings: CornerSettings,
}

impl CornerContext {
    /// 基于指定 [`CornerSettings`] 构造圆角解析上下文。
    #[must_use]
    pub const fn new(settings: CornerSettings) -> Self {
        Self { settings }
    }

    /// 解析语义角色对应的最终圆角参数。
    #[must_use]
    pub fn resolve_role(self, role: CornerRole) -> ResolvedCorner {
        self.resolve_radii([role.base_radius(); 4], role.is_exempt())
    }

    /// 结合基准语义角色与局部 [`CornerOverride`] 解析最终圆角参数。
    #[must_use]
    pub fn resolve_override(
        self,
        base_role: CornerRole,
        override_spec: CornerOverride,
    ) -> ResolvedCorner {
        match override_spec {
            CornerOverride::Inherit => self.resolve_role(base_role),
            CornerOverride::Exempt => self.resolve_radii([base_role.base_radius(); 4], true),
            CornerOverride::Role(role) => self.resolve_role(role),
            CornerOverride::Custom { radii, corner_n } => ResolvedCorner {
                radii: [
                    sanitize_radius(radii[0]),
                    sanitize_radius(radii[1]),
                    sanitize_radius(radii[2]),
                    sanitize_radius(radii[3]),
                ],
                corner_n: corner_n
                    .map_or_else(|| self.settings.effective_n(), canonicalize_corner_n),
                exempt: true,
            },
        }
    }

    /// 解析单个逻辑圆角半径；非有限或非正值安全归零，豁免态原样保留。
    #[must_use]
    pub fn resolve_radius(self, radius: f32, exempt: bool) -> f32 {
        let safe = sanitize_radius(radius);
        if exempt {
            safe
        } else {
            safe * self.settings.effective_radius_scale()
        }
    }

    /// 将当前上下文的圆角尺度应用到四角独立半径数组。
    #[must_use]
    pub fn apply_to_radii(self, radii: [f32; 4], exempt: bool) -> [f32; 4] {
        [
            self.resolve_radius(radii[0], exempt),
            self.resolve_radius(radii[1], exempt),
            self.resolve_radius(radii[2], exempt),
            self.resolve_radius(radii[3], exempt),
        ]
    }

    /// 将当前上下文应用到基准四角半径数组并返回完整 [`ResolvedCorner`]。
    #[must_use]
    pub fn resolve_radii(self, base_radii: [f32; 4], exempt: bool) -> ResolvedCorner {
        let radii = self.apply_to_radii(base_radii, exempt);
        let corner_n = if exempt {
            CORNER_N_ROUND
        } else {
            self.settings.effective_n()
        };
        ResolvedCorner {
            radii,
            corner_n,
            exempt,
        }
    }
}

/// 清理非有限或负值圆角半径，防止脏数据污染 SDF。
#[inline]
fn sanitize_radius(radius: f32) -> f32 {
    if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::corner::{
        CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND, CORNER_N_XIAOMI, canonicalize_corner_n,
    };

    use super::{
        CornerContext, CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
        WindowCornerTier,
    };

    #[test]
    fn serde_default_deserializes_empty_and_partial_objects() {
        let empty: CornerSettings =
            serde_json::from_str("{}").expect("empty json must deserialize");
        assert_eq!(empty, CornerSettings::default());
        assert_eq!(empty.preset, CornerPreset::CssRound);
        assert_eq!(empty.radius_scale, CornerRadiusScale::Standard);
        assert!((empty.custom_n - CORNER_N_XIAOMI).abs() < f32::EPSILON);

        let partial: CornerSettings = serde_json::from_str(r#"{"preset":"IosSquircle"}"#)
            .expect("partial json must deserialize");
        assert_eq!(partial.preset, CornerPreset::IosSquircle);
        assert_eq!(partial.radius_scale, CornerRadiusScale::Standard);
        assert!((partial.custom_n - CORNER_N_XIAOMI).abs() < f32::EPSILON);

        let roundtrip_json = serde_json::to_string(&partial).expect("must serialize");
        let roundtrip: CornerSettings =
            serde_json::from_str(&roundtrip_json).expect("must deserialize roundtrip");
        assert_eq!(roundtrip, partial);
    }

    #[test]
    fn preset_and_scale_resolve_radii_and_exponents() {
        // 标准 CSS 圆弧
        let default_ctx = CornerContext::default();
        let card = default_ctx.resolve_role(CornerRole::Card);
        assert_eq!(card.radii, [4.0; 4]);
        assert!((card.corner_n - CORNER_N_ROUND).abs() < 1e-6);
        assert!(!card.exempt);

        // 小米 Alive + Generous (1.5x)
        let xiaomi_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });
        let overlay = xiaomi_ctx.resolve_role(CornerRole::Overlay);
        assert_eq!(overlay.radii, [12.0; 4]);
        assert!((overlay.corner_n - CORNER_N_XIAOMI).abs() < 1e-6);
        assert!(!overlay.exempt);

        // Pill 角色豁免全局缩放与超椭圆曲率
        let pill = xiaomi_ctx.resolve_role(CornerRole::Pill);
        assert_eq!(pill.radii, [9999.0; 4]);
        assert!((pill.corner_n - CORNER_N_ROUND).abs() < 1e-6);
        assert!(pill.exempt);

        // Sharp 预设将非豁免半径归零，但 Pill 仍保持豁免
        let sharp_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 4.5,
        });
        assert!(sharp_ctx.settings.is_sharp());
        assert_eq!(sharp_ctx.settings.effective_radius_scale(), 0.0);
        assert_eq!(sharp_ctx.resolve_role(CornerRole::Control).radii, [0.0; 4]);
        assert_eq!(sharp_ctx.resolve_role(CornerRole::Pill).radii, [9999.0; 4]);

        // Custom 预设通过 canonicalize_corner_n 与 GPU 6-bit 精度对齐
        let custom_settings = CornerSettings {
            preset: CornerPreset::Custom,
            radius_scale: CornerRadiusScale::Compact,
            custom_n: 5.2,
        };
        assert!((custom_settings.effective_n() - canonicalize_corner_n(5.2)).abs() < 1e-6);
        let custom_ctx = CornerContext::new(custom_settings);
        assert_eq!(custom_ctx.resolve_role(CornerRole::Dialog).radii, [6.0; 4]);
        assert!((custom_settings.css_k() - custom_settings.effective_n().log2()).abs() < 1e-5);
    }

    #[test]
    fn window_corner_tier_maps_all_presets_and_scales() {
        // Sharp 预设无论尺度如何均强制 DoNotRound
        for scale in CornerRadiusScale::ALL {
            let settings = CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: scale,
                custom_n: 3.0,
            };
            assert_eq!(settings.window_corner_tier(), WindowCornerTier::DoNotRound);
        }

        // 非 Sharp 预设按尺度映射：None -> DoNotRound，Compact -> RoundSmall，Standard/Generous -> Round
        for preset in [
            CornerPreset::CssRound,
            CornerPreset::XiaomiAlive,
            CornerPreset::IosSquircle,
            CornerPreset::Custom,
        ] {
            let cases = [
                (CornerRadiusScale::None, WindowCornerTier::DoNotRound),
                (CornerRadiusScale::Compact, WindowCornerTier::RoundSmall),
                (CornerRadiusScale::Standard, WindowCornerTier::Round),
                (CornerRadiusScale::Generous, WindowCornerTier::Round),
            ];
            for (scale, expected) in cases {
                let settings = CornerSettings {
                    preset,
                    radius_scale: scale,
                    custom_n: 3.5,
                };
                assert_eq!(
                    settings.window_corner_tier(),
                    expected,
                    "preset={preset:?}, scale={scale:?} must map to {expected:?}"
                );
            }
        }
    }

    #[test]
    fn corner_override_and_preset_hints_work_as_expected() {
        assert_eq!(CornerPreset::Sharp.n_hint(), None);
        assert_eq!(CornerPreset::CssRound.n_hint(), Some(CORNER_N_ROUND));
        assert_eq!(CornerPreset::XiaomiAlive.n_hint(), Some(CORNER_N_XIAOMI));
        assert_eq!(
            CornerPreset::IosSquircle.n_hint(),
            Some(CORNER_N_IOS_SQUIRCLE)
        );
        assert_eq!(CornerPreset::Custom.n_hint(), None);

        let ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::IosSquircle,
            radius_scale: CornerRadiusScale::Compact,
            custom_n: 3.0,
        });

        let inherited = ctx.resolve_override(CornerRole::Card, CornerOverride::Inherit);
        assert_eq!(inherited.radii, [3.0; 4]);
        assert!((inherited.corner_n - CORNER_N_IOS_SQUIRCLE).abs() < 1e-6);

        let exempt = ctx.resolve_override(CornerRole::Card, CornerOverride::Exempt);
        assert_eq!(exempt.radii, [4.0; 4]);
        assert!((exempt.corner_n - CORNER_N_ROUND).abs() < 1e-6);
        assert!(exempt.exempt);

        let role_override =
            ctx.resolve_override(CornerRole::Card, CornerOverride::Role(CornerRole::Overlay));
        assert_eq!(role_override.radii, [6.0; 4]);

        let custom_override = ctx.resolve_override(
            CornerRole::Card,
            CornerOverride::Custom {
                radii: [10.0, 0.0, -2.0, f32::NAN],
                corner_n: Some(CORNER_N_XIAOMI),
            },
        );
        assert_eq!(custom_override.radii, [10.0, 0.0, 0.0, 0.0]);
        assert!((custom_override.corner_n - CORNER_N_XIAOMI).abs() < 1e-6);
        assert!(custom_override.exempt);
    }
}
