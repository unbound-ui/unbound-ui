//! Windows 11（WinUI 3）Fluent 设计语言的语义调色板。
//!
//! 取值对齐 WinUI 3 的公开语义画刷（`SolidBackgroundFillColorBase`、
//! `CardBackgroundFillColorDefault`、`TextFillColorPrimary`、`DividerStrokeColorDefault`
//! 等），并保留其**半透明**语义：卡片与控件填充是叠加在云母背板上的白色薄纱，
//! 而非不透明实色。这正是 Win11 观感的核心——层次来自「同一张云母上叠几层薄纱」，
//! 而不是为每一层发明一个新灰色。
//!
//! 两套调色板都刻意让 [`crate::Token::SURFACE`] 保持不透明：它同时充当
//! GPU 硬件清屏色（交换链为 `OPAQUE` 合成），透明度会让未覆盖区域变黑。

use unbound_math::color::{Color, Oklch};

use crate::{Palette, ThemeKind, Token};

/// Win11 列表/网格项选中态圆角半径（`4px`，对齐 Fluent `ControlCornerRadius = 4`）。
#[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
pub const ITEM_SELECTED_CORNER_RADIUS: f32 = crate::corner::CornerRole::ItemSelected.base_radius();

/// 从 8 位 sRGB 分量构造调色板表项。
fn c(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_srgb8(r, g, b, a)
}

/// 把 sRGB 空间里的 alpha 字节换算成线性空间里的等效 alpha 字节。
///
/// 渲染管线的颜色附件是 `B8G8R8A8_SRGB`：GPU 的 alpha 混合发生在**线性**空间，
/// 而 WinUI 的半透明画刷在 **sRGB** 空间混合。同一份「白色 12%」在两种空间里
/// 差得很远——线性混合会把 `#202020` 抬到 `#464646`，比 Win11 的 `#2A2A2A`
/// 亮了三倍。卡片于是像 Material 的实色块，而不是 Win11 的薄纱，
/// 分隔线、悬停态、导航选中态也会统统「发白」。
///
/// 这里按 WinUI 在 sRGB 空间的结果反解线性 alpha，把观感拉回原生。
/// 参照底色取深色基准面 `#202020`；底色更亮时偏差略增，但仍在肉眼难辨的范围内。
pub(crate) fn veil(alpha: u8) -> u8 {
    const BASE: f32 = 32.0;
    let base_linear = unbound_math::color::srgb_to_linear(BASE / 255.0);
    let target = BASE + (255.0 - BASE) * (f32::from(alpha) / 255.0);
    let target_linear = unbound_math::color::srgb_to_linear(target / 255.0);
    let linear = ((target_linear - base_linear) / (1.0 - base_linear)).clamp(0.0, 1.0);
    (linear * 255.0).round() as u8
}

/// 深色基准面（`#202020`）上的黑色压暗薄纱换算（用于深色 `CONTROL_PRESSED`）。
fn dark_black_veil(alpha: u8) -> u8 {
    const BASE: f32 = 32.0;
    let base_linear = unbound_math::color::srgb_to_linear(BASE / 255.0);
    let target = BASE * (1.0 - f32::from(alpha) / 255.0);
    let target_linear = unbound_math::color::srgb_to_linear(target / 255.0);
    let linear = ((base_linear - target_linear) / base_linear).clamp(0.0, 1.0);
    (linear * 255.0).round() as u8
}

/// 透明 Mica/Tabbed 双主题窗口的 WinUI 3 全量真实 sRGB alpha 对偶校准（ADR-0128）。
///
/// 透明预乘合成窗口已由 GPU 条件化 sRGB-Premul Resolve Pass 将离屏结果精确转换为 DWM 所需的
/// sRGB 空间预乘字节（`Out_sRGB = C_sRGB * a + (1 - a) * Mica_sRGB`）。
/// - **深色透明云母**：将全部由 [`veil`] / [`dark_black_veil`] 线性反解生成的薄纱令牌还原为
///   真实 WinUI 3 sRGB alpha，消除白纱塌陷与按压黑纱偏移；
/// - **浅色透明云母**：将全部由 [`light_base_veil`] 线性预膨胀生成的黑纱令牌还原为真实
///   WinUI 3 sRGB alpha，消除 DWM sRGB 混合下约 `2.1x` 过暗；
/// - **高对比度**：保持原样不变。
pub(crate) fn apply_transparent_mica_srgb_calibration(kind: ThemeKind, entries: &mut [Color]) {
    match kind {
        ThemeKind::Dark => {
            entries[Token::PILL_INPUT_FILL.index()] = c(255, 255, 255, 14);
            entries[Token::CHROME_SURFACE.index()] = c(255, 255, 255, 20);
            entries[Token::ITEM_SELECTED_BG.index()] = c(255, 255, 255, 28);
            entries[Token::ITEM_SELECTED_BORDER.index()] = c(255, 255, 255, 110);
            entries[Token::FLYOUT_STROKE.index()] = c(255, 255, 255, 18);
            entries[Token::SURFACE_TOP_HIGHLIGHT.index()] = c(255, 255, 255, 20);
            entries[Token::DIVIDER.index()] = c(255, 255, 255, 14);
            entries[Token::CARD_BORDER_HOVER.index()] = c(255, 255, 255, 18);
            entries[Token::CARD_BORDER_HOVER_TOP.index()] = c(255, 255, 255, 24);
            entries[Token::CARD_BORDER_HOVER_BOTTOM.index()] = c(255, 255, 255, 18);
            entries[Token::INFO_SOFT.index()] = c(255, 255, 255, 10);
            entries[Token::HOVER.index()] = c(255, 255, 255, 15);
            entries[Token::PRESSED.index()] = c(255, 255, 255, 10);
            entries[Token::DISABLED.index()] = c(255, 255, 255, 15);
            entries[Token::CONTROL_TRACK_STROKE.index()] = c(255, 255, 255, 139);
            entries[Token::SCROLLBAR_THUMB.index()] = c(255, 255, 255, 139);
            entries[Token::SWITCH_THUMB_OFF.index()] = c(255, 255, 255, 197);
            entries[Token::CONTROL_HOVER.index()] = c(255, 255, 255, 26);
            entries[Token::CONTROL_PRESSED.index()] = c(0, 0, 0, 16);
            entries[Token::CONTROL_DISABLED_BORDER.index()] = c(255, 255, 255, 10);
            entries[Token::NAV_HOVER.index()] = c(255, 255, 255, 15);
            entries[Token::NAV_SELECTED.index()] = c(255, 255, 255, 14);
            entries[Token::CARD_BG.index()] = c(255, 255, 255, 13);
            entries[Token::CARD_BG_HOVER.index()] = c(255, 255, 255, 20);
            entries[Token::CARD_BG_PRESSED.index()] = c(255, 255, 255, 8);
            entries[Token::EXPANDER_CONTENT_BG.index()] = c(255, 255, 255, 8);
            entries[Token::NAV_CONTENT_BG.index()] = c(255, 255, 255, 6);
            entries[Token::CONTROL_STROKE_SUBTLE.index()] = c(255, 255, 255, 18);
            entries[Token::INPUT_BG.index()] = c(255, 255, 255, 12);
            entries[Token::CONTROL_FILL.index()] = c(255, 255, 255, 19);
            entries[Token::CONTROL_STROKE.index()] = c(255, 255, 255, 24);
            entries[Token::INPUT_BORDER_HOVER.index()] = c(255, 255, 255, 51);
            entries[Token::GRID.index()] = c(255, 255, 255, 30);
            entries[Token::GRID_DOT.index()] = c(255, 255, 255, 30);
        }
        ThemeKind::Light => {
            entries[Token::ITEM_SELECTED_BG.index()] = c(0, 0, 0, 16);
            entries[Token::ITEM_SELECTED_BORDER.index()] = c(0, 0, 0, 96);
            entries[Token::DIVIDER.index()] = c(0, 0, 0, 18);
            entries[Token::CARD_BORDER.index()] = c(0, 0, 0, 15);
            entries[Token::CARD_BORDER_HOVER.index()] = c(0, 0, 0, 15);
            entries[Token::CARD_BORDER_HOVER_TOP.index()] = c(0, 0, 0, 15);
            entries[Token::CARD_BORDER_HOVER_BOTTOM.index()] = c(0, 0, 0, 41);
            entries[Token::HOVER.index()] = c(0, 0, 0, 9);
            entries[Token::PRESSED.index()] = c(0, 0, 0, 6);
            entries[Token::DISABLED.index()] = c(0, 0, 0, 12);
            entries[Token::CONTROL_TRACK_STROKE.index()] = c(0, 0, 0, 114);
            entries[Token::SWITCH_THUMB_OFF.index()] = c(0, 0, 0, 158);
            entries[Token::CONTROL_DISABLED_BORDER.index()] = c(0, 0, 0, 12);
            entries[Token::NAV_HOVER.index()] = c(0, 0, 0, 8);
            entries[Token::NAV_SELECTED.index()] = c(0, 0, 0, 9);
            entries[Token::NAV_CONTENT_STROKE.index()] = c(0, 0, 0, 15);
            entries[Token::CONTROL_STROKE_SUBTLE.index()] = c(0, 0, 0, 15);
            entries[Token::CONTROL_STROKE.index()] = c(0, 0, 0, 15);
            entries[Token::INPUT_BORDER_HOVER.index()] = c(26, 26, 26, 90);
        }
        ThemeKind::HighContrast => {}
    }
}

/// 浅色基准面上的黑色薄纱换算（原理见 [`veil`]）。
///
/// 浅色主题的薄纱是「压暗」而不是「提亮」：线性空间里黑色薄纱会显得比
/// WinUI 更淡，所以这里按同一套规则反解 alpha。
fn light_base_veil(alpha: u8) -> u8 {
    const BASE: f32 = 243.0;
    let base_linear = unbound_math::color::srgb_to_linear(BASE / 255.0);
    let target = BASE * (1.0 - f32::from(alpha) / 255.0);
    let target_linear = unbound_math::color::srgb_to_linear(target / 255.0);
    let linear = ((base_linear - target_linear) / base_linear).clamp(0.0, 1.0);
    (linear * 255.0).round() as u8
}

/// Windows 11 深色调色板。
///
/// 基准面 `#202020` 即 `SolidBackgroundFillColorBase` 的深色值；卡片、输入框、
/// 悬停态统一为「白色 N%」的薄纱，叠在云母背板上得到 Win11 的层叠灰阶。
#[must_use]
pub fn dark() -> Palette {
    dark_ref().clone()
}

/// 返回进程级缓存的 Win11 深色基础调色板，避免重复计算薄纱换算与堆分配。
pub(crate) fn dark_ref() -> &'static Palette {
    static DARK: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    DARK.get_or_init(build_dark)
}

