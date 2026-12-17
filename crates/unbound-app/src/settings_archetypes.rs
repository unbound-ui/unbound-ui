//! lang-allow: 中文注释与文档
//! Win11 高频设置页面通用范式模板（Phase 1 实测对齐 `#1045` / `#1047`）。
//!
//! 本模块沉淀三类零下游语义、开箱即用的 Win11 设置页面范式，全部几何数值单一事实源来自
//! `unbound_theme::typography::geometry`：
//! - [`SettingsUpdateHero`]：无框更新状态 Hero 横幅（`96×96px` 状态大图标槽、`18px` 间距、
//!   `18px Semibold` 主标题 + `14px Regular` 副文案、右侧与下方 `1000px` 卡片 `0px` 齐平的
//!   `136×32px` 强调色主按钮、Checking 态 `293×3px` 进度条与零跳动原位禁用按钮、`14px` 底距）；
//! - [`SettingsHeroHeader`]：系统 / 网络 / 账户类页面顶部无框画布 Hero 概览摘要区；
//! - [`SettingsListToolbar`] + [`SettingsListItemCard`] + [`SettingsExpandableListItem`]：
//!   可管理列表页黄金范式（顶部 `367×32px` 搜索框 + 计数/筛选/排序双行工具栏、`10px` 距首卡、
//!   `69px` 非导航列表卡片 `24×24px` 图标槽 + `57px` 左缩进 + `|` 分隔元信息 + `40×40px` 三点更多触发器，
//!   以及基于 `SettingsExpander` 的可展开列表项）。

use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_theme::typography::{self, geometry as geo};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, ControlState, ProgressDesc, SettingsIconSlot,
    SettingsIconSlotWidget, ShellIconDesc, TextCtx, TextInputDesc, UiWidget, WidgetInputEvent,
    WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};

use crate::settings::{SettingsCardGroup, SettingsExpanderBody, SettingsPage, SettingsSection};
use crate::{KeyDiscriminator, NodeId, ViewBuilder, mix_key};

/// 使用 `" | "` 拼接非空元信息片段（对齐 Win11 列表项副标题格式，如 `1.2.0 | Publisher | 2026-12-10`）。
#[must_use]
pub fn format_settings_metadata(parts: &[String]) -> String {
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Win11 更新页无框 Hero 状态横幅描述符（严格对齐 `#1047` 实测几何）。
///
/// - 左侧 **`96×96px`** 状态大图标槽（Checking 态自动隐藏状态徽章）；
/// - 距右 **`18px`** 垂直居中主标题（`18px Semibold`）与副状态文案（`14px Regular`，Checking 态隐藏）；
/// - 最右侧与下方 `1000px` 卡片 `0px` 齐平的 **`136×32px`** 强调色主按钮；
/// - Checking 态在按钮左侧显示 **`293×3px`** 强调色进度条，主按钮保持 `136×32px` 原位禁用，**整页零布局跳动**；
/// - 容器底到下方分节标题间距 **`14px`**。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsUpdateHero {
    /// 左侧 `96×96px` 状态大图标槽（支持 `Standard` 与 `StatusBadge`）。
    pub icon: SettingsIconSlot,
    /// 大图标前景色令牌（默认 `Token::PRIMARY`）。
    pub icon_ink: Token,
    /// 主状态标题（`18px Semibold`）。
    pub title: String,
    /// 副状态文案（`14px Regular`；`checking == true` 时自动隐藏）。
    pub subtitle: String,
    /// 右侧强调色主按钮节点键。
    pub primary_button_key: u64,
    /// 右侧强调色主按钮文案。
    pub primary_button_label: String,
    /// 是否显式禁用主按钮（`checking == true` 时会自动置为禁用）。
    pub primary_button_disabled: bool,
    /// 是否处于检查中 / 忙碌态（隐藏状态徽章与副文案，在按钮左侧显示 `293×3px` 进度条，主按钮原位禁用）。
    pub checking: bool,
    /// 可选进度值（`None` 表示不定长进度条，`Some(0.0..=1.0)` 表示确定进度）。
    pub progress: Option<f32>,
    /// Hero 容器底到下方分节标题的间距（默认 `14.0px`）。
    pub bottom_gap: f32,
    /// 是否显示强调色检索定位高亮边框。
    pub highlighted: bool,
}

impl SettingsUpdateHero {
    /// 创建标准 Win11 更新页 Hero 状态横幅描述符。
    #[must_use]
    pub fn new(
        icon: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        primary_button_key: impl KeyDiscriminator,
        primary_button_label: impl Into<String>,
    ) -> Self {
        Self {
            icon,
            icon_ink: Token::PRIMARY,
            title: title.into(),
            subtitle: subtitle.into(),
            primary_button_key: primary_button_key.into_u64(),
            primary_button_label: primary_button_label.into(),
            primary_button_disabled: false,
            checking: false,
            progress: None,
            bottom_gap: geo::SETTINGS_UPDATE_HERO_BOTTOM_GAP,
            highlighted: false,
        }
    }

    /// 设置大图标前景色令牌。
    #[must_use]
    pub const fn with_icon_ink(mut self, ink: Token) -> Self {
        self.icon_ink = ink;
        self
    }

    /// 切换检查中 / 忙碌态（零跳动显示 `293×3px` 进度条并原位禁用主按钮）。
    #[must_use]
    pub const fn with_checking(mut self, checking: bool) -> Self {
        self.checking = checking;
        self
    }

    /// 设置确定进度（`Some(0.0..=1.0)`）或不定长进度（`None`）。
    #[must_use]
    pub const fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    /// 设置右侧主按钮禁用状态。
    #[must_use]
    pub const fn with_primary_disabled(mut self, disabled: bool) -> Self {
        self.primary_button_disabled = disabled;
        self
    }

    /// 设置 Hero 容器底距（默认 `14.0px`）。
    #[must_use]
    pub fn with_bottom_gap(mut self, gap: f32) -> Self {
        self.bottom_gap = if gap.is_finite() && gap >= 0.0 {
            gap
        } else {
            geo::SETTINGS_UPDATE_HERO_BOTTOM_GAP
        };
        self
    }

