//! Win11 规范设置卡片（Settings Card）与设置行排版构建器。
//!
//! 提供符合 Windows 11 设计语言的自包含设置卡片，内置：
//! 1. 恒定 57px 文本左内边距（无图标）或 16px 图标槽 + 22px 间距（带图标）；
//! 2. 连续添加多行时自动插入 1px 细线分隔线（`DividerDesc::settings_card_rule()`），
//!    彻底消除调用方手工计算键值或追加分隔线的样板代码；
//! 3. 下拉选择框弹出浮层（ComboBox Popup Overlay）与行尾溢出菜单（Overflow Menu）的确定性键派生及组合基元。

use crate::ScrollViewConfig;
pub use crate::settings_archetypes::{
    SettingsExpandableListItem, SettingsHeroHeader, SettingsListItemCard, SettingsListToolbar,
    SettingsUpdateHero, format_settings_metadata,
};
use accesskit::{Live, Role};
use unbound_a11y::SemanticIntent;
use unbound_abi::{Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_icons::FluentIcon;
use unbound_input::commands::builtin_contexts;
use unbound_input::{FocusCause, FocusScope, KeyDisplayDialect, PointerButton, ScopeId};
use unbound_math::{Rect, Vec2};
use unbound_theme::OverlayElevationTier;
pub use unbound_theme::SectionDensity;
use unbound_widgets::divider::DividerDesc;
use unbound_widgets::kbd::{KbdSize, KbdVariant};
use unbound_widgets::menu::{
    MENU_ITEM_HEIGHT, MENU_RADIUS, MenuItem, arbitrate_row_shortcut_aligned,
    measure_shortcut_column_width,
};
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::overlay::{PlacedPopup, Placement, place_adaptive_popup};
use unbound_widgets::shortcut_hint::{ShortcutHintDesc, emit_shortcut_hint};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonTokens, ButtonVariant, ControlState, REORDER_HANDLE_INSET_X,
    REORDER_HANDLE_SLOT_HEIGHT, REORDER_HANDLE_SLOT_WIDTH, ReorderDirection, ReorderGhostBarWidget,
    ReorderHandleSlotWidget, ReorderInsertionLineWidget, ReorderOutcome, ReorderableListController,
    ShellIconDesc, SurfaceChrome, TextCtx, UiWidget, WidgetOutput, reorder_command_intent_key,
    reorder_ghost_overlay_key, reorder_grab_cancel_key, reorder_grab_toggle_key,
    reorder_handle_key, reorder_insertion_line_key, reorder_item_scope_key,
    reorder_item_wrapper_key, reorder_live_region_key,
};
pub use unbound_widgets::{SettingsCardIconPolicy, SettingsIconSlot, SettingsIconSlotWidget};

use crate::{AppContext, AppEvent, AppKey, KeyDiscriminator, ViewBuilder, mix_key};
use unbound_world::NodeId;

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

/// `ViewBuilder::settings_expander` 展开/收起过渡时长（秒，对齐 Win11 180ms 规范）。
const SETTINGS_EXPANDER_ANIM_DURATION_S: f32 = 0.18;
/// 设置卡片与可折叠分组触发窄宽垂直堆叠回流的可用宽度阈值（逻辑像素）。
pub(crate) const SETTINGS_CARD_COMPACT_THRESHOLD: f32 = 440.0;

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
pub struct SettingsExpanderAnimState {
    /// 目标展开状态。
    pub target_expanded: bool,
    /// 线性归一化进度 `[0.0, 1.0]`。
    pub linear_progress: f32,
    /// 缓动后的视觉展开进度 `[0.0, 1.0]`。
    pub progress: f32,
    /// 最近一帧测得的内容区自然高度（用于平滑裁切过渡）。
    pub measured_body_height: f32,
    /// 本帧是否恰好收敛至终态（供外层 `LayoutTransitionScope` 在最终落位帧同步 0ms 对齐基线，
    /// 避免展开/折叠尾帧触发多余 FLIP 补间；读取后立即复位）。
    just_settled: bool,
}

impl SettingsExpanderAnimState {
    #[must_use]
    pub fn new(expanded: bool) -> Self {
        let initial = if expanded { 1.0 } else { 0.0 };
        Self {
            target_expanded: expanded,
            linear_progress: initial,
            progress: initial,
            measured_body_height: 0.0,
            just_settled: false,
        }
    }

    /// 返回当前是否处于展开或折叠过渡中。
    #[must_use]
    pub fn is_transitioning(&self) -> bool {
        let target = if self.target_expanded {
            1.0_f32
        } else {
            0.0_f32
        };
        (self.progress - target).abs() > 1e-4
    }

    /// 按帧步长与全局 [`unbound_anim::MotionPolicy`] 推进展开/收起进度；返回视觉进度是否变化。
    pub fn step(&mut self, dt: f32, policy: unbound_anim::MotionPolicy) -> bool {
        let target = if self.target_expanded {
            1.0_f32
        } else {
            0.0_f32
        };
        let prev = self.progress;
        let was_transitioning = (prev - target).abs() > 1e-4;
        if policy.should_snap_for(unbound_anim::MotionCategory::Movement, false) {
            self.linear_progress = target;
            self.progress = target;
            if was_transitioning {
                self.just_settled = true;
            }
            return (self.progress - prev).abs() > 1e-4;
        }
        let delta = policy.effective_dt_for(unbound_anim::MotionCategory::Movement, dt)
            / SETTINGS_EXPANDER_ANIM_DURATION_S;
        if self.linear_progress < target {
            self.linear_progress = (self.linear_progress + delta).min(target);
        } else if self.linear_progress > target {
            self.linear_progress = (self.linear_progress - delta).max(target);
        }
        let t = self.linear_progress.clamp(0.0, 1.0);
        // 平滑 Hermite 缓动，展开与收起双向自然柔和。
        self.progress = t * t * (3.0 - 2.0 * t);
        if was_transitioning && !self.is_transitioning() {
            self.just_settled = true;
        }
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
/// 设置行/卡片内部槽位回调类型别名，避免动态分发闭包参数触发 `clippy::type_complexity`。
type SettingsSlotCallback<'a> = &'a mut dyn FnMut(&mut ViewBuilder<'_>, u64);

pub struct SettingsCard<'a, 'b> {
    pub view: &'b mut ViewBuilder<'a>,
    pub card_key: u64,
    pub row_count: usize,
    /// 当前设置卡片的行排版密度模式。
    pub density: SettingsCardDensity,
    /// 是否处于 `SettingsExpander` 展开体内部（为 `true` 时统一采用 `59px` 左缩进、`45px` 右基准线与 `50px` 子行最小高）。
    pub in_expander: bool,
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
            in_expander: false,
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
            in_expander: false,
        }
    }

    /// 创建 `SettingsExpander` 展开体内部的标准密度子行构建器（`59px` 左缩进、`45px` 右基准线、`50px` 最小高）。
    #[must_use]
    pub fn new_in_expander(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Standard,
            in_expander: true,
        }
    }

    /// 创建 `SettingsExpander` 展开体内部的紧凑密度子行构建器。
    #[must_use]
    pub fn new_compact_in_expander(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Compact,
            in_expander: true,
        }
    }

    /// 解析当前卡片在 `Standard` 密度宽屏（`>= 440px`）下的右侧内边距。
    ///
    /// 普通设置卡片保持 `17px`（`SETTINGS_TRAILING_INSET`），仅 `SettingsExpander` 展开体子行保持
    /// `45px`（`SETTINGS_TRAILING_EXPANDER_INSET`）以与折叠箭头区域对齐。
    fn resolved_standard_trailing_inset(&self) -> f32 {
        if self.in_expander {
            unbound_theme::typography::geometry::SETTINGS_TRAILING_EXPANDER_INSET
        } else {
            unbound_theme::typography::geometry::SETTINGS_TRAILING_INSET
        }
    }

    /// 发射单条 1px 水平分隔线（常规多行设置卡与折叠展开体统一使用 `SETTINGS_CARD_DIVIDER` + `Line` + `NO_AA`）。
    fn emit_row_divider(&mut self, div_key: u64) -> NodeId {
        self.view
            .divider(div_key, DividerDesc::settings_card_rule())
    }

    /// 若此前已添加过行，则自动插入一条 1px 分隔线并递增计数。
    pub fn auto_divider(&mut self, next_key: u64) {
        if self.row_count > 0 {
            let div_key = mix_key(next_key, 0xd171de);
            let _ = self.emit_row_divider(div_key);
        }
        self.row_count += 1;
    }

    /// 手动追加一条 1px 分隔线。
    pub fn divider(&mut self) -> NodeId {
        let div_key = mix_key(self.card_key, 0xd17100 | (self.row_count as u64));
        self.row_count += 1;
        self.emit_row_divider(div_key)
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

    /// 内部通用显式无图标设置行渲染（非泛型类型擦除实现，避免窄宽双分支导致单态化膨胀）。
    fn build_settings_row_dyn(
        &mut self,
        raw_key: u64,
        title: String,
        subtitle: String,
        highlighted: bool,
        min_height_override: Option<f32>,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        self.auto_divider(raw_key);
        let narrow = self.is_narrow();

        let (base_left_inset, pad_y, pad_right) = match self.density {
            SettingsCardDensity::Standard => {
                let trailing_inset = self.resolved_standard_trailing_inset();
                if self.in_expander {
                    (geo::SETTINGS_ROW_TEXT_INSET, 10.0, trailing_inset)
                } else {
                    (geo::SETTINGS_ICONLESS_TEXT_INSET, 12.0, trailing_inset)
                }
            }
            SettingsCardDensity::Compact => (16.0, 10.0, 16.0),
        };
        let left_inset = if narrow { 16.0 } else { base_left_inset };
        let right_inset = if narrow { 16.0 } else { pad_right };
        let title_weight = unbound_theme::typography::weight::REGULAR;
        let min_h = min_height_override.unwrap_or(match self.density {
            SettingsCardDensity::Standard => {
                if self.in_expander {
                    geo::SETTINGS_EXPANDER_ITEM_HEIGHT
                } else {
                    geo::SETTINGS_CARD_MIN_HEIGHT
                }
            }
            SettingsCardDensity::Compact => 44.0,
        });
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(
                left_inset,
                pad_y,
                right_inset,
                pad_y,
            ))
            .gap(if narrow { 8.0 } else { 2.0 })
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if highlighted {
            row_desc = row_desc
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.min_height = Dim::px(min_h);
        row_desc.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            if narrow {
                text_col_stacked_clipped(row, mix_key(raw_key, 0x5E77_0002), 2.0, |left| {
                    emit_wrapped_row_labels(
                        left,
                        mix_key(raw_key, 0x5E77_0003),
                        mix_key(raw_key, 0x5E77_0004),
                        title,
                        subtitle,
                        title_weight,
                    );
                });
                row.row_start(mix_key(raw_key, 0x5E77_0005), 8.0, |right| {
                    right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                });
            } else {
                row.row_space_between_safe(mix_key(raw_key, 0x5E77_0001), 12.0, |r| {
                    text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0002), 2.0, |left| {
                        emit_wrapped_row_labels(
                            left,
                            mix_key(raw_key, 0x5E77_0003),
                            mix_key(raw_key, 0x5E77_0004),
                            title,
                            subtitle,
                            title_weight,
                        );
                    });
                    r.row_center(mix_key(raw_key, 0x5E77_0005), 8.0, |right| {
                        right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                    });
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
            None,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    /// 内部通用显式图标槽位设置行渲染（支持 `Standard` / `StatusBadge` / `ExplicitlyIconless`）。
    #[expect(clippy::too_many_arguments)]
    fn build_settings_row_with_icon_slot_dyn(
        &mut self,
        raw_key: u64,
        icon_slot: SettingsIconSlot,
        title: String,
        subtitle: String,
        highlighted: bool,
        min_height_override: Option<f32>,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row_with_icon_or_handle_dyn(
            raw_key,
            icon_slot,
            None,
            title,
            subtitle,
            highlighted,
            min_height_override,
            control,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn build_settings_row_with_icon_or_handle_dyn(
        &mut self,
        raw_key: u64,
        icon_slot: SettingsIconSlot,
        handle_slot: Option<(u64, ReorderHandleSlotWidget)>,
        title: String,
        subtitle: String,
        highlighted: bool,
        min_height_override: Option<f32>,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        if handle_slot.is_none() && !icon_slot.has_icon() {
            return self.build_settings_row_dyn(
                raw_key,
                title,
                subtitle,
                highlighted,
                min_height_override,
                control,
            );
        }

        use unbound_theme::typography::geometry as geo;

        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let (pad_y, pad_right) = match self.density {
            SettingsCardDensity::Standard => (
                if self.in_expander { 10.0 } else { 12.0 },
                self.resolved_standard_trailing_inset(),
            ),
            SettingsCardDensity::Compact => (10.0, 16.0),
        };
        let right_inset = if narrow { 16.0 } else { pad_right };
        let title_weight = unbound_theme::typography::weight::REGULAR;

        let min_h = min_height_override.unwrap_or(match self.density {
            SettingsCardDensity::Standard => {
                if self.in_expander {
                    geo::SETTINGS_EXPANDER_ITEM_HEIGHT
                } else {
                    geo::SETTINGS_CARD_MIN_HEIGHT
                }
            }
            SettingsCardDensity::Compact => 44.0,
        });
        let left_pad = if self.in_expander && !narrow {
            geo::SETTINGS_ROW_TEXT_INSET
        } else {
            geo::SETTINGS_ROW_ICON_INSET
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(
                left_pad,
                pad_y,
                right_inset,
                pad_y,
            ))
            .gap(if narrow { 8.0 } else { 2.0 })
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if highlighted {
            row_desc = row_desc
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.min_height = Dim::px(min_h);
        row_desc.flex_shrink = 0.0;

        let mut icon_layout = RawNodeDesc::container();
        icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
        icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
        icon_layout.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            if narrow {
                row.row_start(
                    mix_key(raw_key, 0x5E77_0001),
                    geo::SETTINGS_ROW_ICON_GAP,
                    |r| {
                        if let Some((hkey, hwidget)) = handle_slot {
                            let hlayout = icon_layout.stop_pointer_bubble();
                            r.add_with_layout(hkey, hlayout, hwidget);
                        } else {
                            r.add_with_layout(
                                mix_key(raw_key, 0x5E77_0002),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                        }
                        text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0003), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x5E77_0004),
                                mix_key(raw_key, 0x5E77_0005),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                    },
                );
                row.row_start(mix_key(raw_key, 0x5E77_0006), 8.0, |right| {
                    right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                });
            } else {
                row.row_start(
                    mix_key(raw_key, 0x5E77_0001),
                    geo::SETTINGS_ROW_ICON_GAP,
                    |r| {
                        if let Some((hkey, hwidget)) = handle_slot {
                            let hlayout = icon_layout.stop_pointer_bubble();
                            r.add_with_layout(hkey, hlayout, hwidget);
                        } else {
                            r.add_with_layout(
                                mix_key(raw_key, 0x5E77_0002),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                        }
                        text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0003), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x5E77_0004),
                                mix_key(raw_key, 0x5E77_0005),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(raw_key, 0x5E77_0006), 8.0, |right| {
                            right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                        });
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
        self.build_settings_row_with_icon_slot_dyn(
            key.into_u64(),
            SettingsIconSlot::fluent(icon),
            title.into(),
            subtitle.into(),
            highlighted,
            None,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    /// 声明遵循显式图标槽位策略（[`SettingsIconSlot`] / [`SettingsCardIconPolicy`]）的设置行。
    ///
    /// - [`SettingsIconSlot::Standard`] / [`SettingsIconSlot::StatusBadge`]：`dx = 17px` 图标槽（`24×20px`）+ `18px` 间距 → 正文 `59px`；
    /// - [`SettingsIconSlot::ExplicitlyIconless`]：独立卡片正文左对齐 `17px`，展开体子行统一 `59px`。
    pub fn row_with_icon_slot(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut control = Some(control);
        self.build_settings_row_with_icon_slot_dyn(
            key.into_u64(),
            icon_slot,
            title.into(),
            subtitle.into(),
            false,
            None,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    /// [`Self::row_with_icon_slot`] 的语义别名（显式图标策略）。
    pub fn row_with_icon_policy(
        &mut self,
        key: impl KeyDiscriminator,
        policy: SettingsCardIconPolicy,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.row_with_icon_slot(key, policy, title, subtitle, control)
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
    ///
    /// 在标准密度 `SettingsExpander` 展开体内自动应用 `59px` 左缩进与 `45px` 右双基线内边距；
    /// 独立卡片与紧凑密度下保持 `17px` / `16px` 标准内边距。
    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.custom_row_highlighted(key, false, build)
    }

    /// 声明带可选搜索命中高亮边框的自定义卡片行容器。
    pub fn custom_row_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        highlighted: bool,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let raw_key = key.into_u64();
        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let (pad_left, pad_y, pad_right, gap) = match self.density {
            SettingsCardDensity::Standard => {
                let left = if self.in_expander && !narrow {
                    geo::SETTINGS_ROW_TEXT_INSET
                } else {
                    geo::SETTINGS_ICONLESS_TEXT_INSET
                };
                let right = if narrow {
                    16.0
                } else {
                    self.resolved_standard_trailing_inset()
                };
                (left, 12.0, right, 0.0)
            }
            SettingsCardDensity::Compact => (16.0, 10.0, 16.0, 6.0),
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(pad_left, pad_y, pad_right, pad_y))
            .gap(gap);
        if highlighted {
            row_desc = row_desc
                .radius(unbound_theme::CornerRole::Card.base_radius())
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.flex_shrink = 0.0;
        self.view.container(raw_key, row_desc, |row| {
            row.with_settings_trailing_slot(false, build);
        })
    }

    /// 内部通用双行全宽设置行渲染（上行图标 + 标题/副标题 + 可选右侧操作槽，下行全宽内容槽）。
    ///
    /// 下行全宽内容槽左缩进严格遵循 ADR-0079 `SettingsIconSlot` 规范：
    /// 有图标时对齐标题起始线 `59px`（`SETTINGS_ROW_TEXT_INSET`），无图标时对齐 `17px`（`SETTINGS_ICONLESS_TEXT_INSET`）。
    #[expect(clippy::too_many_arguments)]
    fn build_full_width_row_with_icon_slot_dyn(
        &mut self,
        raw_key: u64,
        icon_slot: SettingsIconSlot,
        title: String,
        subtitle: String,
        highlighted: bool,
        header_action: Option<SettingsSlotCallback<'_>>,
        content: SettingsSlotCallback<'_>,
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let has_icon = icon_slot.has_icon();
        let (pad_y, pad_right) = match self.density {
            SettingsCardDensity::Standard => (
                if self.in_expander { 10.0 } else { 12.0 },
                self.resolved_standard_trailing_inset(),
            ),
            SettingsCardDensity::Compact => (10.0, 16.0),
        };
        let right_inset = if narrow { 16.0 } else { pad_right };
        let header_left_inset = match self.density {
            SettingsCardDensity::Standard => {
                if self.in_expander && !narrow {
                    geo::SETTINGS_ROW_TEXT_INSET
                } else if narrow {
                    16.0
                } else if has_icon {
                    geo::SETTINGS_ROW_ICON_INSET
                } else {
                    geo::SETTINGS_ICONLESS_TEXT_INSET
                }
            }
            SettingsCardDensity::Compact => 16.0,
        };
        let content_left_inset = match self.density {
            SettingsCardDensity::Standard => {
                if narrow {
                    16.0
                } else if self.in_expander || has_icon {
                    geo::SETTINGS_ROW_TEXT_INSET
                } else {
                    geo::SETTINGS_ICONLESS_TEXT_INSET
                }
            }
            SettingsCardDensity::Compact => 16.0,
        };
        let title_weight = unbound_theme::typography::weight::REGULAR;

        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(0.0, pad_y, 0.0, pad_y))
            .gap(10.0)
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if highlighted {
            row_desc = row_desc
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.flex_shrink = 0.0;

        let mut icon_layout = RawNodeDesc::container();
        icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
        icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
        icon_layout.flex_shrink = 0.0;

        let mut header_wrap_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(
                header_left_inset,
                0.0,
                right_inset,
                0.0,
            ))
            .gap(8.0);
        header_wrap_desc.min_width = Dim::px(0.0);
        header_wrap_desc.flex_shrink = 0.0;

        let mut content_slot_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(
                content_left_inset,
                0.0,
                right_inset,
                0.0,
            ))
            .gap(6.0);
        content_slot_desc.min_width = Dim::px(0.0);
        content_slot_desc.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            row.container(mix_key(raw_key, 0x5E77_0001), header_wrap_desc, |hdr| {
                let (inline_action, deferred_action) = if narrow {
                    (None, header_action)
                } else {
                    (header_action, None)
                };
                if has_icon {
                    hdr.row_start(
                        mix_key(raw_key, 0x5E77_0002),
                        geo::SETTINGS_ROW_ICON_GAP,
                        |r| {
                            r.add_with_layout(
                                mix_key(raw_key, 0x5E77_0003),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                            text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0004), 2.0, |left| {
                                emit_wrapped_row_labels(
                                    left,
                                    mix_key(raw_key, 0x5E77_0005),
                                    mix_key(raw_key, 0x5E77_0006),
                                    title,
                                    subtitle,
                                    title_weight,
                                );
                            });
                            if let Some(action) = inline_action {
                                r.row_center(mix_key(raw_key, 0x5E77_0007), 8.0, |right| {
                                    right.with_settings_trailing_slot(true, |slot| {
                                        action(slot, raw_key);
                                    });
                                });
                            }
                        },
                    );
                } else {
                    hdr.row_space_between_safe(mix_key(raw_key, 0x5E77_0002), 12.0, |r| {
                        text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0004), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x5E77_0005),
                                mix_key(raw_key, 0x5E77_0006),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        if let Some(action) = inline_action {
                            r.row_center(mix_key(raw_key, 0x5E77_0007), 8.0, |right| {
                                right.with_settings_trailing_slot(true, |slot| {
                                    action(slot, raw_key);
                                });
                            });
                        }
                    });
                }
                if let Some(action) = deferred_action {
                    hdr.row_start(mix_key(raw_key, 0x5E77_0008), 8.0, |right| {
                        right.with_settings_trailing_slot(true, |slot| {
                            action(slot, raw_key);
                        });
                    });
                }
            });
            row.container(mix_key(raw_key, 0x5E77_000A), content_slot_desc, |slot| {
                // 第二行全宽内容槽明确退出右侧槽位标准宽作用域，避免污染全宽输入框/选择器。
                slot.with_settings_trailing_slot(false, |full_slot| {
                    content(full_slot, raw_key);
                });
            });
        })
    }

    /// 声明双行全宽设置行（上行图标 + 标题/副标题，下行全宽内容槽；有图标左缩进 `59px`，无图标 `17px`）。
    pub fn full_width_row_with_icon_slot(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_row_with_icon_slot_highlighted(
            key, icon_slot, title, subtitle, false, content,
        )
    }

    /// 声明支持搜索命中高亮的双行全宽设置行（上行图标 + 标题/副标题，下行全宽内容槽）。
    pub fn full_width_row_with_icon_slot_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut content = Some(content);
        self.build_full_width_row_with_icon_slot_dyn(
            key.into_u64(),
            icon_slot,
            title.into(),
            subtitle.into(),
            highlighted,
            None,
            &mut |ui, k| {
                if let Some(c) = content.take() {
                    c(ui, k);
                }
            },
        )
    }

    /// 声明带头部右侧操作槽的双行全宽设置行（上行右侧承载辅助动作按钮，下行全宽内容槽）。
    pub fn full_width_row_with_icon_slot_and_action(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_row_with_icon_slot_and_action_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            false,
            header_action,
            content,
        )
    }

    /// 声明支持搜索命中高亮且带头部右侧操作槽的双行全宽设置行（上行右侧承载辅助动作按钮，下行全宽内容槽）。
    #[expect(clippy::too_many_arguments)]
    pub fn full_width_row_with_icon_slot_and_action_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut header_action = Some(header_action);
        let mut action_adapter = |ui: &mut ViewBuilder<'_>, k: u64| {
            if let Some(a) = header_action.take() {
                a(ui, k);
            }
        };
        let mut content = Some(content);
        self.build_full_width_row_with_icon_slot_dyn(
            key.into_u64(),
            icon_slot,
            title.into(),
            subtitle.into(),
            highlighted,
            Some(&mut action_adapter),
            &mut |ui, k| {
                if let Some(c) = content.take() {
                    c(ui, k);
                }
            },
        )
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