fn build_dark() -> Palette {
    let mut entries: Vec<(Token, Color)> = vec![
        // ---- 表面与文本 -------------------------------------------------
        (Token::SURFACE, c(32, 32, 32, 255)),
        (Token::SURFACE_RAISED, c(43, 43, 43, 255)),
        (Token::SURFACE_SUNKEN, c(26, 26, 26, 255)),
        // Win11 暗色壳层分层：主工作区 #191919、独立状态栏 #1c1c1c、半透明云母地址栏薄纱与壳层叠加面
        (Token::WORKSPACE_SURFACE, c(25, 25, 25, 255)),
        (Token::STATUS_BAR_SURFACE, c(28, 28, 28, 255)),
        (Token::PILL_INPUT_FILL, c(255, 255, 255, veil(14))),
        // WinUI 3 `LayerOnMicaBaseAltFillColorDefault`：供壳层选中标签、外凹角与地址栏共享的半透明云母叠加层
        (Token::CHROME_SURFACE, c(255, 255, 255, veil(20))),
        // 列表/网格中性选中态：半透明深灰底 + 浅灰白 1px 细描边（不强绑亮蓝）
        (Token::ITEM_SELECTED_BG, c(255, 255, 255, veil(28))),
        (Token::ITEM_SELECTED_BORDER, c(255, 255, 255, veil(110))),
        // 嵌套工作台按深度递进的暗色阶梯与聚焦窗格轻量高亮
        (Token::WORKSPACE_NESTED_BG_1, c(31, 31, 31, 255)),
        (Token::WORKSPACE_NESTED_BG_2, c(37, 37, 37, 255)),
        (Token::WORKSPACE_NESTED_BG_3, c(44, 44, 44, 255)),
        (Token::WORKSPACE_NESTED_BORDER_1, c(56, 56, 56, 255)),
        (Token::WORKSPACE_NESTED_BORDER_2, c(72, 72, 72, 255)),
        (Token::WORKSPACE_NESTED_BORDER_3, c(92, 92, 92, 255)),
        (Token::WORKSPACE_PANE_FOCUS_BORDER, c(96, 205, 255, 160)),
        (Token::ACRYLIC_TINT_TRANSIENT, c(44, 44, 44, 255)),
        (Token::ACRYLIC_FALLBACK, c(44, 44, 44, 255)),
        // 暗色浮层细描边经 veil(18) 线性校正（a=4），避免线性混合下发白至 #5C5C5C。
        (Token::FLYOUT_STROKE, c(255, 255, 255, veil(18))),
        // 暗色浮层顶部 1px 微高光：约 8% 白薄纱（经 veil(20) 线性校正）。
        (Token::SURFACE_TOP_HIGHLIGHT, c(255, 255, 255, veil(20))),
        (Token::CAPTION_CLOSE_HOVER, c(196, 43, 28, 255)),
        (Token::CAPTION_CLOSE_PRESSED, c(178, 42, 26, 255)),
        (Token::ON_CAPTION_CLOSE, c(255, 255, 255, 255)),
        (Token::ON_SURFACE, c(255, 255, 255, 255)),
        (Token::ON_SURFACE_MUTED, c(197, 197, 197, 255)),
        (Token::TEXT_PRIMARY, c(255, 255, 255, 255)),
        (Token::TEXT_SECONDARY, c(197, 197, 197, 255)),
        (Token::TEXT_DISABLED, c(255, 255, 255, 42)),
        // ---- 描边 -------------------------------------------------------
        (Token::OUTLINE, c(58, 58, 58, 255)),
        (Token::OUTLINE_STRONG, c(92, 92, 92, 255)),
        (Token::DIVIDER, c(255, 255, 255, veil(14))),
        // 设置卡片专属 `1px` 清晰硬边分隔线：不透明 `#1D1D1D` 确保在卡片底色、展开体底色与透明 Mica 档位下均稳定合成命中 `#1D1D1D`。
        (Token::SETTINGS_CARD_DIVIDER, c(29, 29, 29, 255)),
        // 深色 `CardStrokeColorDefault` 为 `#19000000`（10% 黑），叠在 `#202020` 上实测为 (29,29,29)。
        (Token::CARD_BORDER, c(0, 0, 0, 38)),
        // 深色卡片悬停/按下外描边：由 `#1D1D1D` 点亮为 `#303030`（左/右/底）+ 顶部 `#353535` 高光边（#1048 实测）。
        (Token::CARD_BORDER_HOVER, c(255, 255, 255, veil(18))),
        (Token::CARD_BORDER_HOVER_TOP, c(255, 255, 255, veil(24))),
        (Token::CARD_BORDER_HOVER_BOTTOM, c(255, 255, 255, veil(18))),
        // ---- 语义状态 ---------------------------------------------------
        (Token::ERROR, c(255, 153, 164, 255)),
        (Token::ON_ERROR, c(0, 0, 0, 255)),
        (Token::WARNING, c(252, 225, 0, 255)),
        (Token::SUCCESS, c(108, 203, 95, 255)),
        (Token::INFO, c(96, 205, 255, 255)),
        (Token::ERROR_SOFT, c(58, 34, 36, 255)),
        (Token::WARNING_SOFT, c(51, 41, 12, 255)),
        (Token::SUCCESS_SOFT, c(35, 43, 30, 255)),
        // Win11 暗色 InfoBar 柔和中性半透明薄纱底板。
        (Token::INFO_SOFT, c(255, 255, 255, veil(10))),
        (Token::SHADOW, c(0, 0, 0, 140)),
        (Token::SCRIM, c(0, 0, 0, 128)),
        // ---- 强调色（实测 #1048 深色 AccentButton 反向逐级变暗：#4CC2FF -> #47B2E9 -> #43A1D2） ----
        (Token::PRIMARY, c(76, 194, 255, 255)),
        (Token::ON_PRIMARY, c(0, 0, 0, 255)),
        (Token::PRIMARY_HOVER, c(71, 178, 233, 255)),
        (Token::PRIMARY_PRESSED, c(67, 161, 210, 255)),
        (Token::PRIMARY_SOFT, c(10, 46, 66, 255)),
        (Token::ACCENT, c(153, 235, 255, 255)),
        (Token::ON_ACCENT, c(0, 20, 32, 255)),
        (Token::ACCENT_SOFT, c(10, 46, 66, 255)),
        (Token::SECONDARY, c(153, 235, 255, 255)),
        (Token::SECONDARY_SOFT, c(27, 42, 51, 255)),
        (Token::FOCUS_RING, c(255, 255, 255, 255)),
        (Token::FOCUS_RING_INNER, c(0, 0, 0, 0xB3)),
        (Token::INDETERMINATE_FILL, c(96, 205, 255, 255)),
        (Token::PREEDIT_UNDERLINE, c(96, 205, 255, 255)),
        // ---- 选区与控件状态（Win11 一律是白色薄纱） ----------------------
        (Token::SELECTION, c(96, 205, 255, 90)),
        (Token::ON_SELECTION, c(255, 255, 255, 255)),
        // 深色 Subtle 交互表面对齐 WinUI 3 SubtleFillColorSecondary/Tertiary（#2D2D2D / #292929）。
        (Token::HOVER, c(255, 255, 255, veil(15))),
        (Token::PRESSED, c(255, 255, 255, veil(10))),
        (Token::DISABLED, c(255, 255, 255, veil(15))),
        // `TextFillColorDisabled`：WinUI 深色下约 16.5% 白薄纱。
        // 像素对照实测禁用标签墨迹为 (120,120,120)，按线性空间反解得到该 alpha。
        (Token::ON_DISABLED, c(255, 255, 255, 42)),
        (Token::CONTROL_TRACK, c(154, 154, 154, 255)),
        // 关闭态开关轨道的描边：WinUI 的 `ControlStrongStrokeColorDefault`
        // 深色值 `#8BFFFFFF`（54.5% 白）。实测本机 Win11 关闭态开关的轨道
        // 内部与卡片同色（#2C2932），只有一圈 1px 淡灰描边。
        // 关闭态的轨道是**透明底 + 1px 描边**，不是实心灰块——
        // 实心灰块会让开关看起来像一坨积灰的胶囊。
        (Token::CONTROL_TRACK_STROKE, c(255, 255, 255, veil(139))),
        (Token::SCROLLBAR_THUMB, c(255, 255, 255, veil(139))),
        // 开启态旋钮是纯黑：Win11 的开关靠「亮色轨道 + 黑旋钮」读出开启。
        // 对应 WinUI 的 `TextOnAccentFillColorPrimary` 深色值 `#000000`。
        (Token::CONTROL_THUMB_ON, c(0, 0, 0, 255)),
        // 关闭态旋钮：WinUI 的 `TextFillColorSecondary` 深色值 `#C5FFFFFF`。
        // 实测本机 Win11 关闭态旋钮像素为 `#CECDCF`（(206,205,207)），
        // 与「197/255 白薄纱叠在轨道底 #282530 上」完全吻合。
        (Token::SWITCH_THUMB_OFF, c(255, 255, 255, veil(197))),
        (Token::CONTROL_THUMB, c(255, 255, 255, 255)),
        // 深色控件悬停（ControlFillColorSecondary）：高于 CONTROL_FILL（veil(19)），确保卡片内下拉框/按钮悬停提亮至 #3C3C3C 附近。
        (Token::CONTROL_HOVER, c(255, 255, 255, veil(26))),
        // 深色控件按压（ControlFillColorTertiary）：半透明暗纱，在 #202020 上合成命中 #1E1E1E（低于 Rest）。
        (Token::CONTROL_PRESSED, c(0, 0, 0, dark_black_veil(16))),
        (Token::CONTROL_DISABLED_BG, c(42, 42, 42, 255)),
        (Token::CONTROL_DISABLED_BORDER, c(255, 255, 255, veil(10))),
        (Token::CONTROL_DISABLED_THUMB, c(116, 116, 116, 255)),
        // WinUI 深色下复选框未选中与开关关闭态的实际填充（实测 #272727）。
        (Token::CONTROL_ALT_FILL_SECONDARY, c(39, 39, 39, 255)),
        (Token::CONTROL_ALT_FILL_DISABLED, c(36, 36, 36, 255)),
        // 禁用描边按 WinUI `ControlStrongStrokeColorDisabled`（light #37000000 /
        // dark #28FFFFFF）在基准表面上的合成结果取实色。交换链在线性空间混合，
        // 直接写半透明白/黑会在深色主题下把 67 抬到 115；实色同时不受亚像素
        // 相位影响，禁用开关的 1px 轨道轮廓才与参考一致。
        (Token::CONTROL_STRONG_STROKE_DISABLED, c(67, 67, 67, 255)),
        (Token::SLIDER_TRACK_DISABLED, c(87, 87, 87, 255)),
        (Token::SLIDER_FILL_DISABLED, c(113, 113, 113, 255)),
        (Token::SLIDER_THUMB_DISABLED, c(98, 98, 98, 255)),
        // 滑块拇指外盘（`SliderThumbBackground`）：深色实测 #454545。
        (Token::SLIDER_THUMB_DISK, c(69, 69, 69, 255)),
        // ---- 外壳容器（云母之上不再加第二层不透明底） --------------------
        // 标题栏与导航面板不另加底色：Win11 的导航窗格本身就是云母。
        (Token::HEADER_BG, c(32, 32, 32, 0)),
        (Token::NAV_BG, c(32, 32, 32, 0)),
        (Token::NAV_HOVER, c(255, 255, 255, veil(15))),
        // 侧边栏选中态在 #202020 上线性混合至 #2D2D2D（Δ=+12.8），透明 Mica 下另由 mica_veil 校准。
        (Token::NAV_SELECTED, c(255, 255, 255, 3)),
        (Token::NAV_TEXT, c(255, 255, 255, 255)),
        (Token::NAV_TEXT_MUTED, c(197, 197, 197, 255)),
        // 深色 `CardBackgroundFillColorDefault` 为 5.12% 白薄纱，叠在 `#202020` 上实测为 (43,43,43)。
        // 不透明 #202020 暗色画布下线性混合精准命中 Win11 #2B2B2B（42.9，误差 -0.1）；透明 Mica 下由 sRGB 映射回归 `#0DFFFFFF`。
        (Token::CARD_BG, c(235, 235, 235, 3)),
        // 深色卡片悬停提亮至 #323232 (50)、按下压暗至 #272727 (39)，与透明 Mica 校准值精准对齐。
        (Token::CARD_BG_HOVER, c(240, 240, 240, 5)),
        (Token::CARD_BG_PRESSED, c(225, 225, 225, 2)),
        // 对齐 WinUI 3 `ExpanderContentBackground`，比卡片背景略深一档的白薄纱。
        // 去双层叠加后在 #202020 上单层线性混合至 #262626（38.3，对照 Win11 #272727 误差 -0.7）；透明 Mica 下另由 mica_veil 校准。
        (Token::EXPANDER_CONTENT_BG, c(215, 215, 215, 2)),
        // `NavigationViewContentBackground` = `LayerFillColorDefault`：深色实测 (39,39,39)。
        (Token::NAV_CONTENT_BG, c(255, 255, 255, veil(6))),
        // `ControlStrokeColorDefault` 深色为 15% 黑，叠在 `#202020` 上实测 (29,29,29)。
        (Token::NAV_CONTENT_STROKE, c(0, 0, 0, 38)),
        // `ControlStrokeColorDefault` 的深色薄纱：7% 白，叠在 `#1F1F1F` 上实测 `#303030`（48）。
        (Token::CONTROL_STROKE_SUBTLE, c(255, 255, 255, veil(18))),
        (Token::OVERLAY_BG, c(44, 44, 44, 255)),
        (Token::HUD_BG, c(44, 44, 44, 240)),
        (Token::HUD_TEXT, c(255, 255, 255, 255)),
        // ---- 输入 -------------------------------------------------------
        (Token::INPUT_BG, c(255, 255, 255, veil(12))),
        // 控件表面（下拉框/输入框）：WinUI 的 `ControlFillColorDefault` 是
        // 叠在卡片之上的 6% 白色薄纱，实测比卡片亮 13 级（#37373C vs #2A2A31）。
        // 薄纱的 alpha 字节按 sRGB 空间的百分比给定，而卡片比薄纱的参照底色
        // #202020 更亮，因此这里取 19（≈6% 在更亮底色上的线性等价值）。
        (Token::CONTROL_FILL, c(255, 255, 255, veil(19))),
        // 控件描边（`ControlStrokeColorDefault`）：`#18FFFFFF`（9.4% 白）。
        // 像素对照实测按钮顶边为 53，正是 32 + 223 × 9.4%。
        // 不能拿 `OUTLINE`（92,92,92）去描边，那会让下拉框变成一个「黑框」。
        (Token::CONTROL_STROKE, c(255, 255, 255, veil(24))),
        // 控件描边的下半段（`ControlStrokeColorSecondary`）：叠在顶边描边之上，
        // 使底边由 53 加深到实测的 48，构成 WinUI 的「浮起」描边。
        (Token::CONTROL_STROKE_SECONDARY, c(0, 0, 0, 44)),
        // 输入框底边的强描边（`ControlStrongStrokeColorDefault`）：
        // 叠在默认描边之上，由 53 提亮到实测的 154。
        (Token::CONTROL_STROKE_STRONG, c(255, 255, 255, 76)),
        (Token::INPUT_BORDER_HOVER, c(255, 255, 255, veil(51))),
        (Token::INPUT_BORDER_ERROR, c(255, 153, 164, 255)),
        (Token::INPUT_BORDER_WARNING, c(252, 225, 0, 255)),
        (Token::SUBMENU_ARROW, c(197, 197, 197, 255)),
        // ---- 代码 / 画布 / 主视觉 ----------------------------------------
        (Token::CODE_BG, c(26, 26, 26, 255)),
        (Token::CODE_TEXT, c(214, 214, 214, 255)),
        (Token::CANVAS_BACKDROP, c(26, 26, 26, 255)),
        (Token::CANVAS_NODE, c(43, 43, 43, 255)),
        (Token::CANVAS_NODE_SELECTED, c(96, 205, 255, 255)),
        (Token::SNAP_GUIDE, c(255, 153, 164, 255)),
        (Token::GRID, c(255, 255, 255, veil(30))),
        (Token::GRID_DOT, c(255, 255, 255, veil(30))),
        (Token::HERO_START, c(96, 205, 255, 255)),
        (Token::HERO_END, c(120, 150, 255, 255)),
        (Token::ON_HERO, c(0, 20, 32, 255)),
        (Token::HERO_SCRIM, c(0, 0, 0, 180)),
        // ---- ANSI 16 色暗色调色板（针对 #1A1A1A 代码背景校准）-----------
        (Token::ANSI_BLACK, c(118, 118, 118, 255)),
        (Token::ANSI_RED, c(231, 72, 86, 255)),
        (Token::ANSI_GREEN, c(22, 198, 12, 255)),
        (Token::ANSI_YELLOW, c(249, 241, 165, 255)),
        (Token::ANSI_BLUE, c(59, 120, 255, 255)),
        (Token::ANSI_MAGENTA, c(180, 0, 158, 255)),
        (Token::ANSI_CYAN, c(97, 214, 214, 255)),
        (Token::ANSI_WHITE, c(204, 204, 204, 255)),
        (Token::ANSI_BRIGHT_BLACK, c(140, 140, 140, 255)),
        (Token::ANSI_BRIGHT_RED, c(255, 107, 122, 255)),
        (Token::ANSI_BRIGHT_GREEN, c(78, 201, 78, 255)),
        (Token::ANSI_BRIGHT_YELLOW, c(252, 225, 0, 255)),
        (Token::ANSI_BRIGHT_BLUE, c(96, 205, 255, 255)),
        (Token::ANSI_BRIGHT_MAGENTA, c(216, 132, 232, 255)),
        (Token::ANSI_BRIGHT_CYAN, c(122, 232, 232, 255)),
        (Token::ANSI_BRIGHT_WHITE, c(242, 242, 242, 255)),
        // ---- 图标专用语义色令牌（深色强调层取高对比度浅强调档位）--------
        (Token::ICON_PRIMARY, c(255, 255, 255, 255)),
        (Token::ICON_SECONDARY, c(197, 197, 197, 255)),
        (Token::ICON_ACCENT, c(153, 235, 255, 255)),
        (Token::ICON_ACCENT_SOFT, c(96, 205, 255, 72)),
        // ---- 骨架屏专用不透明中性灰阶（在 #191919 与 #202020 暗底上均柔和可辨） ----
        (Token::SKELETON_BASE, c(46, 46, 46, 255)),
        (Token::SKELETON_SHIMMER, c(62, 62, 62, 255)),
        // ---- DAG 泳道调色板（8 槽，深色底板降饱和防眩光）----
        (Token::DAG_LANE_0, c(102, 178, 255, 255)),
        (Token::DAG_LANE_1, c(78, 206, 196, 255)),
        (Token::DAG_LANE_2, c(240, 172, 84, 255)),
        (Token::DAG_LANE_3, c(192, 146, 242, 255)),
        (Token::DAG_LANE_4, c(104, 206, 136, 255)),
        (Token::DAG_LANE_5, c(242, 128, 168, 255)),
        (Token::DAG_LANE_6, c(144, 164, 248, 255)),
        (Token::DAG_LANE_7, c(244, 142, 110, 255)),
    ];
    entries.extend(swatch_ramp(true));
    Palette::new(ThemeKind::Dark, &entries)
}

