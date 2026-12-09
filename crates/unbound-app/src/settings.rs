//! lang-allow: 中文注释与文档
//! Win11 规范设置卡片（Settings Card）与设置行排版构建器。
//!
//! 提供符合 Windows 11 设计语言的自包含设置卡片，内置：
//! 1. 恒定 57px 文本左内边距（无图标）或 16px 图标槽 + 22px 间距（带图标）；
//! 2. 连续添加多行时自动插入 1px 细线分隔线（`DividerDesc::rule()`），
//!    彻底消除调用方手工计算键值或追加分隔线的样板代码；
//! 3. 下拉选择框弹出浮层（ComboBox Popup Overlay）与行尾溢出菜单（Overflow Menu）的确定性键派生及组合基元。

use accesskit::Role;
use unbound_a11y::SemanticIntent;
use unbound_abi::{Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_widgets::divider::DividerDesc;
use unbound_widgets::kbd::{KbdSize, KbdVariant};
use unbound_widgets::menu::{
    MENU_ITEM_HEIGHT, MENU_LABEL_SHORTCUT_GAP, MENU_MIN_LABEL_WIDTH, MENU_RADIUS, MENU_SHADOW,
    MenuItem,
};
use unbound_widgets::overlay::{PlacedPopup, Placement, place_anchored_popup};
use unbound_widgets::shortcut_hint::{OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonTokens, ButtonVariant, ControlState, ShellIconDesc, TextCtx,
    UiWidget, WidgetOutput,
};

use crate::{KeyDiscriminator, NodeId, ViewBuilder, mix_key};

/// 行尾 `···` 溢出菜单触发按钮的标准尺寸（28×28px，与 `ButtonSize::Sm` 对齐）。
const OVERFLOW_TRIGGER_SIZE: f32 = 28.0;
/// 溢出菜单弹出浮层的最小宽度（逻辑像素）。
const OVERFLOW_POPUP_MIN_WIDTH: f32 = 160.0;
/// 溢出菜单弹出浮层的最大宽度（逻辑像素）。
const OVERFLOW_POPUP_MAX_WIDTH: f32 = 320.0;
/// 溢出菜单弹出浮层的上下内边距（逻辑像素）。
const OVERFLOW_POPUP_PAD_Y: f32 = 4.0;
/// 溢出菜单弹出浮层与视口边界的安全边距（逻辑像素）。
const OVERFLOW_POPUP_VIEWPORT_MARGIN: f32 = 8.0;
/// 溢出菜单分隔符行高（4px 上间距 + 1px 细线 + 4px 下间距）。
const OVERFLOW_SEPARATOR_HEIGHT: f32 = 9.0;
/// 溢出菜单单行高亮胶囊的水平内边距（对齐 WinUI `MenuFlyoutItemMargin`）。
const OVERFLOW_ITEM_INSET_X: f32 = 4.0;
/// 溢出菜单单行高亮胶囊的垂直内边距（对齐 WinUI `MenuFlyoutItemMargin`）。
const OVERFLOW_ITEM_INSET_Y: f32 = 2.0;
/// 溢出菜单弹出浮层的 Portal Z 基准（高于 `PORTAL_Z_BASE` 与下拉框浮层）。
const OVERFLOW_POPUP_Z: i32 = 1260;

/// `ViewBuilder::settings_expander` 展开/收起过渡时长（秒，对齐 Win11 180ms 规范）。
const SETTINGS_EXPANDER_ANIM_DURATION_S: f32 = 0.18;
/// 设置卡片与可折叠分组触发窄宽垂直堆叠回流的可用宽度阈值（逻辑像素）。
const SETTINGS_CARD_COMPACT_THRESHOLD: f32 = 440.0;

/// 构建带 `min_width = 0` 与 `NodeFlags::CLIP` 的弹性文本列，彻底阻断窄屏文字溢出穿透右侧控件或箭头。
fn text_col_grow_clipped(
    parent: &mut ViewBuilder<'_>,
    key: u64,
    gap: f32,
    build: impl FnOnce(&mut ViewBuilder<'_>),
) {
    let mut desc = RawNodeDesc::container()
        .column()
        .gap(gap)
        .flags(NodeFlags::CLIP);
    desc.min_width = Dim::px(0.0);
    desc.min_height = Dim::px(0.0);
    desc.flex_grow = 1.0;
    desc.flex_basis = Dim::px(0.0);
    parent.container(key, desc, build);
}

/// 构建窄宽垂直堆叠模式下的全宽裁切文本列。
fn text_col_stacked_clipped(
    parent: &mut ViewBuilder<'_>,
    key: u64,
    gap: f32,
    build: impl FnOnce(&mut ViewBuilder<'_>),
) {
    let mut desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(gap)
        .flags(NodeFlags::CLIP);
    desc.min_width = Dim::px(0.0);
    desc.min_height = Dim::px(0.0);
    desc.flex_shrink = 0.0;
    parent.container(key, desc, build);
}

/// 在设置行文本列内渲染可自动换行的标题与可选副标题。
fn emit_wrapped_row_labels(
    left: &mut ViewBuilder<'_>,
    title_key: u64,
    subtitle_key: u64,
    title: String,
    subtitle: String,
    title_weight: u16,
) {
    let mut title_style =
        unbound_text::TextStyle::sized(unbound_theme::typography::font_size::BODY);
    title_style.weight = title_weight;
    left.text_primary_wrap(title_key, title, title_style);
    if !subtitle.is_empty() {
        let subtitle_style =
            unbound_text::TextStyle::sized(unbound_theme::typography::font_size::CAPTION);
        left.text_muted_wrap(subtitle_key, subtitle, subtitle_style);
    }
}

/// `ViewBuilder::settings_expander` 运行时展开/收起动画状态（存储于 `WidgetStateStore`）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SettingsExpanderAnimState {
    /// 目标展开状态。
    pub(crate) target_expanded: bool,
    /// 线性归一化进度 `[0.0, 1.0]`。
    pub(crate) linear_progress: f32,
    /// 缓动后的视觉展开进度 `[0.0, 1.0]`。
    pub(crate) progress: f32,
    /// 最近一帧测得的内容区自然高度（用于平滑裁切过渡）。
    pub(crate) measured_body_height: f32,
}

impl SettingsExpanderAnimState {
    #[must_use]
    pub(crate) fn new(expanded: bool) -> Self {
        let initial = if expanded { 1.0 } else { 0.0 };
        Self {
            target_expanded: expanded,
            linear_progress: initial,
            progress: initial,
            measured_body_height: 0.0,
        }
    }

    /// 按帧步长与全局 [`unbound_anim::MotionPolicy`] 推进展开/收起进度；返回视觉进度是否变化。
    pub(crate) fn step(&mut self, dt: f32, policy: unbound_anim::MotionPolicy) -> bool {
        let target = if self.target_expanded {
            1.0_f32
        } else {
            0.0_f32
        };
        let prev = self.progress;
        if policy.reduced_motion || policy.speed_scale <= 0.0 {
            self.linear_progress = target;
            self.progress = target;
            return (self.progress - prev).abs() > 1e-4;
        }
        let delta = (dt.max(0.0) * policy.speed_scale) / SETTINGS_EXPANDER_ANIM_DURATION_S;
        if self.linear_progress < target {
            self.linear_progress = (self.linear_progress + delta).min(target);
        } else if self.linear_progress > target {
            self.linear_progress = (self.linear_progress - delta).max(target);
        }
        let t = self.linear_progress.clamp(0.0, 1.0);
        // 平滑 Hermite 缓动，展开与收起双向自然柔和。
        self.progress = t * t * (3.0 - 2.0 * t);
        (self.progress - prev).abs() > 1e-4
    }
}

/// 派生指定下拉选择框的选项键。
#[must_use]
pub fn select_option_key(select_key: u64, index: usize) -> u64 {
    mix_key(select_key, 0x5e1000 | (index as u64))
}

/// 派生指定下拉选择框的弹出浮层容器键。
#[must_use]
pub fn select_popup_key(select_key: u64) -> u64 {
    mix_key(select_key, 0x005e_1000_f100)
}

/// 派生指定行尾溢出菜单触发器的第 `index` 个菜单项逻辑键。
#[must_use]
pub fn overflow_menu_item_key(trigger_key: u64, index: usize) -> u64 {
    mix_key(trigger_key, 0x0f10_0000_0000u64 ^ (index as u64))
}

/// 派生指定行尾溢出菜单触发器的弹出浮层容器键。
#[must_use]
pub fn overflow_menu_popup_key(trigger_key: u64) -> u64 {
    mix_key(trigger_key, 0x0f10_ffff_f100u64)
}

/// 设置卡片与可折叠设置分组的排版密度模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCardDensity {
    /// Win11 全页设置标准密度（57px 文本左缩进、48px 折叠头高度、12px 行上下内边距）。
    #[default]
    Standard,
    /// Win11 紧凑浮层/侧栏密度（16px 统一左右内边距、40px 折叠头高度、10px 行上下内边距、`REGULAR` 二级标签）。
    Compact,
}

/// 包含自动分割线与行排版管理的 Win11 规范设置卡片构建器。
pub struct SettingsCard<'a, 'b> {
    pub view: &'b mut ViewBuilder<'a>,
    pub card_key: u64,
    pub row_count: usize,
    /// 当前设置卡片的行排版密度模式。
    pub density: SettingsCardDensity,
}

impl<'a, 'b> SettingsCard<'a, 'b> {
    /// 创建新的标准密度设置卡片包装器。
    #[must_use]
    pub fn new(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Standard,
        }
    }

    /// 创建紧凑弹层/侧栏密度设置卡片包装器（16px 统一左右内边距、10px 上下内边距与常规字重标签）。
    #[must_use]
    pub fn new_compact(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Compact,
        }
    }

    /// 若此前已添加过行，则自动插入一条 1px 分隔线并递增计数。
    pub fn auto_divider(&mut self, next_key: u64) {
        if self.row_count > 0 {
            let div_key = mix_key(next_key, 0xd171de);
            self.view.divider(div_key, DividerDesc::rule());
        }
        self.row_count += 1;
    }

    /// 手动追加一条 1px 分隔线。
    pub fn divider(&mut self) -> NodeId {
        let div_key = mix_key(self.card_key, 0xd17100 | (self.row_count as u64));
        self.row_count += 1;
        self.view.divider(div_key, DividerDesc::rule())
    }

    /// 判断当前卡片是否处于窄宽紧凑回流区间（容器可用宽度 `< 440.0px`）。
    fn is_narrow(&self) -> bool {
        let available_width = self
            .view
            .widget_rect(self.card_key)
            .map(|r| r.size.x)
            .filter(|&w| w > 1.0 && w.is_finite())
            .unwrap_or_else(|| self.view.viewport_rect().size.x);
        available_width < SETTINGS_CARD_COMPACT_THRESHOLD
    }

    /// 内部通用无图标设置行渲染（非泛型类型擦除实现，避免窄宽双分支导致单态化膨胀）。
    fn build_settings_row_dyn(
        &mut self,
        raw_key: u64,
        title: String,
        subtitle: String,
        highlighted: bool,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.auto_divider(raw_key);
        let narrow = self.is_narrow();

        let (base_left_inset, pad_y) = match self.density {
            SettingsCardDensity::Standard => (
                unbound_theme::typography::geometry::SETTINGS_ROW_TEXT_INSET,
                12.0,
            ),
            SettingsCardDensity::Compact => (16.0, 10.0),
        };
        // 窄宽下缩减无图标行左缩进（57px -> 16px），并采用垂直堆叠避免右侧控件挤压标题至 0px。
        let left_inset = if narrow { 16.0 } else { base_left_inset };
        let title_weight = unbound_theme::typography::weight::REGULAR;
        let min_h = match self.density {
            SettingsCardDensity::Standard => {
                unbound_theme::typography::geometry::SETTINGS_CARD_MIN_HEIGHT
            }
            SettingsCardDensity::Compact => 44.0,
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(left_inset, pad_y, 16.0, pad_y))
            .gap(if narrow { 8.0 } else { 2.0 });
        if highlighted {
            row_desc = row_desc
                .radius(unbound_theme::typography::geometry::CARD_RADIUS)
                .border(u32::from(unbound_theme::Token::PRIMARY.raw()), 1.5);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.min_height = Dim::px(min_h);
        row_desc.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            if narrow {
                text_col_stacked_clipped(row, mix_key(raw_key, 0x2), 2.0, |left| {
                    emit_wrapped_row_labels(
                        left,
                        mix_key(raw_key, 0x3),
                        mix_key(raw_key, 0x4),
                        title,
                        subtitle,
                        title_weight,
                    );
                });
                row.row_start(mix_key(raw_key, 0x5), 8.0, |right| control(right, raw_key));
            } else {
                row.row_space_between_safe(mix_key(raw_key, 0x1), 12.0, |r| {
                    text_col_grow_clipped(r, mix_key(raw_key, 0x2), 2.0, |left| {
                        emit_wrapped_row_labels(
                            left,
                            mix_key(raw_key, 0x3),
                            mix_key(raw_key, 0x4),
                            title,
                            subtitle,
                            title_weight,
                        );
                    });
                    r.row_center(mix_key(raw_key, 0x5), 8.0, |right| control(right, raw_key));
                });
            }
        })
    }

    #[inline]
    fn build_settings_row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut control = Some(control);
        self.build_settings_row_dyn(
            key.into_u64(),
            title.into(),
            subtitle.into(),
            highlighted,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    /// 内部通用带前置图标设置行渲染（非泛型类型擦除实现，避免窄宽双分支导致单态化膨胀）。
    fn build_settings_row_with_icon_dyn(
        &mut self,
        raw_key: u64,
        icon: FluentIcon,
        title: String,
        subtitle: String,
        highlighted: bool,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let pad_y = match self.density {
            SettingsCardDensity::Standard => 12.0,
            SettingsCardDensity::Compact => 10.0,
        };
        let title_weight = unbound_theme::typography::weight::REGULAR;

        let min_h = match self.density {
            SettingsCardDensity::Standard => {
                unbound_theme::typography::geometry::SETTINGS_CARD_MIN_HEIGHT
            }
            SettingsCardDensity::Compact => 44.0,
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(
                unbound_theme::typography::geometry::SETTINGS_ROW_ICON_INSET,
                pad_y,
                16.0,
                pad_y,
            ))
            .gap(if narrow { 8.0 } else { 2.0 });
        if highlighted {
            row_desc = row_desc
                .radius(unbound_theme::typography::geometry::CARD_RADIUS)
                .border(u32::from(unbound_theme::Token::PRIMARY.raw()), 1.5);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.min_height = Dim::px(min_h);
        row_desc.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            if narrow {
                row.row_start(
                    mix_key(raw_key, 0x1),
                    unbound_theme::typography::geometry::SETTINGS_ROW_ICON_GAP,
                    |r| {
                        r.shell_icon(
                            mix_key(raw_key, 0x2),
                            ShellIconDesc::new(icon)
                                .size(unbound_theme::typography::geometry::SETTINGS_ROW_ICON_SIZE),
                        );
                        text_col_grow_clipped(r, mix_key(raw_key, 0x3), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x4),
                                mix_key(raw_key, 0x5),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                    },
                );
                row.row_start(mix_key(raw_key, 0x6), 8.0, |right| control(right, raw_key));
            } else {
                row.row_start(
                    mix_key(raw_key, 0x1),
                    unbound_theme::typography::geometry::SETTINGS_ROW_ICON_GAP,
                    |r| {
                        r.shell_icon(
                            mix_key(raw_key, 0x2),
                            ShellIconDesc::new(icon)
                                .size(unbound_theme::typography::geometry::SETTINGS_ROW_ICON_SIZE),
                        );
                        text_col_grow_clipped(r, mix_key(raw_key, 0x3), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x4),
                                mix_key(raw_key, 0x5),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(raw_key, 0x6), 8.0, |right| control(right, raw_key));
                    },
                );
            }
        })
    }

    #[inline]
    fn build_settings_row_with_icon(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut control = Some(control);
        self.build_settings_row_with_icon_dyn(
            key.into_u64(),
            icon,
            title.into(),
            subtitle.into(),
            highlighted,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    /// 声明设置卡片内的一行（无图标：标题在左上、说明在左下，右侧放置行内控件）。
    ///
    /// 宽屏文字左缩进为 57px（`SETTINGS_ROW_TEXT_INSET`），窄宽（`< 440px`）自动缩减为 16px
    /// 并转为垂直堆叠。在同一卡片内连续添加多行时，自动插入 1px 细线分隔线。
    pub fn settings_row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row(key, title, subtitle, false, control)
    }

    /// 声明带前置图标槽的设置行（16px 图标槽 + 22px 间距，文字基线与无图标行精准对齐）。
    pub fn settings_row_with_icon(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row_with_icon(key, icon, title, subtitle, false, control)
    }

    /// [`Self::settings_row`] 的简短别名。
    pub fn row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.settings_row(key, title, subtitle, control)
    }

    /// [`Self::settings_row_with_icon`] 的简短别名。
    pub fn row_with_icon(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.settings_row_with_icon(key, icon, title, subtitle, control)
    }

    /// 带可选搜索定位高亮边框的设置行（无图标）。
    pub fn row_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row(key, title, subtitle, highlighted, control)
    }

    /// 带可选搜索定位高亮边框的前置图标设置行。
    pub fn row_with_icon_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row_with_icon(key, icon, title, subtitle, highlighted, control)
    }

    /// 声明带有自动分割线管理的自定义卡片行容器。
    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        self.auto_divider(raw_key);
        let (pad_y, gap) = match self.density {
            SettingsCardDensity::Standard => (12.0, 0.0),
            SettingsCardDensity::Compact => (10.0, 6.0),
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(16.0, pad_y, 16.0, pad_y))
            .gap(gap);
        row_desc.flex_shrink = 0.0;
        self.view.container(raw_key, row_desc, build)
    }
}