/// `SettingsExpander` 展开体内部子行声明式构建器。
///
/// 由框架封闭管理全部 Win11 24H2 展开体几何契约：
/// - 头部下方与相邻子行之间自动插入全宽 `1px` 水平分隔线（`DividerDesc::settings_card_rule()`）；
/// - 全部子行统一左缩进 **`59px`**（`SETTINGS_ROW_TEXT_INSET`）与头卡标题严格齐平；
/// - 右侧子控件统一对齐 **`45px`** 双基线（`SETTINGS_TRAILING_EXPANDER_INSET`，较独立卡左移 `28px`）；
/// - 标准子行最小高度 **`50px`**（`SETTINGS_EXPANDER_ITEM_HEIGHT`），支持任意声明式子控件（开关、下拉框、滑块、按钮、属性表等）。
pub struct SettingsExpanderBody<'a, 'b> {
    card: SettingsCard<'a, 'b>,
}

impl<'a, 'b> SettingsExpanderBody<'a, 'b> {
    /// 创建标准密度展开体子行构建器。
    #[must_use]
    pub fn new(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            card: SettingsCard::new_in_expander(view, card_key),
        }
    }

    /// 创建紧凑密度展开体子行构建器。
    #[must_use]
    pub fn new_compact(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            card: SettingsCard::new_compact_in_expander(view, card_key),
        }
    }

    /// 挂载一条带任意右侧声明式控件的标准展开子行（`50px` 最小高、`59px` 左缩进、`45px` 右双基线、自动全宽 `1px` 分隔线）。
    pub fn row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.card.settings_row(key, title, subtitle, control)
    }

    /// 挂载一条带显式图标策略的展开子行。
    pub fn row_with_icon_slot(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.card
            .row_with_icon_slot(key, icon_slot, title, subtitle, control)
    }

    /// 挂载一条键值属性展示行（如系统规格 / 网络详情只读属性表，左键 `59px` 缩进、右值对齐 `45px` 双基线）。
    pub fn property_row(
        &mut self,
        key: impl KeyDiscriminator,
        label: impl Into<String>,
        value: impl Into<String>,
    ) -> NodeId {
        let val = value.into();
        self.card.settings_row(key, label, "", move |right, rkey| {
            right.text_muted(
                mix_key(rkey, 0x9090_0001),
                val,
                unbound_theme::typography::font_size::BODY,
            );
        })
    }

    /// 挂载任意自定义声明式子行内容（如色板网格、单选组、滑块复合条等），自动插入全宽 `1px` 分隔线与 `59px / 45px` 左右对齐。
    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.card.custom_row(key, build)
    }

    /// 挂载带可选搜索命中高亮边框的自定义声明式子行内容。
    pub fn custom_row_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        highlighted: bool,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.card.custom_row_highlighted(key, highlighted, build)
    }
}

impl<'a, 'b> core::ops::Deref for SettingsExpanderBody<'a, 'b> {
    type Target = SettingsCard<'a, 'b>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.card
    }
}

impl<'a, 'b> core::ops::DerefMut for SettingsExpanderBody<'a, 'b> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.card
    }
}

/// Win11 语义化同节卡片组容器（`SettingsCardGroup`）。
///
/// 内部封闭管理同节独立卡片之间的 **`3px`** 外框间距（`SETTINGS_CARD_STACK_GAP`，叠双边 `1px` 描边形成 `5px` 视觉缝隙）、
/// 圆角 `4px`、显式图标槽位（`59px` vs `17px`）与右侧双基线对齐（`17px` vs `45px`），下游无需手写任何像素 gap。
pub struct SettingsCardGroup<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
}