/// Windows 11 浅色调色板。
///
/// 基准面 `#F3F3F3` 即浅色云母的等效色调；卡片是 70% 白色薄纱（
/// `CardBackgroundFillColorDefault`），描边为 6% 黑色。
#[must_use]
pub fn light() -> Palette {
    light_ref().clone()
}

/// 返回进程级缓存的 Win11 浅色基础调色板，避免重复计算薄纱换算与堆分配。
pub(crate) fn light_ref() -> &'static Palette {
    static LIGHT: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    LIGHT.get_or_init(build_light)
}

fn build_light() -> Palette {
    let mut entries: Vec<(Token, Color)> = vec![
        (Token::SURFACE, c(243, 243, 243, 255)),
        (Token::SURFACE_RAISED, c(255, 255, 255, 255)),
        (Token::SURFACE_SUNKEN, c(233, 233, 233, 255)),
        (Token::WORKSPACE_SURFACE, c(255, 255, 255, 255)),
        (Token::STATUS_BAR_SURFACE, c(243, 243, 243, 255)),
        (Token::PILL_INPUT_FILL, c(255, 255, 255, 204)),
        // WinUI 3 `#B3FFFFFF`：浅色云母壳层选中标签、外凹角与地址栏共享薄纱
        (Token::CHROME_SURFACE, c(255, 255, 255, 179)),
        (Token::ITEM_SELECTED_BG, c(0, 0, 0, light_base_veil(16))),
        (Token::ITEM_SELECTED_BORDER, c(0, 0, 0, light_base_veil(96))),
        // 嵌套工作台按深度递进的浅色阶梯与聚焦窗格轻量高亮
        (Token::WORKSPACE_NESTED_BG_1, c(247, 247, 247, 255)),
        (Token::WORKSPACE_NESTED_BG_2, c(239, 239, 239, 255)),
        (Token::WORKSPACE_NESTED_BG_3, c(230, 230, 230, 255)),
        (Token::WORKSPACE_NESTED_BORDER_1, c(218, 218, 218, 255)),
        (Token::WORKSPACE_NESTED_BORDER_2, c(196, 196, 196, 255)),
        (Token::WORKSPACE_NESTED_BORDER_3, c(172, 172, 172, 255)),
        (Token::WORKSPACE_PANE_FOCUS_BORDER, c(0, 95, 184, 150)),
        (Token::ACRYLIC_TINT_TRANSIENT, c(252, 252, 252, 255)),
        (Token::ACRYLIC_FALLBACK, c(249, 249, 249, 255)),
        (Token::FLYOUT_STROKE, c(0, 0, 0, 15)),
        // 浅色浮层顶部 1px 微高光：约 70% 白薄纱（178 / 255）。
        (Token::SURFACE_TOP_HIGHLIGHT, c(255, 255, 255, 178)),
        (Token::CAPTION_CLOSE_HOVER, c(196, 43, 28, 255)),
        (Token::CAPTION_CLOSE_PRESSED, c(178, 42, 26, 255)),
        (Token::ON_CAPTION_CLOSE, c(255, 255, 255, 255)),
        (Token::ON_SURFACE, c(26, 26, 26, 255)),
        (Token::ON_SURFACE_MUTED, c(92, 92, 92, 255)),
        (Token::TEXT_PRIMARY, c(26, 26, 26, 255)),
        (Token::TEXT_SECONDARY, c(92, 92, 92, 255)),
        (Token::TEXT_DISABLED, c(26, 26, 26, 164)),
        (Token::OUTLINE, c(209, 209, 209, 255)),
        (Token::OUTLINE_STRONG, c(134, 134, 134, 255)),
        (Token::DIVIDER, c(0, 0, 0, light_base_veil(18))),
        // 设置卡片专属 `1px` 清晰硬边分隔线：浅色主题稳定命中 `#E5E5E5`。
        (Token::SETTINGS_CARD_DIVIDER, c(229, 229, 229, 255)),
        // 浅色 `CardStrokeColorDefault` 对齐 Win11 Fluent 2 6% 黑色薄纱，确保浅色卡片边框柔和自然。
        (Token::CARD_BORDER, c(0, 0, 0, light_base_veil(15))),
        // 浅色卡片悬停外描边：顶/左/右保持 `#E5E5E5`，底边 1px 加深至 `#CCCCCC`（#1048 实测）。
        (Token::CARD_BORDER_HOVER, c(0, 0, 0, light_base_veil(15))),
        (
            Token::CARD_BORDER_HOVER_TOP,
            c(0, 0, 0, light_base_veil(15)),
        ),
        (
            Token::CARD_BORDER_HOVER_BOTTOM,
            c(0, 0, 0, light_base_veil(41)),
        ),
        (Token::ERROR, c(196, 43, 28, 255)),
        (Token::ON_ERROR, c(255, 255, 255, 255)),
        (Token::WARNING, c(157, 93, 0, 255)),
        (Token::SUCCESS, c(15, 123, 15, 255)),
        (Token::INFO, c(0, 95, 184, 255)),
        (Token::ERROR_SOFT, c(253, 231, 233, 255)),
        (Token::WARNING_SOFT, c(252, 240, 214, 255)),
        (Token::SUCCESS_SOFT, c(223, 246, 221, 255)),
        (Token::INFO_SOFT, c(244, 244, 244, 255)),
        (Token::SHADOW, c(0, 0, 0, 36)),
        (Token::SCRIM, c(0, 0, 0, 90)),
        // 实测 #1048 浅色 AccentButton 反向逐级变亮：#0067C0 -> #1875C5 -> #3183CB。
        (Token::PRIMARY, c(0, 103, 192, 255)),
        (Token::ON_PRIMARY, c(255, 255, 255, 255)),
        (Token::PRIMARY_HOVER, c(24, 117, 197, 255)),
        (Token::PRIMARY_PRESSED, c(49, 131, 203, 255)),
        (Token::PRIMARY_SOFT, c(219, 235, 250, 255)),
        (Token::ACCENT, c(0, 103, 192, 255)),
        (Token::ON_ACCENT, c(255, 255, 255, 255)),
        (Token::ACCENT_SOFT, c(232, 240, 250, 255)),
        (Token::SECONDARY, c(0, 103, 192, 255)),
        (Token::SECONDARY_SOFT, c(232, 240, 250, 255)),
        (Token::FOCUS_RING, c(0, 0, 0, 0xE4)),
        (Token::FOCUS_RING_INNER, c(255, 255, 255, 0xB3)),
        (Token::INDETERMINATE_FILL, c(0, 95, 184, 255)),
        (Token::PREEDIT_UNDERLINE, c(0, 95, 184, 255)),
        (Token::SELECTION, c(0, 95, 184, 64)),
        (Token::ON_SELECTION, c(255, 255, 255, 255)),
        // 浅色 Subtle 交互表面对齐 WinUI 3 SubtleFillColorSecondary/Tertiary（#EAEAEA / 略回亮 #EDEDED）。
        (Token::HOVER, c(0, 0, 0, light_base_veil(9))),
        (Token::PRESSED, c(0, 0, 0, light_base_veil(6))),
        (Token::DISABLED, c(0, 0, 0, light_base_veil(12))),
        // `TextFillColorDisabled` 浅色值等价于 36% 黑：禁用标签墨迹实测为 157。
        // 渲染管线在线性空间混合，故反解出线性 alpha 164。
        (Token::ON_DISABLED, c(26, 26, 26, 164)),
        (Token::CONTROL_TRACK, c(138, 138, 138, 255)),
        // 浅色下的关闭态轨道描边是 `ControlStrongStrokeColorDefault` 的
        // 浅色值 `#72000000`（44.7% 黑），靠它把透明轨道从白卡片上「抠」出来。
        (
            Token::CONTROL_TRACK_STROKE,
            c(0, 0, 0, light_base_veil(114)),
        ),
        // 浅色滚动条滑块对齐 Win11 `ControlStrongFillColorDefault` 叠在 `#F3F3F3` 上的实色中性灰 `#868686`，
        // 避免透明云母区与离屏截图下按 72.5% 纯黑直出。
        (Token::SCROLLBAR_THUMB, c(134, 134, 134, 255)),
        // 开启态旋钮在浅色下是**白色**：`TextOnAccentFillColorPrimary`
        // 跟着主题翻转（浅 `#FFFFFF` / 深 `#000000`）。
        (Token::CONTROL_THUMB_ON, c(255, 255, 255, 255)),
        // 关闭态旋钮是次级文字色 `TextFillColorSecondary` 浅色值 `#9E000000`。
        // 若沿用深色的白色旋钮，浅色下旋钮会与白色轨道糊成一片，开关直接消失。
        (Token::SWITCH_THUMB_OFF, c(0, 0, 0, light_base_veil(158))),
        (Token::CONTROL_THUMB, c(255, 255, 255, 255)),
        // 对齐 WinUI 3 `ControlFillColorSecondary`（`#80F9F9F9` 半透明白纱），避免控件悬停突变为不透明死灰块。
        (Token::CONTROL_HOVER, c(249, 249, 249, 128)),
        // 对齐 WinUI 3 `ControlFillColorTertiary` 半透明柔白纱，在 #F3F3F3 上双管线均合成命中 #F4F4F4 (244)。
        (Token::CONTROL_PRESSED, c(245, 245, 245, 128)),
        // `ControlFillColorDisabled` 浅色值等价于 #F5F5F5（实测禁用按钮填充 245）。
        (Token::CONTROL_DISABLED_BG, c(245, 245, 245, 255)),
        (
            Token::CONTROL_DISABLED_BORDER,
            c(0, 0, 0, light_base_veil(12)),
        ),
        (Token::CONTROL_DISABLED_THUMB, c(153, 153, 153, 255)),
        // 实测浅色开关关闭态 Rest 轨道填充 #F5F5F5（Hover 时通过 Token::HOVER 压暗至 #E8E8E8）。
        (Token::CONTROL_ALT_FILL_SECONDARY, c(245, 245, 245, 255)),
        (Token::CONTROL_ALT_FILL_DISABLED, c(240, 240, 240, 255)),
        (Token::CONTROL_STRONG_STROKE_DISABLED, c(191, 191, 191, 255)),
        (Token::SLIDER_TRACK_DISABLED, c(166, 166, 166, 255)),
        (Token::SLIDER_FILL_DISABLED, c(130, 130, 130, 255)),
        (Token::SLIDER_THUMB_DISABLED, c(200, 200, 200, 255)),
        // 滑块拇指外盘（`SliderThumbBackground`）：浅色为纯白圆盘。
        (Token::SLIDER_THUMB_DISK, c(255, 255, 255, 255)),
        (Token::HEADER_BG, c(243, 243, 243, 0)),
        (Token::NAV_BG, c(243, 243, 243, 0)),
        (Token::NAV_HOVER, c(0, 0, 0, light_base_veil(8))),
        (Token::NAV_SELECTED, c(0, 0, 0, light_base_veil(9))),
        (Token::NAV_TEXT, c(26, 26, 26, 255)),
        (Token::NAV_TEXT_MUTED, c(92, 92, 92, 255)),
        (Token::CARD_BG, c(255, 255, 255, 178)),
        // 浅色卡片悬停/按下对齐 WinUI 3 `CardBackgroundFillColorSecondary/Tertiary` 半透明柔白纱，
        // 在 Opaque 与 Transparent Mica 下精准命中 Win11 24H2 原生 #F6F6F6 (246) / #F5F5F5 (245)。
        (Token::CARD_BG_HOVER, c(249, 249, 249, 128)),
        (Token::CARD_BG_PRESSED, c(247, 247, 247, 128)),
        // 浅色 `ExpanderContentBackground`：50% 白薄纱。
        (Token::EXPANDER_CONTENT_BG, c(255, 255, 255, 128)),
        // 浅色 `LayerFillColorDefault` 为 50% 白薄纱，叠在 `#F3F3F3` 上实测 (249,249,249)。
        (Token::NAV_CONTENT_BG, c(255, 255, 255, 128)),
        // `ControlStrokeColorDefault` 浅色为 6% 黑，叠在 `#F3F3F3` 上实测 (229,229,229)。
        (Token::NAV_CONTENT_STROKE, c(0, 0, 0, light_base_veil(15))),
        // 同一支画笔的半透明形态：压 `#F3F3F3` → `#E5E5E5`、压 `#FFFFFF` → `#F0F0F0`。
        (
            Token::CONTROL_STROKE_SUBTLE,
            c(0, 0, 0, light_base_veil(15)),
        ),
        (Token::OVERLAY_BG, c(249, 249, 249, 255)),
        (Token::HUD_BG, c(249, 249, 249, 246)),
        (Token::HUD_TEXT, c(26, 26, 26, 255)),
        (Token::INPUT_BG, c(255, 255, 255, 178)),
        // 浅色 `ControlFillColorDefault` 是 70% 白色薄纱：叠在 `#F3F3F3`
        // 底上得到实测的 251，而不是不透明白色。
        // `ControlFillColorDefault` 的 70% 白薄纱；取 178 使线性混合后落在
        // 实测的 251，而不是 252（179 会因四舍五入多亮一级）。
        (Token::CONTROL_FILL, c(255, 255, 255, 178)),
        // 浅色下的控件描边是 6% 黑色薄纱：白控件靠这圈灰线从卡片上「抠」出来。
        (Token::CONTROL_STROKE, c(0, 0, 0, light_base_veil(15))),
        // 控件描边下半段（`ControlStrokeColorSecondary`）：叠在顶边描边之上加深到 204。
        (Token::CONTROL_STROKE_SECONDARY, c(0, 0, 0, 58)),
        // 对齐 WinUI 3 `ControlStrongStrokeColorDefault` 浅色 `#72000000`（约 0.447 灰），在透明云母上避免近纯黑。
        (Token::CONTROL_STROKE_STRONG, c(0, 0, 0, 114)),
        (
            Token::INPUT_BORDER_HOVER,
            c(26, 26, 26, light_base_veil(90)),
        ),
        (Token::INPUT_BORDER_ERROR, c(196, 43, 28, 255)),
        (Token::INPUT_BORDER_WARNING, c(157, 93, 0, 255)),
        (Token::SUBMENU_ARROW, c(92, 92, 92, 255)),
        (Token::CODE_BG, c(255, 255, 255, 255)),
        (Token::CODE_TEXT, c(26, 26, 26, 255)),
        (Token::CANVAS_BACKDROP, c(233, 233, 233, 255)),
        (Token::CANVAS_NODE, c(255, 255, 255, 255)),
        (Token::CANVAS_NODE_SELECTED, c(0, 95, 184, 255)),
        (Token::SNAP_GUIDE, c(196, 43, 28, 255)),
        (Token::GRID, c(0, 0, 0, 26)),
        (Token::GRID_DOT, c(0, 0, 0, 26)),
        (Token::HERO_START, c(0, 95, 184, 255)),
        (Token::HERO_END, c(0, 120, 212, 255)),
        (Token::ON_HERO, c(255, 255, 255, 255)),
        (Token::HERO_SCRIM, c(0, 0, 0, 160)),
        // ---- ANSI 16 色浅色调色板（针对浅色代码背景校准）----------------
        (Token::ANSI_BLACK, c(31, 31, 31, 255)),
        (Token::ANSI_RED, c(197, 15, 31, 255)),
        (Token::ANSI_GREEN, c(19, 161, 14, 255)),
        (Token::ANSI_YELLOW, c(154, 103, 0, 255)),
        (Token::ANSI_BLUE, c(0, 55, 218, 255)),
        (Token::ANSI_MAGENTA, c(136, 23, 152, 255)),
        (Token::ANSI_CYAN, c(10, 123, 131, 255)),
        (Token::ANSI_WHITE, c(89, 89, 89, 255)),
        (Token::ANSI_BRIGHT_BLACK, c(110, 110, 110, 255)),
        (Token::ANSI_BRIGHT_RED, c(209, 52, 56, 255)),
        (Token::ANSI_BRIGHT_GREEN, c(14, 122, 13, 255)),
        (Token::ANSI_BRIGHT_YELLOW, c(138, 87, 0, 255)),
        (Token::ANSI_BRIGHT_BLUE, c(0, 95, 184, 255)),
        (Token::ANSI_BRIGHT_MAGENTA, c(154, 46, 166, 255)),
        (Token::ANSI_BRIGHT_CYAN, c(0, 110, 117, 255)),
        (Token::ANSI_BRIGHT_WHITE, c(17, 17, 17, 255)),
        // ---- 图标专用语义色令牌 -----------------------------------------
        (Token::ICON_PRIMARY, c(26, 26, 26, 255)),
        (Token::ICON_SECONDARY, c(97, 97, 97, 255)),
        (Token::ICON_ACCENT, c(0, 103, 192, 255)),
        (Token::ICON_ACCENT_SOFT, c(0, 103, 192, 56)),
        // ---- 骨架屏专用不透明中性灰阶（对齐 Fluent 2 colorNeutralStencil1/2） ----
        (Token::SKELETON_BASE, c(230, 230, 230, 255)),
        (Token::SKELETON_SHIMMER, c(245, 245, 245, 255)),
        // ---- DAG 泳道调色板（8 槽，浅色纯白/微灰底板对比度校准）----
        (Token::DAG_LANE_0, c(0, 103, 192, 255)),
        (Token::DAG_LANE_1, c(0, 122, 118, 255)),
        (Token::DAG_LANE_2, c(176, 92, 0, 255)),
        (Token::DAG_LANE_3, c(128, 68, 178, 255)),
        (Token::DAG_LANE_4, c(22, 126, 62, 255)),
        (Token::DAG_LANE_5, c(186, 45, 98, 255)),
        (Token::DAG_LANE_6, c(68, 84, 186, 255)),
        (Token::DAG_LANE_7, c(194, 65, 36, 255)),
    ];
    entries.extend(swatch_ramp(false));
    Palette::new(ThemeKind::Light, &entries)
}