impl<'a, 'b> core::ops::Deref for SettingsCard<'a, 'b> {
    type Target = ViewBuilder<'a>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.view
    }
}

impl<'a, 'b> core::ops::DerefMut for SettingsCard<'a, 'b> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.view
    }
}

impl<'a> ViewBuilder<'a> {
    /// 声明 Win11 可读限宽内容列（最大宽度钳制在 [`unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH`] = 1000px）。
    ///
    /// 在宽视口（如 1440p / 4K / 超宽屏）下将表单与设置卡片列宽钳制在 `1000px`，
    /// 避免标题与右侧行内控件被无限拉扯；在窄视口下 `width: 100%` 自动收缩至可用宽度。
    pub fn readable_column(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        self.readable_column_with_max_width(
            key,
            unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH,
            gap,
            build,
        )
    }

    /// 声明自定义最大宽度的可读限宽内容列。
    ///
    /// 宽视口下宽度被钳制在 `max_width`（非负有限值，非有限值时回退至 `READABLE_FORM_MAX_WIDTH`），
    /// 窄视口下 `width: 100%` 自动收缩至父容器可用宽度。
    pub fn readable_column_with_max_width(
        &mut self,
        key: u64,
        max_width: f32,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let clamped_max = if max_width.is_finite() {
            max_width.max(0.0)
        } else {
            unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH
        };
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(gap);
        desc.max_width = Dim::px(clamped_max);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    /// 声明 Win11 同组设置卡片堆叠容器（内置 [`unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP`] = `4px` 间距）。
    ///
    /// 用于将同一设置小节下的多张独立 [`Self::settings_card`] 或 [`Self::settings_expander`] 紧密排列，
    /// 避免调用方手写硬编码间距。
    pub fn settings_card_stack(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
            build,
        )
    }