    /// 设置搜索定位高亮态。
    #[must_use]
    pub const fn with_highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }
}

/// Win11 系统 / 网络 / 账户类页面顶部无框画布 Hero 概览头描述符（对齐 `page-archetypes.md` §1）。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsHeroHeader {
    /// 可选默认图标（当未通过自定义媒体插槽绘制缩略图时居中显示）。
    pub icon: Option<FluentIcon>,
    /// 主标题（`24px Semibold`，如设备名、账户名或网络配置名）。
    pub title: String,
    /// 副标题（`14px Regular`，如型号或当前状态说明）。
    pub subtitle: String,
    /// 可选辅助说明或操作提示行（`12px Regular`）。
    pub caption: String,
    /// 左侧缩略图 / 图标媒体槽宽度（默认 `112.0px`）。
    pub media_width: f32,
    /// 左侧缩略图 / 图标媒体槽高度（默认 `82.0px`）。
    pub media_height: f32,
    /// 容器底到下方分节的间距（默认 `14.0px`）。
    pub bottom_gap: f32,
}

impl SettingsHeroHeader {
    /// 创建标准 Win11 顶部无框 Hero 概览头描述符。
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            icon: None,
            title: title.into(),
            subtitle: subtitle.into(),
            caption: String::new(),
            media_width: geo::SETTINGS_HERO_MEDIA_WIDTH,
            media_height: geo::SETTINGS_HERO_MEDIA_HEIGHT,
            bottom_gap: geo::SETTINGS_UPDATE_HERO_BOTTOM_GAP,
        }
    }

    /// 设置左侧媒体槽默认图标。
    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置第三行辅助说明文案。
    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = caption.into();
        self
    }

    /// 自定义左侧媒体槽宽高（默认 `112×82px`）。
    #[must_use]
    pub fn with_media_size(mut self, width: f32, height: f32) -> Self {
        if width.is_finite() && width > 0.0 {
            self.media_width = width;
        }
        if height.is_finite() && height > 0.0 {
            self.media_height = height;
        }
        self
    }

    /// 设置容器底距（默认 `14.0px`）。
    #[must_use]
    pub fn with_bottom_gap(mut self, gap: f32) -> Self {
        if gap.is_finite() && gap >= 0.0 {
            self.bottom_gap = gap;
        }
        self
    }
}

/// Win11 可管理列表页双行工具栏描述符（严格对齐 `#1045` 实测几何）。
///
/// - **Row 1**：左侧 **`367×32px`** 搜索输入框 + 右侧可选视图切换器或主操作区；
/// - **Row 2**（距 Row 1 下方 **`26px`**）：左侧计数标签 + 右侧筛选 / 排序下拉框区；
/// - **工具栏到首张卡片间距**：**`10px`**。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsListToolbar {
    /// 搜索输入框确定性节点键。
    pub search_input_key: u64,
    /// 搜索框占位文案。
    pub search_placeholder: String,
    /// 左下角计数文案（如 `"12 items found"`）。
    pub count_label: String,
    /// 搜索框宽度（默认 `367.0px`）。
    pub search_width: f32,
    /// 双行工具栏行间距（默认 `26.0px`）。
    pub row_gap: f32,
    /// 工具栏底部到首张列表卡片的间距（默认 `10.0px`）。
    pub bottom_gap: f32,
}

impl SettingsListToolbar {
    /// 创建标准 Win11 双行列表工具栏描述符。
    #[must_use]
    pub fn new(
        search_input_key: impl KeyDiscriminator,
        search_placeholder: impl Into<String>,
        count_label: impl Into<String>,
    ) -> Self {
        Self {
            search_input_key: search_input_key.into_u64(),
            search_placeholder: search_placeholder.into(),
            count_label: count_label.into(),
            search_width: geo::SETTINGS_LIST_SEARCH_WIDTH,
            row_gap: geo::SETTINGS_LIST_TOOLBAR_ROW_GAP,
            bottom_gap: geo::SETTINGS_LIST_TOOLBAR_BOTTOM_GAP,
        }
    }

    /// 自定义搜索输入框宽度（默认 `367.0px`）。
    #[must_use]
    pub fn with_search_width(mut self, width: f32) -> Self {
        if width.is_finite() && width > 0.0 {
            self.search_width = width;
        }
        self
    }
}

/// Win11 标准 `69px` 非导航列表项卡片描述符（严格对齐 `#1045` 实测几何）。
///
/// - 最小高 **`69px`**、`4px` 圆角、`1px` 卡片描边；
/// - 左侧 `17px` 边距 + **`24×24px`** 图标槽 + `16px` 间隙 → 文字左缩进 **`57px`**；无图标时左缩进 **`17px`**；
/// - 副标题自动以 `" | "` 拼接非空 `metadata` 片段；
/// - 右侧支持可选辅助文本（距按钮 `8px`）+ **`40×40px`** 三点更多菜单触发器（`...`）及自定义控件。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsListItemCard {
    /// 显式图标槽位策略（`24×24px` 图标槽或 `ExplicitlyIconless`）。
    pub icon: SettingsIconSlot,
    /// 列表项标题（`14px Regular`）。
    pub title: String,
    /// 管道 `|` 分隔的元信息片段（如版本、发布者、更新日期）。
    pub metadata: Vec<String>,
    /// 可选右侧辅助摘要文案（如体积、状态，距右侧操作按钮 `8px`）。
    pub trailing_summary: String,
    /// 可选 `40×40px` 三点更多菜单触发器节点键（`None` 时不渲染三点按钮）。
    pub more_button_key: Option<u64>,
    /// 是否显示搜索定位强调色边框。
    pub highlighted: bool,
    /// 右侧控件对齐策略覆写（默认 [`crate::settings::SettingsTrailingAlignment::Inherit`]）。
    pub trailing_alignment: crate::settings::SettingsTrailingAlignment,
}