/// 10 套品牌色板在给定明暗模式下的主强调色。
///
/// 「颜色网格」控件（Win11 设置 → 个性化 → 颜色）需要逐格上色，
/// 因此每套品牌各占一个调色板槽位，而不是在图元里塞字面颜色。
fn swatch_ramp(dark_mode: bool) -> Vec<(Token, Color)> {
    crate::AccentBrand::ALL
        .iter()
        .enumerate()
        .map(|(idx, brand)| (Token::accent_swatch(idx), accent_ramp(*brand, dark_mode).0))
        .collect()
}

/// Win11 强调色四元组 `(primary, hover, pressed, soft)` 与前景色。
///
/// WinUI 的强调填充比 Material 更亮更淡（深色下接近 `#60CDFF`），
/// 且在深色主题里配**深色**前景，与 Material 的「亮底白字」习惯相反。
#[must_use]
pub fn accent_ramp(
    brand: crate::AccentBrand,
    dark_mode: bool,
) -> (Color, Color, Color, Color, Color) {
    let (hue, chroma) = brand.oklch_hue_chroma();
    if dark_mode {
        let chroma = chroma.min(0.10);
        (
            Oklch::new(0.80, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.75, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.70, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.30, chroma * 0.45, hue, 1.0).to_linear(),
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear(),
        )
    } else {
        let chroma = chroma.min(0.12);
        (
            Oklch::new(0.52, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.57, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.62, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.94, chroma * 0.18, hue, 1.0).to_linear(),
            Color::WHITE,
        )
    }
}