impl<'a, 'b> SettingsCardGroup<'a, 'b> {
    /// crate 内部构造器：包装已锁定 `SETTINGS_CARD_STACK_GAP` 的 [`ViewBuilder`]。
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>) -> Self {
        Self { view }
    }

    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut ViewBuilder<'a> {
        self.view
    }

    /// 在当前 `3px` 卡片组内声明一行受控自定义卡片或扩展控件（如提示条、定制折叠卡等）。
    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }

    /// 声明一张独立静态承载设置卡（`69px` 最小高、`4px` 圆角、`1px` 描边、无悬停高亮、右侧控件对齐 `17px` 独立基线）。
    pub fn card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.card_highlighted(key, icon_slot, title, subtitle, false, control)
    }

    /// 声明一张支持搜索命中高亮的独立静态承载设置卡（`69px` 最小高）。
    pub fn card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut control = Some(control);
        self.view.settings_card(raw_key, |card| {
            card.build_settings_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                None,
                &mut |ui, k| {
                    if let Some(c) = control.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    /// 声明一张含 `ToggleSwitch` 的独立设置卡（`70px` 最小高、`4px` 圆角、`1px` 描边、右侧控件对齐 `17px` 独立基线）。
    pub fn toggle_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.toggle_card_highlighted(key, icon_slot, title, subtitle, false, control)
    }

    /// 声明一张支持搜索命中高亮的 `ToggleSwitch` 独立设置卡（`70px` 最小高）。
    pub fn toggle_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut control = Some(control);
        self.view.settings_card(raw_key, |card| {
            card.build_settings_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                Some(unbound_theme::typography::geometry::SETTINGS_CARD_TOGGLE_MIN_HEIGHT),
                &mut |ui, k| {
                    if let Some(c) = control.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    /// 声明一张整卡可点击钻入卡（`69px` 最小高、`receive_ancestor_hover`、尾随 `32×32px` 导航箭头 `>`、内联控件左移 `28px` 至 `45px` 右基线且无竖线）。
    pub fn drill_in_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        inline_control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let raw_key = key.into_u64();
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let effective_key = if !self.view.key_scope.is_root() && raw_key != 0 {
            self.view.key_scope.key(raw_key)
        } else {
            raw_key
        };
        let is_pressed = self.view.ctx.is_pressed(effective_key);
        let is_hovered = self.view.ctx.is_hovered(effective_key);

        let bg_token = if is_pressed {
            unbound_theme::Token::CARD_BG_PRESSED
        } else if is_hovered {
            unbound_theme::Token::CARD_BG_HOVER
        } else {
            unbound_theme::Token::CARD_BG
        };
        let border_token = if is_hovered || is_pressed {
            unbound_theme::Token::CARD_BORDER_HOVER
        } else {
            unbound_theme::Token::CARD_BORDER
        };

        let left_pad = if icon_slot.has_icon() {
            geo::SETTINGS_ROW_ICON_INSET
        } else {
            geo::SETTINGS_ICONLESS_TEXT_INSET
        };
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(left_pad, 12.0, 9.0, 12.0))
            .gap(2.0)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(bg_token.raw()))
            .border(u32::from(border_token.raw()), 1.0)
            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE)
            .receive_ancestor_hover();
        card_desc.min_width = Dim::px(0.0);
        card_desc.min_height = Dim::px(geo::SETTINGS_CARD_MIN_HEIGHT);
        card_desc.flex_shrink = 0.0;

        let mut drill_actions = unbound_a11y::A11yActions::single(unbound_a11y::A11yAction::Click);
        drill_actions.insert(unbound_a11y::A11yAction::Focus);
        let mut intent = SemanticIntent::new(Role::Button, title_str.clone())
            .with_focusable(true)
            .with_actions(drill_actions);
        if !subtitle_str.is_empty() {
            intent = intent.with_description(subtitle_str.clone());
        }
        self.view.declare_semantics(raw_key, intent);

        let mut icon_layout = RawNodeDesc::container();
        icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
        icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
        icon_layout.flex_shrink = 0.0;

        let mut chevron_box = RawNodeDesc::container()
            .row()
            .justify(Justify::Center)
            .align(unbound_abi::Align::Center);
        chevron_box.width = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
        chevron_box.height = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
        chevron_box.flex_shrink = 0.0;

        let node = self.view.container(raw_key, card_desc, |card| {
            let has_icon = icon_slot.has_icon();
            card.row_start(
                mix_key(raw_key, 0x5E77_0001),
                if has_icon {
                    geo::SETTINGS_ROW_ICON_GAP
                } else {
                    12.0
                },
                |r| {
                    if has_icon {
                        r.add_with_layout(
                            mix_key(raw_key, 0x2),
                            icon_layout,
                            SettingsIconSlotWidget::new(icon_slot),
                        );
                    }
                    text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0003), 2.0, |left| {
                        emit_wrapped_row_labels(
                            left,
                            mix_key(raw_key, 0x5E77_0004),
                            mix_key(raw_key, 0x5E77_0005),
                            title_str,
                            subtitle_str,
                            unbound_theme::typography::weight::REGULAR,
                        );
                    });
                    r.row_center(
                        mix_key(raw_key, 0x5E77_0006),
                        geo::SETTINGS_TRAILING_CHEVRON_GAP,
                        |right| {
                            let ctrl_desc = RawNodeDesc::container()
                                .row()
                                .align(unbound_abi::Align::Center)
                                .stop_pointer_bubble();
                            right.container(mix_key(raw_key, 0x5E77_0009), ctrl_desc, |ctrl| {
                                ctrl.with_settings_trailing_slot(true, |slot| {
                                    inline_control(slot, raw_key);
                                });
                            });
                            right.container(mix_key(raw_key, 0x5E77_0007), chevron_box, |chev| {
                                chev.shell_icon(
                                    mix_key(raw_key, 0x5E77_0008),
                                    ShellIconDesc::new(FluentIcon::ChevronRight).size(14.0),
                                );
                            });
                        },
                    );
                },
            );
        });
        self.view.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsCard").with_role_name("SettingsCard"),
        );
        node
    }

    /// 声明一张双行全宽设置卡（上行图标 + 标题/说明，下行全宽内容槽；有图标左缩进 `59px`，无图标 `17px`）。
    ///
    /// 适用于 `PathPicker`、长路径输入框、多行表单控件等需要完整水平宽度的设置项，
    /// 避免单行尾部槽位与 `width: 100%` 控件冲突导致中部大留白或窄态截断。
    pub fn full_width_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_card_highlighted(key, icon_slot, title, subtitle, false, content)
    }

    /// 声明一张支持搜索命中高亮的双行全宽设置卡。
    pub fn full_width_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut content = Some(content);
        self.view.settings_card(raw_key, |card| {
            card.build_full_width_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                None,
                &mut |ui, k| {
                    if let Some(c) = content.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    /// 声明一张带头部右侧操作槽的双行全宽设置卡（上行右侧承载「重新探测」「保存」「应用」等按钮，下行全宽内容槽）。
    pub fn full_width_card_with_action(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_card_with_action_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            false,
            header_action,
            content,
        )
    }

    /// 声明一张支持搜索命中高亮且带头部右侧操作槽的双行全宽设置卡。
    #[expect(clippy::too_many_arguments)]
    pub fn full_width_card_with_action_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut header_action = Some(header_action);
        let mut action_adapter = |ui: &mut ViewBuilder<'_>, k: u64| {
            if let Some(a) = header_action.take() {
                a(ui, k);
            }
        };
        let mut content = Some(content);
        self.view.settings_card(raw_key, |card| {
            card.build_full_width_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                Some(&mut action_adapter),
                &mut |ui, k| {
                    if let Some(c) = content.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    /// 声明一张可折叠展开设置卡（`68px` 头卡 + 全宽 `1px` 分隔线 + 任意自定义声明式子控件行 + 180ms 动画）。
    pub fn expander(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view.settings_expander_with_icon_slot(
            key.into_u64(),
            icon_slot,
            title,
            subtitle,
            expanded,
            build_body,
        )
    }

    /// 声明一张头部内联控件的复合折叠展开设置卡（内联控件与 `32×32px` 箭头保持 `4px` 安全间隙、无竖线，展开子行对齐 `59px / 45px`）。
    #[expect(clippy::too_many_arguments)]
    pub fn expander_with_header_control(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view
            .settings_expander_with_header_control_and_icon_slot(
                key.into_u64(),
                icon_slot,
                title,
                subtitle,
                expanded,
                build_header_control,
                build_body,
            )
    }

    /// 声明一张底层多行 [`SettingsCard`] 表面容器（适用于多行共享外框与自动 `1px` 分隔线的特殊卡片）。
    pub fn card_surface(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.view.settings_card(key, build)
    }

    /// 声明式正交可重排设置卡片组（ADR-0122）。
    ///
    /// 零侵入包裹任意 `SettingsCard`、`SettingsExpander` 或自定义卡片：
    /// - 复用左侧 `dx = 17px`、`24×20px` 图标槽承载六点抓手，死守 `59px` 正文左基线与 `3px` 卡距；
    /// - 拖起时在顶层 Overlay 渲染紧凑 `44px` 幽灵条（逃逸 `NodeFlags::CLIP`）并绘制 `2px` 强调色插入线；
    /// - 键盘排序接入 `"ReorderableItem"` 上下文与统一命令管线（默认 `Ctrl+Shift+Up/Down/Home/End` 与抓手 `Space` 拾放），
    ///   强制锚定稳定业务 ID 跟焦并发布 `LiveRegion` 位置变更播报。
    pub fn reorderable(
        &mut self,
        list_key: impl KeyDiscriminator,
        controller: &ReorderableListController,
        item_count: usize,
        build: impl FnOnce(&mut ReorderableSettingsCardGroup<'_, '_>),
    ) -> NodeId {
        let raw_list_key = list_key.into_u64();
        let mut emitted_ids = Vec::with_capacity(item_count);
        let node = self.view.col_stretch(
            raw_list_key,
            unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
            |ui| {
                let mut reorder_group = ReorderableSettingsCardGroup {
                    view: ui,
                    list_key: raw_list_key,
                    controller,
                    item_count,
                    next_index: 0,
                    emitted_ids: &mut emitted_ids,
                };
                build(&mut reorder_group);

                // 列表级无障碍 LiveRegion 节点：位置变更或取消时向 AccessKit 发布 Polite 播报。
                let live_key = reorder_live_region_key(raw_list_key);
                let live_text = controller.last_announcement.clone().unwrap_or_default();
                let mut live_desc = RawNodeDesc::container()
                    .width(Dim::px(0.0))
                    .height(Dim::px(0.0));
                live_desc.flex_shrink = 0.0;
                ui.container_semantic(
                    live_key,
                    live_desc,
                    SemanticIntent::new(Role::Status, live_text).with_live(Live::Polite),
                    |_| {},
                );
            },
        );

        // 活跃指针拖拽态：在顶层 Overlay 发射 2px 强调色插入线与紧凑 44px 幽灵条（逃逸 CLIP）。
        if let Some(session) = controller.drag.as_ref().filter(|s| s.active) {
            let list_rect = self
                .view
                .widget_rect(raw_list_key)
                .unwrap_or_else(|| self.view.viewport_rect());
            let item_rects: Vec<(u64, Rect)> = emitted_ids
                .iter()
                .filter_map(|&id| {
                    self.view
                        .widget_rect(reorder_item_wrapper_key(raw_list_key, id))
                        .map(|r| (id, r))
                })
                .collect();
            if let Some(line_rect) = controller.insertion_line_rect(list_rect, &item_rects) {
                let line_key = reorder_insertion_line_key(raw_list_key);
                let line_entry = OverlayEntry::tooltip(line_key, raw_list_key, line_rect);
                self.view.overlay_layer(line_key, line_entry, |ov| {
                    let mut desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0));
                    desc.flex_shrink = 0.0;
                    ov.add_with_layout(
                        mix_key(line_key, 0x1),
                        desc,
                        ReorderInsertionLineWidget::default(),
                    );
                });
            }
            if let Some(ghost_rect) = controller.ghost_bar_rect(list_rect.size.x) {
                let ghost_key = reorder_ghost_overlay_key(raw_list_key);
                let ghost_entry = OverlayEntry::tooltip(ghost_key, raw_list_key, ghost_rect);
                let ghost_title = session.ghost_title.clone();
                self.view.overlay_layer(ghost_key, ghost_entry, |ov| {
                    let mut desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0));
                    desc.flex_shrink = 0.0;
                    ov.add_with_layout(
                        mix_key(ghost_key, 0x1),
                        desc,
                        ReorderGhostBarWidget::new(ghost_title),
                    );
                });
            }
        }

        node
    }
}

/// 供 [`reduce_reorderable_list_event`] 使用的稳定条目元信息（零堆分配借用视图）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderableItemMeta<'a> {
    /// 稳定业务 ID（严禁使用列表索引）。
    pub id: u64,
    /// 可读标题（用于紧凑幽灵条与 `LiveRegion` 播报）。
    pub label: &'a str,
    /// 当前是否处于展开态（拖起展开卡时记录并在状态中保留草稿）。
    pub expanded: bool,
}

impl<'a> ReorderableItemMeta<'a> {
    /// 构造单条可重排元信息。
    #[must_use]
    pub const fn new(id: u64, label: &'a str, expanded: bool) -> Self {
        Self {
            id,
            label,
            expanded,
        }
    }
}

/// 在 [`SettingsCardGroup::reorderable`] 内部声明可重排设置卡片与展开卡的构建器。
pub struct ReorderableSettingsCardGroup<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
    list_key: u64,
    controller: &'b ReorderableListController,
    item_count: usize,
    next_index: usize,
    emitted_ids: &'b mut Vec<u64>,
}

impl<'a, 'b> ReorderableSettingsCardGroup<'a, 'b> {
    fn prepare_item(
        &mut self,
        stable_item_id: u64,
        title: &str,
        icon_slot: SettingsIconSlot,
    ) -> (u64, u64, u64, ReorderHandleSlotWidget) {
        let position = self.next_index + 1;
        let total = self.item_count.max(position);
        self.next_index += 1;
        self.emitted_ids.push(stable_item_id);

        let scope_key = reorder_item_scope_key(self.list_key, stable_item_id);
        let wrapper_key = reorder_item_wrapper_key(self.list_key, stable_item_id);
        let handle_key = reorder_handle_key(self.list_key, stable_item_id);

        let active_highlight = self.view.ctx.is_hovered(wrapper_key)
            || self.view.ctx.is_hovered(handle_key)
            || self.view.ctx.focused == Some(handle_key)
            || self.view.ctx.focused == Some(wrapper_key);
        let grabbed = self.controller.is_item_grabbed(stable_item_id);
        let keyboard_grabbed = self.controller.keyboard_grabbed_item_id() == Some(stable_item_id);

        let handle_widget = ReorderHandleSlotWidget::new(
            self.list_key,
            stable_item_id,
            title,
            position,
            total,
            icon_slot,
            active_highlight,
            grabbed,
            keyboard_grabbed,
        );
        (scope_key, wrapper_key, handle_key, handle_widget)
    }

    fn wrap_item_scope(
        &mut self,
        scope_key: u64,
        wrapper_key: u64,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let scope = FocusScope::new(ScopeId::from_raw(scope_key))
            .with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
        let mut wrapper_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(0.0);
        wrapper_desc.min_width = Dim::px(0.0);
        wrapper_desc.flex_shrink = 0.0;
        let mut out_node = self.view.world.root();
        self.view.focus_scope(scope, |scoped| {
            out_node = scoped.container(wrapper_key, wrapper_desc, build);
        });
        out_node
    }

    /// 声明一张可重排独立静态设置卡（复用 `dx = 17px` 图标槽六点抓手，守住 `59px` 左基线）。
    pub fn card(
        &mut self,
        stable_item_id: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let card_key = mix_key(wrapper_key, 0xca2d_1001);
        let mut control = Some(control);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_card(card_key, |card| {
                card.build_settings_row_with_icon_or_handle_dyn(
                    mix_key(card_key, 0xca2d_0001),
                    icon_slot,
                    Some((handle_key, handle_widget)),
                    title_str,
                    subtitle_str,
                    false,
                    None,
                    &mut |v, k| {
                        if let Some(c) = control.take() {
                            c(v, k);
                        }
                    },
                );
            });
        })
    }

    /// 声明一张含 `ToggleSwitch` 的可重排设置卡（`70px` 最小高，复用 `dx = 17px` 抓手槽）。
    pub fn toggle_card(
        &mut self,
        stable_item_id: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let card_key = mix_key(wrapper_key, 0xca2d_1002);
        let mut control = Some(control);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_card(card_key, |card| {
                card.build_settings_row_with_icon_or_handle_dyn(
                    mix_key(card_key, 0xca2d_0001),
                    icon_slot,
                    Some((handle_key, handle_widget)),
                    title_str,
                    subtitle_str,
                    false,
                    Some(unbound_theme::typography::geometry::SETTINGS_CARD_TOGGLE_MIN_HEIGHT),
                    &mut |v, k| {
                        if let Some(c) = control.take() {
                            c(v, k);
                        }
                    },
                );
            });
        })
    }

    /// 声明一张可重排折叠展开设置卡（`expander_key` 由调用方稳定传入用于展开切换，左侧抓手热区严格隔离）。
    #[expect(clippy::too_many_arguments)]
    pub fn expander(
        &mut self,
        stable_item_id: u64,
        expander_key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let exp_key = expander_key.into_u64();
        let mut body_opt = Some(build_body);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_expander_with_density_and_handle_dyn(
                exp_key,
                icon_slot,
                Some((handle_key, handle_widget)),
                title_str,
                subtitle_str,
                expanded,
                SettingsCardDensity::Standard,
                None,
                &mut |card| {
                    if let Some(body) = body_opt.take() {
                        let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                        body(&mut expander_body);
                    }
                },
            );
        })
    }

    /// 声明一张带头部内联控件的可重排折叠展开设置卡（保留 `45px` 右双基线与 `59px` 左基线）。
    #[expect(clippy::too_many_arguments)]
    pub fn expander_with_header_control(
        &mut self,
        stable_item_id: u64,
        expander_key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let exp_key = expander_key.into_u64();
        let mut header_opt = Some(build_header_control);
        let mut header_adapter = |v: &mut ViewBuilder<'_>| {
            if let Some(h) = header_opt.take() {
                h(v);
            }
        };
        let mut body_opt = Some(build_body);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_expander_with_density_and_handle_dyn(
                exp_key,
                icon_slot,
                Some((handle_key, handle_widget)),
                title_str,
                subtitle_str,
                expanded,
                SettingsCardDensity::Standard,
                Some(&mut header_adapter),
                &mut |card| {
                    if let Some(body) = body_opt.take() {
                        let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                        body(&mut expander_body);
                    }
                },
            );
        })
    }

    /// 零侵入包裹任意自定义卡片视图，并在 `dx = 17px` 位置叠加隔离抓手槽位。
    pub fn custom_item(
        &mut self,
        stable_item_id: u64,
        title: impl Into<String>,
        icon_slot: SettingsIconSlot,
        build_card: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let title_str = title.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            build_card(ui);
            let hlayout = RawNodeDesc::container()
                .absolute()
                .bounds(
                    REORDER_HANDLE_INSET_X,
                    24.0,
                    REORDER_HANDLE_SLOT_WIDTH,
                    REORDER_HANDLE_SLOT_HEIGHT,
                )
                .stop_pointer_bubble();
            ui.add_with_layout(handle_key, hlayout, handle_widget);
        })
    }
}