impl SettingsListItemCard {
    /// 创建标准 `69px` 列表项卡片描述符。
    #[must_use]
    pub fn new(
        icon: SettingsIconSlot,
        title: impl Into<String>,
        metadata: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            icon,
            title: title.into(),
            metadata: metadata.into_iter().map(Into::into).collect(),
            trailing_summary: String::new(),
            more_button_key: None,
            highlighted: false,
            trailing_alignment: crate::settings::SettingsTrailingAlignment::Inherit,
        }
    }

    /// 设置右侧辅助摘要文本（如体积或状态值）。
    #[must_use]
    pub fn with_trailing_summary(mut self, summary: impl Into<String>) -> Self {
        self.trailing_summary = summary.into();
        self
    }

    /// 启用右侧 `40×40px` 三点更多菜单触发器并绑定节点键。
    #[must_use]
    pub fn with_more_button(mut self, key: impl KeyDiscriminator) -> Self {
        self.more_button_key = Some(key.into_u64());
        self
    }

    /// 设置搜索定位高亮态。
    #[must_use]
    pub const fn with_highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    /// 显式覆写当前列表项卡片的右侧对齐策略（默认 [`crate::settings::SettingsTrailingAlignment::Inherit`]）。
    #[must_use]
    pub const fn with_trailing_alignment(
        mut self,
        alignment: crate::settings::SettingsTrailingAlignment,
    ) -> Self {
        self.trailing_alignment = alignment;
        self
    }
}

/// Win11 可展开列表项描述符（基于增强版 `SettingsExpander`，零“展开”文字按钮）。
///
/// 头卡 `68px`（含图标、标题、`|` 分隔元信息、可选头部内联控件与 `32×32px` 展开箭头），
/// 展开体通过 [`SettingsExpanderBody`] 挂载任意操作控件行，自动渲染全宽 `1px` 分隔线、
/// `59px` 左缩进与 `45px` 右双基线对齐。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsExpandableListItem {
    /// 显式图标槽位策略。
    pub icon: SettingsIconSlot,
    /// 列表项标题。
    pub title: String,
    /// 管道 `|` 分隔的元信息片段。
    pub metadata: Vec<String>,
    /// 当前是否展开。
    pub expanded: bool,
}

impl SettingsExpandableListItem {
    /// 创建可展开列表项描述符。
    #[must_use]
    pub fn new(
        icon: SettingsIconSlot,
        title: impl Into<String>,
        metadata: impl IntoIterator<Item = impl Into<String>>,
        expanded: bool,
    ) -> Self {
        Self {
            icon,
            title: title.into(),
            metadata: metadata.into_iter().map(Into::into).collect(),
            expanded,
        }
    }
}

/// Win11 更新页 Hero 主按钮包装器：透传真实禁用态（无加载转圈）并执行 `12px` 水平内边距与 `136×32px` 基准尺寸。
#[derive(Clone, Debug)]
struct HeroPrimaryButtonWidget {
    inner: ButtonDesc,
    disabled: bool,
}

impl HeroPrimaryButtonWidget {
    /// Win11 更新页主按钮左右水平内边距（`12px`）。
    const HORIZONTAL_PADDING: f32 = 12.0;

    fn new(inner: ButtonDesc) -> Self {
        Self {
            inner,
            disabled: false,
        }
    }