/// Windows 11 原生系统强调色调色板（线性 RGBA，对应 `Explorer\Accent\AccentPalette` 7 个有效槽位）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Win11AccentPalette {
    /// `SystemAccentColorLight3`（深色模式按压态）。
    pub light3: Color,
    /// `SystemAccentColorLight2`（深色模式主强调色）。
    pub light2: Color,
    /// `SystemAccentColorLight1`（深色模式悬停态）。
    pub light1: Color,
    /// `SystemAccentColor`（系统基准强调色）。
    pub base: Color,
    /// `SystemAccentColorDark1`（浅色模式主强调色）。
    pub dark1: Color,
    /// `SystemAccentColorDark2`（浅色模式悬停态）。
    pub dark2: Color,
    /// `SystemAccentColorDark3`（浅色模式按压态）。
    pub dark3: Color,
}

/// 清理非有限通道或越界 alpha；对合法有限颜色保持按位不变。
#[inline]
fn sanitize_palette_color(color: Color) -> Color {
    let r = if color.r.is_finite() { color.r } else { 0.0 };
    let g = if color.g.is_finite() { color.g } else { 0.0 };
    let b = if color.b.is_finite() { color.b } else { 0.0 };
    let a = if color.a.is_finite() {
        color.a.clamp(0.0, 1.0)
    } else {
        1.0
    };
    Color::new(r, g, b, a)
}