    /// 声明 Win11 规范设置分节容器（分节标题 `14px SemiBold` + `8px` 留白 + `4px` 卡片堆叠）。
    ///
    /// 当 `title` 非空时在顶部渲染分节标题，其下自动包裹 [`Self::settings_card_stack`]；
    /// 多个 `settings_section` 放入 `SETTINGS_SECTION_GAP`（`24px`）列容器即可直接得到与 Windows 11
    /// 原生设置页一致的视觉韵律。
    pub fn settings_section(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let title_str = title.into();
        self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                if !title_str.is_empty() {
                    sec.text_primary(
                        mix_key(key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                }
                sec.settings_card_stack(mix_key(key, 0x5ec7_0002), build);
            },
        )
    }

    /// 声明 Win11 规范透明云母设置侧边栏外壳（标题 + 可选搜索区 + 可滚动导航列表）。
    ///
    /// 由 `unbound-ui` 统一托管内边距、纵向间距与滚动裁切，业务应用仅需注入标题、可选搜索框与导航条目。
    pub fn settings_sidebar_pane(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build_header_extra: impl FnOnce(&mut Self),
        build_nav_items: impl FnOnce(&mut Self),
    ) -> NodeId {
        let title_str = title.into();
        let mut pane_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(12.0, 16.0, 12.0, 16.0))
            .gap(10.0);
        pane_desc.min_width = Dim::px(0.0);
        pane_desc.min_height = Dim::px(0.0);
        pane_desc.flex_shrink = 0.0;
        self.container(key, pane_desc, |sb| {
            if !title_str.is_empty() {
                sb.text_primary(
                    mix_key(key, 0x51de_0001),
                    title_str,
                    unbound_theme::typography::font_size::TITLE_LARGE,
                    unbound_theme::typography::weight::SEMIBOLD,
                );
            }
            build_header_extra(sb);
            let mut list_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(2.0);
            list_desc.flex_grow = 1.0;
            list_desc.min_width = Dim::px(0.0);
            list_desc.min_height = Dim::px(0.0);
            sb.container(mix_key(key, 0x51de_0002), list_desc, build_nav_items);
        })
    }

    /// 声明 Win11 全权托管响应式设置页脚手架（`900px` 断点自动折叠侧栏为汉堡抽屉 + 自适应页边距 + 1000px 限宽内容列）。
    #[expect(clippy::too_many_arguments)]
    pub fn settings_page_scaffold(
        &mut self,
        key: u64,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        build_sidebar: impl FnOnce(&mut Self),
        build_content: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.navigation_scaffold(
            key,
            unbound_theme::typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT,
            sidebar_width,
            drawer_open,
            toggle_key,
            scrim_key,
            build_sidebar,
            build_content,
        )
    }

    /// 声明与 [`SettingsCard`] 同视觉语汇的可折叠设置分组卡片（Win11 Expander）。
    ///
    /// - 头部行直接绑定 `key` 并标记为可交互命中区：包含左侧可选图标、标题/副标题与右侧
    ///   [`FluentIcon::ChevronDown`]（展开）/[`FluentIcon::ChevronRight`]（折叠）矢量箭头；
    ///   应用在 `reduce` 中监听 `AppEvent::Click { node, .. } if node == key` 即可切换 `expanded` 状态。
    /// - 当 `expanded == true` 时在 1px 分隔线下渲染 [`SettingsCard`] 主体内容；
    ///   当 `expanded == false` 时仅渲染头部行并隐藏主体内容。
    pub fn settings_expander(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.settings_expander_with_density(
            key,
            icon,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            None::<fn(&mut Self)>,
            build_body,
        )
    }

    /// 声明支持头部行尾嵌入式控件（如下拉框/开关）的 Win11 可折叠设置分组卡片。
    ///
    /// 宽屏下 `build_header_control` 位于标题与右侧折叠箭头之间（对齐 Win11「强调色 [手动 v] ^」）；
    /// 窄宽（`< 440px`）下自动回流至标题下方，避免挤压标题文字。
    #[expect(clippy::too_many_arguments)]
    pub fn settings_expander_with_header_control(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut Self),
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.settings_expander_with_density(
            key,
            icon,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            Some(build_header_control),
            build_body,
        )
    }

    /// 声明适用于紧凑浮层/侧栏（320~420dp）的可折叠设置分组卡片。
    ///
    /// 与 [`Self::settings_expander`] 共享展开动画与 WinUI 3 `ExpanderContentBackground` 表面层次，
    /// 头部采用 40px 紧凑高度与 14px 水平内边距，展开体内部 [`SettingsCard`] 自动启用
    /// [`SettingsCardDensity::Compact`]（16px 统一左右内边距与常规字重二级标签）。
    pub fn settings_expander_compact(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.settings_expander_with_density(
            key,
            icon,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Compact,
            None::<fn(&mut Self)>,
            build_body,
        )
    }

    #[expect(clippy::too_many_arguments)]
    #[inline]
    fn settings_expander_with_density<H>(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<H>,
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId
    where
        H: FnOnce(&mut Self),
    {
        let has_header = header_control.is_some();
        let mut header_opt = header_control;
        let mut header_adapter = |ui: &mut Self| {
            if let Some(ctrl) = header_opt.take() {
                ctrl(ui);
            }
        };
        let header_dyn: Option<&mut dyn FnMut(&mut Self)> = if has_header {
            Some(&mut header_adapter)
        } else {
            None
        };
        let mut body_opt = Some(build_body);
        self.settings_expander_with_density_dyn(
            key,
            icon,
            title.into(),
            subtitle.into(),
            expanded,
            density,
            header_dyn,
            &mut |card| {
                if let Some(body) = body_opt.take() {
                    body(card);
                }
            },
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn settings_expander_with_density_dyn(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: String,
        subtitle: String,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<&mut dyn FnMut(&mut Self)>,
        build_body: &mut dyn FnMut(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        let card_key = mix_key(key, 0xe49a_ca2d);
        let card_radius = unbound_theme::typography::geometry::CARD_RADIUS;

        let available_width = self
            .widget_rect(card_key)
            .map(|r| r.size.x)
            .filter(|&w| w > 1.0 && w.is_finite())
            .unwrap_or_else(|| self.viewport_rect().size.x);
        let narrow = available_width < SETTINGS_CARD_COMPACT_THRESHOLD;

        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let is_pressed = self.ctx.pressed == Some(effective_key);
        let is_hovered = self.ctx.is_hovered(effective_key);

        let card_border_token = if is_hovered || is_pressed {
            unbound_theme::Token::CARD_BORDER_HOVER
        } else {
            unbound_theme::Token::CARD_BORDER
        };
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(0.0))
            .gap(0.0)
            .radius(card_radius)
            .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()))
            .border(u32::from(card_border_token.raw()), 1.0);
        card_desc.flex_shrink = 0.0;
        let body_inner_key = mix_key(key, 0xe49a_b0d7);
        let body_clip_key = mix_key(key, 0xe49a_c119);
        let measured_now = self
            .widget_rect(body_inner_key)
            .map(|r| r.size.y)
            .filter(|&h| h > 1.0);
        let (anim_progress, measured_height) = {
            let mut store = self.widget_state.borrow_mut();
            let anim =
                store.use_state_or_init(effective_key, || SettingsExpanderAnimState::new(expanded));
            if let Some(h) = measured_now {
                anim.measured_body_height = h;
            }
            if anim.target_expanded != expanded {
                anim.target_expanded = expanded;
                if self.ctx.motion_policy.reduced_motion
                    || self.ctx.motion_policy.speed_scale <= 0.0
                {
                    let snap = if expanded { 1.0 } else { 0.0 };
                    anim.linear_progress = snap;
                    anim.progress = snap;
                }
            }
            (anim.progress, anim.measured_body_height)
        };
        self.active_settings_expanders
            .borrow_mut()
            .push(effective_key);

        let show_body = expanded || anim_progress > 0.001;
        let chevron = if anim_progress >= 0.5 {
            FluentIcon::ChevronDown
        } else {
            FluentIcon::ChevronRight
        };

        let mut header_intent =
            SemanticIntent::new(Role::Button, title.clone()).with_expanded(expanded);
        if !subtitle.is_empty() {
            header_intent = header_intent.with_description(subtitle.clone());
        }
        self.declare_semantics(key, header_intent);

        self.container(card_key, card_desc, |ui| {
            let (left_inset, pad_y, pad_right, min_height, icon_gap) = match density {
                SettingsCardDensity::Standard => (
                    if icon.is_some() {
                        unbound_theme::typography::geometry::SETTINGS_ROW_ICON_INSET
                    } else if narrow {
                        16.0
                    } else {
                        unbound_theme::typography::geometry::SETTINGS_ROW_TEXT_INSET
                    },
                    12.0,
                    16.0,
                    unbound_theme::typography::geometry::SETTINGS_CARD_MIN_HEIGHT,
                    unbound_theme::typography::geometry::SETTINGS_ROW_ICON_GAP,
                ),
                SettingsCardDensity::Compact => (14.0, 9.0, 14.0, 40.0, 10.0),
            };
            let title_weight = unbound_theme::typography::weight::REGULAR;
            let has_header_ctrl = header_control.is_some();
            let mut header_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .justify(unbound_abi::Justify::Center)
                .padding(unbound_abi::Edges::ltrb(
                    left_inset, pad_y, pad_right, pad_y,
                ))
                .gap(if narrow && has_header_ctrl { 8.0 } else { 2.0 })
                .flags(NodeFlags::INTERACTIVE)
                .receive_ancestor_hover();
            header_desc.min_width = Dim::px(0.0);
            header_desc.min_height = Dim::px(min_height);
            header_desc.flex_shrink = 0.0;
            header_desc.radius = if show_body {
                [card_radius, card_radius, 0.0, 0.0]
            } else {
                [card_radius, card_radius, card_radius, card_radius]
            };
            if is_pressed {
                header_desc =
                    header_desc.fill_token(u32::from(unbound_theme::Token::PRESSED.raw()));
            } else if is_hovered {
                header_desc = header_desc.fill_token(u32::from(unbound_theme::Token::HOVER.raw()));
            }

            ui.container(key, header_desc, |header| {
                let (inline_ctrl, deferred_ctrl) = if narrow {
                    (None, header_control)
                } else {
                    (header_control, None)
                };
                if let Some(ic) = icon {
                    header.row_start(mix_key(key, 0x1), icon_gap, |r| {
                        r.shell_icon(
                            mix_key(key, 0x2),
                            ShellIconDesc::new(ic)
                                .size(unbound_theme::typography::geometry::SETTINGS_ROW_ICON_SIZE),
                        );
                        text_col_grow_clipped(r, mix_key(key, 0x3), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(key, 0x4),
                                mix_key(key, 0x5),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(key, 0x6), 8.0, |right| {
                            if let Some(ctrl) = inline_ctrl {
                                let ctrl_desc = RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .stop_pointer_bubble();
                                right.container(mix_key(key, 0x9), ctrl_desc, ctrl);
                            }
                            right.shell_icon(
                                mix_key(key, 0x7),
                                ShellIconDesc::new(chevron).size(12.0),
                            );
                        });
                    });
                } else {
                    header.row_space_between_safe(mix_key(key, 0x1), 12.0, |r| {
                        text_col_grow_clipped(r, mix_key(key, 0x2), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(key, 0x3),
                                mix_key(key, 0x4),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(key, 0x5), 8.0, |right| {
                            if let Some(ctrl) = inline_ctrl {
                                let ctrl_desc = RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .stop_pointer_bubble();
                                right.container(mix_key(key, 0x9), ctrl_desc, ctrl);
                            }
                            right.shell_icon(
                                mix_key(key, 0x6),
                                ShellIconDesc::new(chevron).size(12.0),
                            );
                        });
                    });
                }
                if let Some(ctrl) = deferred_ctrl {
                    let ctrl_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0)
                        .stop_pointer_bubble();
                    header.container(mix_key(key, 0x8), ctrl_desc, ctrl);
                }
            });

            if show_body {
                ui.divider(mix_key(key, 0xe49a_d171), DividerDesc::rule());
                let mut clip_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(unbound_abi::Edges::all(0.0))
                    .gap(0.0)
                    .fill_token(u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw()))
                    .flags(NodeFlags::CLIP);
                clip_desc.radius = [0.0, 0.0, card_radius, card_radius];
                clip_desc.flex_shrink = 0.0;
                if anim_progress < 0.999 && measured_height > 1.0 {
                    clip_desc.height = Dim::px((measured_height * anim_progress).max(1.0));
                }
                let mut inner_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(unbound_abi::Edges::all(0.0))
                    .gap(0.0);
                inner_desc.flex_shrink = 0.0;
                ui.container(body_clip_key, clip_desc, |clip_ui| {
                    clip_ui.container(body_inner_key, inner_desc, |body_ui| {
                        let mut card = match density {
                            SettingsCardDensity::Standard => SettingsCard::new(body_ui, card_key),
                            SettingsCardDensity::Compact => {
                                SettingsCard::new_compact(body_ui, card_key)
                            }
                        };
                        build_body(&mut card);
                    });
                });
            }
        })
    }

    /// 渲染标准的 28×28px 行尾 `···` 矢量图标按钮（`ButtonVariant::Subtle` + [`FluentIcon::MoreHorizontal`]）。
    ///
    /// - 点击该按钮将通过路由器精确命中 `trigger_key`（`AppEvent::Click { node, .. } if node == trigger_key`）；
    /// - 当 `tooltip_or_label` 非空时自动声明按钮的无障碍名称语义（`Role::Button`）。
    pub fn overflow_menu_trigger(&mut self, trigger_key: u64, tooltip_or_label: &str) -> NodeId {
        let btn = ButtonDesc::label("")
            .variant(ButtonVariant::Subtle)
            .size(ButtonSize::Sm)
            .shell_icon(FluentIcon::MoreHorizontal);

        let mut layout = RawNodeDesc::container();
        layout.width = Dim::px(OVERFLOW_TRIGGER_SIZE);
        layout.height = Dim::px(OVERFLOW_TRIGGER_SIZE);
        layout.flex_shrink = 0.0;

        if !tooltip_or_label.is_empty() {
            self.declare_semantics(
                trigger_key,
                SemanticIntent::new(Role::Button, tooltip_or_label),
            );
        }

        self.add_with_layout(trigger_key, layout, btn)
    }

    /// 在根浮层容器绘制锚定于 `anchor_rect` 的标准 Win11 溢出菜单弹出层。
    ///
    /// - `items` 为空时直接返回 `None`；
    /// - 复用 [`unbound_widgets::overlay::place_anchored_popup`]（首选 [`Placement::BottomEnd`]）
    ///   进行视口边界自动翻转与钳制，保证靠近右侧或底边时不溢出视口；
    /// - 弹出层挂载至根节点的 Portal 浮层（`z_index = 1260` + `portal_root()`），
    ///   每个可交互菜单项按索引确定性绑定 [`overflow_menu_item_key`]，点击即可精确命中。
    pub fn overflow_menu_popup(
        &mut self,
        trigger_key: u64,
        anchor_rect: Rect,
        viewport: Vec2,
        items: &[MenuItem],
    ) -> Option<NodeId> {
        if items.is_empty() {
            return None;
        }

        let mut est_width = OVERFLOW_POPUP_MIN_WIDTH;
        for item in items {
            if item.separator {
                continue;
            }
            let label_w: f32 = item
                .label
                .chars()
                .map(|c| if c.is_ascii() { 8.0 } else { 14.5 })
                .sum();
            let shortcut_w: f32 = if let Some(spec) = item.effective_shortcut_spec() {
                let layout = ShortcutHintDesc::from_spec(Rect::ZERO, spec)
                    .with_size(KbdSize::Xs)
                    .compute_layout(None);
                16.0 + layout.bounds.width()
            } else if !item.shortcut.is_empty() {
                16.0 + item
                    .shortcut
                    .chars()
                    .map(|c| if c.is_ascii() { 7.5 } else { 13.0 })
                    .sum::<f32>()
            } else {
                0.0
            };
            let row_w = label_w + shortcut_w + 36.0;
            if row_w > est_width {
                est_width = row_w;
            }
        }
        let popup_width = est_width.clamp(OVERFLOW_POPUP_MIN_WIDTH, OVERFLOW_POPUP_MAX_WIDTH);

        let items_height: f32 = items
            .iter()
            .map(|item| {
                if item.separator {
                    OVERFLOW_SEPARATOR_HEIGHT
                } else {
                    MENU_ITEM_HEIGHT
                }
            })
            .sum();
        let popup_height = items_height + OVERFLOW_POPUP_PAD_Y * 2.0;

        let vp = if viewport.x > 0.0 && viewport.y > 0.0 {
            viewport
        } else {
            self.ctx.viewport
        };
        let full_viewport = Rect::new(0.0, 0.0, vp.x.max(0.0), vp.y.max(0.0));
        let safe_viewport = if full_viewport.width() > OVERFLOW_POPUP_VIEWPORT_MARGIN * 2.0
            && full_viewport.height() > OVERFLOW_POPUP_VIEWPORT_MARGIN * 2.0
        {
            full_viewport.inflate(-OVERFLOW_POPUP_VIEWPORT_MARGIN)
        } else {
            full_viewport
        };

        let placed: PlacedPopup = place_anchored_popup(
            anchor_rect,
            Vec2::new(popup_width, popup_height),
            safe_viewport,
            Placement::BottomEnd,
        );
        let rect = placed.rect;

        let popup_key = overflow_menu_popup_key(trigger_key);
        let mut popup_desc = RawNodeDesc::container()
            .column()
            .absolute()
            .bounds(rect.origin.x, rect.origin.y, rect.width(), rect.height())
            .z_index(OVERFLOW_POPUP_Z)
            .portal_root()
            .padding(Edges::ltrb(
                0.0,
                OVERFLOW_POPUP_PAD_Y,
                0.0,
                OVERFLOW_POPUP_PAD_Y,
            ))
            .gap(0.0)
            .radius(MENU_RADIUS)
            .fill_token(u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
            .border(u32::from(unbound_theme::Token::OUTLINE.raw()), 1.0);
        popup_desc.shadow_blur = MENU_SHADOW;

        let parent_saved = core::mem::replace(&mut self.parent, self.world.root());
        let popup_node = self.container(popup_key, popup_desc, |popup| {
            for (idx, item) in items.iter().enumerate() {
                if item.separator {
                    let sep_row_key = mix_key(popup_key, 0x5e9a_0000u64 ^ (idx as u64));
                    let mut sep_row = RawNodeDesc::container()
                        .column()
                        .justify(Justify::Center)
                        .width(Dim::percent(100.0))
                        .height(Dim::px(OVERFLOW_SEPARATOR_HEIGHT))
                        .padding(Edges::ltrb(8.0, 4.0, 8.0, 4.0));
                    sep_row.flex_shrink = 0.0;
                    popup.container(sep_row_key, sep_row, |row| {
                        row.divider(mix_key(sep_row_key, 0xd171de), DividerDesc::rule());
                    });
                    continue;
                }

                let item_key = overflow_menu_item_key(trigger_key, idx);

                if item.disabled {
                    popup.declare_semantics(
                        item_key,
                        SemanticIntent::new(Role::MenuItem, item.label.clone()).with_disabled(true),
                    );
                    let mut row_desc = RawNodeDesc::container()
                        .column()
                        .justify(Justify::Center)
                        .width(Dim::percent(100.0))
                        .height(Dim::px(MENU_ITEM_HEIGHT))
                        .padding(Edges::ltrb(
                            12.0 + OVERFLOW_ITEM_INSET_X,
                            0.0,
                            12.0 + OVERFLOW_ITEM_INSET_X,
                            0.0,
                        ));
                    row_desc.flex_shrink = 0.0;
                    popup.container(item_key, row_desc, |row| {
                        row.text_muted(
                            mix_key(item_key, 0x1),
                            item.label.clone(),
                            unbound_theme::typography::font_size::BODY,
                        );
                    });
                    continue;
                }

                let is_selected = item.selected || item.checked == Some(true);
                let tokens = if is_selected {
                    ButtonTokens {
                        fill: unbound_theme::Token::HOVER,
                        fill_hover: unbound_theme::Token::HOVER,
                        fill_pressed: unbound_theme::Token::PRESSED,
                        fill_disabled: unbound_theme::Token::NONE,
                        border: unbound_theme::Token::NONE,
                        label: unbound_theme::Token::TEXT_PRIMARY,
                        label_disabled: unbound_theme::Token::ON_DISABLED,
                        focus_ring: unbound_theme::Token::NONE,
                    }
                } else {
                    ButtonTokens {
                        fill: unbound_theme::Token::NONE,
                        fill_hover: unbound_theme::Token::CONTROL_HOVER,
                        fill_pressed: unbound_theme::Token::SURFACE_SUNKEN,
                        fill_disabled: unbound_theme::Token::NONE,
                        border: unbound_theme::Token::NONE,
                        label: unbound_theme::Token::TEXT_PRIMARY,
                        label_disabled: unbound_theme::Token::ON_DISABLED,
                        focus_ring: unbound_theme::Token::NONE,
                    }
                };

                let mut btn = ButtonDesc::label(item.label.clone())
                    .variant(ButtonVariant::Subtle)
                    .left_align()
                    .selected(is_selected)
                    .with_font_size(unbound_theme::typography::font_size::BODY)
                    .with_label_inset(12.0)
                    .with_tokens(tokens);
                btn.radius = 4.0;
                btn.shadow = 0.0;

                popup.declare_semantics(
                    item_key,
                    SemanticIntent::new(Role::MenuItem, item.label.clone())
                        .with_selected(is_selected),
                );

                let mut row_desc = RawNodeDesc::container().column();
                row_desc.width = Dim::percent(100.0);
                row_desc.height = Dim::px(MENU_ITEM_HEIGHT);
                row_desc.padding = Edges::ltrb(
                    OVERFLOW_ITEM_INSET_X,
                    OVERFLOW_ITEM_INSET_Y,
                    OVERFLOW_ITEM_INSET_X,
                    OVERFLOW_ITEM_INSET_Y,
                );
                row_desc.flex_shrink = 0.0;
                let item_box_key = mix_key(popup_key, (idx as u64) + 1);
                let shortcut_spec = item.effective_shortcut_spec();
                popup.container(item_box_key, row_desc, |row| {
                    let mut item_layout = RawNodeDesc::container();
                    item_layout.width = Dim::percent(100.0);
                    item_layout.height = Dim::px(MENU_ITEM_HEIGHT - 2.0 * OVERFLOW_ITEM_INSET_Y);
                    row.add_with_layout(item_key, item_layout, btn);
                    if let Some(spec) = shortcut_spec {
                        let content_span =
                            (popup_width - 2.0 * OVERFLOW_ITEM_INSET_X - 24.0).max(0.0);
                        let hint_avail =
                            (content_span - MENU_MIN_LABEL_WIDTH - MENU_LABEL_SHORTCUT_GAP)
                                .max(0.0);
                        let hint_desc = ShortcutHintDesc::from_spec(Rect::ZERO, spec)
                            .with_size(KbdSize::Xs)
                            .with_variant(KbdVariant::Subtle)
                            .with_overflow_policy(OverflowPolicy::Hide)
                            .with_available_width(Some(hint_avail))
                            .with_z(
                                u16::try_from(OVERFLOW_POPUP_Z.saturating_add(2).max(0))
                                    .unwrap_or(u16::MAX),
                            );
                        let hint_layout = hint_desc.compute_layout(None);
                        if !hint_layout.is_hidden() {
                            let hint_w = hint_layout.bounds.width();
                            let hint_h = KbdSize::Xs.height();
                            let hint_x =
                                (popup_width - OVERFLOW_ITEM_INSET_X - 12.0 - hint_w).max(0.0);
                            let hint_y = (MENU_ITEM_HEIGHT - hint_h) * 0.5;
                            let hint_node_layout = RawNodeDesc::container()
                                .absolute()
                                .bounds(hint_x, hint_y, hint_w, hint_h);
                            row.add_with_layout(
                                mix_key(item_key, 0x5c07),
                                hint_node_layout,
                                OverflowShortcutHintWidget(hint_desc),
                            );
                        }
                    }
                });
            }
        });
        self.parent = parent_saved;

        Some(popup_node)
    }
}

