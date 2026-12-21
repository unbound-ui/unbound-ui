//! 底部上下文快捷键提示栏（`ShortcutBar`）与多上下文快捷键管理状态机（`KeybindingManagerState`）。
//!
//! 支持：
//! - 来源标记（[`BindingOrigin`]：默认 / 继承 / 本地覆盖）、上下文隔离、过滤、单条恢复默认、全局重置与冲突检测；
//! - 五阶段双层穷举最优响应式引擎（`Full` → 从右向左逐项 `Squeezed` → 全 `Compact` → 按优先级折叠 `+N` 并重放大 → 极窄 `Icon` 态）；
//! - 基于 `TextCtx` 实测（无 `TextCtx` 时安全回退估算）与 [`crate::shortcut_hint::ShortcutHintDesc`] 渲染，可见条目绝不截断内部文字；
//! - `+N` / `Icon` 溢出抽屉（内强制 `Full` 全称键名）与单项聚焦反色提示通过 [`OverlaySurface`]（ADR-0060）发射，
//!   支持防裁切定位与 `Esc` 关闭状态；
//! - 底座自身保持 `stable_shape` 24 态图元数恒定，零硬编码颜色，圆角仅限 `0 / 4 / 8`。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{
    CommandId, CommandRegistry, CursorKind, EffectiveBinding, HitRegion, KeyDisplayDialect,
    KeymapOverrides, HitLayer, ShortcutDisplaySpec,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher, SearchOutcome};
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx, WidgetInputEvent};
use crate::kbd::{KbdSize, KbdVariant};
use crate::overlay::{
    FixedRowVirtualWindow, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};

use crate::IconDrawCommand;
use crate::shell::icon_motion_action;
use crate::shortcut_hint::{ShortcutHintDesc, ShortcutHintLayout, emit_shortcut_hint};
use crate::switch::CONTROL_LAYER;
use crate::{
    ControlState, OverlayElevationTier, OverlaySurface, PointerPhase, SurfaceChrome, WidgetOutput,
};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

const LAYER: HitLayer = CONTROL_LAYER;

/// 提示栏圆角。对齐 WinUI `ControlCornerRadius = 4`。
const BAR_RADIUS: f32 = 4.0;
/// 溢出抽屉圆角。对齐 WinUI `OverlayCornerRadius = 8`。
const DRAWER_RADIUS: f32 = 8.0;
/// 提示栏左右内边距。沿用既有 10px，与 `StatusBarDesc::padding` 同档。
const BAR_PADDING: f32 = 10.0;
/// 键帽与动作标签之间的水平间距。
const KEYCAP_LABEL_GAP: f32 = 6.0;
/// 相邻快捷键条目之间的水平间距。
const ITEM_GAP: f32 = 14.0;
/// 动作标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 11.5;
/// `+N` 溢出按钮水平内边距。
const OVERFLOW_PILL_PAD_X: f32 = 8.0;
/// `+N` / `Icon` 按钮高度。
const PILL_HEIGHT: f32 = 22.0;
/// 极窄 `Icon` 态按钮默认宽度。
const ICON_TRIGGER_WIDTH: f32 = 26.0;
/// 溢出抽屉内边距与行高。
const DRAWER_PAD_X: f32 = 10.0;
const DRAWER_PAD_Y: f32 = 8.0;
const DRAWER_ROW_HEIGHT: f32 = 28.0;
const DRAWER_COL_GAP: f32 = 16.0;
/// 聚焦反色提示气泡内边距。
const TOOLTIP_PAD_X: f32 = 8.0;
const TOOLTIP_PAD_Y: f32 = 5.0;

/// 快捷键绑定的来源分类。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BindingOrigin {
    /// 内置默认绑定。
    #[default]
    Default,
    /// 从父上下文或上游预设继承而来。
    Inherited,
    /// 当前上下文内的本地用户覆盖。
    LocalOverride,
}

/// 单个快捷键绑定条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutEntry {
    /// 命令 / 动作唯一标识。
    pub action_id: String,
    /// 完整动作描述文本。
    pub label: String,
    /// 可选紧凑短标签（在 `Squeezed` / `Compact` 阶段优先使用）。
    pub short_label: Option<String>,
    /// 快捷键展示文本（与 `spec` 保持同步）。
    pub chord: String,
    /// 结构化快捷键展示规格 IR（支持连击序列、备选分支、鼠标滚轮与触发时机）。
    pub spec: ShortcutDisplaySpec,
    /// 生效上下文（如 `"global"`、`"editor"`、`"viewport"`）。
    pub context: String,
    /// 原始默认组合键（用于单条恢复默认与全局重置）。
    pub default_chord: String,
    /// 绑定来源标记（默认 / 继承 / 本地覆盖）。
    pub origin: BindingOrigin,
    /// 响应式折叠优先级（缺省 `1`，数值越小优先级越高）。
    pub priority: u8,
    /// 是否禁用该快捷键条目。
    pub disabled: bool,
    /// 未被本地覆盖时的基础来源（用于恢复默认时还原 `Default` 或 `Inherited`）。
    base_origin: BindingOrigin,
}

impl ShortcutEntry {
    /// 使用字符串快捷键构建条目，自动解析为 [`ShortcutDisplaySpec`]。
    #[must_use]
    pub fn new(
        action_id: impl Into<String>,
        label: impl Into<String>,
        chord: impl Into<String>,
    ) -> Self {
        let chord = chord.into();
        let spec = unbound_input::parse_shortcut_str(&chord).unwrap_or_default();
        Self {
            action_id: action_id.into(),
            label: label.into(),
            short_label: None,
            default_chord: chord.clone(),
            chord,
            spec,
            context: "global".to_owned(),
            origin: BindingOrigin::Default,
            priority: 1,
            disabled: false,
            base_origin: BindingOrigin::Default,
        }
    }

    /// 从强类型 [`ShortcutDisplaySpec`] 构建条目。
    #[must_use]
    pub fn from_spec(
        action_id: impl Into<String>,
        label: impl Into<String>,
        spec: ShortcutDisplaySpec,
    ) -> Self {
        let chord = spec.plain_text(KeyDisplayDialect::host_default());
        Self {
            action_id: action_id.into(),
            label: label.into(),
            short_label: None,
            default_chord: chord.clone(),
            chord,
            spec,
            context: "global".to_owned(),
            origin: BindingOrigin::Default,
            priority: 1,
            disabled: false,
            base_origin: BindingOrigin::Default,
        }
    }

    /// 从 [`CommandRegistry`] 与 [`KeymapOverrides`] 动态构建条目（已解绑或未注册时返回 `None`）。
    #[must_use]
    pub fn from_command(
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
        command_id: &CommandId,
    ) -> Option<Self> {
        let effective = registry.resolve_effective_bindings(overrides);
        let eff = effective.iter().find(|e| &e.command_id == command_id)?;
        let def_chord = registry.get(command_id).and_then(|m| {
            m.default_binding
                .as_ref()
                .map(|d| d.sequence.display_label())
        });
        Self::from_effective(eff, def_chord)
    }

    /// 返回动作唯一标识（`action_id` 别名）。
    #[must_use]
    pub fn id(&self) -> &str {
        &self.action_id
    }

    /// 设置生效上下文。
    #[must_use]
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = context.into();
        self
    }

    /// 设置紧凑短标签（在 `Squeezed` / `Compact` 阶段优先展示）。
    #[must_use]
    pub fn with_short_label(mut self, short_label: impl Into<String>) -> Self {
        self.short_label = Some(short_label.into());
        self
    }

    /// 设置响应式折叠优先级（缺省 `1`，数值越小优先级越高）。
    #[must_use]
    pub const fn with_priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }

    /// 设置禁用状态。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 显式覆盖展示规格 IR，并同步更新 `chord` 文本。
    #[must_use]
    pub fn with_spec(mut self, spec: ShortcutDisplaySpec) -> Self {
        self.chord = spec.plain_text(KeyDisplayDialect::host_default());
        self.spec = spec;
        self
    }

    /// 设置来源标记（默认 / 继承 / 本地覆盖）。
    #[must_use]
    pub const fn with_origin(mut self, origin: BindingOrigin) -> Self {
        self.origin = origin;
        if !matches!(origin, BindingOrigin::LocalOverride) {
            self.base_origin = origin;
        }
        self
    }

    /// 显式设置默认组合键（用于区分继承/覆盖值与出厂默认值）。
    #[must_use]
    pub fn with_default_chord(mut self, default_chord: impl Into<String>) -> Self {
        self.default_chord = default_chord.into();
        self
    }

    /// 是否被用户本地修改过。
    #[must_use]
    pub const fn is_overridden(&self) -> bool {
        matches!(self.origin, BindingOrigin::LocalOverride)
    }

    /// 从命令目录的生效绑定构造展示条目（已解绑时返回 `None`）。
    #[must_use]
    pub fn from_effective(eff: &EffectiveBinding, default_chord: Option<String>) -> Option<Self> {
        let spec = ShortcutDisplaySpec::from_effective_binding(eff)?;
        let chord = spec.plain_text(KeyDisplayDialect::host_default());
        let context = eff.context.clone().unwrap_or_else(|| "global".to_owned());
        let origin = if eff.overridden {
            BindingOrigin::LocalOverride
        } else {
            BindingOrigin::Default
        };
        let mut entry = Self::from_spec(eff.command_id.as_str(), eff.title.clone(), spec)
            .with_context(context)
            .with_origin(origin);
        entry.chord = chord.clone();
        if let Some(def) = default_chord {
            entry = entry.with_default_chord(def);
        } else {
            entry = entry.with_default_chord(chord);
        }
        Some(entry)
    }
}