/// 将线性颜色与基准画布色在 sRGB 空间按 `fg_weight` 混合（对齐 WinUI 3 `AccentFillColorSecondary/Tertiary` 90%/80% 规则）。
fn mix_srgb_with_backdrop(fg: Color, backdrop_srgb: f32, fg_weight: f32) -> Color {
    let to_srgb = |v: f32| {
        if !v.is_finite() {
            return 0.0;
        }
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    };
    let fg_w = if fg_weight.is_finite() {
        fg_weight.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bg_srgb = if backdrop_srgb.is_finite() {
        backdrop_srgb.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bg_weight = 1.0 - fg_w;
    let r = (to_srgb(fg.r) * fg_w + bg_srgb * bg_weight).clamp(0.0, 1.0);
    let g = (to_srgb(fg.g) * fg_w + bg_srgb * bg_weight).clamp(0.0, 1.0);
    let b = (to_srgb(fg.b) * fg_w + bg_srgb * bg_weight).clamp(0.0, 1.0);
    let alpha = if fg.a.is_finite() {
        fg.a.clamp(0.0, 1.0)
    } else {
        1.0
    };
    Color::new(
        unbound_math::color::srgb_to_linear(r),
        unbound_math::color::srgb_to_linear(g),
        unbound_math::color::srgb_to_linear(b),
        alpha,
    )
}

/// 使用 Windows 11 系统原生 `AccentPalette` 主槽位构建强调色五元组
/// `(primary, hover, pressed, soft, on_primary)`，1:1 对齐 WinUI 3 `AccentFillColor` 亮度方向。
///
/// - 深色模式：主色 = `Light2`，悬停/按压按 90%/80% 与深底 `#202020` sRGB 混合，逐级变暗（`ΔL < 0`）；
/// - 浅色模式：主色 = `Dark1`，悬停/按压按 90%/80% 与浅底 `#F3F3F3` sRGB 混合，逐级变亮（`ΔL > 0`）。
#[must_use]
pub fn accent_ramp_from_palette(
    palette: Win11AccentPalette,
    dark_mode: bool,
) -> (Color, Color, Color, Color, Color) {
    let base_oklch = palette.base.to_oklch();
    let hue = if base_oklch.h_deg.is_finite() {
        base_oklch.h_deg
    } else {
        255.0
    };
    let raw_chroma = if base_oklch.c.is_finite() {
        base_oklch.c.max(0.0)
    } else {
        0.10
    };

    if dark_mode {
        let primary = sanitize_palette_color(palette.light2);
        let hover = mix_srgb_with_backdrop(primary, 32.0 / 255.0, 0.90);
        let pressed = mix_srgb_with_backdrop(primary, 32.0 / 255.0, 0.80);
        let soft = Oklch::new(0.30, (raw_chroma * 0.45).min(0.08), hue, 1.0).to_linear();
        let on_primary = if primary.luminance_perceptual() > 0.62 {
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear()
        } else {
            Color::WHITE
        };
        (primary, hover, pressed, soft, on_primary)
    } else {
        let primary = sanitize_palette_color(palette.dark1);
        let hover = mix_srgb_with_backdrop(primary, 243.0 / 255.0, 0.90);
        let pressed = mix_srgb_with_backdrop(primary, 243.0 / 255.0, 0.80);
        let soft = Oklch::new(0.94, (raw_chroma * 0.18).min(0.05), hue, 1.0).to_linear();
        let on_primary = if primary.luminance_perceptual() > 0.72 {
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear()
        } else {
            Color::WHITE
        };
        (primary, hover, pressed, soft, on_primary)
    }
}

/// 从任意强调色（手动选色或非 Windows 回退色）派生 Win11 强调色五元组
/// `(primary, hover, pressed, soft, on_primary)`。
///
/// 保留原始颜色的鲜艳彩度与 OKLCH 色相（配合 [`Oklch::to_linear`] 的保色相二分降彩度映射，
/// 避免高饱和红/橙/蓝发灰发粉），仅在亮度维度做可读对比度保障。
#[must_use]
pub fn accent_ramp_from_color(base: Color, dark_mode: bool) -> (Color, Color, Color, Color, Color) {
    let oklch = base.to_oklch();
    let hue = if oklch.h_deg.is_finite() {
        oklch.h_deg
    } else {
        255.0
    };
    let raw_chroma = if oklch.c.is_finite() {
        oklch.c.clamp(0.0, 0.37)
    } else {
        0.14
    };
    if dark_mode {
        let chroma = raw_chroma;
        let l_primary = if oklch.l.is_finite() {
            oklch.l.clamp(0.64, 0.84)
        } else {
            0.74
        };
        let primary = Oklch::new(l_primary, chroma, hue, 1.0).to_linear();
        let hover = Oklch::new((l_primary - 0.05).max(0.56), chroma, hue, 1.0).to_linear();
        let pressed = Oklch::new((l_primary - 0.10).max(0.50), chroma, hue, 1.0).to_linear();
        let soft = Oklch::new(0.30, (chroma * 0.45).min(0.08), hue, 1.0).to_linear();
        let on_primary = if primary.luminance_perceptual() > 0.62 {
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear()
        } else {
            Color::WHITE
        };
        (primary, hover, pressed, soft, on_primary)
    } else {
        let chroma = raw_chroma;
        let l_primary = if oklch.l.is_finite() {
            oklch.l.clamp(0.42, 0.58)
        } else {
            0.52
        };
        let primary = Oklch::new(l_primary, chroma, hue, 1.0).to_linear();
        let hover = Oklch::new((l_primary + 0.05).min(0.66), chroma, hue, 1.0).to_linear();
        let pressed = Oklch::new((l_primary + 0.10).min(0.72), chroma, hue, 1.0).to_linear();
        let soft = Oklch::new(0.94, (chroma * 0.18).min(0.05), hue, 1.0).to_linear();
        (primary, hover, pressed, soft, Color::WHITE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(deprecated)]
    fn win11_dark_surface_layering_and_neutral_selection_tokens_match_spec() {
        let dark = dark();
        let light = light();

        // 纯净深灰主工作区表面（#191919，无暖色偏）
        assert_eq!(dark.color(Token::WORKSPACE_SURFACE), c(25, 25, 25, 255));
        // 次级深灰独立状态栏表面（#1c1c1c）
        assert_eq!(dark.color(Token::STATUS_BAR_SURFACE), c(28, 28, 28, 255));
        // 无描边云母胶囊输入框填充（线性空间白色薄纱，自然透出底层云母）
        let pill = dark.color(Token::PILL_INPUT_FILL);
        assert_eq!(pill, c(255, 255, 255, veil(14)));
        assert!(pill.a > 0.0 && pill.a < 0.5);
        // 壳层选中标签与外凹角共享半透明云母叠加层
        let chrome_dark = dark.color(Token::CHROME_SURFACE);
        assert_eq!(chrome_dark, c(255, 255, 255, veil(20)));
        assert!(chrome_dark.a > 0.0 && chrome_dark.a < 0.5);
        let chrome_light = light.color(Token::CHROME_SURFACE);
        assert_eq!(chrome_light, c(255, 255, 255, 179));
        assert!(chrome_light.a > 0.5 && chrome_light.a < 1.0);

        // 列表/网格选中态：半透明深灰底 + 浅灰白 1px 细描边（中性无蓝偏）+ 2px 近直角圆角
        let sel_bg = dark.color(Token::ITEM_SELECTED_BG);
        let sel_border = dark.color(Token::ITEM_SELECTED_BORDER);
        assert!(sel_bg.a > 0.0 && sel_bg.a < 0.5);
        assert!((sel_bg.r - sel_bg.g).abs() < 1e-4 && (sel_bg.g - sel_bg.b).abs() < 1e-4);
        assert!(sel_border.a > sel_bg.a);
        assert!(
            (sel_border.r - sel_border.g).abs() < 1e-4
                && (sel_border.g - sel_border.b).abs() < 1e-4
        );
        assert!((ITEM_SELECTED_CORNER_RADIUS - 4.0).abs() < 1e-4);

        // 浅色卡片边框对齐 Fluent 2 6% 黑色薄纱
        assert_eq!(
            light.color(Token::CARD_BORDER),
            c(0, 0, 0, light_base_veil(15))
        );

        // 浅色模式同样具备非透明有效值
        for tok in [
            Token::WORKSPACE_SURFACE,
            Token::STATUS_BAR_SURFACE,
            Token::PILL_INPUT_FILL,
            Token::ITEM_SELECTED_BG,
            Token::ITEM_SELECTED_BORDER,
        ] {
            assert!(light.color(tok).a > 0.0, "light {tok:?} must be visible");
        }
    }

    #[test]
    fn accent_ramp_from_color_preserves_hue_and_ensures_dark_light_contrast() {
        let orchid = Color::from_srgb8(0xDB, 0x9A, 0xE5, 255);
        let (dp, dh, dpr, dsoft, don) = accent_ramp_from_color(orchid, true);
        let (lp, lh, lpr, lsoft, lon) = accent_ramp_from_color(orchid, false);

        for c in [dp, dh, dpr, dsoft, don, lp, lh, lpr, lsoft, lon] {
            assert!(c.is_finite());
            assert!((c.a - 1.0).abs() < 1e-4);
        }
        // 暗色强调色应比默认亮蓝显著偏紫红（红蓝分量高于绿分量）
        assert!(dp.r > dp.g && dp.b > dp.g);
        // 浅色强调色更深、配白色前景
        assert!(lp.luminance_perceptual() < dp.luminance_perceptual());
        assert_eq!(lon, Color::WHITE);
    }

    #[test]
    fn accent_ramp_from_palette_uses_win11_native_slots_1to1() {
        let pal = Win11AccentPalette {
            light3: Color::from_srgb8(0x99, 0xEB, 0xFF, 255),
            light2: Color::from_srgb8(0x60, 0xCD, 0xFF, 255),
            light1: Color::from_srgb8(0x4C, 0xC2, 0xFF, 255),
            base: Color::from_srgb8(0x00, 0x78, 0xD4, 255),
            dark1: Color::from_srgb8(0x00, 0x5F, 0xB8, 255),
            dark2: Color::from_srgb8(0x00, 0x4E, 0x98, 255),
            dark3: Color::from_srgb8(0x00, 0x3D, 0x73, 255),
        };
        let (dp, dh, dpr, dsoft, don) = accent_ramp_from_palette(pal, true);
        assert_eq!(dp, pal.light2);
        assert!(
            dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance(),
            "dark accent_ramp_from_palette must darken monotonically: rest={}, hover={}, pressed={}",
            dp.luminance(),
            dh.luminance(),
            dpr.luminance()
        );
        assert!(dsoft.is_finite() && don.is_finite());

        let (lp, lh, lpr, lsoft, lon) = accent_ramp_from_palette(pal, false);
        assert_eq!(lp, pal.dark1);
        assert!(
            lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance(),
            "light accent_ramp_from_palette must brighten monotonically: rest={}, hover={}, pressed={}",
            lp.luminance(),
            lh.luminance(),
            lpr.luminance()
        );
        assert!(lsoft.is_finite());
        assert_eq!(lon, Color::WHITE);
    }

    #[test]
    fn accent_ramp_from_color_retains_vivid_chroma_and_hue_for_red() {
        let vivid_red = Color::from_srgb8(0xE8, 0x11, 0x23, 255);
        let base_oklch = vivid_red.to_oklch();
        let (dp, _, _, _, _) = accent_ramp_from_color(vivid_red, true);
        let (lp, _, _, _, _) = accent_ramp_from_color(vivid_red, false);
        let dp_oklch = dp.to_oklch();
        let lp_oklch = lp.to_oklch();

        // 放宽彩度上限后，鲜艳正红不再被压成 0.14 灰粉色
        assert!(
            lp_oklch.c > 0.18,
            "light red chroma should stay vivid, got {}",
            lp_oklch.c
        );
        assert!(
            dp_oklch.c > 0.16,
            "dark red chroma should stay vivid, got {}",
            dp_oklch.c
        );
        let hue_diff = (dp_oklch.h_deg - base_oklch.h_deg).abs();
        let hue_diff = hue_diff.min(360.0 - hue_diff);
        assert!(hue_diff < 1.0, "dark red hue drifted by {hue_diff}°");
    }

    fn composite_over(fg: Color, bg: Color) -> Color {
        let inv = 1.0 - fg.a;
        Color::new(
            fg.r * fg.a + bg.r * inv,
            fg.g * fg.a + bg.g * inv,
            fg.b * fg.a + bg.b * inv,
            fg.a + bg.a * inv,
        )
    }

    #[test]
    fn light_and_dark_hover_pressed_brightness_directions_match_measured_spec() {
        let light = light();
        let dark = dark();

        // 浅色画布（#F3F3F3）与卡片（#FBFBFB）
        let l_canvas = light.color(Token::SURFACE);
        let l_card_rest = composite_over(light.color(Token::CARD_BG), l_canvas);
        let l_card_hover = composite_over(light.color(Token::CARD_BG_HOVER), l_canvas);
        let l_card_pressed = composite_over(light.color(Token::CARD_BG_PRESSED), l_canvas);
        assert!(
            light.color(Token::CARD_BG_HOVER).r > 0.85
                && light.color(Token::CARD_BG_HOVER).a > 0.0
                && light.color(Token::CARD_BG_HOVER).a < 1.0,
            "light CARD_BG_HOVER must be a translucent soft white veil"
        );
        assert!(
            light.color(Token::CARD_BG_PRESSED).r > 0.80
                && light.color(Token::CARD_BG_PRESSED).a > 0.0
                && light.color(Token::CARD_BG_PRESSED).a < 1.0,
            "light CARD_BG_PRESSED must be a translucent soft white veil"
        );
        assert!(
            light.color(Token::CONTROL_HOVER).r > 0.90
                && light.color(Token::CONTROL_HOVER).a > 0.0
                && light.color(Token::CONTROL_HOVER).a < 1.0,
            "light CONTROL_HOVER must be a translucent white veil"
        );
        let stroke_strong_a = light.color(Token::CONTROL_STROKE_STRONG).a;
        assert!(
            (stroke_strong_a - 0.447).abs() < 0.02,
            "light CONTROL_STROKE_STRONG alpha should align with WinUI 3 ~0.445 gray, got {stroke_strong_a}"
        );
        assert!(
            l_card_rest.luminance() > l_card_hover.luminance()
                && l_card_hover.luminance() > l_card_pressed.luminance(),
            "light neutral card must darken monotonically: rest={}, hover={}, pressed={}",
            l_card_rest.luminance(),
            l_card_hover.luminance(),
            l_card_pressed.luminance()
        );

        // 浅色标准控件（ComboBox / Button）使用 CONTROL_PRESSED 在页面与卡片内均逐级变暗
        for bg in [l_canvas, l_card_rest] {
            let rest = composite_over(light.color(Token::CONTROL_FILL), bg);
            let hover = composite_over(light.color(Token::CONTROL_HOVER), bg);
            let pressed = composite_over(light.color(Token::CONTROL_PRESSED), bg);
            assert!(
                rest.luminance() > hover.luminance() && hover.luminance() > pressed.luminance(),
                "light neutral control must darken monotonically: rest={}, hover={}, pressed={}",
                rest.luminance(),
                hover.luminance(),
                pressed.luminance()
            );
        }

        // 浅色 AccentButton 反向逐级变亮（#0067C0 -> #1875C5 -> #3183CB）
        let l_pri = light.color(Token::PRIMARY);
        let l_pri_h = light.color(Token::PRIMARY_HOVER);
        let l_pri_p = light.color(Token::PRIMARY_PRESSED);
        assert_eq!(l_pri, c(0, 103, 192, 255));
        assert_eq!(l_pri_h, c(24, 117, 197, 255));
        assert_eq!(l_pri_p, c(49, 131, 203, 255));
        assert!(
            l_pri.luminance() < l_pri_h.luminance() && l_pri_h.luminance() < l_pri_p.luminance(),
            "light AccentButton must brighten monotonically"
        );

        // 深色画布（#202020）与卡片（#2B2B2B）：中性控件 Hover 变亮、Pressed 比 Rest 更暗
        let d_canvas = dark.color(Token::SURFACE);
        let d_card_rest = composite_over(dark.color(Token::CARD_BG), d_canvas);
        let d_card_hover = composite_over(dark.color(Token::CARD_BG_HOVER), d_canvas);
        let d_card_pressed = composite_over(dark.color(Token::CARD_BG_PRESSED), d_canvas);
        assert!(
            d_card_hover.luminance() > d_card_rest.luminance()
                && d_card_pressed.luminance() < d_card_rest.luminance(),
            "dark neutral card must brighten on hover and darken below rest on pressed: rest={}, hover={}, pressed={}",
            d_card_rest.luminance(),
            d_card_hover.luminance(),
            d_card_pressed.luminance()
        );

        // 深色标准控件（ComboBox / Button）使用 CONTROL_PRESSED 在页面与卡片内均满足 Hover 变亮、Pressed 低于 Rest
        for bg in [d_canvas, d_card_rest] {
            let rest = composite_over(dark.color(Token::CONTROL_FILL), bg);
            let hover = composite_over(dark.color(Token::CONTROL_HOVER), bg);
            let pressed = composite_over(dark.color(Token::CONTROL_PRESSED), bg);
            assert!(
                hover.luminance() > rest.luminance() && pressed.luminance() < rest.luminance(),
                "dark neutral control must brighten on hover and darken below rest on pressed: rest={}, hover={}, pressed={}",
                rest.luminance(),
                hover.luminance(),
                pressed.luminance()
            );
        }

        // 深色 AccentButton 反向逐级变暗（#4CC2FF -> #47B2E9 -> #43A1D2）
        let d_pri = dark.color(Token::PRIMARY);
        let d_pri_h = dark.color(Token::PRIMARY_HOVER);
        let d_pri_p = dark.color(Token::PRIMARY_PRESSED);
        assert_eq!(d_pri, c(76, 194, 255, 255));
        assert_eq!(d_pri_h, c(71, 178, 233, 255));
        assert_eq!(d_pri_p, c(67, 161, 210, 255));
        assert!(
            d_pri.luminance() > d_pri_h.luminance() && d_pri_h.luminance() > d_pri_p.luminance(),
            "dark AccentButton must darken monotonically"
        );

        // 10 套品牌强调色与任意系统强调色同样严格遵守浅色变亮、深色变暗契约
        for brand in crate::AccentBrand::ALL {
            let (lp, lh, lpr, _, _) = accent_ramp(brand, false);
            assert!(lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance());
            let (dp, dh, dpr, _, _) = accent_ramp(brand, true);
            assert!(dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance());
        }
        let sample = c(0x00, 0x78, 0xD4, 255);
        let (lp, lh, lpr, _, _) = accent_ramp_from_color(sample, false);
        assert!(lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance());
        let (dp, dh, dpr, _, _) = accent_ramp_from_color(sample, true);
        assert!(dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance());
    }

    #[test]
    fn dark_card_and_expander_tokens_match_win11_opaque_and_transparent_mica_targets() {
        let dark_pal = dark();
        let canvas = dark_pal.color(Token::SURFACE);
        let to_srgb8 = |v: f32| {
            let s = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (s.clamp(0.0, 1.0) * 255.0).round()
        };

        // 不透明 #202020 上 CARD_BG 命中 #2B2B2B(43 ± 1)，EXPANDER_CONTENT_BG 命中 #272727(39 ± 1)
        let card_srgb = to_srgb8(composite_over(dark_pal.color(Token::CARD_BG), canvas).r);
        let exp_srgb =
            to_srgb8(composite_over(dark_pal.color(Token::EXPANDER_CONTENT_BG), canvas).r);
        assert!(
            (card_srgb - 43.0).abs() <= 1.0,
            "dark CARD_BG over #202020 should be ~43 (#2B2B2B), got {card_srgb}"
        );
        assert!(
            (exp_srgb - 39.0).abs() <= 1.0,
            "dark EXPANDER_CONTENT_BG over #202020 should be ~39 (#272727), got {exp_srgb}"
        );
        assert_eq!(
            dark_pal.color(Token::FLYOUT_STROKE),
            c(255, 255, 255, veil(18))
        );

        // 透明 Mica 暗色校准（ADR-0128）：移除 a=1 hack，回归真实 WinUI 3 sRGB alpha，
        // 并在 DWM sRGB 预乘合成模型下核验深色卡片相对 #202020 (32) 抬升落在 +10..+13 基线。
        let mica_pal = dark_pal.with_transparent_mica_calibration(true);
        assert_eq!(mica_pal.color(Token::CARD_BG), c(255, 255, 255, 13));
        assert_eq!(mica_pal.color(Token::CARD_BG_HOVER), c(255, 255, 255, 20));
        assert_eq!(mica_pal.color(Token::CARD_BG_PRESSED), c(255, 255, 255, 8));
        assert_eq!(
            mica_pal.color(Token::EXPANDER_CONTENT_BG),
            c(255, 255, 255, 8)
        );
        assert_eq!(mica_pal.color(Token::NAV_SELECTED), c(255, 255, 255, 14));
        let mica_card_a = mica_pal.color(Token::CARD_BG).a;
        let dwm_card_srgb = 255.0 * mica_card_a + 32.0 * (1.0 - mica_card_a);
        let dwm_lift = dwm_card_srgb - 32.0;
        assert!(
            (10.0..=13.0).contains(&dwm_lift),
            "dark transparent mica CARD_BG lift over #202020 must match +10..+13 baseline, got +{dwm_lift:.2}"
        );

        // 设置卡片分隔线在暗色不透明（卡片/展开体底板）与透明 Mica 档位下均合成命中 `#1D1D1D` (29)
        let dark_card = composite_over(dark_pal.color(Token::CARD_BG), canvas);
        let dark_exp = composite_over(dark_pal.color(Token::EXPANDER_CONTENT_BG), canvas);
        let div_over_card =
            to_srgb8(composite_over(dark_pal.color(Token::SETTINGS_CARD_DIVIDER), dark_card).r);
        let div_over_exp =
            to_srgb8(composite_over(dark_pal.color(Token::SETTINGS_CARD_DIVIDER), dark_exp).r);
        let mica_div =
            to_srgb8(composite_over(mica_pal.color(Token::SETTINGS_CARD_DIVIDER), canvas).r);
        assert!(
            (div_over_card - 29.0).abs() <= 1.0,
            "dark SETTINGS_CARD_DIVIDER over CARD_BG should hit #1D1D1D (29), got {div_over_card}"
        );
        assert!(
            (div_over_exp - 29.0).abs() <= 1.0,
            "dark SETTINGS_CARD_DIVIDER over EXPANDER_CONTENT_BG should hit #1D1D1D (29), got {div_over_exp}"
        );
        assert!(
            (mica_div - 29.0).abs() <= 1.0,
            "dark Mica SETTINGS_CARD_DIVIDER should hit #1D1D1D (29), got {mica_div}"
        );
        // 通用 CARD_BORDER 与 DIVIDER 保持原值不变
        assert_eq!(dark_pal.color(Token::CARD_BORDER), c(0, 0, 0, 38));
        assert_eq!(dark_pal.color(Token::DIVIDER), c(255, 255, 255, veil(14)));

        // 浅色主题不受暗色透明 Mica 校准影响，且 SETTINGS_CARD_DIVIDER 命中 `#E5E5E5` (229)
        let light_pal = light();
        let light_canvas = light_pal.color(Token::SURFACE);
        let light_card = composite_over(light_pal.color(Token::CARD_BG), light_canvas);
        let light_div =
            to_srgb8(composite_over(light_pal.color(Token::SETTINGS_CARD_DIVIDER), light_card).r);
        assert!(
            (light_div - 229.0).abs() <= 1.0,
            "light SETTINGS_CARD_DIVIDER over CARD_BG should hit #E5E5E5 (229), got {light_div}"
        );
        assert_eq!(
            light_pal.color(Token::CARD_BORDER),
            c(0, 0, 0, light_base_veil(15))
        );
        assert_eq!(
            light_pal.color(Token::DIVIDER),
            c(0, 0, 0, light_base_veil(18))
        );
        assert_eq!(
            light_pal
                .with_transparent_mica_calibration(true)
                .color(Token::CARD_BG),
            light_pal.color(Token::CARD_BG)
        );
    }

    #[test]
    fn four_quadrant_opaque_and_transparent_mica_composite_parity_and_targets() {
        let to_srgb8 = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            let s = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            s * 255.0
        };
        let opaque_srgb = |fg: Color, bg: Color| to_srgb8(composite_over(fg, bg).r);
        let mica_srgb = |fg: Color, bg_srgb: f32| to_srgb8(fg.r) * fg.a + bg_srgb * (1.0 - fg.a);

        let base_set = crate::ThemeSet::default_set();
        let mica_set = base_set.with_transparent_mica_calibration(true);

        // 高对比度调色板严格不受透明 Mica 校准影响，且 SURFACE_SUNKEN 保持不透明实色不变。
        assert_eq!(
            mica_set.palette(ThemeKind::HighContrast),
            base_set.palette(ThemeKind::HighContrast)
        );
        assert_eq!(
            base_set
                .palette(ThemeKind::Light)
                .color(Token::SURFACE_SUNKEN),
            c(233, 233, 233, 255)
        );
        assert_eq!(
            base_set
                .palette(ThemeKind::Dark)
                .color(Token::SURFACE_SUNKEN),
            c(26, 26, 26, 255)
        );

        let light_op = base_set.palette(ThemeKind::Light);
        let light_mc = mica_set.palette(ThemeKind::Light);
        let light_bg = light_op.color(Token::SURFACE);
        for (tok, target, tol) in [
            (Token::CARD_BG, 251.0_f32, 1.5_f32),
            (Token::CARD_BG_HOVER, 246.0, 1.5),
            (Token::CARD_BG_PRESSED, 245.0, 1.5),
            (Token::EXPANDER_CONTENT_BG, 249.0, 1.5),
            (Token::CONTROL_FILL, 251.0, 2.0),
            (Token::CONTROL_HOVER, 246.0, 2.0),
            (Token::CONTROL_PRESSED, 244.0, 2.0),
            (Token::HOVER, 234.4, 2.0),
            (Token::PRESSED, 237.4, 2.0),
            (Token::NAV_HOVER, 235.4, 2.0),
            (Token::NAV_SELECTED, 234.4, 2.0),
            (Token::CARD_BORDER, 228.7, 2.0),
            (Token::CARD_BORDER_HOVER_BOTTOM, 204.0, 2.0),
            (Token::DIVIDER, 225.8, 2.0),
            (Token::CONTROL_TRACK_STROKE, 134.4, 2.0),
        ] {
            let op_v = opaque_srgb(light_op.color(tok), light_bg);
            let mc_v = mica_srgb(light_mc.color(tok), 243.0);
            assert!(
                (op_v - target).abs() <= tol,
                "light opaque {tok:?} expected {target} +/- {tol}, got {op_v:.2}"
            );
            assert!(
                (mc_v - target).abs() <= tol,
                "light mica {tok:?} expected {target} +/- {tol}, got {mc_v:.2}"
            );
            assert!(
                (op_v - mc_v).abs() <= 2.0,
                "light opaque vs mica drift for {tok:?}: op={op_v:.2}, mica={mc_v:.2}"
            );
        }
        // 浅色 CONTROL_PRESSED 必须保持半透明以保留 Mica 透传。
        assert!(
            light_op.color(Token::CONTROL_PRESSED).a > 0.0
                && light_op.color(Token::CONTROL_PRESSED).a < 1.0
        );

        let dark_op = base_set.palette(ThemeKind::Dark);
        let dark_mc = mica_set.palette(ThemeKind::Dark);
        let dark_bg = dark_op.color(Token::SURFACE);
        for (tok, target, tol) in [
            (Token::CARD_BG, 43.0_f32, 1.5_f32),
            (Token::CARD_BG_HOVER, 50.0, 1.5),
            (Token::CARD_BG_PRESSED, 39.0, 1.5),
            (Token::EXPANDER_CONTENT_BG, 39.0, 1.5),
            (Token::CONTROL_FILL, 48.5, 2.0),
            (Token::CONTROL_HOVER, 54.6, 2.0),
            (Token::CONTROL_PRESSED, 30.0, 2.0),
            (Token::HOVER, 45.0, 2.0),
            (Token::PRESSED, 41.0, 2.0),
            (Token::NAV_HOVER, 45.0, 2.0),
            (Token::NAV_SELECTED, 45.0, 2.0),
            (Token::CARD_BORDER_HOVER, 48.0, 2.0),
            (Token::CARD_BORDER_HOVER_TOP, 52.5, 2.0),
            (Token::CONTROL_STROKE, 52.5, 2.0),
            (Token::DIVIDER, 44.5, 2.0),
        ] {
            let op_v = opaque_srgb(dark_op.color(tok), dark_bg);
            let mc_v = mica_srgb(dark_mc.color(tok), 32.0);
            assert!(
                (op_v - target).abs() <= tol,
                "dark opaque {tok:?} expected {target} +/- {tol}, got {op_v:.2}"
            );
            assert!(
                (mc_v - target).abs() <= tol,
                "dark mica {tok:?} expected {target} +/- {tol}, got {mc_v:.2}"
            );
            assert!(
                (op_v - mc_v).abs() <= 2.0,
                "dark opaque vs mica drift for {tok:?}: op={op_v:.2}, mica={mc_v:.2}"
            );
        }
        // 深色 CONTROL_PRESSED 必须保持半透明并在透明 Mica 下完成 sRGB 校准。
        assert!(
            dark_op.color(Token::CONTROL_PRESSED).a > 0.0
                && dark_op.color(Token::CONTROL_PRESSED).a < 1.0
        );
        assert_eq!(dark_mc.color(Token::CONTROL_PRESSED), c(0, 0, 0, 16));

        // 深色（不透明 + 透明 Mica）下 NAV_HOVER 与 PRESSED 必须保持严格 8-bit 灰度单调性，防止量化碰撞。
        for base_u8 in [32u8, 37u8] {
            let bg = c(base_u8, base_u8, base_u8, 255);
            let op_hover = opaque_srgb(dark_op.color(Token::NAV_HOVER), bg);
            let op_pressed = opaque_srgb(dark_op.color(Token::PRESSED), bg);
            assert!(
                op_hover > op_pressed && op_pressed > f32::from(base_u8),
                "dark opaque NAV_HOVER ({op_hover:.2}) > PRESSED ({op_pressed:.2}) > base ({base_u8})"
            );
            assert!(
                (op_hover.round() as u8) > (op_pressed.round() as u8)
                    && (op_pressed.round() as u8) > base_u8,
                "dark opaque 8-bit monotonicity failed on base {base_u8}: hover={}, pressed={}",
                op_hover.round() as u8,
                op_pressed.round() as u8
            );

            let mc_hover = mica_srgb(dark_mc.color(Token::NAV_HOVER), f32::from(base_u8));
            let mc_pressed = mica_srgb(dark_mc.color(Token::PRESSED), f32::from(base_u8));
            assert!(
                mc_hover > mc_pressed && mc_pressed > f32::from(base_u8),
                "dark mica NAV_HOVER ({mc_hover:.2}) > PRESSED ({mc_pressed:.2}) > base ({base_u8})"
            );
            assert!(
                (mc_hover.round() as u8) > (mc_pressed.round() as u8)
                    && (mc_pressed.round() as u8) > base_u8,
                "dark mica 8-bit monotonicity failed on base {base_u8}: hover={}, pressed={}",
                mc_hover.round() as u8,
                mc_pressed.round() as u8
            );
        }
    }

    #[test]
    fn skeleton_tokens_preserve_opaque_parity_under_transparent_mica() {
        let base_set = crate::ThemeSet::default_set();
        let mica_set = base_set.with_transparent_mica_calibration(true);

        // Dark：不透明实色在 Opaque 与 Transparent Mica 下完全一致，且明显高于主工作区与基准面避免融底。
        let dark_op = base_set.palette(ThemeKind::Dark);
        let dark_mc = mica_set.palette(ThemeKind::Dark);
        for tok in [Token::SKELETON_BASE, Token::SKELETON_SHIMMER] {
            assert_eq!(dark_op.color(tok), dark_mc.color(tok));
            assert_eq!(dark_op.color(tok).a, 1.0);
        }
        assert!(
            dark_op.color(Token::SKELETON_BASE).luminance()
                > dark_op.color(Token::WORKSPACE_SURFACE).luminance()
        );
        assert!(
            dark_op.color(Token::SKELETON_BASE).luminance()
                > dark_op.color(Token::SURFACE).luminance()
        );
        assert!(
            dark_op.color(Token::SKELETON_SHIMMER).luminance()
                > dark_op.color(Token::SKELETON_BASE).luminance()
        );

        // Light：不透明实色在 Opaque 与 Transparent Mica 下完全一致，且在纯白工作区下保持可见边界。
        let light_op = base_set.palette(ThemeKind::Light);
        let light_mc = mica_set.palette(ThemeKind::Light);
        for tok in [Token::SKELETON_BASE, Token::SKELETON_SHIMMER] {
            assert_eq!(light_op.color(tok), light_mc.color(tok));
            assert_eq!(light_op.color(tok).a, 1.0);
        }
        assert!(
            light_op.color(Token::SKELETON_BASE).luminance()
                < light_op.color(Token::WORKSPACE_SURFACE).luminance()
        );
        assert!(
            light_op.color(Token::SKELETON_SHIMMER).luminance()
                < light_op.color(Token::WORKSPACE_SURFACE).luminance()
        );
        assert!(
            light_op.color(Token::SKELETON_SHIMMER).luminance()
                > light_op.color(Token::SKELETON_BASE).luminance()
        );
    }

    #[test]
    fn accent_ramps_sanitize_nan_inf_and_out_of_bounds_alpha() {
        let dirty = Color::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2.5);
        let dirty_neg_alpha = Color::new(0.2, 0.4, 0.8, -0.75);
        let dirty_pal = Win11AccentPalette {
            base: dirty,
            light1: dirty,
            light2: dirty,
            light3: dirty,
            dark1: dirty_neg_alpha,
            dark2: dirty_neg_alpha,
            dark3: dirty_neg_alpha,
        };
        for dark_mode in [false, true] {
            let ramp_pal = accent_ramp_from_palette(dirty_pal, dark_mode);
            let ramp_col = accent_ramp_from_color(dirty, dark_mode);
            for col in [
                ramp_pal.0, ramp_pal.1, ramp_pal.2, ramp_pal.3, ramp_pal.4, ramp_col.0, ramp_col.1,
                ramp_col.2, ramp_col.3, ramp_col.4,
            ] {
                assert!(
                    col.r.is_finite()
                        && col.g.is_finite()
                        && col.b.is_finite()
                        && col.a.is_finite()
                        && (0.0..=1.0).contains(&col.a),
                    "derived accent color must be finite with alpha in [0, 1], got {col:?}"
                );
            }
        }
    }
}