    const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl UiWidget for HeroPrimaryButtonWidget {
    type State = <ButtonDesc as UiWidget>::State;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.inner.label, self.inner.font_size, 400);
        let width = (measured.x + Self::HORIZONTAL_PADDING * 2.0)
            .ceil()
            .max(geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH);
        Vec2::new(width, geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

impl<'a> ViewBuilder<'a> {
    /// 声明式挂载 Win11 更新页无框 Hero 状态横幅（`96×96px` 图标、`136×32px` 主按钮、Checking 态 `293×3px` 进度条零跳动）。
    pub fn settings_update_hero(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsUpdateHero,
    ) -> NodeId {
        self.settings_update_hero_with_extras(key, desc, |_| {}, |_| {})
    }

    /// 声明式挂载 Win11 更新页 Hero 状态横幅，支持在主按钮旁追加次操作（如取消按钮）以及在横幅下方挂载状态详情行。
    pub fn settings_update_hero_with_extras(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsUpdateHero,
        build_secondary_actions: impl FnOnce(&mut Self),
        build_extras: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut outer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(0.0, 0.0, 0.0, desc.bottom_gap))
            .gap(10.0)
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if desc.highlighted {
            outer_desc = outer_desc
                .outline(Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        outer_desc.flex_shrink = 0.0;

        let effective_icon = if desc.checking {
            let mut src = unbound_icons::AnimatedIconSource::new(
                unbound_icons::AnimatedIconPreset::SyncSpin,
                0.0,
            );
            if self
                .ctx
                .motion_policy
                .should_snap_for(unbound_anim::MotionCategory::Decorative, false)
            {
                src.reduced_motion = true;
            }
            SettingsIconSlot::animated(src)
        } else {
            desc.icon
        };

        let node = self.container(raw_key, outer_desc, |outer| {
            // 固定 96px 高度的 Hero 主行，保证检查中/空闲态切换零布局跳动。
            let mut row_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .height(Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE))
                .align(Align::Center)
                .gap(geo::SETTINGS_UPDATE_HERO_ICON_GAP);
            row_desc.min_height = Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE);
            row_desc.flex_shrink = 0.0;

            outer.container(mix_key(raw_key, 0x4e20_0001), row_desc, |row| {
                // 1. 左侧 96×96px Hero 状态大图标槽。
                let mut icon_box = RawNodeDesc::container()
                    .width(Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE))
                    .height(Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE));
                icon_box.flex_shrink = 0.0;
                row.add_with_layout(
                    mix_key(raw_key, 0x4e20_0002),
                    icon_box,
                    SettingsIconSlotWidget::new(effective_icon)
                        .with_ink(desc.icon_ink)
                        .with_slot_size(Vec2::splat(geo::SETTINGS_UPDATE_HERO_ICON_SIZE)),
                );

                // 2. 距右 18px 的垂直居中主标题（18px Semibold）+ 副状态文案（14px Regular；Checking 态隐藏）。
                let mut text_col = RawNodeDesc::container()
                    .column()
                    .justify(Justify::Center)
                    .gap(0.0);
                text_col.flex_grow = 1.0;
                text_col.min_width = Dim::px(0.0);
                row.container(mix_key(raw_key, 0x4e20_0003), text_col, |meta| {
                    meta.text_primary(
                        mix_key(raw_key, 0x4e20_0004),
                        desc.title,
                        geo::SETTINGS_UPDATE_HERO_TITLE_SIZE,
                        typography::weight::SEMIBOLD,
                    );
                    if !desc.checking && !desc.subtitle.is_empty() {
                        meta.text_muted(
                            mix_key(raw_key, 0x4e20_0005),
                            desc.subtitle,
                            geo::SETTINGS_UPDATE_HERO_SUBTITLE_SIZE,
                        );
                    }
                });

                // 3. 右侧：Checking 态在按钮左侧渲染 293×3px 强调色进度条 + 136×32px 主按钮（右缘 0px 齐平）。
                let mut right_desc = RawNodeDesc::container()
                    .row()
                    .align(Align::Center)
                    .gap(12.0);
                right_desc.flex_shrink = 0.0;
                row.container(mix_key(raw_key, 0x4e20_0006), right_desc, |actions| {
                    if desc.checking {
                        let mut prog_wrap = RawNodeDesc::container()
                            .width(Dim::px(geo::SETTINGS_UPDATE_HERO_PROGRESS_WIDTH))
                            .height(Dim::px(geo::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT));
                        prog_wrap.flex_shrink = 0.0;
                        let prog_desc = match desc.progress {
                            Some(val) => ProgressDesc::new(Rect::ZERO).value(val.clamp(0.0, 1.0)),
                            None => ProgressDesc::new(Rect::ZERO).indeterminate(),
                        };
                        actions.container(mix_key(raw_key, 0x4e20_0007), prog_wrap, |pw| {
                            let mut prog_layout = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(geo::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT));
                            prog_layout.flex_shrink = 0.0;
                            pw.add_with_layout(
                                mix_key(raw_key, 0x4e20_0008),
                                prog_layout,
                                prog_desc,
                            );
                        });
                    }

                    build_secondary_actions(actions);

                    let mut btn_box = RawNodeDesc::container()
                        .height(Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT));
                    btn_box.min_width = Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH);
                    btn_box.flex_shrink = 0.0;
                    actions.container(mix_key(raw_key, 0x4e20_0009), btn_box, |bw| {
                        let btn = HeroPrimaryButtonWidget::new(
                            ButtonDesc::label(desc.primary_button_label)
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Md),
                        )
                        .disabled(desc.checking || desc.primary_button_disabled);
                        let mut btn_layout = RawNodeDesc::container()
                            .height(Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT));
                        btn_layout.min_width = Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH);
                        btn_layout.flex_shrink = 0.0;
                        bw.unscoped(|ui| {
                            ui.add_with_layout(desc.primary_button_key, btn_layout, btn);
                        });
                    });
                });
            });

            build_extras(outer);
        });
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsUpdateHero").with_role_name("SettingsUpdateHero"),
        );
        node
    }

    /// 声明式挂载 Win11 顶部无框画布 Hero 概览头（适用于系统 / 网络 / 账户类页面摘要区）。
    pub fn settings_hero_header(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsHeroHeader,
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let fallback_icon = desc.icon;
        let media_w = desc.media_width;
        let media_h = desc.media_height;
        self.settings_hero_header_with_media(
            key,
            desc,
            move |media| {
                if let Some(icon) = fallback_icon {
                    let icon_sz = (media_w.min(media_h) * 0.5).clamp(24.0, 48.0);
                    media.shell_icon(
                        mix_key(0x4e20_1001, icon as u64),
                        ShellIconDesc::new(icon).size(icon_sz),
                    );
                }
            },
            build_trailing,
        )
    }

    /// 声明式挂载带自定义媒体预览槽的 Win11 顶部无框 Hero 概览头。
    pub fn settings_hero_header_with_media(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsHeroHeader,
        build_media: impl FnOnce(&mut Self),
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut root_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .padding(Edges::ltrb(0.0, 0.0, 0.0, desc.bottom_gap))
            .gap(20.0);
        root_desc.min_height = Dim::px(desc.media_height);
        root_desc.flex_shrink = 0.0;

        self.container(raw_key, root_desc, |row| {
            let mut media_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(desc.media_width))
                .height(Dim::px(desc.media_height))
                .align(Align::Center)
                .justify(Justify::Center)
                .radius(unbound_theme::CornerRole::Card.base_radius())
                .fill_token(u32::from(Token::CARD_BG.raw()))
                .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
            media_desc.flex_shrink = 0.0;
            row.container(mix_key(raw_key, 0x4e20_2001), media_desc, build_media);

            let mut text_col = RawNodeDesc::container()
                .column()
                .justify(Justify::Center)
                .gap(2.0);
            text_col.flex_grow = 1.0;
            text_col.min_width = Dim::px(0.0);
            row.container(mix_key(raw_key, 0x4e20_2002), text_col, |meta| {
                meta.text_primary(
                    mix_key(raw_key, 0x4e20_2003),
                    desc.title,
                    24.0,
                    typography::weight::SEMIBOLD,
                );
                if !desc.subtitle.is_empty() {
                    meta.text_muted(
                        mix_key(raw_key, 0x4e20_2004),
                        desc.subtitle,
                        typography::font_size::BODY,
                    );
                }
                if !desc.caption.is_empty() {
                    meta.text_muted(
                        mix_key(raw_key, 0x4e20_2005),
                        desc.caption,
                        typography::font_size::CAPTION,
                    );
                }
            });

            let mut trailing_desc = RawNodeDesc::container()
                .row()
                .align(Align::Center)
                .gap(12.0);
            trailing_desc.flex_shrink = 0.0;
            row.container(mix_key(raw_key, 0x4e20_2006), trailing_desc, build_trailing);
        })
    }

    /// 声明式挂载 Win11 可管理列表页双行工具栏（Row 1: `367×32px` 搜索框 + 右侧槽；Row 2: 计数 + 筛选/排序下拉；距首卡 `10px`）。
    pub fn settings_list_toolbar(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListToolbar,
        build_top_trailing: impl FnOnce(&mut Self),
        build_filters: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut col_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(0.0, 0.0, 0.0, desc.bottom_gap))
            .gap(desc.row_gap);
        col_desc.flex_shrink = 0.0;

        self.container(raw_key, col_desc, |col| {
            // Row 1：左侧 367×32px 搜索框 + 右侧视图切换器/主操作。
            let mut row1 = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .justify(Justify::SpaceBetween)
                .align(Align::Center)
                .gap(12.0);
            row1.min_height = Dim::px(geo::SETTINGS_LIST_SEARCH_HEIGHT);
            row1.flex_shrink = 0.0;
            col.container(mix_key(raw_key, 0x1157_0001), row1, |r1| {
                let mut search_box = RawNodeDesc::container()
                    .width(Dim::px(desc.search_width))
                    .height(Dim::px(geo::SETTINGS_LIST_SEARCH_HEIGHT));
                search_box.max_width = Dim::percent(100.0);
                search_box.flex_shrink = 1.0;
                r1.container(mix_key(raw_key, 0x1157_0002), search_box, |sb| {
                    let mut input_layout = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(geo::SETTINGS_LIST_SEARCH_HEIGHT));
                    input_layout.flex_shrink = 0.0;
                    sb.unscoped(|ui| {
                        ui.add_with_layout(
                            desc.search_input_key,
                            input_layout,
                            TextInputDesc::new(Rect::ZERO)
                                .placeholder(desc.search_placeholder)
                                .clearable(true),
                        );
                    });
                });

                let mut top_right = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
                top_right.flex_shrink = 0.0;
                r1.container(mix_key(raw_key, 0x1157_0003), top_right, build_top_trailing);
            });

            // Row 2：左侧计数标签 + 右侧筛选/排序下拉。
            let mut row2 = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .justify(Justify::SpaceBetween)
                .align(Align::Center)
                .gap(12.0);
            row2.flex_shrink = 0.0;
            col.container(mix_key(raw_key, 0x1157_0004), row2, |r2| {
                r2.text_muted(
                    mix_key(raw_key, 0x1157_0005),
                    desc.count_label,
                    typography::font_size::BODY,
                );
                let mut filters_box = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
                filters_box.flex_shrink = 0.0;
                r2.container(mix_key(raw_key, 0x1157_0006), filters_box, build_filters);
            });
        })
    }

    /// 声明式挂载 Win11 标准 `69px` 非导航列表项卡片（`24×24px` 图标槽、`57px` 左缩进、`|` 分隔元信息、`40×40px` 三点更多触发器）。
    pub fn settings_list_item_card(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListItemCard,
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let has_icon = desc.icon.has_icon();
        let subtitle = format_settings_metadata(&desc.metadata);

        let available_width = self
            .widget_rect(raw_key)
            .map(|r| r.size.x)
            .filter(|&w| w > 1.0 && w.is_finite())
            .unwrap_or_else(|| self.viewport_rect().size.x);
        let right_inset = if available_width < crate::settings::SETTINGS_CARD_COMPACT_THRESHOLD {
            16.0
        } else {
            self.resolved_settings_trailing_inset(desc.trailing_alignment)
        };
        let mut card_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .padding(Edges::ltrb(
                geo::SETTINGS_ROW_ICON_INSET,
                12.0,
                right_inset,
                12.0,
            ))
            .gap(if has_icon {
                geo::SETTINGS_LIST_ITEM_ICON_GAP
            } else {
                12.0
            })
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
        if desc.highlighted {
            card_desc = card_desc
                .outline(Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        card_desc.min_width = Dim::px(0.0);
        card_desc.min_height = Dim::px(geo::SETTINGS_CARD_MIN_HEIGHT);
        card_desc.flex_shrink = 0.0;

        self.container(raw_key, card_desc, |row| {
            if has_icon {
                let mut icon_box = RawNodeDesc::container()
                    .width(Dim::px(geo::SETTINGS_LIST_ITEM_ICON_SIZE))
                    .height(Dim::px(geo::SETTINGS_LIST_ITEM_ICON_SIZE));
                icon_box.flex_shrink = 0.0;
                row.add_with_layout(
                    mix_key(raw_key, 0x1157_1001),
                    icon_box,
                    SettingsIconSlotWidget::new(desc.icon)
                        .with_slot_size(Vec2::splat(geo::SETTINGS_LIST_ITEM_ICON_SIZE)),
                );
            }

            let mut text_col = RawNodeDesc::container()
                .column()
                .justify(Justify::Center)
                .gap(2.0)
                .flags(NodeFlags::CLIP);
            text_col.flex_grow = 1.0;
            text_col.flex_shrink = 1.0;
            text_col.flex_basis = Dim::px(0.0);
            text_col.min_width = Dim::px(0.0);
            row.container(mix_key(raw_key, 0x1157_1002), text_col, |meta| {
                let mut title_style = unbound_text::TextStyle::sized(typography::font_size::BODY);
                title_style.weight = typography::weight::REGULAR;
                meta.text_elided(
                    mix_key(raw_key, 0x1157_1003),
                    desc.title,
                    title_style,
                    Token::TEXT_PRIMARY,
                );
                if !subtitle.is_empty() {
                    let subtitle_style =
                        unbound_text::TextStyle::sized(typography::font_size::CAPTION);
                    meta.text_elided(
                        mix_key(raw_key, 0x1157_1004),
                        subtitle,
                        subtitle_style,
                        Token::TEXT_SECONDARY,
                    );
                }
            });

            let mut trailing_box = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
            trailing_box.flex_shrink = 0.0;
            row.container(mix_key(raw_key, 0x1157_1005), trailing_box, |right| {
                if !desc.trailing_summary.is_empty() {
                    right.text_muted(
                        mix_key(raw_key, 0x1157_1006),
                        desc.trailing_summary,
                        typography::font_size::CAPTION,
                    );
                }
                right.with_settings_trailing_slot(true, build_trailing);
                if let Some(more_key) = desc.more_button_key {
                    let mut more_layout = RawNodeDesc::container()
                        .width(Dim::px(geo::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE))
                        .height(Dim::px(geo::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE));
                    more_layout.flex_shrink = 0.0;
                    right.unscoped(|ui| {
                        ui.add_with_layout(
                            more_key,
                            more_layout,
                            ButtonDesc::icon_btn("")
                                .shell_icon(FluentIcon::MoreHorizontal)
                                .with_icon_size(16.0)
                                .variant(ButtonVariant::Subtle)
                                .size(ButtonSize::Md),
                        );
                    });
                }
            });
        })
    }

    /// 声明式挂载 Win11 可展开列表项（基于增强版 `SettingsExpander`，零“展开”文字按钮）。
    pub fn settings_expandable_list_item(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsExpandableListItem,
        build_header_control: impl FnOnce(&mut Self),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let subtitle = format_settings_metadata(&desc.metadata);
        self.settings_expander_with_header_control_and_icon_slot(
            key.into_u64(),
            desc.icon,
            desc.title,
            subtitle,
            desc.expanded,
            build_header_control,
            build_body,
        )
    }
}

impl<'a, 'b> SettingsPage<'a, 'b> {
    /// 在设置页顶部挂载 Win11 更新页无框 Hero 状态横幅。
    pub fn update_hero(&mut self, key: impl KeyDiscriminator, desc: SettingsUpdateHero) -> NodeId {
        self.view_mut().settings_update_hero(key, desc)
    }

    /// 在设置页顶部挂载带扩展操作与详情行的 Win11 更新页 Hero 状态横幅。
    pub fn update_hero_with_extras(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsUpdateHero,
        build_secondary_actions: impl FnOnce(&mut ViewBuilder<'_>),
        build_extras: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut().settings_update_hero_with_extras(
            key,
            desc,
            build_secondary_actions,
            build_extras,
        )
    }

    /// 在设置页顶部挂载 Win11 无框画布 Hero 概览头。
    pub fn hero_header(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsHeroHeader,
        build_trailing: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_hero_header(key, desc, build_trailing)
    }

    /// 在设置页内挂载 Win11 可管理列表页双行工具栏。
    pub fn list_toolbar(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListToolbar,
        build_top_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build_filters: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_toolbar(key, desc, build_top_trailing, build_filters)
    }
}

impl<'a, 'b> SettingsCardGroup<'a, 'b> {
    /// 声明一张标准 `69px` 非导航列表项卡片（`24×24px` 图标槽、`57px` 左缩进、`|` 分隔元信息、`40×40px` 三点更多触发器）。
    pub fn list_item_card(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListItemCard,
        build_trailing: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_item_card(key, desc, build_trailing)
    }

    /// 声明一张基于 `SettingsExpander` 的可展开列表项卡片（零“展开”文字按钮）。
    pub fn expandable_list_item(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsExpandableListItem,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view_mut()
            .settings_expandable_list_item(key, desc, build_header_control, build_body)
    }
}

impl<'a, 'b> SettingsSection<'a, 'b> {
    /// 在分节内挂载 Win11 可管理列表页双行工具栏。
    pub fn list_toolbar(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListToolbar,
        build_top_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build_filters: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_toolbar(key, desc, build_top_trailing, build_filters)
    }

    /// 在分节内声明一张标准 `69px` 非导航列表项卡片。
    pub fn list_item_card(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListItemCard,
        build_trailing: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_item_card(key, desc, build_trailing)
    }

    /// 在分节内声明一张可展开列表项卡片。
    pub fn expandable_list_item(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsExpandableListItem,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view_mut()
            .settings_expandable_list_item(key, desc, build_header_control, build_body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_widgets::WidgetIcon;

    #[test]
    fn format_settings_metadata_joins_non_empty_segments_with_pipe() {
        let parts = vec![
            "2.4.0".to_owned(),
            "   ".to_owned(),
            "Core Team".to_owned(),
            "2026-12-10".to_owned(),
        ];
        assert_eq!(
            format_settings_metadata(&parts),
            "2.4.0 | Core Team | 2026-12-10"
        );
    }

    #[test]
    fn update_hero_enforces_phase1_geometry_and_zero_layout_shift_between_idle_and_checking() {
        const HERO_KEY: u64 = 0x9100_0001;
        const BTN_KEY: u64 = 0x9100_0002;

        struct UpdateHeroApp {
            checking: bool,
        }
        impl Application for UpdateHeroApp {
            type State = bool;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                self.checking
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, checking: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(0x9100_0010, |page| {
                    page.update_hero(
                        HERO_KEY,
                        SettingsUpdateHero::new(
                            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
                            if *checking {
                                "Checking for updates..."
                            } else {
                                "You're up to date"
                            },
                            "Last checked: Today, 09:30",
                            BTN_KEY,
                            "Check for updates",
                        )
                        .with_checking(*checking),
                    );
                });
            }
        }

        // 1. 空闲态检查几何与位置
        let mut rt = AppRuntime::new(UpdateHeroApp { checking: false }, Vec2::new(1280.0, 900.0));
        let _ = rt.frame(0.0);

        let hero_outer = rt.world.get(rt.world.find_key(HERO_KEY).unwrap()).unwrap();
        assert_eq!(hero_outer.desc.padding.bottom, 14.0);

        let hero_row = rt
            .world
            .get(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0001)).unwrap())
            .unwrap();
        assert_eq!(hero_row.desc.height, Dim::px(96.0));
        assert_eq!(hero_row.desc.gap_column, 18.0);

        let icon_node = rt
            .world
            .get(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0002)).unwrap())
            .unwrap();
        assert_eq!(icon_node.desc.width, Dim::px(96.0));
        assert_eq!(icon_node.desc.height, Dim::px(96.0));

        // 空闲态显示副文案、不显示检查中进度条
        assert!(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0005)).is_some());
        assert!(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0007)).is_none());

        let btn_node = rt.world.get(rt.world.find_key(BTN_KEY).unwrap()).unwrap();
        assert_eq!(btn_node.desc.min_width, Dim::px(136.0));
        assert_eq!(btn_node.desc.height, Dim::px(32.0));
        let idle_hero_rect = rt.widget_rect(HERO_KEY).unwrap();
        let idle_btn_rect = rt.widget_rect(BTN_KEY).unwrap();

        // 2. 切换至检查中态：隐藏副文案、显示 293×3px 进度条、按钮与 Hero 外框零布局跳动
        *rt.state_mut() = true;
        rt.request_full_rebuild();
        let _ = rt.frame(0.016);

        assert!(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0005)).is_none());
        let prog_wrap = rt
            .world
            .get(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0007)).unwrap())
            .unwrap();
        assert_eq!(prog_wrap.desc.width, Dim::px(293.0));
        assert_eq!(prog_wrap.desc.height, Dim::px(3.0));

        let checking_hero_rect = rt.widget_rect(HERO_KEY).unwrap();
        let checking_btn_rect = rt.widget_rect(BTN_KEY).unwrap();
        assert_eq!(
            idle_hero_rect.size, checking_hero_rect.size,
            "Update Hero outer size must not shift between idle and checking states"
        );
        assert_eq!(
            idle_btn_rect, checking_btn_rect,
            "Primary action button must stay at exact same rect in checking state (zero layout shift)"
        );

        // Checking 态 293×3px 进度条与禁用主按钮垂直居中对齐。
        let prog_rect = rt.widget_rect(mix_key(HERO_KEY, 0x4e20_0007)).unwrap();
        assert!(
            (prog_rect.center().y - checking_btn_rect.center().y).abs() < 0.5,
            "Checking progress bar must be vertically centered with disabled primary button: prog={prog_rect:?}, btn={checking_btn_rect:?}"
        );

        // Checking 态主按钮真实禁用（不可悬停，无命中区，禁止走 loading 亮蓝转圈）。
        rt.pointer_move(checking_btn_rect.center());
        let _ = rt.frame(0.032);
        assert!(
            !rt.context().is_hovered(BTN_KEY),
            "Primary action button must be truly disabled (non-hoverable) in Checking state"
        );
    }

    #[test]
    fn list_toolbar_item_card_and_expandable_item_enforce_phase1_geometry() {
        const TOOLBAR_KEY: u64 = 0x9101_0001;
        const SEARCH_KEY: u64 = 0x9101_0002;
        const ITEM_KEY: u64 = 0x9101_0010;
        const MORE_KEY: u64 = 0x9101_0011;
        const EXP_ITEM_KEY: u64 = 0x9101_0020;
        const EXP_CHILD_KEY: u64 = 0x9101_0021;
        const HERO_HDR_KEY: u64 = 0x9101_0030;

        struct ListArchetypeApp;
        impl Application for ListArchetypeApp {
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
                ui.settings_page(0x9101_0000, |page| {
                    page.hero_header(
                        HERO_HDR_KEY,
                        SettingsHeroHeader::new("WORKSTATION-01", "Desktop · 64 GB RAM")
                            .with_icon(FluentIcon::Desktop)
                            .with_caption("Local profile"),
                        |trailing| {
                            trailing.text_muted(0x9101_0031, "Connected", 14.0);
                        },
                    );
                    page.list_toolbar(
                        TOOLBAR_KEY,
                        SettingsListToolbar::new(SEARCH_KEY, "Search extensions", "2 items found"),
                        |_| {},
                        |_| {},
                    );
                    page.card_group(0x9101_0009u64, |group| {
                        group.list_item_card(
                            ITEM_KEY,
                            SettingsListItemCard::new(
                                SettingsIconSlot::fluent(FluentIcon::Package),
                                "Syntax Highlighter",
                                ["1.4.2", "Core Team", "2026-12-01"],
                            )
                            .with_trailing_summary("4.2 MB")
                            .with_more_button(MORE_KEY),
                            |_| {},
                        );
                        group.expandable_list_item(
                            EXP_ITEM_KEY,
                            SettingsExpandableListItem::new(
                                SettingsIconSlot::fluent(FluentIcon::Layers),
                                "Background Sync Worker",
                                ["3.0.0", "Enabled"],
                                true,
                            ),
                            |hdr| {
                                hdr.text_muted(0x9101_0025, "Active", 14.0);
                            },
                            |body| {
                                body.row(
                                    EXP_CHILD_KEY,
                                    "Auto-start",
                                    "Launch on sign-in",
                                    |r, _| {
                                        r.text_muted(0x9101_0026, "On", 14.0);
                                    },
                                );
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(ListArchetypeApp, Vec2::new(1280.0, 900.0));
        let _ = rt.frame(0.0);

        // 1. Hero Header: 112×82 媒体槽 + 14px 底距
        let hero_hdr = rt
            .world
            .get(rt.world.find_key(HERO_HDR_KEY).unwrap())
            .unwrap();
        assert_eq!(hero_hdr.desc.padding.bottom, 14.0);
        let hero_media = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(HERO_HDR_KEY, 0x4e20_2001))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(hero_media.desc.width, Dim::px(112.0));
        assert_eq!(hero_media.desc.height, Dim::px(82.0));

        // 2. List Toolbar: 26px 双行间距 + 10px 距首卡 + 367×32px 搜索框
        let toolbar = rt
            .world
            .get(rt.world.find_key(TOOLBAR_KEY).unwrap())
            .unwrap();
        assert_eq!(toolbar.desc.gap_row, 26.0);
        assert_eq!(toolbar.desc.padding.bottom, 10.0);
        let search_box = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(TOOLBAR_KEY, 0x1157_0002))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(search_box.desc.width, Dim::px(367.0));
        assert_eq!(search_box.desc.height, Dim::px(32.0));

        // 3. List Item Card: 69px 最小高 + 24×24px 图标槽 + 17px 边距 + 16px 间隙(=57px 左缩进) + 40×40px 三点按钮
        let item_card = rt.world.get(rt.world.find_key(ITEM_KEY).unwrap()).unwrap();
        assert_eq!(item_card.desc.min_height, Dim::px(69.0));
        assert_eq!(item_card.desc.padding.left, 17.0);
        assert_eq!(item_card.desc.gap_column, 16.0);
        let item_icon = rt
            .world
            .get(rt.world.find_key(mix_key(ITEM_KEY, 0x1157_1001)).unwrap())
            .unwrap();
        assert_eq!(item_icon.desc.width, Dim::px(24.0));
        assert_eq!(item_icon.desc.height, Dim::px(24.0));
        let more_btn = rt.world.get(rt.world.find_key(MORE_KEY).unwrap()).unwrap();
        assert_eq!(more_btn.desc.width, Dim::px(40.0));
        assert_eq!(more_btn.desc.height, Dim::px(40.0));

        // 4. Expandable List Item: 68px 头卡 + 59px/45px/50px 子行
        let exp_hdr = rt
            .world
            .get(rt.world.find_key(EXP_ITEM_KEY).unwrap())
            .unwrap();
        assert_eq!(exp_hdr.desc.min_height, Dim::px(68.0));
        let exp_child = rt
            .world
            .get(rt.world.find_key(EXP_CHILD_KEY).unwrap())
            .unwrap();
        assert_eq!(exp_child.desc.padding.left, 59.0);
        assert_eq!(exp_child.desc.padding.right, 45.0);
        assert_eq!(exp_child.desc.min_height, Dim::px(50.0));
    }

    #[test]
    fn list_item_card_elides_long_title_and_subtitle_without_invading_trailing_box() {
        const ITEM_KEY: u64 = 0x9102_0010;
        const MORE_KEY: u64 = 0x9102_0011;
        const ACTION_KEY: u64 = 0x9102_0012;

        struct OverflowListItemApp;
        impl Application for OverflowListItemApp {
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
                ui.settings_page(0x9102_0000, |page| {
                    page.card_group(0x9102_0001u64, |group| {
                        group.list_item_card(
                            ITEM_KEY,
                            SettingsListItemCard::new(
                                SettingsIconSlot::fluent(FluentIcon::Link),
                                "Extremely Long Mirror Rewrite Rule Name That Must Truncate With Ellipsis In Narrow Layouts Without Overflowing",
                                [
                                    "#10",
                                    "github.com, raw.githubusercontent.com, objects.githubusercontent.com, release-assets.githubusercontent.com",
                                    "https://mirror.example.invalid/very/long/prefix/path/for/overflow/regression/testing/",
                                ],
                            )
                            .with_trailing_summary("128 ms")
                            .with_more_button(MORE_KEY),
                            |right| {
                                right.button(
                                    ACTION_KEY,
                                    ButtonDesc::label("Probe")
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm),
                                );
                            },
                        );
                    });
                });
            }
        }

        for viewport in [Vec2::new(560.0, 480.0), Vec2::new(900.0, 600.0)] {
            let mut rt = AppRuntime::new(OverflowListItemApp, viewport);
            let _ = rt.frame(0.0);

            let title_key = mix_key(ITEM_KEY, 0x1157_1003);
            let subtitle_key = mix_key(ITEM_KEY, 0x1157_1004);
            let text_col_key = mix_key(ITEM_KEY, 0x1157_1002);
            let trailing_key = mix_key(ITEM_KEY, 0x1157_1005);

            let title_node = rt.world.get(rt.world.find_key(title_key).unwrap()).unwrap();
            assert_eq!(title_node.desc.flex_shrink, 1.0);
            assert_eq!(title_node.desc.min_width, Dim::px(0.0));

            let subtitle_node = rt
                .world
                .get(rt.world.find_key(subtitle_key).unwrap())
                .unwrap();
            assert_eq!(subtitle_node.desc.flex_shrink, 1.0);
            assert_eq!(subtitle_node.desc.min_width, Dim::px(0.0));

            let card_rect = rt.widget_rect(ITEM_KEY).unwrap();
            let text_col_rect = rt.widget_rect(text_col_key).unwrap();
            let title_rect = rt.widget_rect(title_key).unwrap();
            let subtitle_rect = rt.widget_rect(subtitle_key).unwrap();
            let trailing_rect = rt.widget_rect(trailing_key).unwrap();

            assert!(
                text_col_rect.origin.x + text_col_rect.size.x <= trailing_rect.origin.x + 0.5,
                "viewport {:?}: text_col right ({}) must not invade trailing_box left ({})",
                viewport,
                text_col_rect.origin.x + text_col_rect.size.x,
                trailing_rect.origin.x
            );
            assert!(
                title_rect.origin.x + title_rect.size.x <= trailing_rect.origin.x + 0.5,
                "viewport {:?}: title right ({}) must not invade trailing_box left ({})",
                viewport,
                title_rect.origin.x + title_rect.size.x,
                trailing_rect.origin.x
            );
            assert!(
                subtitle_rect.origin.x + subtitle_rect.size.x <= trailing_rect.origin.x + 0.5,
                "viewport {:?}: subtitle right ({}) must not invade trailing_box left ({})",
                viewport,
                subtitle_rect.origin.x + subtitle_rect.size.x,
                trailing_rect.origin.x
            );
            assert!(
                trailing_rect.origin.x + trailing_rect.size.x
                    <= card_rect.origin.x + card_rect.size.x + 0.5,
                "viewport {:?}: trailing_box right ({}) must remain inside card right ({})",
                viewport,
                trailing_rect.origin.x + trailing_rect.size.x,
                card_rect.origin.x + card_rect.size.x
            );
        }
    }
}