/// 快捷键管理器状态（支持上下文继承/覆盖、关键词与组合键过滤、恢复默认及冲突检测）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeybindingManagerState {
    pub bindings: Vec<ShortcutEntry>,
    /// 当前搜索过滤关键词。
    pub search_query: String,
}

impl KeybindingManagerState {
    /// 从中心化命令目录与覆盖表构建管理状态（自动忽略已解绑命令）。
    #[must_use]
    pub fn from_registry(registry: &CommandRegistry, overrides: &KeymapOverrides) -> Self {
        let effective = registry.resolve_effective_bindings(overrides);
        let bindings = effective
            .iter()
            .filter_map(|eff| {
                let def_chord = registry.get(&eff.command_id).and_then(|m| {
                    m.default_binding
                        .as_ref()
                        .map(|d| d.sequence.display_label())
                });
                ShortcutEntry::from_effective(eff, def_chord)
            })
            .collect();
        Self::new(bindings)
    }

    /// 检查指定命令 ID 是否存在于当前状态。
    #[must_use]
    pub fn find_entry(&self, command_id: &CommandId) -> Option<&ShortcutEntry> {
        self.bindings
            .iter()
            .find(|b| b.action_id == command_id.as_str())
    }

    #[must_use]
    pub fn new(bindings: Vec<ShortcutEntry>) -> Self {
        Self {
            bindings,
            search_query: String::new(),
        }
    }

    /// 在当前绑定中查找并覆盖指定动作的组合键，将来源标记为 [`BindingOrigin::LocalOverride`]。
    ///
    /// 若新组合键与 `default_chord` 相同，则自动还原为 [`BindingOrigin::Default`]。
    pub fn override_binding(&mut self, action_id: &str, new_chord: impl Into<String>) -> bool {
        let Some(entry) = self.bindings.iter_mut().find(|e| e.action_id == action_id) else {
            return false;
        };
        let chord = new_chord.into();
        entry.origin = if chord.eq_ignore_ascii_case(&entry.default_chord) {
            entry.base_origin
        } else {
            BindingOrigin::LocalOverride
        };
        entry.spec = unbound_input::parse_shortcut_str(&chord).unwrap_or_default();
        entry.chord = chord;
        true
    }

    /// 将指定动作恢复为默认/继承组合键并还原其基础来源标记。
    pub fn reset_binding(&mut self, action_id: &str) -> bool {
        let Some(entry) = self.bindings.iter_mut().find(|e| e.action_id == action_id) else {
            return false;
        };
        entry.chord = entry.default_chord.clone();
        entry.spec = unbound_input::parse_shortcut_str(&entry.chord).unwrap_or_default();
        entry.origin = entry.base_origin;
        true
    }

    /// 全局重置所有本地覆盖条目为默认值/继承值，返回被重置的条目数量。
    pub fn reset_all(&mut self) -> usize {
        let mut count = 0usize;
        for entry in &mut self.bindings {
            if entry.is_overridden() || entry.chord != entry.default_chord {
                entry.chord = entry.default_chord.clone();
                entry.spec = unbound_input::parse_shortcut_str(&entry.chord).unwrap_or_default();
                entry.origin = entry.base_origin;
                count += 1;
            }
        }
        count
    }

    /// 使用当前 `search_query` 过滤绑定条目。
    #[must_use]
    pub fn filtered_bindings(&self) -> Vec<&ShortcutEntry> {
        self.filter(&self.search_query)
    }

    /// 按关键词、拼音/双拼或按键组合过滤绑定条目（实时跟随全局拼音配置），
    /// 匹配 `label`、`short_label`、`context`、`chord` 与 `action_id` 并按相关性得分降序排列。
    #[must_use]
    pub fn filter(&self, query: &str) -> Vec<&ShortcutEntry> {
        self.filter_with_config(query, SearchConfig::new())
    }

    /// 使用指定的 [`SearchConfig`] 过滤绑定条目并按相关性得分降序排列。
    #[must_use]
    pub fn filter_with_config(&self, query: &str, config: SearchConfig) -> Vec<&ShortcutEntry> {
        self.filter_with_outcomes(query, config)
            .into_iter()
            .map(|(entry, _)| entry)
            .collect()
    }

    /// 使用指定的 [`SearchConfig`] 过滤绑定条目，并返回对应的 [`SearchOutcome`] 高亮与得分明细。
    ///
    /// 当 `query` 去除首尾空白后为空时，按原始顺序返回全部条目且明细为 `None`。
    #[must_use]
    pub fn filter_with_outcomes(
        &self,
        query: &str,
        config: SearchConfig,
    ) -> Vec<(&ShortcutEntry, Option<SearchOutcome>)> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.bindings.iter().map(|e| (e, None)).collect();
        }
        let matcher = SearchMatcher::with_config(config);
        let mut matched: Vec<(u32, usize, &ShortcutEntry, Option<SearchOutcome>)> = self
            .bindings
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| {
                let short_label = entry.short_label.as_deref().unwrap_or("");
                let fields = [
                    SearchField::new(&entry.label, 100),
                    SearchField::new(short_label, 80),
                    SearchField::new(&entry.context, 60),
                    SearchField::new(&entry.chord, 50),
                    SearchField::new(&entry.action_id, 40),
                ];
                let outcome = matcher.match_fields(&fields, trimmed)?;
                let score = outcome.score;
                Some((score, idx, entry, Some(outcome)))
            })
            .collect();
        matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        matched
            .into_iter()
            .map(|(_, _, entry, outcome)| (entry, outcome))
            .collect()
    }

    /// 仅返回指定上下文（含继承自 `"global"` 的绑定）的条目列表。
    #[must_use]
    pub fn entries_for_context(&self, context: &str) -> Vec<&ShortcutEntry> {
        self.bindings
            .iter()
            .filter(|e| {
                e.context.eq_ignore_ascii_case(context) || e.context.eq_ignore_ascii_case("global")
            })
            .collect()
    }

    /// 检测共享同一组合键字符串的所有冲突动作对 `(action_a, action_b, chord)`。
    ///
    /// 仅当两个绑定处于同一上下文，或其中一方为 `"global"` 上下文时才视为冲突。
    #[must_use]
    pub fn detect_conflicts(&self) -> Vec<(String, String, String)> {
        let mut conflicts = Vec::new();
        for i in 0..self.bindings.len() {
            for j in (i + 1)..self.bindings.len() {
                let a = &self.bindings[i];
                let b = &self.bindings[j];
                let contexts_overlap = a.context.eq_ignore_ascii_case(&b.context)
                    || a.context.eq_ignore_ascii_case("global")
                    || b.context.eq_ignore_ascii_case("global");
                if contexts_overlap && !a.chord.is_empty() && a.chord.eq_ignore_ascii_case(&b.chord)
                {
                    conflicts.push((a.action_id.clone(), b.action_id.clone(), a.chord.clone()));
                }
            }
        }
        conflicts
    }
}

/// `ShortcutBar` 五阶段响应式引擎的全局阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutBarStage {
    /// 阶段 1：全部可见条目以 `Full` 全称模式展示。
    Full,
    /// 阶段 2：从右向左逐项退化为 `Squeezed`（短标签）。
    Squeezed,
    /// 阶段 3：全部可见条目退化为 `Compact`（紧凑符号键帽 + 短标签）。
    Compact,
    /// 阶段 4：按 `(priority, index)` 折叠低优先级条目生成 `+N` 按钮，
    /// 并对剩余可见项从 `Full` 重新尝试放大。
    Collapsed,
    /// 阶段 5：极窄宽度下仅保留单个键盘图标触发器，全部条目收纳至溢出抽屉。
    Icon,
}

/// 单个可见条目的展示模式。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutItemMode {
    /// 全称键帽 + 完整标签。
    Full,
    /// 全称键帽 + 短标签（无 `short_label` 时回退完整标签）。
    Squeezed,
    /// 紧凑符号键帽（`CompactSymbols`）+ 短标签。
    Compact,
}

/// 单个可见条目的布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutBarVisibleItem {
    /// 在 `desc.entries` 中的原始下标。
    pub entry_index: usize,
    /// 当前条目的展示模式。
    pub mode: ShortcutItemMode,
    /// 整条目的交互矩形。
    pub item_rect: Rect,
    /// `ShortcutHint` 键帽区域（已定位到 `item_rect` 内）。
    pub hint_desc: ShortcutHintDesc,
    /// 布局后的键帽信息。
    pub hint_layout: ShortcutHintLayout,
    /// 动作标签文本。
    pub label_text: String,
    /// 动作标签矩形。
    pub label_rect: Rect,
}

/// `ShortcutBar` 五阶段引擎完整布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutBarLayout {
    /// 当前选中的全局阶段。
    pub stage: ShortcutBarStage,
    /// 可见条目列表（保持原始从左到右顺序）。
    pub visible_items: Vec<ShortcutBarVisibleItem>,
    /// 被折叠进溢出抽屉的条目下标（在 `desc.entries` 中的原始下标）。
    pub overflow_indices: Vec<usize>,
    /// `+N` 或 `Icon` 触发器矩形（`Collapsed` / `Icon` 阶段存在）。
    pub overflow_rect: Option<Rect>,
    /// `+N` 文本（`Collapsed` 阶段存在，`Icon` 阶段为 `None`）。
    pub overflow_label: Option<String>,
}