/// 将应用级输入事件归约到正交可重排控制器（覆盖抓手拖拽、`ActiveDragKind::ItemReorder`、
/// 取消回滚、`"ReorderableItem"` 键盘命令、`Space` 拾放、稳定 ID 跟焦与 `BringIntoView`）。
pub fn reduce_reorderable_list_event(
    list_key: u64,
    controller: &mut ReorderableListController,
    items: &[ReorderableItemMeta<'_>],
    event: &AppEvent,
    ctx: &mut AppContext,
) -> Option<ReorderOutcome> {
    let ordered_ids: Vec<u64> = items.iter().map(|i| i.id).collect();
    let item_rects: Vec<(u64, Rect)> = items
        .iter()
        .filter_map(|item| {
            ctx.widget_rect(reorder_item_wrapper_key(list_key, item.id))
                .map(|r| (item.id, r))
        })
        .collect();

    let now_ms = (ctx.time.max(0.0) * 1000.0).round() as u64;
    let mut outcome: Option<ReorderOutcome> = None;

    match event {
        AppEvent::PointerDown {
            pos,
            target: Some(target),
            button: PointerButton::Left,
            ..
        } => {
            for (idx, item) in items.iter().enumerate() {
                if *target == reorder_handle_key(list_key, item.id) {
                    controller.begin_pointer_press_at(
                        item.id,
                        idx,
                        *pos,
                        item.label,
                        item.expanded,
                        now_ms,
                    );
                    ctx.request_capture(*target);
                    outcome = Some(ReorderOutcome {
                        consumed: true,
                        focus_item_id: Some(item.id),
                        ..Default::default()
                    });
                    break;
                }
            }
        }
        AppEvent::PointerMove { pos, .. }
        | AppEvent::DragStart { pos, .. }
        | AppEvent::Drag { pos, .. } => {
            if controller.drag.is_some() {
                let res = controller.update_pointer_move_at(*pos, &item_rects, now_ms);
                if res.consumed || res.begin_drag_item.is_some() {
                    outcome = Some(res);
                }
            }
        }
        AppEvent::PointerUp {
            button: PointerButton::Left,
            ..
        }
        | AppEvent::DragEnd {
            button: PointerButton::Left,
            ..
        } => {
            if controller.drag.is_some() {
                let res = controller.finish_pointer_release_at(&ordered_ids, now_ms);
                if res.consumed || res.finish_drag_item.is_some() {
                    outcome = Some(res);
                }
            }
        }
        AppEvent::PointerDown {
            button: PointerButton::Right,
            ..
        }
        | AppEvent::PointerCancel { .. }
        | AppEvent::WindowFocused(false)
        | AppEvent::Key {
            key: AppKey::Escape,
            pressed: true,
            ..
        } => {
            if controller.drag.is_some() {
                let res = controller.cancel_pointer_drag();
                if res.consumed || res.cancel_drag {
                    outcome = Some(res);
                }
            }
        }
        AppEvent::Click { node, .. } => {
            for item in items {
                if *node == reorder_grab_toggle_key(list_key, item.id) {
                    outcome =
                        Some(controller.toggle_keyboard_grab(item.id, item.label, &ordered_ids));
                    break;
                }
                if *node == reorder_grab_cancel_key(list_key, item.id) {
                    outcome =
                        Some(controller.cancel_keyboard_grab(item.id, item.label, &ordered_ids));
                    break;
                }
                for dir in [
                    ReorderDirection::Up,
                    ReorderDirection::Down,
                    ReorderDirection::Top,
                    ReorderDirection::Bottom,
                ] {
                    if *node == reorder_command_intent_key(list_key, item.id, dir) {
                        outcome = Some(controller.move_in_direction(
                            item.id,
                            item.label,
                            &ordered_ids,
                            dir,
                        ));
                        break;
                    }
                }
                if outcome.is_some() {
                    break;
                }
            }
        }
        AppEvent::Command { id, target, .. } => {
            if let Some(dir) = ReorderDirection::from_command_id(id.as_str()) {
                for item in items {
                    let scope_key = reorder_item_scope_key(list_key, item.id);
                    let handle_key = reorder_handle_key(list_key, item.id);
                    let matched_target =
                        matches!(*target, Some(t) if t == scope_key || t == handle_key);
                    let matched_focus = ctx.is_focus_within(ScopeId::from_raw(scope_key))
                        || ctx.is_focused(handle_key);
                    if matched_target || matched_focus {
                        outcome = Some(controller.move_in_direction(
                            item.id,
                            item.label,
                            &ordered_ids,
                            dir,
                        ));
                        break;
                    }
                }
            }
        }
        _ => {}
    }

    if let Some(ref res) = outcome {
        if let Some(item_id) = res.begin_drag_item {
            let _ = ctx.begin_item_reorder(list_key, item_id);
        }
        if let Some(item_id) = res.finish_drag_item {
            let _ = ctx.finish_item_reorder(list_key, item_id);
        }
        if res.cancel_drag {
            let _ = ctx.cancel_item_reorder();
            ctx.cancel_drag();
        }
        if let Some(item_id) = res.focus_item_id {
            let handle_key = reorder_handle_key(list_key, item_id);
            let scope_key = reorder_item_scope_key(list_key, item_id);
            // 若当前焦点已在该稳定条目的作用域内部（如折叠头或抓手），保持其稳定焦点；否则锚定至该条目的稳定抓手键。
            let target_focus = if ctx.is_focus_within(ScopeId::from_raw(scope_key)) {
                ctx.focused_raw().unwrap_or(handle_key)
            } else {
                handle_key
            };
            ctx.request_focus = Some((target_focus, FocusCause::Keyboard));
            if res.bring_into_view {
                ctx.request_bring_into_view(target_focus);
            }
        }
    }

    outcome
}

/// Win11 语义化设置分节容器（`SettingsSection`）。
///
/// 封闭管理分节标题（`14px SemiBold`）到首卡的 **`8px`** 留白（`SETTINGS_SECTION_HEADER_GAP`）
/// 及节内卡片组 **`3px`** 间距（`SETTINGS_CARD_STACK_GAP`），直接提供卡片、开关卡、钻入卡与折叠展开卡构建方法。
pub struct SettingsSection<'a, 'b> {
    group: SettingsCardGroup<'a, 'b>,
}

impl<'a, 'b> SettingsSection<'a, 'b> {
    /// crate 内部构造器：包装已锁定分节间距的 [`ViewBuilder`]。
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>) -> Self {
        Self {
            group: SettingsCardGroup::new(view),
        }
    }

    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut ViewBuilder<'a> {
        self.group.view
    }

    /// 在当前分节的 `3px` 卡片组内声明一行受控自定义卡片或扩展控件。
    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.group.custom_row(key, build)
    }

    /// 在当前分节内声明式包裹一组正交可重排设置卡片（透传至 [`SettingsCardGroup::reorderable`]）。
    pub fn reorderable(
        &mut self,
        list_key: impl KeyDiscriminator,
        controller: &ReorderableListController,
        item_count: usize,
        build: impl FnOnce(&mut ReorderableSettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.group
            .reorderable(list_key, controller, item_count, build)
    }

    /// 在当前分节内显式嵌套一个子 [`SettingsCardGroup`]。
    pub fn card_group(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.group.view.settings_card_group(key.into_u64(), build)
    }

    /// 声明一张独立静态承载设置卡（`69px` 最小高）。
    pub fn card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.card(key, icon_slot, title, subtitle, control)
    }

    /// 声明一张含 `ToggleSwitch` 的独立设置卡（`70px` 最小高）。
    pub fn toggle_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .toggle_card(key, icon_slot, title, subtitle, control)
    }

    /// 声明一张支持搜索命中高亮的独立静态承载设置卡（`69px` 最小高）。
    pub fn card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .card_highlighted(key, icon_slot, title, subtitle, highlighted, control)
    }

    /// 声明一张支持搜索命中高亮的 `ToggleSwitch` 独立设置卡（`70px` 最小高）。
    pub fn toggle_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .toggle_card_highlighted(key, icon_slot, title, subtitle, highlighted, control)
    }

    /// 声明一张整卡可点击钻入卡（`69px` 最小高 + 祖先悬停冒泡 + `32×32px` 尾随箭头）。
    pub fn drill_in_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        inline_control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .drill_in_card(key, icon_slot, title, subtitle, inline_control)
    }

    /// 声明一张双行全宽设置卡（上行图标 + 标题/说明，下行全宽内容槽；有图标左缩进 `59px`，无图标 `17px`）。
    pub fn full_width_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .full_width_card(key, icon_slot, title, subtitle, content)
    }

    /// 声明一张支持搜索命中高亮的双行全宽设置卡。
    pub fn full_width_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.full_width_card_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            content,
        )
    }

    /// 声明一张带头部右侧操作槽的双行全宽设置卡。
    pub fn full_width_card_with_action(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.full_width_card_with_action(
            key,
            icon_slot,
            title,
            subtitle,
            header_action,
            content,
        )
    }

    /// 声明一张支持搜索命中高亮且带头部右侧操作槽的双行全宽设置卡。
    #[expect(clippy::too_many_arguments)]
    pub fn full_width_card_with_action_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.full_width_card_with_action_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            header_action,
            content,
        )
    }

    /// 声明一张可折叠展开设置卡（`68px` 头卡 + 全宽 `1px` 分隔线 + 任意自定义子控件行）。
    pub fn expander(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.group
            .expander(key, icon_slot, title, subtitle, expanded, build_body)
    }

    /// 声明一张带头部内联控件的复合折叠展开设置卡。
    #[expect(clippy::too_many_arguments)]
    pub fn expander_with_header_control(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.group.expander_with_header_control(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            build_header_control,
            build_body,
        )
    }

    /// 声明一张底层多行 [`SettingsCard`] 表面容器。
    pub fn card_surface(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.group.card_surface(key, build)
    }
}

/// Win11 语义化设置页面容器（`SettingsPage`）。
///
/// 内部自动套用 `READABLE_FORM_MAX_WIDTH`（`1000px`）可读限宽列与 **`32px`** 跨节间距
/// （`SETTINGS_SECTION_GAP`），彻底消除下游页面手写任何分节/卡片像素间距的需求。
pub struct SettingsPage<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
}

impl<'a, 'b> SettingsPage<'a, 'b> {
    /// crate 内部构造器：包装已锁定 `SETTINGS_SECTION_GAP` 的 [`ViewBuilder`]。
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>) -> Self {
        Self { view }
    }

    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut ViewBuilder<'a> {
        self.view
    }

    /// 声明一个带标题的设置分节（自动与上一分节保持 `32px` 间距，标题到首卡 `8px`，卡片间 `3px`）。
    pub fn section(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        self.view.settings_section(key.into_u64(), title, build)
    }

    /// 声明一个带标题及右侧尾随槽位（计数徽标、操作按钮等）的设置分节。
    ///
    /// 左侧固定渲染 `14px SemiBold` 标准分节标题，右侧由 `build_header_trailing` 注入徽标或按钮，
    /// 下方严格维持 `SETTINGS_SECTION_HEADER_GAP`（`8px`）与 `SETTINGS_CARD_STACK_GAP`（`3px`）。
    pub fn section_with_header(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build_header_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        self.view
            .settings_section_with_header(key.into_u64(), title, build_header_trailing, build)
    }

    /// 声明一个无标题设置分节（适用于页顶主要配置组，自动与下一分节保持 `32px` 间距）。
    pub fn section_untitled(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        self.view.settings_section(key.into_u64(), "", build)
    }

    /// 声明一个复合子分节容器（分节标题 `14px SemiBold` + `8px` 留白 + 内层 `32px` 子设置页列）。
    ///
    /// 用于在复合设置模块内包裹多个子设置分节，维持 Win11 `32px / 8px / 3px` 垂直节奏。
    pub fn composite_section(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        self.view
            .settings_composite_section(key.into_u64(), title, build)
    }

    /// 直接在页面内声明一个独立卡片组（`3px` 卡片间距）。
    pub fn card_group(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.view.settings_card_group(key.into_u64(), build)
    }

    /// 在页面内声明一个受控的强类型横幅通知块（自动锁定全宽、`CARD_BG` + `CARD_BORDER` 表面、
    /// `16×12` 内边距与 `8px` 纵距，供内置 `SoftRestart` 三态提交栏与宿主 `PageTopBanner` 复用）。
    pub fn banner_block(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
            .gap(8.0)
            .radius(4.0)
            .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()))
            .border(u32::from(unbound_theme::Token::CARD_BORDER.raw()), 1.0);
        card_desc.min_width = Dim::px(0.0);
        card_desc.flex_shrink = 0.0;
        self.view.container(key.into_u64(), card_desc, build)
    }

    /// 在页面内插入标准语义化提示条（[`unbound_widgets::AlertDesc`]），常用于滚动区首部 `PageTopBanner` 状态通知。
    pub fn alert(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::AlertDesc,
    ) -> NodeId {
        self.view.alert(key.into_u64(), desc)
    }

    /// 在页面内插入标准语义化横幅（[`unbound_widgets::BannerDesc`]），常用于滚动区首部 `PageTopBanner` 提示栏。
    pub fn banner(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::BannerDesc,
    ) -> NodeId {
        self.view.banner(key.into_u64(), desc)
    }

    /// 在页面内插入自定义区块（如 Hero 预览卡、顶部状态横幅或页脚辅助链接）。
    pub fn custom_block(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }
}

/// 跨场景通用内容分节容器（`ContentSection`）。
///
/// 由 [`SectionStack`] 构造并锁死单源 [`SectionDensity`] 项间距，不实现 `DerefMut<Target = ViewBuilder>`，
/// 确保非设置页（弹窗、向导、更新说明、任务列表、侧栏面板等）无法绕过格式塔间距契约。
pub struct ContentSection<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
    density: SectionDensity,
}

impl<'a, 'b> ContentSection<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>, density: SectionDensity) -> Self {
        Self { view, density }
    }

    /// 返回当前分节锁定的密度档位。
    #[must_use]
    pub const fn density(&self) -> SectionDensity {
        self.density
    }

    /// 在当前分节内添加一个受控单列内容项（自动遵守 `density.item_gap()`）。
    pub fn item(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }

    /// 在当前分节内添加一个全宽水平行容器（`width: 100%`, `min_width: 0`, `flex_shrink: 0`）。
    pub fn row(
        &mut self,
        key: impl KeyDiscriminator,
        gap: f32,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .gap(gap);
        desc.flex_shrink = 0.0;
        desc.min_width = Dim::px(0.0);
        self.view.container(key.into_u64(), desc, build)
    }

    /// 在当前分节内放置一行主前景色文本。
    pub fn text_primary(
        &mut self,
        key: impl KeyDiscriminator,
        text: impl Into<String>,
        size: f32,
        weight: u16,
    ) -> NodeId {
        self.view.text_primary(key.into_u64(), text, size, weight)
    }

    /// 在当前分节内放置一行次级柔和色文本。
    pub fn text_muted(
        &mut self,
        key: impl KeyDiscriminator,
        text: impl Into<String>,
        size: f32,
    ) -> NodeId {
        self.view.text_muted(key.into_u64(), text, size)
    }

    /// 在当前分节内放置一段自动折行的次级柔和色文本。
    pub fn text_muted_wrap(
        &mut self,
        key: impl KeyDiscriminator,
        text: impl Into<String>,
        style: unbound_text::TextStyle,
    ) -> NodeId {
        self.view.text_muted_wrap(key.into_u64(), text, style)
    }

    /// 在当前分节内声明一张独立卡片表面（[`SettingsCard`]）。
    pub fn card(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.view.settings_card(key.into_u64(), build)
    }
}

/// 跨场景通用分节栈容器（`SectionStack`）。
///
/// 通过 [`ViewBuilder::section_stack`] 按 [`SectionDensity`] 构造，外列锁死 `density.section_gap()`，
/// 内部各分节锁死 `density.header_gap()` 与 `density.item_gap()`，编译期与运行时双重保证格式塔接近律。
pub struct SectionStack<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
    density: SectionDensity,
}