/// 溢出菜单行尾快捷键提示声明式适配器（委托至 [`emit_shortcut_hint`]，无热区穿透点击）。
#[derive(Clone, Debug)]
struct OverflowShortcutHintWidget(ShortcutHintDesc);

impl UiWidget for OverflowShortcutHintWidget {
    type State = ();

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.compute_layout(Some(text_ctx)).bounds.size
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        desc.available_width = Some(rect.width().max(0.0));
        emit_shortcut_hint(node, &desc, control, Some(text_ctx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_widgets::SelectDesc;

    #[test]
    fn settings_expander_compact_applies_compact_padding_bg_and_regular_row_weight() {
        const EXPANDER_KEY: u64 = 0x9010_0001;
        const ROW_KEY: u64 = 0x9010_0002;
        const CUSTOM_KEY: u64 = 0x9010_0003;

        struct CompactExpanderApp;
        impl Application for CompactExpanderApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander_compact(
                    EXPANDER_KEY,
                    Some(FluentIcon::Settings),
                    "紧凑分组",
                    "",
                    true,
                    |card| {
                        card.settings_row(ROW_KEY, "紧凑开关项", "", |r, _| {
                            r.text_muted(0x9010_0010, "开", 12.0);
                        });
                        card.custom_row(CUSTOM_KEY, |r| {
                            r.text_primary(0x9010_0011, "自定义行", 13.0, 400);
                        });
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(CompactExpanderApp, Vec2::new(380.0, 400.0));
        let _ = rt.frame(0.0);

        let header_id = rt
            .world
            .find_key(EXPANDER_KEY)
            .expect("紧凑分组头部节点应已挂载");
        let header = rt.world.get(header_id).expect("紧凑分组头部数据应存在");
        assert_eq!(header.desc.min_height, Dim::px(40.0));
        assert_eq!(header.desc.padding.left, 14.0);
        assert_eq!(header.desc.padding.right, 14.0);

        let body_clip_id = rt
            .world
            .find_key(mix_key(EXPANDER_KEY, 0xe49a_c119))
            .expect("展开体裁剪容器应已挂载");
        let body_clip = rt
            .world
            .get(body_clip_id)
            .expect("展开体裁剪容器数据应存在");
        assert_eq!(
            body_clip.desc.fill,
            u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw())
        );

        let row_id = rt.world.find_key(ROW_KEY).expect("紧凑设置行容器应已挂载");
        let row = rt.world.get(row_id).expect("紧凑设置行数据应存在");
        assert_eq!(row.desc.padding.left, 16.0);
        assert_eq!(row.desc.padding.right, 16.0);
        assert_eq!(row.desc.padding.top, 10.0);

        let custom_id = rt
            .world
            .find_key(CUSTOM_KEY)
            .expect("紧凑自定义行容器应已挂载");
        let custom = rt.world.get(custom_id).expect("紧凑自定义行数据应存在");
        assert_eq!(custom.desc.padding.left, 16.0);
        assert_eq!(custom.desc.padding.right, 16.0);
        assert_eq!(custom.desc.padding.top, 10.0);
        assert_eq!(custom.desc.gap_row, 6.0);
    }

    #[test]
    fn select_action_with_layout_respects_custom_min_width() {
        const SELECT_KEY: u64 = 0x9010_0020;

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Pick(usize);

        struct SelectLayoutApp;
        impl Application for SelectLayoutApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut layout = RawNodeDesc::container();
                layout.min_width = Dim::px(136.0);
                let mut desc = SelectDesc::new(Rect::ZERO, vec!["横向".into(), "纵向".into()]);
                desc.initial_selection = Some(0);
                ui.select_action_with_layout(SELECT_KEY, layout, desc, Pick);
            }
        }

        let mut rt = AppRuntime::new(SelectLayoutApp, Vec2::new(380.0, 200.0));
        let _ = rt.frame(0.0);

        let node_id = rt
            .world
            .find_key(SELECT_KEY)
            .expect("带自定义布局的下拉选择节点应已挂载");
        let node = rt.world.get(node_id).expect("下拉选择节点数据应存在");
        assert_eq!(node.desc.min_width, Dim::px(136.0));
    }

    #[test]
    fn settings_expander_header_select_click_does_not_toggle_expander() {
        const EXPANDER_KEY: u64 = 0x9010_0030;
        const SELECT_KEY: u64 = 0x9010_0031;

        struct ExpanderHeaderSelectApp;
        impl Application for ExpanderHeaderSelectApp {
            type State = bool;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                false
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event
                    && node == EXPANDER_KEY
                {
                    *state = !*state;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, expanded: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander_with_header_control(
                    EXPANDER_KEY,
                    None,
                    "Appearance",
                    "Accent mode",
                    *expanded,
                    |ctrl| {
                        let mut desc =
                            SelectDesc::new(Rect::ZERO, vec!["Auto".into(), "Manual".into()]);
                        desc.initial_selection = Some(0);
                        ctrl.select(SELECT_KEY, desc);
                    },
                    |_| {},
                );
            }
        }

        let mut rt = AppRuntime::new(ExpanderHeaderSelectApp, Vec2::new(640.0, 320.0));
        let _ = rt.frame(0.0);

        let select_rect = rt
            .widget_rect(SELECT_KEY)
            .expect("header Select should have layout rect");
        let center = select_rect.center();
        let _ = rt.pointer_down(center, crate::PointerButton::Left);
        let _ = rt.pointer_up(center, crate::PointerButton::Left);

        assert!(
            !*rt.state(),
            "clicking Select inside settings_expander_with_header_control must not bubble and toggle the expander"
        );
        assert!(
            rt.context().select_is_open(SELECT_KEY),
            "clicking Select trigger should still open its popup"
        );
    }

    #[test]
    fn settings_expander_header_bubbles_hover_from_child_and_blocks_when_popup_covers() {
        const EXPANDER_KEY: u64 = 0x9010_0040;
        const SELECT_KEY: u64 = 0x9010_0041;
        const MODAL_OVERLAY_KEY: u64 = 0x9010_0042;

        struct AncestorHoverExpanderApp;
        impl Application for AncestorHoverExpanderApp {
            type State = bool; // show_modal
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                false
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, show_modal: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander_with_header_control(
                    EXPANDER_KEY,
                    None,
                    "Appearance",
                    "Accent mode",
                    false,
                    |ctrl| {
                        let mut desc =
                            SelectDesc::new(Rect::ZERO, vec!["Auto".into(), "Manual".into()]);
                        desc.initial_selection = Some(0);
                        ctrl.select(SELECT_KEY, desc);
                    },
                    |_| {},
                );
                if *show_modal {
                    let modal_desc = RawNodeDesc::container()
                        .absolute()
                        .inset(unbound_abi::Edges::all(0.0))
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0))
                        .z_index(i32::from(unbound_abi::ZBand::MODAL_BASE))
                        .fill_token(u32::from(unbound_theme::Token::SCRIM.raw()))
                        .flags(NodeFlags::PORTAL_ROOT | NodeFlags::INTERACTIVE);
                    ui.container(MODAL_OVERLAY_KEY, modal_desc, |_| {});
                }
            }
        }

        let mut rt = AppRuntime::new(AncestorHoverExpanderApp, Vec2::new(640.0, 320.0));
        let _ = rt.frame(0.0);

        let select_rect = rt
            .widget_rect(SELECT_KEY)
            .expect("header Select should have layout rect");
        let center = select_rect.center();

        // 1. 悬停在折叠卡头内部 Select 控件上：Select 为顶层 hovered，折叠卡头进入 hovered_ancestors。
        let _ = rt.pointer_move(center);
        let _ = rt.frame(0.016);
        assert_eq!(rt.context().hovered, Some(SELECT_KEY));
        assert!(
            rt.context().is_hovered(EXPANDER_KEY),
            "expander header must remain hovered when pointer is over its inline child control"
        );

        // 2. 当模态浮层覆盖在卡片上方时，祖先悬停绝不穿透误亮底层折叠卡头。
        *rt.state_mut() = true;
        rt.invalidate();
        let _ = rt.frame(0.032);
        let _ = rt.pointer_move(center);
        let _ = rt.frame(0.048);
        assert_eq!(rt.context().hovered, Some(MODAL_OVERLAY_KEY));
        assert!(
            !rt.context().is_hovered(EXPANDER_KEY),
            "modal overlay must block ancestor hover propagation to underlying expander header"
        );
    }
}