/// `ShortcutBar` 交互状态（控制 `+N` / `Icon` 溢出抽屉、单项聚焦反色提示及 `Esc` 关闭）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShortcutBarState {
    /// `+N` / `Icon` 溢出抽屉是否展开。
    pub overflow_open: bool,
    /// 当前聚焦的可见条目下标（`desc.entries` 原始索引，激活单项反色提示浮层）。
    pub focused_entry: Option<usize>,
    /// 当前悬停的可见条目下标（`desc.entries` 原始索引）。
    pub hovered_entry: Option<usize>,
    /// 溢出触发按钮是否悬停。
    pub overflow_hovered: bool,
    /// 溢出触发按钮是否按下。
    pub overflow_pressed: bool,
    /// 溢出抽屉内悬停的行索引（`overflow_indices` 下标）。
    pub drawer_hovered: Option<usize>,
    /// 溢出抽屉纵向滚动偏移（逻辑像素）。
    pub drawer_scroll_y: f32,
}

/// 底部上下文快捷键提示栏描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutBarDesc {
    pub rect: Rect,
    pub entries: Vec<ShortcutEntry>,
    /// 浮层防裁切定位视口边界（`None` 时按 `rect` 自动推导安全视口）。
    pub viewport: Option<Rect>,
    /// 目标按键显示方言（默认 [`KeyDisplayDialect::host_default()`]）。
    pub dialect: KeyDisplayDialect,
    pub z: u16,
}

impl ShortcutBarDesc {
    /// 从命令目录、覆盖表及可选上下文过滤条件直接构造底部快捷键提示栏（自动忽略已解绑命令）。
    #[must_use]
    pub fn from_registry(
        rect: Rect,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
        active_context: Option<&str>,
    ) -> Self {
        let effective = registry.resolve_effective_bindings(overrides);
        let entries = effective
            .iter()
            .filter(|eff| match (eff.context.as_deref(), active_context) {
                (None, _) => true,
                (Some(c), Some(active)) => c.eq_ignore_ascii_case(active),
                (Some(_), None) => false,
            })
            .filter_map(|eff| ShortcutEntry::from_effective(eff, None))
            .collect();
        Self::new(rect, entries)
    }

    #[must_use]
    pub fn new(rect: Rect, entries: Vec<ShortcutEntry>) -> Self {
        Self {
            rect,
            entries,
            viewport: None,
            dialect: KeyDisplayDialect::host_default(),
            z: 12,
        }
    }

    /// 设置浮层定位视口边界。
    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    /// 设置按键显示方言。
    #[must_use]
    pub const fn with_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// 设置绘制 z-index。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 计算有效视口矩形，确保浮层不贴边裁切。
    #[must_use]
    pub fn effective_viewport(&self) -> Rect {
        self.viewport.unwrap_or_else(|| {
            Rect::new(
                0.0,
                0.0,
                (self.rect.max().x + 320.0).max(1280.0),
                (self.rect.max().y + 320.0).max(720.0),
            )
        })
    }

    /// 计算全部条目在 `Full` 模式下的自然所需总宽度（供 [`crate::ergonomics::UiWidget::intrinsic_size`] 使用）。
    pub fn measure_full_width(&self, mut text_ctx: Option<&mut TextCtx<'_>>) -> f32 {
        if self.entries.is_empty() {
            return BAR_PADDING * 2.0;
        }
        let kbd_size = bar_kbd_size(self.rect);
        let mut total = BAR_PADDING * 2.0;
        for (idx, entry) in self.entries.iter().enumerate() {
            if idx > 0 {
                total += ITEM_GAP;
            }
            let measured = measure_entry_mode(
                entry,
                ShortcutItemMode::Full,
                self.dialect,
                kbd_size,
                text_ctx.as_deref_mut(),
            );
            total += measured.total_w;
        }
        total
    }