impl<'a, 'b> SectionStack<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>, density: SectionDensity) -> Self {
        Self { view, density }
    }

    /// 返回当前分节栈锁定的密度档位。
    #[must_use]
    pub const fn density(&self) -> SectionDensity {
        self.density
    }

    /// 声明一个带标准标题（`BODY_STRONG` + `SEMIBOLD`）的通用内容分节。
    pub fn section(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build: impl FnOnce(&mut ContentSection<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let title_str = title.into();
        let density = self.density;
        let node = self.view.col_stretch(raw_key, density.header_gap(), |sec| {
            if !title_str.is_empty() {
                let hdr_node = sec.text_primary(
                    mix_key(raw_key, 0x5ec7_0001),
                    title_str,
                    unbound_theme::typography::font_size::BODY_STRONG,
                    unbound_theme::typography::weight::SEMIBOLD,
                );
                sec.world.set_debug_meta_if_absent(
                    hdr_node,
                    crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                );
            }
            sec.col_stretch(mix_key(raw_key, 0x5ec7_0002), density.item_gap(), |body| {
                let mut content = ContentSection::new(body, density);
                build(&mut content);
            });
        });
        self.view.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("ContentSection").with_role_name("ContentSection"),
        );
        node
    }

    /// 声明一个无标题通用内容分节（仍与相邻分节保持 `density.section_gap()` 跨节间距）。
    pub fn section_untitled(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ContentSection<'_, '_>),
    ) -> NodeId {
        self.section(key, "", build)
    }

    /// 声明一个带标题及右侧尾随槽位（计数徽标、操作按钮、折叠触发器等）的通用内容分节。
    pub fn section_with_header(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build_header_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build: impl FnOnce(&mut ContentSection<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let title_str = title.into();
        let density = self.density;
        let node = self.view.col_stretch(raw_key, density.header_gap(), |sec| {
            let mut hdr_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .gap(8.0)
                .align(unbound_abi::Align::Center);
            hdr_desc.flex_shrink = 0.0;
            hdr_desc.min_width = Dim::px(0.0);
            let hdr_node = sec.container(mix_key(raw_key, 0x5ec7_0010), hdr_desc, |hdr| {
                if !title_str.is_empty() {
                    hdr.text_primary(
                        mix_key(raw_key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                }
                build_header_trailing(hdr);
            });
            sec.world.set_debug_meta_if_absent(
                hdr_node,
                crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
            );
            sec.col_stretch(mix_key(raw_key, 0x5ec7_0002), density.item_gap(), |body| {
                let mut content = ContentSection::new(body, density);
                build(&mut content);
            });
        });
        self.view.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("ContentSection").with_role_name("ContentSection"),
        );
        node
    }

    /// 在分节栈内插入一个受控自定义独立区块（与相邻分节保持 `density.section_gap()`）。
    pub fn custom_block(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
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

    /// 声明 Win11 语义化设置页面容器（`1000px` 限宽内容列 + `32px` 跨节间距）。
    ///
    /// 下游通过闭包参数 [`SettingsPage`] 依次挂载分节与卡片组，无需手写任何像素间距。
    pub fn settings_page(
        &mut self,
        key: u64,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        self.readable_column(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
            |col| {
                let mut page = SettingsPage::new(col);
                build(&mut page);
            },
        )
    }

    /// 声明自定义最大宽度的 Win11 语义化设置页面容器（按 `max_width` 限宽 + 强制 `32px` 跨节间距）。
    ///
    /// 供需要覆盖默认 `1000px` 可读限宽的设置宿主与内部子页入口使用；内部强制锁定 `SETTINGS_SECTION_GAP`。
    pub fn settings_page_with_width(
        &mut self,
        key: u64,
        max_width: f32,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        self.readable_column_with_max_width(
            key,
            max_width,
            unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
            |col| {
                let mut page = SettingsPage::new(col);
                build(&mut page);
            },
        )
    }

    /// 声明带页面大标题（`28px SemiBold`）的 Win11 语义化设置页面容器。
    pub fn settings_page_with_title(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        self.readable_column(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
            |col| {
                if !title_str.is_empty() {
                    col.text_primary(
                        mix_key(key, 0x9a9e_0001),
                        title_str,
                        unbound_theme::typography::font_size::PAGE_TITLE,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                }
                let mut page = SettingsPage::new(col);
                build(&mut page);
            },
        )
    }

    /// 声明跨场景通用分节栈容器（[`SectionStack`]），按单源 [`SectionDensity`] 锁定跨节、标题下与项间垂直间距。
    pub fn section_stack(
        &mut self,
        key: impl KeyDiscriminator,
        density: SectionDensity,
        build: impl FnOnce(&mut SectionStack<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        self.col_stretch(raw_key, density.section_gap(), |col| {
            let mut stack = SectionStack::new(col, density);
            build(&mut stack);
        })
    }

    /// 声明 Win11 语义化同节设置卡片组容器（[`SettingsCardGroup`]，内置 `3px` 外框间距）。
    pub fn settings_card_group(
        &mut self,
        key: u64,
        build: impl FnOnce(&mut SettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
            |ui| {
                let mut group = SettingsCardGroup::new(ui);
                build(&mut group);
            },
        )
    }

    /// crate 内部 Win11 规范设置分节构造器（外部统一通过 [`SettingsPage::section`] 入口构造，
    /// 编译期保证父列恒为 `SETTINGS_SECTION_GAP`）。
    pub(crate) fn settings_section(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let node = self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                if !title_str.is_empty() {
                    let hdr_node = sec.text_primary(
                        mix_key(key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                    sec.world.set_debug_meta_if_absent(
                        hdr_node,
                        crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                    );
                }
                sec.col_stretch(
                    mix_key(key, 0x5ec7_0002),
                    unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
                    |stack| {
                        let mut section = SettingsSection::new(stack);
                        build(&mut section);
                    },
                );
            },
        );
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsSection").with_role_name("SettingsSection"),
        );
        node
    }

    /// crate 内部带自定义尾随头槽位的 Win11 设置分节构造器。
    pub(crate) fn settings_section_with_header(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build_header_trailing: impl FnOnce(&mut Self),
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let node = self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                let mut hdr_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .gap(8.0)
                    .align(unbound_abi::Align::Center);
                hdr_desc.flex_shrink = 0.0;
                hdr_desc.min_width = Dim::px(0.0);
                let hdr_node = sec.container(mix_key(key, 0x5ec7_0010), hdr_desc, |hdr| {
                    if !title_str.is_empty() {
                        hdr.text_primary(
                            mix_key(key, 0x5ec7_0001),
                            title_str,
                            unbound_theme::typography::font_size::BODY_STRONG,
                            unbound_theme::typography::weight::SEMIBOLD,
                        );
                    }
                    build_header_trailing(hdr);
                });
                sec.world.set_debug_meta_if_absent(
                    hdr_node,
                    crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                );
                sec.col_stretch(
                    mix_key(key, 0x5ec7_0002),
                    unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
                    |stack| {
                        let mut section = SettingsSection::new(stack);
                        build(&mut section);
                    },
                );
            },
        );
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsSection").with_role_name("SettingsSection"),
        );
        node
    }

    /// crate 内部复合子分节构造器（外层标题 + `8px` 留白 + 内层 `32px` 子设置页列）。
    pub(crate) fn settings_composite_section(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let node = self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                if !title_str.is_empty() {
                    let hdr_node = sec.text_primary(
                        mix_key(key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                    sec.world.set_debug_meta_if_absent(
                        hdr_node,
                        crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                    );
                }
                sec.col_stretch(
                    mix_key(key, 0x5ec7_0002),
                    unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
                    |body| {
                        let mut sub_page = SettingsPage::new(body);
                        build(&mut sub_page);
                    },
                );
            },
        );
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsSection").with_role_name("SettingsSection"),
        );
        node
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
        let pad_x = unbound_theme::typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
        let mut pane_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(pad_x, 16.0, pad_x, 16.0))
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

    /// 声明带外置固定静态 Header 锚点槽位的 Win11 响应式设置页脚手架。
    ///
    /// 在右侧内容列顶部固定放置静态 Header（`flex_shrink = 0`），自动复用自适应水平页边距
    ///（`SETTINGS_PAGE_PADDING_WIDE` / `SETTINGS_PAGE_PADDING_NARROW`）与居中阅读列
    ///（`max_content_width`）约束，保证 Header 与下方内容阅读列左缘像素对齐，且严格位于
    /// 滚动与转场容器外部、切页与滚动时均不位移。
    #[expect(clippy::too_many_arguments)]
    pub fn settings_page_scaffold_with_header(
        &mut self,
        key: u64,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        max_content_width: f32,
        build_sidebar: impl FnOnce(&mut Self),
        build_header: impl FnOnce(&mut Self),
        build_content: impl FnOnce(&mut Self),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let breakpoint = geo::SETTINGS_NAV_COLLAPSE_BREAKPOINT;
        let page_pad_x = if self.viewport_rect().size.x < breakpoint {
            geo::SETTINGS_PAGE_PADDING_NARROW
        } else {
            geo::SETTINGS_PAGE_PADDING_WIDE
        };

        self.navigation_scaffold(
            key,
            breakpoint,
            sidebar_width,
            drawer_open,
            toggle_key,
            scrim_key,
            build_sidebar,
            |pane| {
                let mut header_wrap = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .align(unbound_abi::Align::Center)
                    .padding(Edges::ltrb(page_pad_x, 24.0, page_pad_x, 12.0));
                header_wrap.flex_shrink = 0.0;
                header_wrap.min_width = Dim::px(0.0);
                pane.container(mix_key(key, 0x4ead_57a7), header_wrap, |center| {
                    center.readable_column_with_max_width(
                        mix_key(key, 0x4ead_c010),
                        max_content_width,
                        geo::SETTINGS_SECTION_GAP,
                        build_header,
                    );
                });

                let mut body_wrap = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .gap(0.0);
                body_wrap.flex_grow = 1.0;
                body_wrap.flex_basis = Dim::px(0.0);
                body_wrap.min_width = Dim::px(0.0);
                body_wrap.min_height = Dim::px(0.0);
                pane.container(mix_key(key, 0xc017_57a7), body_wrap, build_content);
            },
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
        let icon_slot = icon.map_or(
            SettingsIconSlot::ExplicitlyIconless,
            SettingsIconSlot::fluent,
        );
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            None::<fn(&mut Self)>,
            build_body,
        )
    }

    /// 声明支持显式图标槽位（[`SettingsIconSlot`]）与任意自定义声明式子控件行的 Win11 折叠展开设置卡。
    ///
    /// 自动渲染 `68px` 头卡、全宽 `1px` 水平分隔线、子行 `59px` 左缩进、右侧 `45px` 双基线对齐、
    /// 顶部 `[4,4,0,0]` / 底部 `[0,0,4,4]` 圆角衔接与 180ms 折叠展开动画。
    pub fn settings_expander_with_icon_slot(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let mut body_opt = Some(build_body);
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            None::<fn(&mut Self)>,
            |card| {
                if let Some(body) = body_opt.take() {
                    let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                    body(&mut expander_body);
                }
            },
        )
    }

    /// 声明支持头部行尾嵌入式控件（如下拉框/开关）的 Win11 可折叠设置分组卡片。
    ///
    /// 宽屏下 `build_header_control` 位于标题与右侧 `32×32px` 折叠箭头之间（`4px` 安全间隙、无竖线，右缘对齐 `45px` 双基线）；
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
        let icon_slot = icon.map_or(
            SettingsIconSlot::ExplicitlyIconless,
            SettingsIconSlot::fluent,
        );
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            Some(build_header_control),
            build_body,
        )
    }

    /// 声明支持显式图标槽位与头部内联控件的复合 Win11 折叠展开设置卡。
    #[expect(clippy::too_many_arguments)]
    pub fn settings_expander_with_header_control_and_icon_slot(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut Self),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let mut body_opt = Some(build_body);
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            Some(build_header_control),
            |card| {
                if let Some(body) = body_opt.take() {
                    let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                    body(&mut expander_body);
                }
            },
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
        let icon_slot = icon.map_or(
            SettingsIconSlot::ExplicitlyIconless,
            SettingsIconSlot::fluent,
        );
        self.settings_expander_with_density(
            key,
            icon_slot,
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
        icon_slot: SettingsIconSlot,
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
            icon_slot,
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
        icon_slot: SettingsIconSlot,
        title: String,
        subtitle: String,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<&mut dyn FnMut(&mut Self)>,
        build_body: &mut dyn FnMut(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.settings_expander_with_density_and_handle_dyn(
            key,
            icon_slot,
            None,
            title,
            subtitle,
            expanded,
            density,
            header_control,
            build_body,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn settings_expander_with_density_and_handle_dyn(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        handle_slot: Option<(u64, ReorderHandleSlotWidget)>,
        title: String,
        subtitle: String,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<&mut dyn FnMut(&mut Self)>,
        build_body: &mut dyn FnMut(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let card_key = mix_key(key, 0xe49a_ca2d);
        let card_radius = unbound_theme::CornerRole::Card.base_radius();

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
        let is_pressed = self.ctx.is_pressed(effective_key);
        let is_hovered = self.ctx.is_hovered(effective_key);

        let body_inner_key = mix_key(key, 0xe49a_b0d7);
        let body_clip_key = mix_key(key, 0xe49a_c119);
        let measured_now = self
            .widget_rect(body_inner_key)
            .map(|r| r.size.y)
            .filter(|&h| h > 1.0);
        let (anim_progress, measured_height, is_transitioning, suppress_enclosing_flip) = {
            let mut store = self.widget_state.borrow_mut();
            let anim =
                store.use_state_or_init(effective_key, || SettingsExpanderAnimState::new(expanded));
            if let Some(h) = measured_now {
                anim.measured_body_height = h;
            }
            if anim.target_expanded != expanded {
                anim.target_expanded = expanded;
                if self
                    .ctx
                    .motion_policy
                    .should_snap_for(unbound_anim::MotionCategory::Movement, false)
                {
                    let snap = if expanded { 1.0 } else { 0.0 };
                    anim.linear_progress = snap;
                    anim.progress = snap;
                    anim.just_settled = false;
                }
            }
            let was_just_settled = core::mem::take(&mut anim.just_settled);
            let is_transitioning = anim.is_transitioning();
            (
                anim.progress,
                anim.measured_body_height,
                is_transitioning,
                is_transitioning || was_just_settled,
            )
        };
        self.active_settings_expanders
            .borrow_mut()
            .push(effective_key);
        if is_transitioning {
            self.request_animation_demand(crate::AnimationDemand::Continuous);
        }
        if suppress_enclosing_flip {
            // ADR-0129 / #1987：展开或折叠过渡期（含最终收敛落位帧）向所在 LayoutTransitionScope
            // 注入显式互斥抑制信号，防止下方兄弟卡片逐帧下推与 FLIP 弹簧叠加产生二次滞后抖动。
            self.pending.push(crate::PendingWidget {
                key: effective_key,
                node: unbound_world::no_node(),
                spec: crate::WidgetSpec::LayoutTransitionSuppress(
                    unbound_widgets::layout_transition::ReorderSuppressionSignal::new(true, 0),
                ),
                z_base: self.z_base,
                depth_z: crate::container_depth_z_offset(self.z_base, 0),
            });
        }

        let show_body = expanded || anim_progress > 0.001;
        // 折叠态沿用外框悬停高亮；展开态外框锁定静息 `CARD_BORDER`，悬停/按下反馈严格限定于
        // 折叠头底色与折叠头底部分隔线，保证展开体背景、内部分隔线与左/右/底外框零像素变化。
        let card_border_token = if !show_body && (is_hovered || is_pressed) {
            unbound_theme::Token::CARD_BORDER_HOVER
        } else {
            unbound_theme::Token::CARD_BORDER
        };
        // 外层单一容器仅承载 1px 描边（无填充，走 `border_only` / `PrimType::Stroke` 路径）与 `[4,4,4,4]` 圆角，
        // 开启 `NodeFlags::CLIP` 裁切头/体背景；布局层自动按 `border_width = 1.0` 将子容器内缩至外框内缘，
        // 避免与子容器半透明薄纱发生双层叠加失真并消除头/体双边框 3px 暗带。
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(0.0))
            .gap(0.0)
            .border(u32::from(card_border_token.raw()), 1.0)
            .flags(NodeFlags::CLIP);
        card_desc.min_width = Dim::px(0.0);
        card_desc.radius = [card_radius; 4];
        card_desc.flex_shrink = 0.0;
        let chevron = if anim_progress >= 0.5 {
            FluentIcon::ChevronUp
        } else {
            FluentIcon::ChevronDown
        };

        let mut expander_actions = crate::A11yActions::single(crate::A11yAction::Click);
        expander_actions.insert(crate::A11yAction::Focus);
        expander_actions.insert(if expanded {
            crate::A11yAction::Collapse
        } else {
            crate::A11yAction::Expand
        });
        let mut header_intent = SemanticIntent::new(Role::Button, title.clone())
            .with_expanded(expanded)
            .with_focusable(true)
            .with_actions(expander_actions);
        if !subtitle.is_empty() {
            header_intent = header_intent.with_description(subtitle.clone());
        }

        let node = self.container(card_key, card_desc, |ui| {
            let has_icon = handle_slot.is_some() || icon_slot.has_icon();
            let (left_inset, pad_y, pad_right, min_height, icon_gap, chevron_gap) = match density {
                SettingsCardDensity::Standard => (
                    if has_icon {
                        geo::SETTINGS_ROW_ICON_INSET
                    } else if narrow {
                        16.0
                    } else {
                        geo::SETTINGS_ICONLESS_TEXT_INSET
                    },
                    12.0,
                    9.0,
                    geo::SETTINGS_EXPANDER_HEADER_HEIGHT,
                    geo::SETTINGS_ROW_ICON_GAP,
                    geo::SETTINGS_TRAILING_CHEVRON_GAP,
                ),
                SettingsCardDensity::Compact => (14.0, 9.0, 14.0, 40.0, 10.0, 8.0),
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
                .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE)
                .receive_ancestor_hover();
            header_desc.min_width = Dim::px(0.0);
            header_desc.min_height = Dim::px(min_height);
            header_desc.flex_shrink = 0.0;
            let inner_radius = (card_radius - 1.0).max(0.0);
            header_desc.radius = if show_body {
                [inner_radius, inner_radius, 0.0, 0.0]
            } else {
                [inner_radius; 4]
            };
            let header_bg_token = if is_pressed {
                unbound_theme::Token::CARD_BG_PRESSED
            } else if is_hovered {
                unbound_theme::Token::CARD_BG_HOVER
            } else {
                unbound_theme::Token::CARD_BG
            };
            header_desc = header_desc.fill_token(u32::from(header_bg_token.raw()));

            let mut icon_layout = RawNodeDesc::container();
            icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
            icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
            icon_layout.flex_shrink = 0.0;

            let mut chevron_box = RawNodeDesc::container()
                .row()
                .justify(Justify::Center)
                .align(unbound_abi::Align::Center);
            if density == SettingsCardDensity::Standard {
                chevron_box.width = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
                chevron_box.height = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
            } else {
                chevron_box.width = Dim::px(16.0);
                chevron_box.height = Dim::px(16.0);
            }
            chevron_box.flex_shrink = 0.0;

            ui.container_semantic(key, header_desc, header_intent, |header| {
                let (inline_ctrl, deferred_ctrl) = if narrow {
                    (None, header_control)
                } else {
                    (header_control, None)
                };
                if has_icon {
                    header.row_start(mix_key(key, 0x5E77_0001), icon_gap, |r| {
                        if let Some((hkey, hwidget)) = handle_slot {
                            let hlayout = icon_layout.stop_pointer_bubble();
                            r.add_with_layout(hkey, hlayout, hwidget);
                        } else {
                            r.add_with_layout(
                                mix_key(key, 0x5E77_0002),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                        }
                        text_col_grow_clipped(r, mix_key(key, 0x5E77_0003), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(key, 0x5E77_0004),
                                mix_key(key, 0x5E77_0005),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(key, 0x5E77_0006), chevron_gap, |right| {
                            if let Some(ctrl) = inline_ctrl {
                                let ctrl_desc = RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .stop_pointer_bubble();
                                right.container(mix_key(key, 0x5E77_0009), ctrl_desc, |slot| {
                                    slot.with_settings_trailing_slot(true, ctrl);
                                });
                            }
                            right.container(mix_key(key, 0x5E77_0007), chevron_box, |chev| {
                                chev.shell_icon(
                                    mix_key(key, 0x5E77_0070),
                                    ShellIconDesc::new(chevron).size(14.0),
                                );
                            });
                        });
                    });
                } else {
                    header.row_space_between_safe(mix_key(key, 0x5E77_0001), 12.0, |r| {
                        text_col_grow_clipped(r, mix_key(key, 0x5E77_0002), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(key, 0x5E77_0003),
                                mix_key(key, 0x5E77_0004),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(key, 0x5E77_0005), chevron_gap, |right| {
                            if let Some(ctrl) = inline_ctrl {
                                let ctrl_desc = RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .stop_pointer_bubble();
                                right.container(mix_key(key, 0x5E77_0009), ctrl_desc, |slot| {
                                    slot.with_settings_trailing_slot(true, ctrl);
                                });
                            }
                            right.container(mix_key(key, 0x5E77_0006), chevron_box, |chev| {
                                chev.shell_icon(
                                    mix_key(key, 0x5E77_0060),
                                    ShellIconDesc::new(chevron).size(14.0),
                                );
                            });
                        });
                    });
                }
                if let Some(ctrl) = deferred_ctrl {
                    let ctrl_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0)
                        .stop_pointer_bubble();
                    header.container(mix_key(key, 0x5E77_0008), ctrl_desc, |slot| {
                        slot.with_settings_trailing_slot(true, ctrl);
                    });
                }
            });

            if show_body {
                let header_divider_key = mix_key(key, 0xe49a_d170);
                // 展开态悬停折叠头时同步加深折叠头底部分隔线（Light `#E5E5E5 -> #CCCCCC`），
                // 按下或离开后恢复 `SETTINGS_CARD_DIVIDER`，展开体其余行分隔线不受影响。
                let header_divider_desc = if is_hovered && !is_pressed {
                    DividerDesc::settings_card_rule()
                        .with_rule_token(unbound_theme::Token::CARD_BORDER_HOVER_BOTTOM)
                } else {
                    DividerDesc::settings_card_rule()
                };
                ui.divider(header_divider_key, header_divider_desc);

                let mut clip_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(unbound_abi::Edges::all(0.0))
                    .gap(0.0)
                    .fill_token(u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw()))
                    .flags(NodeFlags::CLIP);
                clip_desc.radius = [0.0, 0.0, inner_radius, inner_radius];
                clip_desc.flex_shrink = 0.0;
                if anim_progress < 0.999 {
                    let clip_h = if measured_height > 1.0 {
                        (measured_height * anim_progress).max(1.0)
                    } else {
                        // #1987：首次展开首帧尚未完成 `body_inner_key` 自然高度测量时，
                        // 先以 0px 裁切壳挂载内部 flex_shrink=0 容器完成测量，避免首帧全展后再骤缩跳变。
                        0.0
                    };
                    clip_desc.height = Dim::px(clip_h);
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
                            SettingsCardDensity::Standard => {
                                SettingsCard::new_in_expander(body_ui, card_key)
                            }
                            SettingsCardDensity::Compact => {
                                SettingsCard::new_compact_in_expander(body_ui, card_key)
                            }
                        };
                        build_body(&mut card);
                    });
                });
            }
        });
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsExpander").with_role_name("SettingsExpander"),
        );
        node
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
    /// - 复用 [`unbound_widgets::overlay::place_adaptive_popup`]（首选 [`Placement::BottomEnd`]）
    ///   进行视口边界自动翻转与钳制，保证靠近右侧或底边时不溢出视口；
    /// - 弹出层经由官方 [`Self::overlay_layer`] 登记至 [`crate::OverlayManager`]（`OverlayKind::Menu` /
    ///   [`unbound_abi::LayerTier::TransientPopup`]），底板统一走 [`SurfaceChrome::overlay`]，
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

        let dialect = KeyDisplayDialect::host_default();
        let shortcut_col_w = measure_shortcut_column_width(
            items
                .iter()
                .filter(|item| !item.separator && !item.disabled)
                .filter_map(|item| item.effective_shortcut_spec()),
            dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            None,
        );
        let aligned_col_w = (shortcut_col_w > 0.0).then_some(shortcut_col_w);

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
            let shortcut_w: f32 = if !item.disabled && item.effective_shortcut_spec().is_some() {
                16.0 + shortcut_col_w
            } else if !item.disabled && !item.shortcut.is_empty() {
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
        let popup_height = items_height + OVERFLOW_POPUP_PAD_Y * 2.0 + 2.0;

        let vp = if viewport.x > 0.0 && viewport.y > 0.0 {
            viewport
        } else {
            self.ctx.viewport
        };
        let full_viewport = Rect::new(0.0, 0.0, vp.x.max(0.0), vp.y.max(0.0));
        let min_height = (MENU_ITEM_HEIGHT * 3.0 + OVERFLOW_POPUP_PAD_Y * 2.0).min(popup_height);
        let placed: PlacedPopup = place_adaptive_popup(
            anchor_rect,
            Vec2::new(popup_width, popup_height),
            Vec2::new(popup_width, min_height),
            full_viewport,
            Placement::BottomEnd,
            OVERFLOW_POPUP_VIEWPORT_MARGIN,
        );
        let rect = placed.rect;

        let popup_key = overflow_menu_popup_key(trigger_key);
        let effective_popup_key = self.scoped_key(popup_key);
        if self.overlays.is_dismissed(effective_popup_key) {
            self.declared_overlays.insert(effective_popup_key);
            return None;
        }
        let effective_trigger_key = self.scoped_key(trigger_key);
        let mut entry = OverlayEntry::menu(effective_popup_key, effective_trigger_key, rect);
        // 溢出菜单由调用方显式传入 `anchor_rect` 定位，且部分无头测试场景仅渲染弹层而不挂载触发器节点；
        // 清除 `lifecycle_anchor` 防止 `OverlayManager::prune_anchors` 误裁。
        entry.lifecycle_anchor = None;

        let scroll_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(
                0.0,
                OVERFLOW_POPUP_PAD_Y,
                0.0,
                OVERFLOW_POPUP_PAD_Y,
            ))
            .gap(0.0);

        let slide_edge =
            crate::overlay_motion::slide_edge_from_placement(Some(placed.chosen_placement));
        let popup_node = self.overlay_layer(popup_key, entry, |overlay| {
            let overlay_node = overlay.parent;
            let overlay_z = overlay.z_base;
            overlay.popup_slide_scope(popup_key, rect, slide_edge, |scope_ui| {
                let popup_chrome = SurfaceChrome::overlay(Rect::ZERO, overlay_z)
                    .with_node(effective_popup_key)
                    .with_radius(MENU_RADIUS)
                    .with_elevation(OverlayElevationTier::Menu);
                scope_ui.pending.push(crate::PendingWidget {
                    key: effective_popup_key,
                    node: overlay_node,
                    spec: crate::WidgetSpec::SurfaceChrome(popup_chrome),
                    z_base: overlay_z,
                    depth_z: crate::container_depth_z_offset(overlay_z, 0),
                });

                let clip_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0))
                    .flags(NodeFlags::CLIP)
                    .radius(MENU_RADIUS);
                scope_ui.container(mix_key(popup_key, 0x434C_4950), clip_desc, |popup_root| {
                    popup_root.scroll_view(
                        mix_key(popup_key, 0x5343_524C),
                        ScrollViewConfig::vertical()
                            .layout(scroll_desc)
                            .adaptive(true)
                            .persistence(unbound_widgets::ScrollPersistence::Ephemeral),
                        |popup| {
                            for (idx, item) in items.iter().enumerate() {
                                if item.separator {
                                    let sep_row_key =
                                        mix_key(popup_key, 0x5e9a_0000u64 ^ (idx as u64));
                                    let mut sep_row = RawNodeDesc::container()
                                        .column()
                                        .justify(Justify::Center)
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(OVERFLOW_SEPARATOR_HEIGHT))
                                        .padding(Edges::ltrb(8.0, 4.0, 8.0, 4.0));
                                    sep_row.flex_shrink = 0.0;
                                    popup.container(sep_row_key, sep_row, |row| {
                                        row.divider(
                                            mix_key(sep_row_key, 0xd171de),
                                            DividerDesc::rule(),
                                        );
                                    });
                                    continue;
                                }

                                let item_key = overflow_menu_item_key(trigger_key, idx);

                                if item.disabled {
                                    popup.declare_semantics(
                                        item_key,
                                        SemanticIntent::new(Role::MenuItem, item.label.clone())
                                            .with_disabled(true),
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
                                        fill_hover: unbound_theme::Token::HOVER,
                                        fill_pressed: unbound_theme::Token::PRESSED,
                                        fill_disabled: unbound_theme::Token::NONE,
                                        border: unbound_theme::Token::NONE,
                                        label: unbound_theme::Token::TEXT_PRIMARY,
                                        label_disabled: unbound_theme::Token::ON_DISABLED,
                                        focus_ring: unbound_theme::Token::NONE,
                                    }
                                };

                                let shortcut_spec = item.effective_shortcut_spec();
                                let content_left = OVERFLOW_ITEM_INSET_X + 12.0;
                                let content_right =
                                    (popup_width - OVERFLOW_ITEM_INSET_X - 12.0).max(content_left);
                                let full_label_w: f32 = item
                                    .label
                                    .chars()
                                    .map(|c| if c.is_ascii() { 8.0 } else { 14.5 })
                                    .sum();
                                let arb = arbitrate_row_shortcut_aligned(
                                    content_left,
                                    content_right,
                                    0.0,
                                    MENU_ITEM_HEIGHT,
                                    full_label_w,
                                    shortcut_spec.as_ref(),
                                    dialect,
                                    KbdSize::Xs,
                                    KbdVariant::Plain,
                                    0,
                                    aligned_col_w,
                                    None,
                                );
                                let display_label =
                                    ellipsize_overflow_menu_label(&item.label, arb.label_max_width);

                                let mut btn = ButtonDesc::label(display_label)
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
                                popup.container(item_box_key, row_desc, |row| {
                                    let mut item_layout = RawNodeDesc::container();
                                    item_layout.width = Dim::percent(100.0);
                                    item_layout.height =
                                        Dim::px(MENU_ITEM_HEIGHT - 2.0 * OVERFLOW_ITEM_INSET_Y);
                                    let shortcut_hint_z = btn.z.saturating_add(2);
                                    row.add_with_layout(item_key, item_layout, btn);
                                    if let Some(mut hint_desc) = arb.shortcut_hint {
                                        hint_desc.z = shortcut_hint_z;
                                        let slot_w = (content_right - hint_desc.rect.origin.x)
                                            .max(hint_desc.rect.size.x);
                                        let hint_node_layout =
                                            RawNodeDesc::container().absolute().bounds(
                                                hint_desc.rect.origin.x,
                                                hint_desc.rect.origin.y,
                                                slot_w,
                                                hint_desc.rect.size.y,
                                            );
                                        row.add_with_layout(
                                            mix_key(item_key, 0x5c07),
                                            hint_node_layout,
                                            OverflowShortcutHintWidget(hint_desc),
                                        );
                                    }
                                });
                            }
                        },
                    );
                });
            });
        });

        Some(popup_node)
    }
}