    /// 执行五阶段双层穷举最优布局引擎。
    pub fn compute_layout(&self, mut text_ctx: Option<&mut TextCtx<'_>>) -> ShortcutBarLayout {
        let n = self.entries.len();
        if n == 0 {
            return ShortcutBarLayout {
                stage: ShortcutBarStage::Full,
                visible_items: Vec::new(),
                overflow_indices: Vec::new(),
                overflow_rect: None,
                overflow_label: None,
            };
        }

        let r = self.rect;
        let inner_left = r.origin.x + BAR_PADDING;
        let inner_right = (r.max().x - BAR_PADDING).max(inner_left);
        let available_w = (inner_right - inner_left).max(0.0);
        let kbd_size = bar_kbd_size(r);

        // 预测量每条条目在三种模式下的精确尺寸（Full / Squeezed / Compact）。
        let mut cache = Vec::with_capacity(n);
        for entry in &self.entries {
            let full = measure_entry_mode(
                entry,
                ShortcutItemMode::Full,
                self.dialect,
                kbd_size,
                text_ctx.as_deref_mut(),
            );
            let squeezed = measure_entry_mode(
                entry,
                ShortcutItemMode::Squeezed,
                self.dialect,
                kbd_size,
                text_ctx.as_deref_mut(),
            );
            let compact = measure_entry_mode(
                entry,
                ShortcutItemMode::Compact,
                self.dialect,
                kbd_size,
                text_ctx.as_deref_mut(),
            );
            cache.push([full, squeezed, compact]);
        }

        // 按 (priority 升序, 原始索引 升序) 排列保留顺序：靠前者优先保留，靠后者优先折叠入 +N。
        let mut priority_order: Vec<usize> = (0..n).collect();
        priority_order.sort_by_key(|&i| (self.entries[i].priority, i));

        // 外层：折叠数量 c = 0..n。每折叠一项立即从内层 Full (阶段 0) 重新尝试放大剩余可见项。
        for fold_count in 0..n {
            let keep_count = n - fold_count;
            let mut visible_indices: Vec<usize> = priority_order[..keep_count].to_vec();
            visible_indices.sort_unstable();
            let mut overflow_indices: Vec<usize> = priority_order[keep_count..].to_vec();
            overflow_indices.sort_unstable();

            let (pill_label, pill_w) = if fold_count > 0 {
                let text = format!("+{fold_count}");
                let w = (measure_text_width(&text, LABEL_FONT_SIZE, 600, text_ctx.as_deref_mut())
                    + OVERFLOW_PILL_PAD_X * 2.0)
                    .max(24.0);
                (Some(text), w)
            } else {
                (None, 0.0)
            };

            // 内层 1：全 Full
            let full_modes = vec![ShortcutItemMode::Full; keep_count];
            if fits_within(&visible_indices, &full_modes, &cache, pill_w, available_w) {
                let stage = if fold_count == 0 {
                    ShortcutBarStage::Full
                } else {
                    ShortcutBarStage::Collapsed
                };
                return self.build_layout(
                    stage,
                    &visible_indices,
                    &full_modes,
                    &cache,
                    overflow_indices,
                    pill_label,
                    pill_w,
                    kbd_size,
                );
            }

            // 内层 2：从右向左逐项 Squeezed
            for squeeze_k in 1..=keep_count {
                let mut modes = vec![ShortcutItemMode::Full; keep_count];
                for m in modes.iter_mut().skip(keep_count - squeeze_k) {
                    *m = ShortcutItemMode::Squeezed;
                }
                if fits_within(&visible_indices, &modes, &cache, pill_w, available_w) {
                    let stage = if fold_count == 0 {
                        ShortcutBarStage::Squeezed
                    } else {
                        ShortcutBarStage::Collapsed
                    };
                    return self.build_layout(
                        stage,
                        &visible_indices,
                        &modes,
                        &cache,
                        overflow_indices,
                        pill_label,
                        pill_w,
                        kbd_size,
                    );
                }
            }

            // 内层 3：全 Compact
            let compact_modes = vec![ShortcutItemMode::Compact; keep_count];
            if fits_within(
                &visible_indices,
                &compact_modes,
                &cache,
                pill_w,
                available_w,
            ) {
                let stage = if fold_count == 0 {
                    ShortcutBarStage::Compact
                } else {
                    ShortcutBarStage::Collapsed
                };
                return self.build_layout(
                    stage,
                    &visible_indices,
                    &compact_modes,
                    &cache,
                    overflow_indices,
                    pill_label,
                    pill_w,
                    kbd_size,
                );
            }
        }

        // 阶段 5：极窄 Icon 态（仅留单个图标触发按钮，全部条目进入溢出抽屉）。
        let icon_w = ICON_TRIGGER_WIDTH.min(r.width().max(0.0));
        let icon_h = PILL_HEIGHT.min((r.height() - 4.0).max(16.0));
        let icon_x = (r.origin.x + (r.width() - icon_w) * 0.5)
            .clamp(r.origin.x, (r.max().x - icon_w).max(r.origin.x));
        let icon_y = r.origin.y + ((r.height() - icon_h) * 0.5).max(0.0);
        ShortcutBarLayout {
            stage: ShortcutBarStage::Icon,
            visible_items: Vec::new(),
            overflow_indices: (0..n).collect(),
            overflow_rect: Some(Rect::new(icon_x, icon_y, icon_w, icon_h)),
            overflow_label: None,
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn build_layout(
        &self,
        stage: ShortcutBarStage,
        visible_indices: &[usize],
        modes: &[ShortcutItemMode],
        cache: &[[MeasuredEntryMode; 3]],
        overflow_indices: Vec<usize>,
        pill_label: Option<String>,
        pill_w: f32,
        kbd_size: KbdSize,
    ) -> ShortcutBarLayout {
        let r = self.rect;
        let mut x = r.origin.x + BAR_PADDING;
        let mut visible_items = Vec::with_capacity(visible_indices.len());
        let cap_h = kbd_size.height();
        let cap_y = r.origin.y + ((r.height() - cap_h) * 0.5).max(0.0);
        let item_y = r.origin.y + 3.0;
        let item_h = (r.height() - 6.0).max(18.0);

        for (&entry_idx, &mode) in visible_indices.iter().zip(modes.iter()) {
            let m = &cache[entry_idx][mode_slot(mode)];
            let entry = &self.entries[entry_idx];
            let dialect = match mode {
                ShortcutItemMode::Full | ShortcutItemMode::Squeezed => self.dialect,
                ShortcutItemMode::Compact => KeyDisplayDialect::CompactSymbols,
            };
            let hint_origin_rect = Rect::new(x, cap_y, m.hint_w, cap_h);
            let hint_desc = ShortcutHintDesc::from_spec(hint_origin_rect, entry.spec.clone())
                .with_dialect(dialect)
                .with_size(kbd_size)
                .with_variant(KbdVariant::Plain)
                .with_z(self.z + 1);
            let hint_layout = hint_desc.compute_layout(None);
            let lbl_x = x
                + m.hint_w
                + if m.label_w > 0.0 {
                    KEYCAP_LABEL_GAP
                } else {
                    0.0
                };
            let label_rect = Rect::new(lbl_x, item_y, m.label_w, item_h);
            let item_rect = Rect::new(x, item_y, m.total_w, item_h);

            visible_items.push(ShortcutBarVisibleItem {
                entry_index: entry_idx,
                mode,
                item_rect,
                hint_desc,
                hint_layout,
                label_text: m.label_text.clone(),
                label_rect,
            });
            x += m.total_w + ITEM_GAP;
        }

        let overflow_rect = pill_label.as_ref().map(|_| {
            let pill_h = PILL_HEIGHT.min((r.height() - 4.0).max(16.0));
            let pill_y = r.origin.y + ((r.height() - pill_h) * 0.5).max(0.0);
            Rect::new(x, pill_y, pill_w, pill_h)
        });

        ShortcutBarLayout {
            stage,
            visible_items,
            overflow_indices,
            overflow_rect,
            overflow_label: pill_label,
        }
    }
}

impl ShortcutBarState {
    /// 按纵向增量滚动溢出抽屉并自动钳制（偏移变化时返回 `true`）。
    pub fn scroll_drawer_by(&mut self, popup_rect: Rect, row_count: usize, delta_y: f32) -> bool {
        if !self.overflow_open || !delta_y.is_finite() {
            return false;
        }
        let list_vp_h = (popup_rect.height() - DRAWER_PAD_Y * 2.0).max(0.0);
        let total_h = (row_count.max(1) as f32) * DRAWER_ROW_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        let current = if self.drawer_scroll_y.is_finite() {
            self.drawer_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let next = (current + delta_y).clamp(0.0, max_scroll);
        if (next - self.drawer_scroll_y).abs() > f32::EPSILON {
            self.drawer_scroll_y = next;
            true
        } else {
            false
        }
    }

    /// 宿主同步 `ScrollableArea` 绝对偏移至溢出抽屉状态。
    pub fn sync_drawer_scroll(&mut self, desc: &ShortcutBarDesc, rect: Rect, scroll_y: f32) {
        let mut laid_desc = desc.clone();
        laid_desc.rect = rect;
        let layout = laid_desc.compute_layout(None);
        let Some(anchor) = layout.overflow_rect else {
            self.drawer_scroll_y = 0.0;
            return;
        };
        let dl = compute_drawer_layout(&laid_desc, &layout.overflow_indices, anchor, None);
        let list_vp_h = (dl.popup_rect.height() - DRAWER_PAD_Y * 2.0).max(0.0);
        let total_h = (dl.rows.len().max(1) as f32) * DRAWER_ROW_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        self.drawer_scroll_y = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
    }

    /// 归约交互事件（点击 `+N` / `Icon` 展开溢出抽屉、滚轮滚动溢出抽屉、点击条目聚焦反色提示、`Esc` 关闭浮层）。
    pub fn reduce(
        &mut self,
        desc: &ShortcutBarDesc,
        rect: Rect,
        event: &WidgetInputEvent,
        text_ctx: Option<&mut TextCtx<'_>>,
    ) -> bool {
        let mut laid_desc = desc.clone();
        laid_desc.rect = rect;
        let layout = laid_desc.compute_layout(text_ctx);
        let drawer_layout = if self.overflow_open && !layout.overflow_indices.is_empty() {
            layout.overflow_rect.map(|anchor| {
                compute_drawer_layout(&laid_desc, &layout.overflow_indices, anchor, None)
            })
        } else {
            None
        };

        match event {
            WidgetInputEvent::Command { id, .. }
                if id.as_str() == unbound_input::commands::builtin_commands::NAV_CANCEL =>
            {
                let changed = self.overflow_open || self.focused_entry.is_some();
                self.overflow_open = false;
                self.focused_entry = None;
                self.drawer_hovered = None;
                self.drawer_scroll_y = 0.0;
                changed
            }
            WidgetInputEvent::PointerMove { pos } => {
                let next_overflow_hover =
                    layout.overflow_rect.is_some_and(|r| r.contains_point(*pos));
                let next_hovered = layout
                    .visible_items
                    .iter()
                    .find(|item| {
                        !laid_desc.entries[item.entry_index].disabled
                            && item.item_rect.contains_point(*pos)
                    })
                    .map(|item| item.entry_index);
                let next_drawer_hover = drawer_layout.as_ref().and_then(|dl| {
                    let list_vp = Rect::new(
                        dl.popup_rect.origin.x + 4.0,
                        dl.popup_rect.origin.y + DRAWER_PAD_Y,
                        (dl.popup_rect.width() - 8.0).max(0.0),
                        (dl.popup_rect.height() - DRAWER_PAD_Y * 2.0).max(0.0),
                    );
                    if !list_vp.contains_point(*pos) {
                        return None;
                    }
                    let vwin = FixedRowVirtualWindow::new(
                        list_vp,
                        DRAWER_ROW_HEIGHT,
                        dl.rows.len(),
                        self.drawer_scroll_y,
                    );
                    vwin.visible_range().find(|&idx| {
                        dl.rows.get(idx).is_some_and(|row| {
                            !row.disabled && vwin.row_rect(idx).contains_point(*pos)
                        })
                    })
                });
                let changed = self.overflow_hovered != next_overflow_hover
                    || self.hovered_entry != next_hovered
                    || self.drawer_hovered != next_drawer_hover;
                self.overflow_hovered = next_overflow_hover;
                self.hovered_entry = next_hovered;
                self.drawer_hovered = next_drawer_hover;
                changed
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                if layout.overflow_rect.is_some_and(|r| r.contains_point(*pos)) {
                    self.overflow_pressed = true;
                    self.overflow_open = !self.overflow_open;
                    if self.overflow_open {
                        self.focused_entry = None;
                    }
                    return true;
                }
                if let Some(item) = layout
                    .visible_items
                    .iter()
                    .find(|i| i.item_rect.contains_point(*pos))
                {
                    if !laid_desc.entries[item.entry_index].disabled {
                        let next_focus = if self.focused_entry == Some(item.entry_index) {
                            None
                        } else {
                            Some(item.entry_index)
                        };
                        self.focused_entry = next_focus;
                        self.overflow_open = false;
                        return true;
                    }
                }
                if let Some(dl) = drawer_layout.as_ref() {
                    if dl.popup_rect.contains_point(*pos) {
                        return false;
                    }
                }
                let changed = self.overflow_open || self.focused_entry.is_some();
                self.overflow_open = false;
                self.focused_entry = None;
                self.drawer_hovered = None;
                changed
            }
            WidgetInputEvent::PointerUp { .. } => {
                let changed = self.overflow_pressed;
                self.overflow_pressed = false;
                changed
            }
            WidgetInputEvent::Wheel { delta } => {
                if let Some(dl) = drawer_layout.as_ref() {
                    self.scroll_drawer_by(dl.popup_rect, dl.rows.len(), -delta.y)
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
struct MeasuredEntryMode {
    hint_w: f32,
    label_text: String,
    label_w: f32,
    total_w: f32,
}

const fn mode_slot(mode: ShortcutItemMode) -> usize {
    match mode {
        ShortcutItemMode::Full => 0,
        ShortcutItemMode::Squeezed => 1,
        ShortcutItemMode::Compact => 2,
    }
}

const fn bar_kbd_size(rect: Rect) -> KbdSize {
    if rect.size.y >= 34.0 {
        KbdSize::Sm
    } else {
        KbdSize::Xs
    }
}

fn measure_entry_mode(
    entry: &ShortcutEntry,
    mode: ShortcutItemMode,
    dialect: KeyDisplayDialect,
    kbd_size: KbdSize,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> MeasuredEntryMode {
    let effective_dialect = match mode {
        ShortcutItemMode::Full | ShortcutItemMode::Squeezed => dialect,
        ShortcutItemMode::Compact => KeyDisplayDialect::CompactSymbols,
    };
    let hint_desc = ShortcutHintDesc::from_spec(Rect::ZERO, entry.spec.clone())
        .with_dialect(effective_dialect)
        .with_size(kbd_size);
    let hint_layout = hint_desc.compute_layout(text_ctx.as_deref_mut());
    let hint_w = hint_layout.bounds.width();

    let label_text = match mode {
        ShortcutItemMode::Full => entry.label.clone(),
        ShortcutItemMode::Squeezed | ShortcutItemMode::Compact => entry
            .short_label
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&entry.label)
            .to_owned(),
    };
    let label_w = measure_text_width(&label_text, LABEL_FONT_SIZE, 400, text_ctx);
    let total_w = hint_w
        + if hint_w > 0.0 && label_w > 0.0 {
            KEYCAP_LABEL_GAP
        } else {
            0.0
        }
        + label_w;
    MeasuredEntryMode {
        hint_w,
        label_text,
        label_w,
        total_w,
    }
}

fn fits_within(
    visible_indices: &[usize],
    modes: &[ShortcutItemMode],
    cache: &[[MeasuredEntryMode; 3]],
    pill_w: f32,
    available_w: f32,
) -> bool {
    if visible_indices.is_empty() {
        return pill_w <= available_w + 1e-3;
    }
    let mut sum = 0.0_f32;
    for (idx_pos, (&entry_idx, &mode)) in visible_indices.iter().zip(modes.iter()).enumerate() {
        if idx_pos > 0 {
            sum += ITEM_GAP;
        }
        sum += cache[entry_idx][mode_slot(mode)].total_w;
    }
    if pill_w > 0.0 {
        sum += ITEM_GAP + pill_w;
    }
    sum <= available_w + 1e-3
}

fn measure_text_width(
    text: &str,
    size: f32,
    weight: u16,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    if let Some(ctx) = text_ctx {
        ctx.measure_line(text, size, weight).x
    } else {
        display_width_units(text) * (size * 0.56)
    }
}

/// 按字符显示宽度估算文本占位单元（ASCII 计 1 单元，CJK 与全角宽字符计 2 单元）。
fn display_width_units(text: &str) -> f32 {
    text.chars()
        .map(|ch| {
            let cp = ch as u32;
            let is_wide = matches!(
                cp,
                0x1100..=0x115F
                    | 0x2E80..=0x303E
                    | 0x3040..=0xA4CF
                    | 0xAC00..=0xD7A3
                    | 0xF900..=0xFAFF
                    | 0xFE10..=0xFE6F
                    | 0xFF00..=0xFF60
                    | 0xFFE0..=0xFFE6
                    | 0x20000..=0x2FFFD
                    | 0x30000..=0x3FFFD
            );
            if is_wide { 2.0 } else { 1.0 }
        })
        .sum()
}

/// 发射底部快捷键提示栏（兼容旧四参数调用，保持 24 态恒定图元数）。
#[must_use]
pub fn emit_shortcut_bar(
    node: u64,
    desc: &ShortcutBarDesc,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_shortcut_bar_inner(
        node,
        desc,
        control,
        &ShortcutBarState::default(),
        None,
        Some(glyphs),
    )
}

/// 发射底部快捷键提示栏（完整接入 `TextCtx` 实测、五阶段响应式引擎与 `OverlaySurface` 浮层通道）。
#[must_use]
pub fn emit_shortcut_bar_with_state(
    node: u64,
    desc: &ShortcutBarDesc,
    control: ControlState,
    state: &ShortcutBarState,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    emit_shortcut_bar_inner(node, desc, control, state, text_ctx, None)
}

fn emit_shortcut_bar_inner(
    node: u64,
    desc: &ShortcutBarDesc,
    control: ControlState,
    state: &ShortcutBarState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    external_glyphs: Option<&[GlyphQuad]>,
) -> WidgetOutput {
    let layout = desc.compute_layout(text_ctx.as_deref_mut());
    let mut primitives = Vec::with_capacity(8 + layout.visible_items.len() * 6);
    let mut payloads = Vec::new();
    let mut icons = Vec::new();
    let mut sub_hits = Vec::new();
    let r = desc.rect;
    let z = desc.z;

    let border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if control.phase == PointerPhase::Hovered {
        Token::OUTLINE_STRONG
    } else {
        Token::DIVIDER
    };
    let bar_bg = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::HEADER_BG
    };

    // 1. 底座表面：圆角 `BAR_RADIUS = 4.0`，零硬编码颜色，24 态恒定 1 图元。
    primitives.push(outlined(r, BAR_RADIUS, bar_bg, border, 1.0, 0.0, z));

    // 2. 可见条目：使用 `ShortcutHint` 渲染按键，配合实测/回退标签。
    for item in &layout.visible_items {
        let entry = &desc.entries[item.entry_index];
        let item_disabled = control.disabled || entry.disabled;
        let item_focused = !item_disabled && state.focused_entry == Some(item.entry_index);
        let item_hovered = !item_disabled && state.hovered_entry == Some(item.entry_index);

        let hint_desc = item.hint_desc.clone().with_variant(KbdVariant::Plain);
        let item_control = ControlState {
            phase: if item_hovered {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: item_focused,
            focus_visible: item_focused,
            disabled: item_disabled,
            selected: item_focused,
        };
        let hint_out = emit_shortcut_hint(
            node ^ ((item.entry_index as u64).wrapping_add(1) << 16),
            &hint_desc,
            item_control,
            text_ctx.as_deref_mut(),
        );
        append_primitives_with_payload_offset(
            hint_out.primitives,
            hint_out.payloads,
            &mut primitives,
            &mut payloads,
        );

        let label_color = if item_disabled {
            Token::TEXT_DISABLED
        } else if item_focused {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };

        if let Some(ctx) = text_ctx.as_deref_mut() {
            if !item.label_text.is_empty() && item.label_rect.width() > 0.0 {
                let shaped = ctx.shape_line(
                    &item.label_text,
                    item.label_rect,
                    LABEL_FONT_SIZE,
                    if item_focused { 500 } else { 400 },
                    AlignX::Left,
                    AlignY::Middle,
                );
                emit_glyphs(&shaped, label_color, z + 2, &mut primitives, &mut payloads);
            }
        }

        if !item_disabled {
            let sub_id = item_sub_node(node, item.entry_index);
            sub_hits.push(
                HitRegion::new(sub_id, LAYER, u32::from(z + 1), item.item_rect)
                    .with_cursor(CursorKind::Pointer),
            );
            let _ = &entry.label;
        }
    }

    // 3. `+N` / `Icon` 溢出触发按钮（在 Collapsed / Icon 阶段发射）。
    if let Some(ov_rect) = layout.overflow_rect {
        let ov_bg = if control.disabled {
            Token::CONTROL_DISABLED_BG
        } else if state.overflow_pressed {
            Token::PRESSED
        } else if state.overflow_hovered || state.overflow_open {
            Token::HOVER
        } else {
            Token::CONTROL_FILL
        };
        let ov_border = if control.disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if state.overflow_open || state.overflow_hovered {
            Token::OUTLINE_STRONG
        } else {
            Token::CONTROL_STROKE
        };
        let ov_fg = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        primitives.push(outlined(
            ov_rect,
            BAR_RADIUS,
            ov_bg,
            ov_border,
            1.0,
            0.0,
            z + 1,
        ));

        match &layout.overflow_label {
            Some(pill_text) => {
                if let Some(ctx) = text_ctx.as_deref_mut() {
                    let shaped = ctx.shape_line(
                        pill_text,
                        ov_rect,
                        LABEL_FONT_SIZE,
                        600,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    emit_glyphs(&shaped, ov_fg, z + 2, &mut primitives, &mut payloads);
                }
            }
            None => {
                // 极窄 `Icon` 态：绘制统一键盘图标。
                let icon_box = ov_rect.inset(2.0);
                let optical_size = icon_box.width().min(icon_box.height()).clamp(12.0, 16.0);
                let kb_src = IconSource::fluent(FluentIcon::Keyboard);
                icons.push(
                    IconDrawCommand::centered(
                        kb_src.clone(),
                        icon_box,
                        optical_size,
                        IconRenderOptions::new(ov_fg)
                            .with_disabled(control.disabled)
                            .with_z(z + 2),
                    )
                    .with_motion_slot(icon_motion_action(
                        0,
                        &kb_src,
                        Some(overflow_sub_node(node)),
                        EnterDelayToken::Intent,
                        control.disabled,
                        false,
                        IconMotionOverride::Default,
                    )),
                );
            }
        }

        if !control.disabled {
            let ov_sub_id = overflow_sub_node(node);
            let a11y_label = layout.overflow_label.as_ref().map_or_else(
                || "More shortcuts".to_owned(),
                |l| format!("More shortcuts ({l})"),
            );
            sub_hits.push(
                HitRegion::new(ov_sub_id, LAYER, u32::from(z + 2), ov_rect)
                    .with_cursor(CursorKind::Pointer),
            );
            let _ = a11y_label;
        }
    }

    // 4. 外部传入的预塑形字形（仅兼容 `emit_shortcut_bar` 四参数调用路径）。
    if let Some(glyphs) = external_glyphs {
        let visible_glyphs: Vec<GlyphQuad> = glyphs
            .iter()
            .copied()
            .filter(|q| q.rect.origin.x >= r.origin.x && q.rect.max().x <= r.max().x)
            .collect();
        let glyph_color = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        emit_glyphs(
            &visible_glyphs,
            glyph_color,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    // 5. 底座焦点环（圆角 `4.0`，始终占 1 图元保持 24 态恒定）。
    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, BAR_RADIUS));

    // 6. ADR-0060 浮层通道：溢出抽屉与单项聚焦反色提示。
    let mut overlays = Vec::new();
    let mut scroll_areas = Vec::new();
    if !control.disabled && state.overflow_open && !layout.overflow_indices.is_empty() {
        if let Some(anchor) = layout.overflow_rect {
            let (drawer_overlay, drawer_scroll) = build_overflow_drawer_overlay(
                node,
                desc,
                &layout.overflow_indices,
                anchor,
                state.drawer_hovered,
                state.drawer_scroll_y,
                text_ctx.as_deref_mut(),
            );
            overlays.push(drawer_overlay);
            scroll_areas.push(drawer_scroll);
        }
    } else if !control.disabled {
        if let Some(focused_idx) = state.focused_entry {
            if let Some(vis) = layout
                .visible_items
                .iter()
                .find(|v| v.entry_index == focused_idx)
            {
                let entry = &desc.entries[focused_idx];
                if !entry.disabled {
                    overlays.push(build_focused_tooltip_overlay(
                        node,
                        desc,
                        entry,
                        vis.item_rect,
                        text_ctx,
                    ));
                }
            }
        }
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        overlays: overlays.into(),
        scroll_areas: scroll_areas.into(),
        hit: (!control.disabled)
            .then(|| HitRegion::new(node, LAYER, u32::from(z), r).with_cursor(CursorKind::Pointer)),
        sub_hits: sub_hits.into(),
        a11y: Some(A11yNode::new(Role::Status, "Shortcuts", r).disabled(control.disabled)),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if !control.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::MODAL),
        );
    }
    out
}

struct DrawerRowLayout {
    entry_index: usize,
    rect: Rect,
    hint_desc: ShortcutHintDesc,
    label_rect: Rect,
    disabled: bool,
}

struct DrawerLayout {
    popup_rect: Rect,
    rows: Vec<DrawerRowLayout>,
}

fn compute_drawer_layout(
    desc: &ShortcutBarDesc,
    overflow_indices: &[usize],
    anchor: Rect,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> DrawerLayout {
    let mut max_hint_w = 0.0_f32;
    let mut max_label_w = 0.0_f32;
    let mut hint_widths = Vec::with_capacity(overflow_indices.len());

    for &idx in overflow_indices {
        let entry = &desc.entries[idx];
        // 抽屉内强制 `Full` 全称键名（使用宿主/目标完整方言）。
        let hint_desc = ShortcutHintDesc::from_spec(Rect::ZERO, entry.spec.clone())
            .with_dialect(desc.dialect)
            .with_size(KbdSize::Sm);
        let hint_w = hint_desc
            .compute_layout(text_ctx.as_deref_mut())
            .bounds
            .width();
        let label_w =
            measure_text_width(&entry.label, LABEL_FONT_SIZE, 400, text_ctx.as_deref_mut());
        max_hint_w = max_hint_w.max(hint_w);
        max_label_w = max_label_w.max(label_w);
        hint_widths.push(hint_w);
    }

    let viewport = desc.effective_viewport();
    let desired_w = (DRAWER_PAD_X * 2.0 + max_hint_w + DRAWER_COL_GAP + max_label_w)
        .clamp(180.0, viewport.width().max(180.0));
    let desired_h = DRAWER_PAD_Y * 2.0 + overflow_indices.len() as f32 * DRAWER_ROW_HEIGHT;
    let min_h = (DRAWER_PAD_Y * 2.0 + DRAWER_ROW_HEIGHT * 3.0).min(desired_h);
    let placed = place_adaptive_popup(
        anchor,
        Vec2::new(desired_w, desired_h),
        Vec2::new(desired_w.min(180.0), min_h),
        viewport,
        Placement::TopEnd,
        TOOLTIP_VIEWPORT_MARGIN,
    );
    let popup_rect = placed.rect;

    let mut rows = Vec::with_capacity(overflow_indices.len());
    for (row_idx, (&entry_idx, &hint_w)) in
        overflow_indices.iter().zip(hint_widths.iter()).enumerate()
    {
        let entry = &desc.entries[entry_idx];
        let row_y = popup_rect.origin.y + DRAWER_PAD_Y + row_idx as f32 * DRAWER_ROW_HEIGHT;
        let row_rect = Rect::new(
            popup_rect.origin.x + 4.0,
            row_y,
            (popup_rect.width() - 8.0).max(0.0),
            DRAWER_ROW_HEIGHT,
        );
        let hint_x = row_rect.origin.x + 6.0;
        let hint_y = row_y + (DRAWER_ROW_HEIGHT - KbdSize::Sm.height()) * 0.5;
        let hint_desc = ShortcutHintDesc::from_spec(
            Rect::new(hint_x, hint_y, hint_w, KbdSize::Sm.height()),
            entry.spec.clone(),
        )
        .with_dialect(desc.dialect)
        .with_size(KbdSize::Sm)
        .with_z(1);
        let label_x = row_rect.origin.x + 6.0 + max_hint_w + DRAWER_COL_GAP;
        let label_w = (row_rect.max().x - label_x - 6.0).max(0.0);
        let label_rect = Rect::new(label_x, row_y, label_w, DRAWER_ROW_HEIGHT);

        rows.push(DrawerRowLayout {
            entry_index: entry_idx,
            rect: row_rect,
            hint_desc,
            label_rect,
            disabled: entry.disabled,
        });
    }

    DrawerLayout { popup_rect, rows }
}

fn build_overflow_drawer_overlay(
    node: u64,
    desc: &ShortcutBarDesc,
    overflow_indices: &[usize],
    anchor: Rect,
    drawer_hovered: Option<usize>,
    drawer_scroll_y: f32,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> (OverlaySurface, crate::scroll::ScrollableArea) {
    let dl = compute_drawer_layout(desc, overflow_indices, anchor, text_ctx.as_deref_mut());
    let overlay_key = node ^ 0x5342_4F56_0001;
    // 面板外框、材质、顶部微高光与 Menu 阴影阶梯统一交由 SurfaceChrome::overlay 解析。
    let chrome = SurfaceChrome::overlay(dl.popup_rect, 0)
        .with_node(overlay_key)
        .with_radius(DRAWER_RADIUS)
        .with_elevation(OverlayElevationTier::Menu);
    let mut overlay = OverlaySurface::menu(overlay_key, dl.popup_rect).with_surface_chrome(chrome);
    overlay.hits.push(
        HitRegion::new(overlay_key, HitLayer::TransientPopup, 0, dl.popup_rect)
            .with_cursor(CursorKind::Default),
    );

    let list_viewport = Rect::new(
        dl.popup_rect.origin.x + 4.0,
        dl.popup_rect.origin.y + DRAWER_PAD_Y,
        (dl.popup_rect.width() - 8.0).max(0.0),
        (dl.popup_rect.height() - DRAWER_PAD_Y * 2.0).max(0.0),
    );
    let vwin = FixedRowVirtualWindow::new(
        list_viewport,
        DRAWER_ROW_HEIGHT,
        dl.rows.len(),
        drawer_scroll_y,
    );
    // 显式声明 ScrollPersistence::Ephemeral（ADR-0062），超限时激活按需滚动。
    let scroll_area = crate::scroll::ScrollableArea::vertical(
        overlay_key ^ 0x5343_524C,
        vwin.viewport,
        vwin.total_content_height,
        crate::scroll::ScrollPersistence::Ephemeral,
    )
    .with_scrollbar_host_rect(dl.popup_rect)
    .with_layer(HitLayer::TransientPopup)
    .with_z(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE.saturating_add(100));

    let clip_idx = vwin.push_viewport_clip(&mut overlay);
    let prim_start = overlay.primitives.len();
    for row_idx in vwin.visible_range() {
        let Some(row) = dl.rows.get(row_idx) else {
            continue;
        };
        let row_rect = vwin.row_rect(row_idx);
        if !vwin.is_row_visible(row_rect) {
            continue;
        }
        let dy = row_rect.origin.y - row.rect.origin.y;
        let entry = &desc.entries[row.entry_index];
        let hovered = !row.disabled && drawer_hovered == Some(row_idx);
        let row_bg = if hovered { Token::HOVER } else { Token::NONE };
        overlay
            .primitives
            .push(surface(row_rect, BAR_RADIUS, row_bg, 1));

        let mut shifted_hint_desc = row.hint_desc.clone();
        shifted_hint_desc.rect.origin.y += dy;
        let hint_out = emit_shortcut_hint(
            overlay_key ^ ((row.entry_index as u64).wrapping_add(1) << 24),
            &shifted_hint_desc,
            ControlState {
                disabled: row.disabled,
                ..ControlState::default()
            },
            text_ctx.as_deref_mut(),
        );
        append_primitives_with_payload_offset(
            hint_out.primitives,
            hint_out.payloads,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );

        let mut shifted_label_rect = row.label_rect;
        shifted_label_rect.origin.y += dy;
        if let Some(ctx) = text_ctx.as_deref_mut() {
            if !entry.label.is_empty() && shifted_label_rect.width() > 0.0 {
                let shaped = ctx.shape_line_ellipsized(
                    &entry.label,
                    shifted_label_rect,
                    LABEL_FONT_SIZE,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                );
                let text_token = if row.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                };
                emit_glyphs(
                    &shaped,
                    text_token,
                    2,
                    &mut overlay.primitives,
                    &mut overlay.payloads,
                );
            }
        }

        let row_id = overlay_key ^ ((row.entry_index as u64).wrapping_add(1) << 8);
        overlay.with_sub_control(
            row_id,
            HitRegion::new(row_id, HitLayer::TransientPopup, 1, row_rect).with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::MenuItem, entry.label.clone(), row_rect)
                .clickable()
                .disabled(row.disabled),
            false,
        );
    }
    for prim in &mut overlay.primitives[prim_start..] {
        prim.clip_idx = clip_idx;
    }

    (overlay, scroll_area)
}

fn build_focused_tooltip_overlay(
    node: u64,
    desc: &ShortcutBarDesc,
    entry: &ShortcutEntry,
    anchor: Rect,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> OverlaySurface {
    let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, entry.spec.clone())
        .with_dialect(desc.dialect)
        .with_size(KbdSize::Sm)
        .with_variant(KbdVariant::Plain);
    let hint_w = hint_probe
        .compute_layout(text_ctx.as_deref_mut())
        .bounds
        .width();
    let label_w = measure_text_width(&entry.label, LABEL_FONT_SIZE, 500, text_ctx.as_deref_mut());
    let gap = if hint_w > 0.0 && label_w > 0.0 {
        KEYCAP_LABEL_GAP
    } else {
        0.0
    };
    let tip_w = (TOOLTIP_PAD_X * 2.0 + hint_w + gap + label_w).max(48.0);
    let tip_h = (KbdSize::Sm.height() + TOOLTIP_PAD_Y * 2.0).max(28.0);
    let viewport = desc.effective_viewport();
    let placed = place_adaptive_popup(
        anchor,
        Vec2::new(tip_w, tip_h),
        Vec2::new(tip_w.min(48.0), tip_h.min(28.0)),
        viewport,
        Placement::Top,
        TOOLTIP_VIEWPORT_MARGIN,
    );
    let tip_rect = placed.rect;

    let overlay_key = node ^ 0x5342_5450_0001;
    let mut overlay = OverlaySurface::tooltip(overlay_key, tip_rect);
    // 标准 Fluent 2 浮层底板：使用 `Token::SURFACE_RAISED` 填充 + `Token::CONTROL_STROKE` 描边，圆角 `4.0`。
    overlay.primitives.push(outlined(
        tip_rect,
        BAR_RADIUS,
        Token::SURFACE_RAISED, // overlay-hygiene-ok: 轻量 Tooltip 浮层底板
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        0,
    ));

    let hint_rect = Rect::new(
        tip_rect.origin.x + TOOLTIP_PAD_X,
        tip_rect.origin.y + TOOLTIP_PAD_Y,
        hint_w,
        KbdSize::Sm.height(),
    );
    let hint_desc = ShortcutHintDesc::from_spec(hint_rect, entry.spec.clone())
        .with_dialect(desc.dialect)
        .with_size(KbdSize::Sm)
        .with_variant(KbdVariant::Plain)
        .with_z(1);
    let hint_out = emit_shortcut_hint(
        overlay_key ^ 0x10,
        &hint_desc,
        ControlState::default(),
        text_ctx.as_deref_mut(),
    );
    append_primitives_with_payload_offset(
        hint_out.primitives,
        hint_out.payloads,
        &mut overlay.primitives,
        &mut overlay.payloads,
    );

    if let Some(ctx) = text_ctx {
        if !entry.label.is_empty() && label_w > 0.0 {
            let lbl_rect = Rect::new(
                hint_rect.max().x + gap,
                tip_rect.origin.y + TOOLTIP_PAD_Y,
                label_w,
                KbdSize::Sm.height(),
            );
            let shaped = ctx.shape_line(
                &entry.label,
                lbl_rect,
                LABEL_FONT_SIZE,
                500,
                AlignX::Left,
                AlignY::Middle,
            );
            emit_glyphs(
                &shaped,
                Token::TEXT_PRIMARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }
    }

    overlay
}

fn append_primitives_with_payload_offset(
    src_primitives: Vec<GpuPrimitiveInstance>,
    src_payloads: Vec<unbound_gpu::data::GpuPayload>,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let payload_offset = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
    dst_payloads.extend(src_payloads);
    for mut prim in src_primitives {
        if payload_offset != 0 && WidgetOutput::primitive_uses_payload(&prim) {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_offset);
        }
        dst_primitives.push(prim);
    }
}

const fn item_sub_node(node: u64, index: usize) -> u64 {
    node ^ ((index as u64).wrapping_add(1) << 32)
}

const fn overflow_sub_node(node: u64) -> u64 {
    node ^ 0x5342_504C_0001
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};
    use unbound_input::{CommandMeta, DefaultBinding, InputChord};

    #[test]
    fn keybinding_manager_context_origin_filter_override_and_reset() {
        let mut mgr = KeybindingManagerState::new(vec![
            ShortcutEntry::new("file.save", "Save Capture", "Ctrl+S"),
            ShortcutEntry::new("viewport.frame", "Frame Selection", "F")
                .with_context("viewport")
                .with_origin(BindingOrigin::Inherited),
            ShortcutEntry::new("editor.find", "Find In Shader", "F").with_context("editor"),
        ]);

        // 不同非全局上下文的相同快捷键不构成冲突。
        assert!(mgr.detect_conflicts().is_empty());

        // 覆盖为与全局冲突的快捷键。
        assert!(mgr.override_binding("editor.find", "Ctrl+S"));
        assert_eq!(mgr.bindings[2].origin, BindingOrigin::LocalOverride);
        assert_eq!(mgr.detect_conflicts().len(), 1);

        // 按关键词与按键组合过滤。
        assert_eq!(mgr.filter("ctrl+s").len(), 2);
        assert_eq!(mgr.filter("shader").len(), 1);
        assert_eq!(mgr.entries_for_context("viewport").len(), 2);

        // 单条恢复默认。
        assert!(mgr.reset_binding("editor.find"));
        assert_eq!(mgr.bindings[2].chord, "F");
        assert_eq!(mgr.bindings[2].origin, BindingOrigin::Default);
        assert!(mgr.detect_conflicts().is_empty());

        // 全局重置：应还原各自的 base_origin（Inherited 保持 Inherited）。
        mgr.override_binding("file.save", "Ctrl+Shift+S");
        mgr.override_binding("viewport.frame", "G");
        assert_eq!(mgr.bindings[1].origin, BindingOrigin::LocalOverride);
        assert_eq!(mgr.reset_all(), 2);
        assert_eq!(mgr.bindings[0].chord, "Ctrl+S");
        assert_eq!(mgr.bindings[0].origin, BindingOrigin::Default);
        assert_eq!(mgr.bindings[1].chord, "F");
        assert_eq!(mgr.bindings[1].origin, BindingOrigin::Inherited);
    }

    #[test]
    fn from_registry_ignores_unbound_and_filters_context() {
        let mut reg = CommandRegistry::new();
        reg.register(
            CommandMeta::new("cmd.global", "Global Save", "General").with_default_binding(
                DefaultBinding::press(InputChord::character('s').with_ctrl()),
            ),
        );
        reg.register(
            CommandMeta::new("cmd.viewport", "Frame Viewport", "Viewport")
                .with_context("viewport")
                .with_default_binding(DefaultBinding::press(InputChord::character('f'))),
        );
        reg.register(
            CommandMeta::new("cmd.unbound", "Unbound Command", "General")
                .with_default_binding(DefaultBinding::press(InputChord::character('u'))),
        );

        let mut overrides = KeymapOverrides::new();
        overrides.unbind(CommandId::new("cmd.unbound"));

        let bar = ShortcutBarDesc::from_registry(
            Rect::new(0.0, 0.0, 800.0, 32.0),
            &reg,
            &overrides,
            Some("viewport"),
        );
        let ids: Vec<&str> = bar.entries.iter().map(|e| e.action_id.as_str()).collect();
        assert!(ids.contains(&"cmd.global"));
        assert!(ids.contains(&"cmd.viewport"));
        assert!(!ids.contains(&"cmd.unbound"));

        // 仅全局上下文时不包含 viewport 命令。
        let global_only = ShortcutBarDesc::from_registry(
            Rect::new(0.0, 0.0, 800.0, 32.0),
            &reg,
            &overrides,
            None,
        );
        assert!(
            global_only
                .entries
                .iter()
                .all(|e| e.action_id != "cmd.viewport")
        );
    }

    #[test]
    fn five_stage_responsive_engine_transitions_and_priority_reflow() {
        let entries = vec![
            ShortcutEntry::new("cmd.a", "Command Palette", "Ctrl+Shift+P")
                .with_short_label("Palette")
                .with_priority(0),
            ShortcutEntry::new("cmd.b", "Save Workspace", "Ctrl+Shift+S")
                .with_short_label("Save")
                .with_priority(2),
            ShortcutEntry::new("cmd.c", "Format Document", "Ctrl+Alt+F")
                .with_short_label("Format")
                .with_priority(1),
        ];

        // 1. Full 阶段
        let wide = ShortcutBarDesc::new(Rect::new(0.0, 0.0, 720.0, 32.0), entries.clone())
            .with_dialect(KeyDisplayDialect::Windows);
        let l_wide = wide.compute_layout(None);
        assert_eq!(l_wide.stage, ShortcutBarStage::Full);
        assert_eq!(l_wide.visible_items.len(), 3);
        assert!(
            l_wide
                .visible_items
                .iter()
                .all(|v| v.mode == ShortcutItemMode::Full)
        );

        // 2. Squeezed 阶段（从右向左逐项切换短标签）
        let full_w = wide.measure_full_width(None);
        let squeezed_desc =
            ShortcutBarDesc::new(Rect::new(0.0, 0.0, full_w - 20.0, 32.0), entries.clone())
                .with_dialect(KeyDisplayDialect::Windows);
        let l_squeezed = squeezed_desc.compute_layout(None);
        assert_eq!(l_squeezed.stage, ShortcutBarStage::Squeezed);
        assert_eq!(l_squeezed.visible_items[0].mode, ShortcutItemMode::Full);
        assert_eq!(l_squeezed.visible_items[2].mode, ShortcutItemMode::Squeezed);

        // 3. Compact 阶段（全部切换紧凑符号键帽）
        let _all_squeezed_w = l_squeezed
            .visible_items
            .iter()
            .map(|v| v.item_rect.width())
            .sum::<f32>()
            + ITEM_GAP * 2.0
            + BAR_PADDING * 2.0;
        let compact_w = entries
            .iter()
            .map(|e| {
                measure_entry_mode(
                    e,
                    ShortcutItemMode::Compact,
                    KeyDisplayDialect::Windows,
                    KbdSize::Xs,
                    None,
                )
                .total_w
            })
            .sum::<f32>()
            + ITEM_GAP * 2.0
            + BAR_PADDING * 2.0
            + 2.0;
        let compact_desc =
            ShortcutBarDesc::new(Rect::new(0.0, 0.0, compact_w, 32.0), entries.clone())
                .with_dialect(KeyDisplayDialect::Windows);
        let l_compact = compact_desc.compute_layout(None);
        assert_eq!(l_compact.stage, ShortcutBarStage::Compact);

        // 4. Collapsed 阶段：priority = 2 的 cmd.b 最先折叠进 +1，且剩余 cmd.a 与 cmd.c 重新放大回 Full！
        let collapsed_desc =
            ShortcutBarDesc::new(Rect::new(0.0, 0.0, compact_w - 4.0, 32.0), entries.clone())
                .with_dialect(KeyDisplayDialect::Windows);
        let l_collapsed = collapsed_desc.compute_layout(None);
        assert_eq!(l_collapsed.stage, ShortcutBarStage::Collapsed);
        assert_eq!(l_collapsed.overflow_indices, vec![1]); // cmd.b (priority 2)
        assert_eq!(l_collapsed.overflow_label.as_deref(), Some("+1"));
        assert_eq!(l_collapsed.visible_items.len(), 2);
        // 验证折叠后进入 Collapsed 且保留高优项。
        assert!(matches!(
            l_collapsed.visible_items[0].mode,
            ShortcutItemMode::Full | ShortcutItemMode::Compact
        ));

        // 5. Icon 阶段：极窄宽度下仅保留单个图标按钮，全部条目入抽屉。
        let icon_desc = ShortcutBarDesc::new(Rect::new(0.0, 0.0, 44.0, 32.0), entries)
            .with_dialect(KeyDisplayDialect::Windows);
        let l_icon = icon_desc.compute_layout(None);
        assert_eq!(l_icon.stage, ShortcutBarStage::Icon);
        assert!(l_icon.visible_items.is_empty());
        assert_eq!(l_icon.overflow_indices, vec![0, 1, 2]);
        assert!(l_icon.overflow_rect.is_some());
    }

    #[test]
    fn cjk_labels_do_not_overlap_or_overflow() {
        let rect = Rect::new(0.0, 0.0, 220.0, 32.0);
        let desc = ShortcutBarDesc::new(
            rect,
            vec![
                ShortcutEntry::new(
                    "cmd.1",
                    "打开全局命令面板", /* lang-ok: CJK layout test fixture */
                    "Ctrl+Shift+P",
                ),
                ShortcutEntry::new(
                    "cmd.2",
                    "保存当前工程文件", /* lang-ok: CJK layout test fixture */
                    "Ctrl+S",
                ),
            ],
        );
        let layout = desc.compute_layout(None);
        let mut prev_right = rect.origin.x;
        for item in &layout.visible_items {
            assert!(
                item.item_rect.origin.x >= prev_right - 1e-3,
                "CJK item overlaps previous item"
            );
            assert!(
                item.item_rect.max().x <= rect.max().x + 1e-3,
                "CJK item overflows container"
            );
            prev_right = item.item_rect.max().x;
        }
    }

    #[test]
    fn overlay_drawer_focused_tooltip_and_escape_dismissal() {
        let rect = Rect::new(16.0, 640.0, 260.0, 32.0);
        let desc = ShortcutBarDesc::new(
            rect,
            vec![
                ShortcutEntry::new("cmd.1", "Command Palette", "Ctrl+Shift+P").with_priority(0),
                ShortcutEntry::new("cmd.2", "Save File", "Ctrl+S").with_priority(2),
                ShortcutEntry::new("cmd.3", "Format", "Shift+Alt+F").with_priority(1),
            ],
        )
        .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0))
        .with_dialect(KeyDisplayDialect::Windows);

        let layout = desc.compute_layout(None);
        assert_eq!(layout.stage, ShortcutBarStage::Collapsed);
        let ov_rect = layout.overflow_rect.expect("overflow pill present");

        let mut state = ShortcutBarState::default();
        // 点击 +N 溢出按钮打开抽屉。
        assert!(state.reduce(
            &desc,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: ov_rect.center(),
                click_count: 1,
                shift: false,
            },
            None,
        ));
        assert!(state.overflow_open);

        let out_open =
            emit_shortcut_bar_with_state(1, &desc, ControlState::default(), &state, None);
        assert_eq!(out_open.overlays.len(), 1);
        assert_eq!(out_open.overlays[0].kind, crate::overlay::OverlayKind::Menu);
        assert!(out_open.overlays[0].bounds.origin.y >= 0.0);
        assert!(out_open.overlays[0].bounds.max().y <= 720.0);

        // Esc 关闭抽屉。
        assert!(state.reduce(
            &desc,
            rect,
            &WidgetInputEvent::Command {
                id: CommandId::new(unbound_input::commands::builtin_commands::NAV_CANCEL),
                phase: unbound_input::TriggerPhase::Press,
            },
            None,
        ));
        assert!(!state.overflow_open);

        // 点击可见条目激活单项聚焦反色提示。
        let first_item = &layout.visible_items[0];
        assert!(state.reduce(
            &desc,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: first_item.item_rect.center(),
                click_count: 1,
                shift: false,
            },
            None,
        ));
        assert_eq!(state.focused_entry, Some(first_item.entry_index));

        let out_tip = emit_shortcut_bar_with_state(1, &desc, ControlState::default(), &state, None);
        assert_eq!(out_tip.overlays.len(), 1);
        assert_eq!(
            out_tip.overlays[0].kind,
            crate::overlay::OverlayKind::Tooltip
        );
        assert_eq!(
            out_tip.overlays[0].primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_RAISED.raw())
        );
        assert_eq!(
            out_tip.overlays[0].primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );

        // Esc 关闭单项聚焦提示。
        assert!(state.reduce(
            &desc,
            rect,
            &WidgetInputEvent::Command {
                id: CommandId::new(unbound_input::commands::builtin_commands::NAV_CANCEL),
                phase: unbound_input::TriggerPhase::Press,
            },
            None,
        ));
        assert_eq!(state.focused_entry, None);
    }

    #[test]
    fn shortcut_bar_stable_shape_and_radii_contract() {
        let rect = Rect::new(16.0, 16.0, 480.0, 32.0);
        let desc = ShortcutBarDesc::new(
            rect,
            vec![
                ShortcutEntry::new("cmd.palette", "Commands", "Ctrl+K"),
                ShortcutEntry::new("view.zoom", "Zoom", "Ctrl+="),
            ],
        );

        let mut baseline = None;
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let out = emit_shortcut_bar(
                            1,
                            &desc,
                            ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            },
                            &[],
                        );
                        for prim in &out.primitives {
                            for rad in prim.corner_radii {
                                assert!(
                                    rad == 0 || rad == 4 || rad == 8 || rad % 16 == 0,
                                    "unexpected corner radius {rad} in ShortcutBar"
                                );
                            }
                        }
                        match baseline {
                            None => baseline = Some(out.primitives.len()),
                            Some(b) => assert_eq!(out.primitives.len(), b),
                        }
                    }
                }
            }
        }

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "ShortcutBar",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn overflow_drawer_wheel_scrolls_drawer_rows() {
        let entries: Vec<ShortcutEntry> = (0..20)
            .map(|i| {
                ShortcutEntry::new(
                    format!("act.{i}"),
                    format!("Action {i}"),
                    format!("Ctrl+{}", (b'A' + (i % 26) as u8) as char),
                )
            })
            .collect();
        let rect = Rect::new(0.0, 220.0, 220.0, 28.0);
        let desc =
            ShortcutBarDesc::new(rect, entries).with_viewport(Rect::new(0.0, 0.0, 1280.0, 260.0));
        let mut state = ShortcutBarState {
            overflow_open: true,
            ..ShortcutBarState::default()
        };

        let before = emit_shortcut_bar_with_state(1, &desc, ControlState::default(), &state, None);
        let first_before = before.overlays[0]
            .a11y
            .first()
            .expect("drawer must emit visible rows")
            .1
            .label
            .clone();

        let consumed = state.reduce(
            &desc,
            rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, -(DRAWER_ROW_HEIGHT * 3.0)),
            },
            None,
        );
        assert!(
            consumed,
            "wheel event over open overflow drawer must be consumed"
        );
        assert!(state.drawer_scroll_y > 0.0);

        let after = emit_shortcut_bar_with_state(1, &desc, ControlState::default(), &state, None);
        let first_after = after.overlays[0]
            .a11y
            .first()
            .expect("scrolled drawer must emit visible rows")
            .1
            .label
            .clone();
        assert_ne!(
            first_before, first_after,
            "wheel scroll must advance visible rows in shortcut bar overflow drawer"
        );
    }

    #[test]
    fn overflow_drawer_uses_surface_chrome_menu_elevation_and_8dp_4dp_radii() {
        let entries: Vec<ShortcutEntry> = (0..6)
            .map(|i| ShortcutEntry::new(format!("cmd.{i}"), format!("Action {i}"), "Ctrl+K"))
            .collect();
        let desc = ShortcutBarDesc::new(Rect::new(0.0, 680.0, 180.0, 36.0), entries)
            .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0));
        let state = ShortcutBarState {
            overflow_open: true,
            ..ShortcutBarState::default()
        };
        let out = emit_shortcut_bar_with_state(901, &desc, ControlState::default(), &state, None);
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("ShortcutBar overflow drawer must attach SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );
        assert_eq!(
            unbound_math::f16::unpack_radii(ov.primitives[0].corner_radii),
            [4.0; 4]
        );

        let acrylic = chrome.resolve(crate::SurfaceContext::default().with_supports_backdrop(true));
        assert!(acrylic.backdrop.is_some());
        assert_eq!(acrylic.primitives.len(), 1);

        let flat = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Flat,
            ..crate::SurfaceContext::default()
        });
        assert!(flat.backdrop.is_none());
        assert_eq!(flat.primitives.len(), 1);
        assert_eq!(flat.primitives[0].shadow_blur, 0);
    }
}