/// 在溢出菜单主文案超过仲裁可读宽度时按字符估算尾端省略，保证与右侧统一快捷键列永不重叠。
fn ellipsize_overflow_menu_label(text: &str, max_w: f32) -> String {
    if max_w <= 0.0 || text.is_empty() {
        return String::new();
    }
    let char_w = |c: char| if c.is_ascii() { 8.0 } else { 14.5 };
    let total_w: f32 = text.chars().map(char_w).sum();
    if total_w <= max_w {
        return text.to_owned();
    }
    let ellipsis_w = 10.0;
    if max_w <= ellipsis_w {
        return "…".to_owned();
    }
    let mut acc = 0.0;
    let mut out = String::new();
    for ch in text.chars() {
        let w = char_w(ch);
        if acc + w + ellipsis_w > max_w {
            break;
        }
        out.push(ch);
        acc += w;
    }
    out.push('…');
    out
}

/// 溢出菜单行尾快捷键提示声明式适配器（委托至 [`emit_shortcut_hint`]，无热区穿透点击）。
#[derive(Clone, Debug)]
struct OverflowShortcutHintWidget(ShortcutHintDesc);

impl UiWidget for OverflowShortcutHintWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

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
                    "紧凑分组", // lang-ok: zh-CN settings layout test sample
                    "",
                    true,
                    |card| {
                        card.settings_row(ROW_KEY, "紧凑开关项", "", |r, _| {
                            // lang-ok: zh-CN settings layout test sample
                            r.text_muted(0x9010_0010, "开", 12.0); // lang-ok: zh-CN settings layout test sample
                        });
                        card.custom_row(CUSTOM_KEY, |r| {
                            r.text_primary(0x9010_0011, "自定义行", 13.0, 400); // lang-ok: zh-CN settings layout test sample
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
            .expect("紧凑分组头部节点应已挂载"); // lang-ok: zh-CN settings layout test sample
        let header = rt.world.get(header_id).expect("紧凑分组头部数据应存在"); // lang-ok: zh-CN settings layout test sample
        assert_eq!(header.desc.min_height, Dim::px(40.0));
        assert_eq!(header.desc.padding.left, 14.0);
        assert_eq!(header.desc.padding.right, 14.0);

        let body_clip_id = rt
            .world
            .find_key(mix_key(EXPANDER_KEY, 0xe49a_c119))
            .expect("展开体裁剪容器应已挂载"); // lang-ok: zh-CN settings layout test sample
        let body_clip = rt
            .world
            .get(body_clip_id)
            .expect("展开体裁剪容器数据应存在"); // lang-ok: zh-CN settings layout test sample
        assert_eq!(
            body_clip.desc.fill,
            u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw())
        );

        let row_id = rt.world.find_key(ROW_KEY).expect("紧凑设置行容器应已挂载"); // lang-ok: zh-CN settings layout test sample
        let row = rt.world.get(row_id).expect("紧凑设置行数据应存在"); // lang-ok: zh-CN settings layout test sample
        assert_eq!(row.desc.padding.left, 16.0);
        assert_eq!(row.desc.padding.right, 16.0);
        assert_eq!(row.desc.padding.top, 10.0);

        let custom_id = rt
            .world
            .find_key(CUSTOM_KEY)
            .expect("紧凑自定义行容器应已挂载"); // lang-ok: zh-CN settings layout test sample
        let custom = rt.world.get(custom_id).expect("紧凑自定义行数据应存在"); // lang-ok: zh-CN settings layout test sample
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
                let mut desc = SelectDesc::new(Rect::ZERO, vec!["横向".into(), "纵向".into()]); // lang-ok: zh-CN settings layout test sample
                desc.initial_selection = Some(0);
                ui.select_action_with_layout(SELECT_KEY, layout, desc, Pick);
            }
        }

        let mut rt = AppRuntime::new(SelectLayoutApp, Vec2::new(380.0, 200.0));
        let _ = rt.frame(0.0);

        let node_id = rt
            .world
            .find_key(SELECT_KEY)
            .expect("带自定义布局的下拉选择节点应已挂载"); // lang-ok: zh-CN settings layout test sample
        let node = rt.world.get(node_id).expect("下拉选择节点数据应存在"); // lang-ok: zh-CN settings layout test sample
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
                        .z_index(unbound_abi::LayerDepth::tier(
                            unbound_abi::LayerTier::ModalStack,
                            0,
                        ))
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

    #[test]
    fn semantic_settings_containers_enforce_phase1_geometry_icon_slots_and_expander_body() {
        const PAGE_KEY: u64 = 0x9020_0001;
        const SEC1_KEY: u64 = 0x9020_0010;
        const SEC2_KEY: u64 = 0x9020_0020;
        const CARD_ICONLESS_KEY: u64 = 0x9020_0011;
        const CARD_TOGGLE_KEY: u64 = 0x9020_0012;
        const CARD_DRILL_KEY: u64 = 0x9020_0013;
        const EXPANDER_KEY: u64 = 0x9020_0021;
        const EXP_ROW_1: u64 = 0x9020_0022;
        const EXP_ROW_2: u64 = 0x9020_0023;
        const EXP_CUSTOM: u64 = 0x9020_0024;

        struct SemanticSettingsApp;
        impl Application for SemanticSettingsApp {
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
                ui.settings_page(PAGE_KEY, |page| {
                    page.section(SEC1_KEY, "Display & Security", |sec| {
                        sec.card(
                            CARD_ICONLESS_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Rename this PC",
                            "Explicitly iconless banner card",
                            |r, _| {
                                r.text_muted(0x9020_0101, "Rename", 14.0);
                            },
                        );
                        sec.toggle_card(
                            CARD_TOGGLE_KEY,
                            SettingsIconSlot::status_ok(unbound_widgets::WidgetIcon::fluent(
                                FluentIcon::Shield,
                            )),
                            "Protection status",
                            "No action needed",
                            |r, _| {
                                r.text_muted(0x9020_0102, "On", 14.0);
                            },
                        );
                        sec.drill_in_card(
                            CARD_DRILL_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Settings),
                            "Advanced display",
                            "Refresh rate and color profile",
                            |_, _| {},
                        );
                    });

                    page.section(SEC2_KEY, "Color & Personalization", |sec| {
                        sec.expander(
                            EXPANDER_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Settings),
                            "Accent color",
                            "Choose manual or automatic accent",
                            true,
                            |body| {
                                body.row(EXP_ROW_1, "Show accent on title bars", "", |r, _| {
                                    r.text_muted(0x9020_0201, "Off", 14.0);
                                });
                                body.property_row(EXP_ROW_2, "Current hex", "#0067C0");
                                body.custom_row(EXP_CUSTOM, |r| {
                                    r.text_primary(0x9020_0202, "Custom swatch strip", 14.0, 400);
                                });
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(SemanticSettingsApp, Vec2::new(1280.0, 900.0));
        let _ = rt.frame(0.0);

        // 1. SettingsPage: 1000px 限宽 + 32px 分节间距
        let page_node = rt.world.get(rt.world.find_key(PAGE_KEY).unwrap()).unwrap();
        assert_eq!(page_node.desc.max_width, Dim::px(1000.0));
        assert_eq!(page_node.desc.gap_row, 32.0);

        // 2. SettingsSection: 8px 节标题到首卡 + 3px 同节卡片组间距
        let sec1_node = rt.world.get(rt.world.find_key(SEC1_KEY).unwrap()).unwrap();
        assert_eq!(sec1_node.desc.gap_row, 8.0);
        let stack1_node = rt
            .world
            .get(rt.world.find_key(mix_key(SEC1_KEY, 0x5ec7_0002)).unwrap())
            .unwrap();
        assert_eq!(stack1_node.desc.gap_row, 3.0);

        // 3. 显式无图标行：左缩进 17px、普通设置卡片右对齐 17px、最小高 69px
        let iconless_row = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(CARD_ICONLESS_KEY, 0xca2d_0001))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(iconless_row.desc.padding.left, 17.0);
        assert_eq!(iconless_row.desc.padding.right, 17.0);
        assert_eq!(iconless_row.desc.min_height, Dim::px(69.0));

        // 4. 含开关 + L2 状态徽章卡：左起 17px 图标槽 + 最小高 70px
        let toggle_row = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(CARD_TOGGLE_KEY, 0xca2d_0001))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(toggle_row.desc.padding.left, 17.0);
        assert_eq!(toggle_row.desc.min_height, Dim::px(70.0));

        // 5. 钻入卡：69px 最小高 + 祖先悬停冒泡
        let drill_node = rt
            .world
            .get(rt.world.find_key(CARD_DRILL_KEY).unwrap())
            .unwrap();
        assert_eq!(drill_node.desc.min_height, Dim::px(69.0));
        assert_ne!(
            drill_node.desc.flags & NodeFlags::RECEIVE_ANCESTOR_HOVER.bits(),
            0
        );

        // 6. SettingsExpander：单一外框 [4,4,4,4] + 1px 描边 + CLIP + 唯一 1px 头体分隔线 + 68px 头卡 + 50px 子行
        let exp_outer = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(EXPANDER_KEY, 0xe49a_ca2d))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(exp_outer.desc.fill, 0);
        assert_eq!(exp_outer.desc.radius, [4.0, 4.0, 4.0, 4.0]);
        assert_eq!(exp_outer.desc.border_width, 1.0);
        assert_eq!(exp_outer.desc.gap_row, 0.0);
        assert_ne!(exp_outer.desc.flags & NodeFlags::CLIP.bits(), 0);

        let exp_header = rt
            .world
            .get(rt.world.find_key(EXPANDER_KEY).unwrap())
            .unwrap();
        assert_eq!(exp_header.desc.min_height, Dim::px(68.0));
        assert_eq!(exp_header.desc.border_width, 0.0);
        assert_eq!(exp_header.desc.radius, [3.0, 3.0, 0.0, 0.0]);

        let exp_body_clip = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(EXPANDER_KEY, 0xe49a_c119))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(exp_body_clip.desc.border_width, 0.0);
        assert_eq!(exp_body_clip.desc.radius, [0.0, 0.0, 3.0, 3.0]);

        assert!(
            rt.world
                .find_key(mix_key(EXPANDER_KEY, 0xe49a_d170))
                .is_some(),
            "expander must insert a single 1px header-body divider"
        );

        let exp_row1 = rt.world.get(rt.world.find_key(EXP_ROW_1).unwrap()).unwrap();
        assert_eq!(exp_row1.desc.padding.left, 59.0);
        assert_eq!(exp_row1.desc.padding.right, 45.0);
        assert_eq!(exp_row1.desc.min_height, Dim::px(50.0));

        let exp_row2 = rt.world.get(rt.world.find_key(EXP_ROW_2).unwrap()).unwrap();
        assert_eq!(exp_row2.desc.padding.left, 59.0);
        assert_eq!(exp_row2.desc.padding.right, 45.0);
        assert!(
            rt.world.find_key(mix_key(EXP_ROW_2, 0xd171de)).is_some(),
            "expander body must auto-insert full-bleed 1px divider between child rows"
        );

        let exp_custom = rt
            .world
            .get(rt.world.find_key(EXP_CUSTOM).unwrap())
            .unwrap();
        assert_eq!(exp_custom.desc.padding.left, 59.0);
        assert_eq!(exp_custom.desc.padding.right, 45.0);
        assert!(
            rt.world.find_key(mix_key(EXP_CUSTOM, 0xd171de)).is_some(),
            "expander custom_row must also auto-insert 1px divider"
        );
    }

    #[test]
    fn settings_card_control_low_salts_do_not_collide_with_internal_nodes() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        enum TestAction {
            Source,
            Probe,
            Target,
        }

        struct TestApp {
            actions: Vec<TestAction>,
        }

        impl Application for TestApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Click { .. }) {
                    if let Some(act) = event.action::<TestAction>(ctx) {
                        self.actions.push(act);
                    }
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.settings_section(100, "Paths", |sec| {
                    sec.card_group(101, |grp| {
                        grp.card(
                            210,
                            SettingsIconSlot::fluent(FluentIcon::Folder),
                            "Source",
                            "Pick source",
                            |ui, k| {
                                ui.row_center(mix_key(k, 1), 8.0, |row| {
                                    row.button_action(
                                        mix_key(k, 2),
                                        ButtonDesc::label("Pick Source"),
                                        TestAction::Source,
                                    );
                                    row.button_action(
                                        mix_key(k, 3),
                                        ButtonDesc::label("Probe"),
                                        TestAction::Probe,
                                    );
                                });
                            },
                        );
                        grp.card(
                            220,
                            SettingsIconSlot::fluent(FluentIcon::Drive),
                            "Target",
                            "Pick target",
                            |ui, k| {
                                ui.button_action(
                                    mix_key(k, 1),
                                    ButtonDesc::label("Pick Target"),
                                    TestAction::Target,
                                );
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(
            TestApp {
                actions: Vec::new(),
            },
            Vec2::new(1000.0, 700.0),
        );
        rt.frame(0.0);

        let src_key = mix_key(mix_key(210, 0xca2d_0001), 2);
        let probe_key = mix_key(mix_key(210, 0xca2d_0001), 3);
        let dst_key = mix_key(mix_key(220, 0xca2d_0001), 1);

        let src_rect = rt.widget_rect(src_key).expect("source button rect");
        let probe_rect = rt.widget_rect(probe_key).expect("probe button rect");
        let dst_rect = rt.widget_rect(dst_key).expect("target button rect");

        for pt in [src_rect.center(), probe_rect.center(), dst_rect.center()] {
            use crate::PointerButton;
            rt.pointer_move(pt);
            rt.pointer_down(pt, PointerButton::Left);
            rt.pointer_up(pt, PointerButton::Left);
        }

        assert_eq!(
            rt.app().actions,
            vec![TestAction::Source, TestAction::Probe, TestAction::Target]
        );
    }

    #[test]
    fn settings_card_divider_sidebar_padding_and_compact_expander_single_frame() {
        const SIDEBAR_KEY: u64 = 500;
        const MULTI_CARD_KEY: u64 = 510;
        const ROW_A_KEY: u64 = 511;
        const ROW_B_KEY: u64 = 512;
        const COMPACT_EXP_KEY: u64 = 520;
        const COMPACT_ROW_1: u64 = 521;
        const COMPACT_ROW_2: u64 = 522;

        struct TestApp;
        impl Application for TestApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.row_start(1, 0.0, |root| {
                    root.settings_sidebar_pane(SIDEBAR_KEY, "Settings", |_| {}, |_| {});
                    root.settings_page(2, |page| {
                        page.section(3, "General", |sec| {
                            sec.card_surface(MULTI_CARD_KEY, |card| {
                                card.row(ROW_A_KEY, "Row A", "", |_, _| {});
                                card.row(ROW_B_KEY, "Row B", "", |_, _| {});
                            });
                        });
                        page.view.settings_expander_compact(
                            COMPACT_EXP_KEY,
                            None,
                            "Compact Expander",
                            "Subtitle",
                            true,
                            |card| {
                                card.row(COMPACT_ROW_1, "Sub 1", "", |_, _| {});
                                card.row(COMPACT_ROW_2, "Sub 2", "", |_, _| {});
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(TestApp, Vec2::new(1000.0, 700.0));
        rt.frame(0.0);

        // 1. 侧栏对称消费 SETTINGS_SIDEBAR_PADDING_X = 12.0px
        let sb = rt
            .world
            .get(rt.world.find_key(SIDEBAR_KEY).unwrap())
            .unwrap();
        let expected_pad = unbound_theme::typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
        assert_eq!(sb.desc.padding.left, expected_pad);
        assert_eq!(sb.desc.padding.right, expected_pad);

        // 2. 常规多行 SettingsCard 与 Compact Expander 均发射 SETTINGS_CARD_DIVIDER + Line + NO_AA
        for (label, div_key) in [
            ("multi-row card", mix_key(ROW_B_KEY, 0xd171de)),
            (
                "compact expander header seam",
                mix_key(COMPACT_EXP_KEY, 0xe49a_d170),
            ),
            (
                "compact expander child seam",
                mix_key(COMPACT_ROW_2, 0xd171de),
            ),
        ] {
            assert!(
                rt.world.find_key(div_key).is_some(),
                "{label} divider node missing"
            );
        }
        let settings_lines: Vec<_> = rt
            .host_primitives()
            .iter()
            .filter(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && p.fill_token_or_uv
                        == u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
            })
            .collect();
        assert_eq!(
            settings_lines.len(),
            3,
            "expected 3 SETTINGS_CARD_DIVIDER Line primitives (multi-row + header seam + child seam)"
        );
        for line in settings_lines {
            assert_ne!(
                ((line.prim_type_and_flags >> 16) as u16)
                    & unbound_gpu::data::PrimFlags::NO_AA.bits(),
                0,
                "SETTINGS_CARD_DIVIDER line must carry PrimFlags::NO_AA"
            );
        }

        // 3. 通用 DividerDesc::rule() 仍保持 Token::DIVIDER 且不设 NO_AA
        let generic = DividerDesc::rule();
        assert_eq!(generic.rule_token, None);
        assert!(!generic.no_aa);

        // 4. Compact Expander 同样收口为单外框
        let outer = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(COMPACT_EXP_KEY, 0xe49a_ca2d))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(outer.desc.fill, 0);
        assert_eq!(outer.desc.radius, [4.0, 4.0, 4.0, 4.0]);
        assert_eq!(outer.desc.border_width, 1.0);
        assert_eq!(outer.desc.gap_row, 0.0);
        assert_ne!(outer.desc.flags & NodeFlags::CLIP.bits(), 0);
        let header = rt
            .world
            .get(rt.world.find_key(COMPACT_EXP_KEY).unwrap())
            .unwrap();
        assert_eq!(header.desc.border_width, 0.0);
        let body_clip = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(COMPACT_EXP_KEY, 0xe49a_c119))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(body_clip.desc.border_width, 0.0);
    }

    #[test]
    fn settings_expander_hover_zero_size_delta_border_only_outer_and_hover_border() {
        const EXP_KEY: u64 = 0x9020_0001;
        const SUB_ROW_1_KEY: u64 = 0x9020_0002;
        const SUB_ROW_2_KEY: u64 = 0x9020_0003;

        struct HoverExpanderApp {
            expanded: bool,
        }
        impl Application for HoverExpanderApp {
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
                ui.settings_expander(
                    EXP_KEY,
                    Some(FluentIcon::Settings),
                    "Display",
                    "Brightness and night light",
                    self.expanded,
                    |card| {
                        card.row(SUB_ROW_1_KEY, "Night light", "", |_, _| {});
                        card.row(SUB_ROW_2_KEY, "HDR", "", |_, _| {});
                    },
                );
            }
        }

        // ---- A. 展开态：外框锁定静息 CARD_BORDER，仅折叠头底色与折叠头底部分隔线响应悬停 ----
        let mut rt = AppRuntime::new(HoverExpanderApp { expanded: true }, Vec2::new(640.0, 360.0));
        let _ = rt.frame(0.0);

        let outer_key = mix_key(EXP_KEY, 0xe49a_ca2d);
        let body_clip_key = mix_key(EXP_KEY, 0xe49a_c119);
        let header_divider_key = mix_key(EXP_KEY, 0xe49a_d170);

        let idle_outer_rect = rt.widget_rect(outer_key).expect("outer rect");
        let idle_header_rect = rt.widget_rect(EXP_KEY).expect("header rect");
        let idle_body_rect = rt.widget_rect(body_clip_key).expect("body rect");
        let idle_header_div_rect = rt
            .widget_rect(header_divider_key)
            .expect("header divider rect");

        // 1. 静态态外框无填充仅 1px 描边（走 PrimType::Stroke），避免与子容器半透明薄纱双层叠加。
        let outer_idle = rt.world.get(rt.world.find_key(outer_key).unwrap()).unwrap();
        assert_eq!(outer_idle.desc.fill, 0);
        assert_eq!(
            outer_idle.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );
        assert_eq!(outer_idle.desc.border_width, 1.0);
        assert_eq!(outer_idle.desc.radius, [4.0, 4.0, 4.0, 4.0]);
        assert_ne!(outer_idle.desc.flags & NodeFlags::CLIP.bits(), 0);

        let idle_outer_stroke = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Stroke
                    && (p.size[0] - idle_outer_rect.size.x).abs() < 0.5
                    && (p.size[1] - idle_outer_rect.size.y).abs() < 0.5
            })
            .expect("outer expander frame must emit border-only PrimType::Stroke");
        assert_eq!(idle_outer_stroke.fill_token_or_uv, 0);
        assert_eq!(
            idle_outer_stroke.border_token_or_tex,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );

        // 子容器内缩于 1px 外框内缘，且头/体采用同心内圆角避免覆盖 1px 描边。
        assert!((idle_header_rect.origin.x - (idle_outer_rect.origin.x + 1.0)).abs() < 0.5);
        assert!((idle_header_rect.origin.y - (idle_outer_rect.origin.y + 1.0)).abs() < 0.5);
        assert!((idle_header_rect.size.x - (idle_outer_rect.size.x - 2.0)).abs() < 0.5);
        assert!((idle_body_rect.origin.x - (idle_outer_rect.origin.x + 1.0)).abs() < 0.5);
        assert!((idle_body_rect.size.x - (idle_outer_rect.size.x - 2.0)).abs() < 0.5);

        // 2. 展开态悬停在头部卡片：物理尺寸严格 0x0px 零扩缩，外框锁定静息 CARD_BORDER，
        //    折叠头切换 CARD_BG_HOVER 底色，折叠头底部分隔线加深为 CARD_BORDER_HOVER_BOTTOM，
        //    展开体底色保持 EXPANDER_CONTENT_BG 且子行分隔线保持 SETTINGS_CARD_DIVIDER。
        let _ = rt.pointer_move(idle_header_rect.center());
        let _ = rt.frame(0.016);

        let hover_outer_rect = rt.widget_rect(outer_key).expect("hovered outer rect");
        let hover_header_rect = rt.widget_rect(EXP_KEY).expect("hovered header rect");
        assert_eq!(idle_outer_rect.size, hover_outer_rect.size);
        assert_eq!(idle_header_rect.size, hover_header_rect.size);

        let outer_hover = rt.world.get(rt.world.find_key(outer_key).unwrap()).unwrap();
        assert_eq!(outer_hover.desc.fill, 0);
        assert_eq!(
            outer_hover.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );
        let header_hover = rt.world.get(rt.world.find_key(EXP_KEY).unwrap()).unwrap();
        assert_eq!(
            header_hover.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_HOVER.raw())
        );
        let body_hover = rt
            .world
            .get(rt.world.find_key(body_clip_key).unwrap())
            .unwrap();
        assert_eq!(
            body_hover.desc.fill,
            u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw())
        );

        let hover_outer_stroke = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Stroke
                    && (p.size[0] - hover_outer_rect.size.x).abs() < 0.5
                    && (p.size[1] - hover_outer_rect.size.y).abs() < 0.5
            })
            .expect("hovered outer expander frame must emit border-only PrimType::Stroke");
        assert_eq!(hover_outer_stroke.fill_token_or_uv, 0);
        assert_eq!(
            hover_outer_stroke.border_token_or_tex,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );

        let header_div_hover_line = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && (p.local_pos[1] - idle_header_div_rect.origin.y).abs() < 1.5
            })
            .expect("expanded hover must emit header bottom divider line");
        assert_eq!(
            header_div_hover_line.fill_token_or_uv,
            u32::from(unbound_theme::Token::CARD_BORDER_HOVER_BOTTOM.raw())
        );
        assert_ne!(
            ((header_div_hover_line.prim_type_and_flags >> 16) as u16)
                & unbound_gpu::data::PrimFlags::NO_AA.bits(),
            0
        );
        let body_child_div_lines = rt
            .host_primitives()
            .iter()
            .filter(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && p.fill_token_or_uv
                        == u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
            })
            .count();
        assert_eq!(
            body_child_div_lines, 1,
            "expanded body inner row divider must remain resting SETTINGS_CARD_DIVIDER"
        );

        // 3. 展开态按下折叠头：物理尺寸严格 0x0px，外框仍锁定 CARD_BORDER，折叠头切换 CARD_BG_PRESSED 底色，展开体零变化。
        let _ = rt.pointer_down(idle_header_rect.center(), crate::PointerButton::Left);
        let _ = rt.frame(0.032);
        let pressed_outer_rect = rt.widget_rect(outer_key).expect("pressed outer rect");
        let pressed_header_rect = rt.widget_rect(EXP_KEY).expect("pressed header rect");
        assert_eq!(idle_outer_rect.size, pressed_outer_rect.size);
        assert_eq!(idle_header_rect.size, pressed_header_rect.size);
        let outer_pressed = rt.world.get(rt.world.find_key(outer_key).unwrap()).unwrap();
        assert_eq!(
            outer_pressed.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );
        let header_pressed = rt.world.get(rt.world.find_key(EXP_KEY).unwrap()).unwrap();
        assert_eq!(
            header_pressed.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
        );
        assert!(
            rt.host_primitives().iter().any(|p| {
                p.fill_token_or_uv == u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
                    && (p.size[0] - pressed_header_rect.size.x).abs() < 0.5
                    && (p.size[1] - pressed_header_rect.size.y).abs() < 0.5
            }),
            "expanded pressed header must emit CARD_BG_PRESSED fill primitive"
        );

        // 4. 松开并移离折叠头：底色与底部分隔线完整恢复静息态，无残留高亮。
        let _ = rt.pointer_up(idle_header_rect.center(), crate::PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(620.0, 340.0));
        let _ = rt.frame(0.048);
        let header_left = rt.world.get(rt.world.find_key(EXP_KEY).unwrap()).unwrap();
        assert_eq!(
            header_left.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG.raw())
        );
        let header_div_rest_line = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && (p.local_pos[1] - idle_header_div_rect.origin.y).abs() < 1.5
            })
            .expect("header bottom divider must exist after pointer leave");
        assert_eq!(
            header_div_rest_line.fill_token_or_uv,
            u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
        );

        // ---- B. 折叠态：沿用外框悬停描边 CARD_BORDER -> CARD_BORDER_HOVER ----
        let mut rt_collapsed = AppRuntime::new(
            HoverExpanderApp { expanded: false },
            Vec2::new(640.0, 360.0),
        );
        let _ = rt_collapsed.frame(0.0);
        let collapsed_outer_rect = rt_collapsed
            .widget_rect(outer_key)
            .expect("collapsed outer rect");
        let collapsed_header_rect = rt_collapsed
            .widget_rect(EXP_KEY)
            .expect("collapsed header rect");

        let _ = rt_collapsed.pointer_move(collapsed_header_rect.center());
        let _ = rt_collapsed.frame(0.016);
        assert_eq!(
            collapsed_outer_rect.size,
            rt_collapsed
                .widget_rect(outer_key)
                .expect("collapsed hovered outer rect")
                .size
        );
        let collapsed_outer_hover = rt_collapsed
            .world
            .get(rt_collapsed.world.find_key(outer_key).unwrap())
            .unwrap();
        assert_eq!(
            collapsed_outer_hover.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
        );
        let collapsed_stroke = rt_collapsed
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Stroke
                    && (p.size[0] - collapsed_outer_rect.size.x).abs() < 0.5
                    && (p.size[1] - collapsed_outer_rect.size.y).abs() < 0.5
            })
            .expect("collapsed hovered outer frame must emit Stroke");
        assert_eq!(
            collapsed_stroke.border_token_or_tex,
            u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
        );
        let collapsed_header_hover = rt_collapsed
            .world
            .get(rt_collapsed.world.find_key(EXP_KEY).unwrap())
            .unwrap();
        assert_eq!(
            collapsed_header_hover.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_HOVER.raw())
        );

        let _ =
            rt_collapsed.pointer_down(collapsed_header_rect.center(), crate::PointerButton::Left);
        let _ = rt_collapsed.frame(0.032);
        assert_eq!(
            collapsed_header_rect.size,
            rt_collapsed
                .widget_rect(EXP_KEY)
                .expect("collapsed pressed header rect")
                .size
        );
        let collapsed_header_pressed = rt_collapsed
            .world
            .get(rt_collapsed.world.find_key(EXP_KEY).unwrap())
            .unwrap();
        assert_eq!(
            collapsed_header_pressed.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
        );
    }

    #[test]
    fn drill_in_cards_use_card_bg_hover_and_pressed_tokens() {
        const PAGE_KEY: u64 = 0x9021_0001;
        const SEC_KEY: u64 = 0x9021_0002;
        const DRILL_KEY: u64 = 0x9021_0010;
        const WIN11_DRILL_KEY: u64 = 0x9021_0020;

        struct DrillInCardsApp;
        impl Application for DrillInCardsApp {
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
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(PAGE_KEY, |page| {
                    page.section(SEC_KEY, "Navigation", |sec| {
                        sec.drill_in_card(
                            DRILL_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Settings),
                            "System",
                            "Display and power",
                            |_, _| {},
                        );
                    });
                    page.view.win11_drill_in_card(
                        WIN11_DRILL_KEY,
                        Some(FluentIcon::Settings),
                        "Personalization",
                        "Colors and themes",
                        Some("Light"),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(DrillInCardsApp, Vec2::new(640.0, 400.0));
        let _ = rt.frame(0.0);

        for card_key in [DRILL_KEY, WIN11_DRILL_KEY] {
            let rect = rt.widget_rect(card_key).expect("drill-in card rect");
            let rest = rt.world.get(rt.world.find_key(card_key).unwrap()).unwrap();
            assert_eq!(
                rest.desc.fill,
                u32::from(unbound_theme::Token::CARD_BG.raw())
            );
            assert_eq!(
                rest.desc.border_color,
                u32::from(unbound_theme::Token::CARD_BORDER.raw())
            );

            let _ = rt.pointer_move(rect.center());
            let _ = rt.frame(0.016);
            let hovered = rt.world.get(rt.world.find_key(card_key).unwrap()).unwrap();
            assert_eq!(
                hovered.desc.fill,
                u32::from(unbound_theme::Token::CARD_BG_HOVER.raw())
            );
            assert_eq!(
                hovered.desc.border_color,
                u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
            );

            let _ = rt.pointer_down(rect.center(), crate::PointerButton::Left);
            let _ = rt.frame(0.032);
            let pressed = rt.world.get(rt.world.find_key(card_key).unwrap()).unwrap();
            assert_eq!(
                pressed.desc.fill,
                u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
            );
            assert_eq!(
                pressed.desc.border_color,
                u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
            );

            let _ = rt.pointer_up(rect.center(), crate::PointerButton::Left);
            let _ = rt.pointer_move(Vec2::new(630.0, 390.0));
            let _ = rt.frame(0.048);
        }
    }

    #[test]
    fn full_width_settings_card_enforces_59px_17px_indent_header_action_and_right_alignment() {
        const PAGE_KEY: u64 = 0x9030_0001;
        const SEC_KEY: u64 = 0x9030_0010;
        const ICON_CARD_KEY: u64 = 0x9030_0020;
        const ICONLESS_CARD_KEY: u64 = 0x9030_0030;
        const ACTION_BTN_KEY: u64 = 0x9030_0025;
        const ICON_CONTENT_KEY: u64 = 0x9030_0026;
        const ICONLESS_CONTENT_KEY: u64 = 0x9030_0036;

        struct FullWidthCardApp;
        impl Application for FullWidthCardApp {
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
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(PAGE_KEY, |page| {
                    page.section(SEC_KEY, "Paths", |sec| {
                        sec.full_width_card_with_action(
                            ICON_CARD_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Folder),
                            "Source library",
                            "Select source folder to migrate",
                            |right, _| {
                                right.button(ACTION_BTN_KEY, ButtonDesc::label("Re-probe"));
                            },
                            |slot, _| {
                                let mut full_bar = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(32.0));
                                full_bar.flex_shrink = 0.0;
                                slot.container(ICON_CONTENT_KEY, full_bar, |_| {});
                            },
                        );
                        sec.full_width_card(
                            ICONLESS_CARD_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Target library",
                            "Select destination folder",
                            |slot, _| {
                                let mut full_bar = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(32.0));
                                full_bar.flex_shrink = 0.0;
                                slot.container(ICONLESS_CONTENT_KEY, full_bar, |_| {});
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(FullWidthCardApp, Vec2::new(900.0, 600.0));
        let _ = rt.frame(0.0);

        let icon_card_rect = rt.widget_rect(ICON_CARD_KEY).expect("icon card rect");
        let iconless_card_rect = rt
            .widget_rect(ICONLESS_CARD_KEY)
            .expect("iconless card rect");
        let icon_content_rect = rt
            .widget_rect(ICON_CONTENT_KEY)
            .expect("icon full-width content rect");
        let iconless_content_rect = rt
            .widget_rect(ICONLESS_CONTENT_KEY)
            .expect("iconless full-width content rect");
        let action_btn_rect = rt.widget_rect(ACTION_BTN_KEY).expect("header action rect");

        // 1. 有图标双行全宽卡下行左缩进严格 59px（1px 边框 + 59px 内容槽内边距）。
        let icon_indent = icon_content_rect.origin.x - (icon_card_rect.origin.x + 1.0);
        assert!(
            (icon_indent - 59.0).abs() < 0.5,
            "expected 59px left indent with icon, got {icon_indent}"
        );

        // 2. 无图标双行全宽卡下行左缩进严格 17px（1px 边框 + 17px 内容槽内边距）。
        let iconless_indent = iconless_content_rect.origin.x - (iconless_card_rect.origin.x + 1.0);
        assert!(
            (iconless_indent - 17.0).abs() < 0.5,
            "expected 17px left indent without icon, got {iconless_indent}"
        );

        // 3. 相邻双行全宽卡的内容区右缘严格齐平，且头部操作按钮位于下行内容上方。
        assert!(
            (icon_content_rect.max().x - iconless_content_rect.max().x).abs() < 0.5,
            "adjacent full-width cards must align right edges"
        );
        assert!(
            action_btn_rect.max().y <= icon_content_rect.origin.y + 0.5,
            "header_action must sit in upper header row above full-width content slot"
        );

        crate::testing::assert_headless_layout_invariants(&rt);
    }

    #[test]
    fn custom_row_and_row_between_enforce_min_width_zero_no_overflow() {
        const CARD_KEY: u64 = 0x9040_0001;
        const CUSTOM_ROW_KEY: u64 = 0x9040_0002;
        const ROW_BETWEEN_KEY: u64 = 0x9040_0003;
        const TRAILING_BTN_KEY: u64 = 0x9040_0004;

        struct OverflowGuardApp;
        impl Application for OverflowGuardApp {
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
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_card(CARD_KEY, |card| {
                    card.custom_row(CUSTOM_ROW_KEY, |row| {
                        row.row_between(ROW_BETWEEN_KEY, |rb| {
                            rb.col_grow(0x9040_0010, 2.0, |left| {
                                left.text_primary_wrap(
                                    0x9040_0011,
                                    "Very long description text that must wrap cleanly inside narrow settings cards without pushing trailing controls outside the card bounds",
                                    unbound_text::TextStyle::sized(14.0),
                                );
                            });
                            rb.button(TRAILING_BTN_KEY, ButtonDesc::label("Action"));
                        });
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(OverflowGuardApp, Vec2::new(480.0, 320.0));
        let _ = rt.frame(0.0);

        let custom_node = rt
            .world
            .get(rt.world.find_key(CUSTOM_ROW_KEY).unwrap())
            .unwrap();
        assert_eq!(custom_node.desc.min_width, Dim::px(0.0));
        let rb_node = rt
            .world
            .get(rt.world.find_key(ROW_BETWEEN_KEY).unwrap())
            .unwrap();
        assert_eq!(rb_node.desc.min_width, Dim::px(0.0));

        let card_rect = rt.widget_rect(CARD_KEY).expect("card rect");
        let btn_rect = rt.widget_rect(TRAILING_BTN_KEY).expect("button rect");
        assert!(
            btn_rect.max().x <= card_rect.max().x - 1.0 + 0.5,
            "trailing button must remain inside card right edge"
        );
        crate::testing::assert_headless_layout_invariants(&rt);
    }

    #[test]
    fn overflow_menu_popup_aligns_plain_shortcuts_in_left_aligned_right_column() {
        const TRIGGER_KEY: u64 = 0x9050_0001;

        struct OverflowShortcutAlignApp;
        impl Application for OverflowShortcutAlignApp {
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
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let items = vec![
                    MenuItem::action("Preferences").with_shortcut("Ctrl+,"),
                    MenuItem::action("Command Palette").with_shortcut("Ctrl+Shift+P"),
                    MenuItem::action(
                        "Extremely long overflow menu item label that exceeds popup max width",
                    )
                    .with_shortcut("Ctrl+K"),
                ];
                ui.overflow_menu_popup(
                    TRIGGER_KEY,
                    Rect::new(260.0, 20.0, 28.0, 28.0),
                    Vec2::new(640.0, 480.0),
                    &items,
                );
            }
        }

        let mut rt = AppRuntime::new(OverflowShortcutAlignApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        let popup_rect = rt
            .widget_rect(overflow_menu_popup_key(TRIGGER_KEY))
            .expect("overflow menu popup rect");
        let hint0 = rt
            .widget_rect(mix_key(overflow_menu_item_key(TRIGGER_KEY, 0), 0x5c07))
            .expect("short shortcut hint rect");
        let hint1 = rt
            .widget_rect(mix_key(overflow_menu_item_key(TRIGGER_KEY, 1), 0x5c07))
            .expect("long shortcut hint rect");
        let hint2 = rt
            .widget_rect(mix_key(overflow_menu_item_key(TRIGGER_KEY, 2), 0x5c07))
            .expect("overflow label shortcut hint rect");

        assert!(
            (hint0.origin.x - hint1.origin.x).abs() < 0.05
                && (hint1.origin.x - hint2.origin.x).abs() < 0.05,
            "all overflow menu shortcuts must share identical left-aligned column origin.x: {hint0:?}, {hint1:?}, {hint2:?}"
        );
        for (idx, h) in [hint0, hint1, hint2].into_iter().enumerate() {
            assert!(
                h.max().x <= popup_rect.max().x + 0.5,
                "shortcut hint #{idx} must stay within popup right edge: {h:?} vs {popup_rect:?}"
            );
        }
        crate::testing::assert_headless_layout_invariants(&rt);
    }
}
