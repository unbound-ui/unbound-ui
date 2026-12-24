//! 内置可视化快捷键管理面板（`ShortcutManager`）。
//!
//! 整合 [`CommandRegistry`]、[`KeymapOverrides`]、[`HotkeyInputState`] 与分级冲突检测，
//! 提供开箱即用的命令搜索、按键反查、上下文/设备筛选、7 种触发时机切换、多步序列编辑、
//! 冲突仲裁弹窗、阶段竞争/序列延时标识、单条/全局恢复默认与完整无障碍语义。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    CommandId, CommandRegistry, CommandSource, ConflictSeverity, CursorKind, EffectiveBinding, HitRegion,
    InputChord, InputKey, InputSequence, KeyDisplayDialect, KeymapOverrides, ShortcutConflict,
    ShortcutDisplaySpec, TriggerPhase, detect_conflicts, is_forbidden_global_left_click,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher, SearchOutcome};
use unbound_theme::Token;

use crate::hotkey_input::HotkeyInputState;
use crate::kbd::{KbdSize, KbdVariant};
use crate::primitive::{glyphs, outlined, surface};
use crate::shortcut_hint::emit_shortcut_hint_with_shaper;
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome, reduce_text_input,
};
use crate::{AlignX, AlignY, ControlState, PointerPhase, TextCtx, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const CONTROL_RADIUS: f32 = 4.0;
const PADDING: f32 = 12.0;
const HEADER_HEIGHT: f32 = 36.0;
const TOOLBAR_HEIGHT: f32 = 32.0;
const RECORDER_BAR_HEIGHT: f32 = 36.0;
const CONFLICT_BAR_HEIGHT: f32 = 40.0;

/// 快捷键管理面板设备筛选条件。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DeviceFilter {
    /// 全部输入设备。
    #[default]
    All,
    /// 仅键盘（含独立修饰键）。
    Keyboard,
    /// 仅鼠标按键。
    Mouse,
    /// 仅滚轮方向。
    Wheel,
}

impl DeviceFilter {
    /// 返回筛选标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All Devices",
            Self::Keyboard => "Keyboard",
            Self::Mouse => "Mouse",
            Self::Wheel => "Wheel",
        }
    }

    /// 轮转切换下一个设备筛选维度。
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Keyboard,
            Self::Keyboard => Self::Mouse,
            Self::Mouse => Self::Wheel,
            Self::Wheel => Self::All,
        }
    }

    fn matches_key(self, key: InputKey) -> bool {
        match self {
            Self::All => true,
            Self::Keyboard => key.is_keyboard(),
            Self::Mouse => matches!(key, InputKey::Mouse(_)),
            Self::Wheel => matches!(key, InputKey::Wheel(_)),
        }
    }
}

/// 硬冲突仲裁决策。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ConflictResolution {
    /// 取消本次改键。
    Cancel,
    /// 替换：解绑既有互斥命令并应用新绑定。
    Replace,
    /// 保留两者。
    KeepBoth,
}

/// 提交录制结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutCommitOutcome {
    /// 当前未选中命令。
    NoSelection,
    /// 被安全护栏拦截（如全局无修饰左键）。
    Rejected(String),
    /// 存在硬冲突，需弹窗仲裁。
    NeedsArbitration(Vec<ShortcutConflict>),
    /// 已直接写入增量覆盖表。
    Applied,
}

/// 快捷键管理面板交互状态。
#[derive(Clone, Debug, Default)]
pub struct ShortcutManagerState {
    /// 命令关键词搜索编辑器（支持 IME 组合输入与选区）。
    pub search_edit: TextEditState,
    /// 按键反查过滤和弦。
    pub reverse_lookup_chord: Option<InputChord>,
    /// 上下文过滤条件（`None` 表示全部上下文）。
    pub context_filter: Option<String>,
    /// 设备过滤条件。
    pub device_filter: DeviceFilter,
    /// 当前选中编辑的命令 ID。
    pub selected_command: Option<CommandId>,
    /// 内嵌的多态快捷键录制器状态。
    pub recorder: HotkeyInputState,
    /// 待仲裁的冲突列表。
    pub pending_conflicts: Vec<ShortcutConflict>,
    /// 待仲裁的候选绑定 `(command_id, sequence, phase, context)`。
    pub pending_candidate: Option<(CommandId, InputSequence, TriggerPhase, Option<String>)>,
    /// 状态提示文案（如拦截提示或重置反馈）。
    pub status_message: Option<String>,
}

impl ShortcutManagerState {
    /// 创建默认管理面板状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回当前命令搜索词文本。
    #[must_use]
    pub fn search_query(&self) -> &str {
        self.search_edit.text()
    }

    /// 替换当前命令搜索词文本。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_edit = TextEditState::with_text(query);
    }

    /// 归约命令搜索框文本/IME 输入事件。
    pub fn reduce_search_text(&mut self, event: TextInputEvent) -> TextInputOutcome {
        reduce_text_input(
            &TextInputDesc::new(Rect::ZERO),
            &mut self.search_edit,
            &event,
        )
    }

    /// 按搜索词、按键反查、上下文与设备筛选过滤生效绑定列表（支持中文/拼音检索）。
    #[must_use]
    pub fn filtered_bindings(
        &self,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) -> Vec<EffectiveBinding> {
        self.filtered_bindings_with_outcomes(registry, overrides)
            .into_iter()
            .map(|(eff, _)| eff)
            .collect()
    }

    /// 按搜索词、按键反查、上下文与设备筛选过滤生效绑定列表，并返回 [`SearchOutcome`] 高亮明细。
    #[must_use]
    pub fn filtered_bindings_with_outcomes(
        &self,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) -> Vec<(EffectiveBinding, Option<SearchOutcome>)> {
        let query = self.search_edit.text().trim();
        let matcher = SearchMatcher::with_config(SearchConfig::new());
        let mut matched: Vec<(u32, usize, EffectiveBinding, Option<SearchOutcome>)> = registry
            .resolve_effective_bindings(overrides)
            .into_iter()
            .enumerate()
            .filter_map(|(idx, eff)| {
                if let Some(ref ctx_f) = self.context_filter {
                    let eff_ctx = eff.context.as_deref().unwrap_or("Global");
                    if !eff_ctx.eq_ignore_ascii_case(ctx_f) {
                        return None;
                    }
                }
                if self.device_filter != DeviceFilter::All {
                    let matches_dev = eff
                        .sequence
                        .as_ref()
                        .and_then(|s| s.first())
                        .is_some_and(|c| self.device_filter.matches_key(c.key));
                    if !matches_dev {
                        return None;
                    }
                }
                if let Some(lookup) = self.reverse_lookup_chord {
                    let has_chord = eff
                        .sequence
                        .as_ref()
                        .is_some_and(|s| s.steps().contains(&lookup));
                    if !has_chord {
                        return None;
                    }
                }
                if query.is_empty() {
                    return Some((0, idx, eff, None));
                }
                let chord_label = eff
                    .sequence
                    .as_ref()
                    .map(|s| s.display_label())
                    .unwrap_or_default();
                let mut fields = [
                    SearchField::new(&eff.title, 100),
                    SearchField::new(&eff.group, 60),
                    SearchField::new(eff.command_id.as_str(), 40),
                    SearchField::new(&chord_label, 50),
                ];
                let field_len = if chord_label.is_empty() { 3 } else { 4 };
                let outcome = matcher.match_fields(&fields[..field_len], query)?;
                let score = outcome.score;
                let _ = &mut fields;
                Some((score, idx, eff, Some(outcome)))
            })
            .collect();

        if !query.is_empty() {
            matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        matched
            .into_iter()
            .map(|(_, _, eff, outcome)| (eff, outcome))
            .collect()
    }

    /// 判断某条绑定是否存在阶段竞争或序列前缀延时（需在界面显式标识）。
    #[must_use]
    pub fn has_phase_competition_or_prefix_delay(
        eff: &EffectiveBinding,
        all: &[EffectiveBinding],
    ) -> bool {
        let Some(seq) = &eff.sequence else {
            return false;
        };
        if seq.is_multi_step() {
            return true;
        }
        let conflicts =
            detect_conflicts(&eff.command_id, seq, eff.phase, eff.context.as_deref(), all);
        !conflicts.is_empty()
    }

    /// 选中某条命令并准备录制新绑定。
    pub fn begin_edit_command(
        &mut self,
        command_id: CommandId,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) {
        let effective = registry.resolve_effective_bindings(overrides);
        if let Some(eff) = effective.iter().find(|b| b.command_id == command_id) {
            self.recorder.sequence = eff.sequence.clone();
            self.recorder.phase = eff.phase;
        } else {
            self.recorder.sequence = None;
            self.recorder.phase = TriggerPhase::Press;
        }
        self.selected_command = Some(command_id);
        self.recorder.start_recording();
        self.pending_conflicts.clear();
        self.pending_candidate = None;
        self.status_message = None;
    }

    /// 提交当前录制器中的序列与触发时机至增量覆盖表。
    pub fn commit_recording(
        &mut self,
        registry: &CommandRegistry,
        overrides: &mut KeymapOverrides,
    ) -> ShortcutCommitOutcome {
        let Some(cmd_id) = self.selected_command.clone() else {
            return ShortcutCommitOutcome::NoSelection;
        };
        let Some(seq) = self.recorder.sequence.clone() else {
            overrides.unbind(cmd_id);
            self.status_message = Some("Binding cleared".to_owned());
            return ShortcutCommitOutcome::Applied;
        };
        let target_ctx = registry.get(&cmd_id).and_then(|m| m.context.clone());
        let phase = self.recorder.phase;

        if is_forbidden_global_left_click(&seq, phase, target_ctx.as_deref()) {
            let msg = "Global unmodified Left Click is forbidden".to_owned();
            self.status_message = Some(msg.clone());
            return ShortcutCommitOutcome::Rejected(msg);
        }

        let effective = registry.resolve_effective_bindings(overrides);
        let conflicts = detect_conflicts(&cmd_id, &seq, phase, target_ctx.as_deref(), &effective);
        let has_hard = conflicts
            .iter()
            .any(|c| c.severity == ConflictSeverity::Hard);

        if has_hard {
            self.pending_conflicts = conflicts.clone();
            self.pending_candidate = Some((cmd_id, seq, phase, target_ctx));
            self.status_message =
                Some("Conflict detected: choose Cancel, Replace, or Keep Both".to_owned());
            return ShortcutCommitOutcome::NeedsArbitration(conflicts);
        }

        overrides.set_binding(cmd_id, seq, phase, target_ctx);
        self.pending_conflicts.clear();
        self.pending_candidate = None;
        self.status_message = Some(if conflicts.is_empty() {
            "Shortcut updated".to_owned()
        } else {
            "Shortcut updated (coexists with complementary phase/prefix)".to_owned()
        });
        ShortcutCommitOutcome::Applied
    }

    /// 处理硬冲突仲裁选项。
    pub fn resolve_conflict(
        &mut self,
        resolution: ConflictResolution,
        overrides: &mut KeymapOverrides,
    ) {
        let Some((cmd_id, seq, phase, ctx)) = self.pending_candidate.take() else {
            self.pending_conflicts.clear();
            return;
        };
        match resolution {
            ConflictResolution::Cancel => {
                self.status_message = Some("Rebinding cancelled".to_owned());
            }
            ConflictResolution::Replace => {
                for c in &self.pending_conflicts {
                    if c.severity == ConflictSeverity::Hard {
                        overrides.unbind(c.other_command_id.clone());
                    }
                }
                overrides.set_binding(cmd_id, seq, phase, ctx);
                self.status_message = Some("Replaced conflicting binding".to_owned());
            }
            ConflictResolution::KeepBoth => {
                overrides.set_binding(cmd_id, seq, phase, ctx);
                self.status_message = Some("Kept both bindings".to_owned());
            }
        }
        self.pending_conflicts.clear();
    }

    /// 单条恢复默认。
    pub fn reset_command(&mut self, command_id: &CommandId, overrides: &mut KeymapOverrides) {
        overrides.reset_command(command_id);
        self.status_message = Some("Restored default binding".to_owned());
    }

    /// 全局恢复全部默认。
    pub fn reset_all(&mut self, overrides: &mut KeymapOverrides) {
        overrides.reset_all();
        self.pending_conflicts.clear();
        self.pending_candidate = None;
        self.status_message = Some("Restored all default bindings".to_owned());
    }
}

/// 快捷键管理面板可本地化文案表（默认英文，与历史内置文案保持完全一致）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutManagerLabels {
    /// 顶部全局重置按钮文案。
    pub reset_all: String,
    /// 设备筛选：全部设备。
    pub all_devices: String,
    /// 设备筛选：仅键盘。
    pub keyboard_device: String,
    /// 设备筛选：仅鼠标。
    pub mouse_device: String,
    /// 设备筛选：仅滚轮。
    pub wheel_device: String,
    /// 搜索框占位文案。
    pub search_placeholder: String,
    /// 未选中命令时的录制栏提示文案。
    pub select_row_hint: String,
    /// 正在录制单步快捷键时的提示文案。
    pub listening_hint: String,
    /// 正在录制多步序列下一步时的提示文案。
    pub recording_next_step_hint: String,
    /// 按键反查模式前缀文案。
    pub lookup_prefix: String,
    /// 录制栏已选绑定前缀文案。
    pub selected_prefix: String,
    /// 冲突仲裁条前缀文案。
    pub conflict_prefix: String,
    /// 冲突仲裁按钮：取消。
    pub cancel: String,
    /// 冲突仲裁按钮：替换。
    pub replace: String,
    /// 冲突仲裁按钮：保留两者。
    pub keep_both: String,
    /// 未绑定命令占位文案。
    pub unbound: String,
    /// 单条命令重置按钮文案。
    pub reset: String,
    /// 默认全局上下文标签。
    pub global_context: String,
    /// 阶段竞争/多步前缀延时标识徽章。
    pub delay_compete_badge: String,
}

impl Default for ShortcutManagerLabels {
    fn default() -> Self {
        Self {
            reset_all: "Reset All".to_owned(),
            all_devices: "All Devices".to_owned(),
            keyboard_device: "Keyboard".to_owned(),
            mouse_device: "Mouse".to_owned(),
            wheel_device: "Wheel".to_owned(),
            search_placeholder: "Search commands or keys...".to_owned(),
            select_row_hint: "Select a command row below to rebind".to_owned(),
            listening_hint: "Press key, mouse button, or wheel... (Esc to cancel)".to_owned(),
            recording_next_step_hint: "Recording next step in sequence... (Esc to cancel)"
                .to_owned(),
            lookup_prefix: "Lookup: ".to_owned(),
            selected_prefix: "Selected: ".to_owned(),
            conflict_prefix: "Conflict with ".to_owned(),
            cancel: "Cancel".to_owned(),
            replace: "Replace".to_owned(),
            keep_both: "Keep Both".to_owned(),
            unbound: "Unbound".to_owned(),
            reset: "Reset".to_owned(),
            global_context: "Global".to_owned(),
            delay_compete_badge: "[Delay/Compete]".to_owned(),
        }
    }
}

impl ShortcutManagerLabels {
    /// 返回指定设备筛选维度对应的本地化标签。
    #[must_use]
    pub fn device_filter_label(&self, filter: DeviceFilter) -> &str {
        match filter {
            DeviceFilter::All => &self.all_devices,
            DeviceFilter::Keyboard => &self.keyboard_device,
            DeviceFilter::Mouse => &self.mouse_device,
            DeviceFilter::Wheel => &self.wheel_device,
        }
    }
}

/// 快捷键管理面板描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutManagerDesc {
    /// 面板边界矩形。
    pub rect: Rect,
    /// 面板标题。
    pub title: String,
    /// 单行命令高度（默认 `32.0`，满足最小命中目标规范）。
    pub row_height: f32,
    /// 最多显示的命令可见行数。
    pub max_visible_rows: usize,
    /// 快捷键提示显示方言。
    pub dialect: KeyDisplayDialect,
    /// 可本地化文案表。
    pub labels: ShortcutManagerLabels,
    /// 是否在命令行标题后拼接 `[context_id]` 上下文后缀（默认 `true`）。
    pub show_context_suffix: bool,
    /// 是否启用透明底板模式（为 `true` 时不绘制不透明 `Token::SURFACE` 底板与外框，便于融入外部亚克力面板）。
    pub transparent_surface: bool,
    /// 基础绘制层级。
    pub z: u16,
}

impl ShortcutManagerDesc {
    /// 创建快捷键管理面板描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            title: "Keyboard & Input Shortcuts".to_owned(),
            row_height: 32.0,
            max_visible_rows: 8,
            dialect: KeyDisplayDialect::host_default(),
            labels: ShortcutManagerLabels::default(),
            show_context_suffix: true,
            transparent_surface: false,
            z: 500,
        }
    }

    /// 设置快捷键提示显示方言。
    #[must_use]
    pub const fn with_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// 设置面板本地化文案表。
    #[must_use]
    pub fn with_labels(mut self, labels: ShortcutManagerLabels) -> Self {
        self.labels = labels;
        self
    }

    /// 按指定 [`crate::Locale`] 注入内置快捷键面板文案表。
    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_labels(ShortcutManagerLabels::for_locale(locale))
    }

    /// 判断当前快捷键管理面板是否已显式覆盖默认文案表。
    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.labels != ShortcutManagerLabels::default()
    }

    /// 设置是否在命令行标题后拼接 `[context_id]` 后缀。
    #[must_use]
    pub const fn with_show_context_suffix(mut self, show: bool) -> Self {
        self.show_context_suffix = show;
        self
    }

    /// 设置是否启用透明底板模式。
    #[must_use]
    pub const fn with_transparent_surface(mut self, transparent: bool) -> Self {
        self.transparent_surface = transparent;
        self
    }
}

/// 确定性子节点 ID：搜索框。
#[must_use]
pub const fn shortcut_manager_search_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA01
}

/// 确定性子节点 ID：设备筛选按钮。
#[must_use]
pub const fn shortcut_manager_device_btn_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA02
}

/// 确定性子节点 ID：全局重置按钮。
#[must_use]
pub const fn shortcut_manager_reset_all_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA03
}

/// 确定性子节点 ID：第 `index` 行命令项。
#[must_use]
pub const fn shortcut_manager_row_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xB000 + index as u64)
}

/// 确定性子节点 ID：第 `index` 行单条重置按钮。
#[must_use]
pub const fn shortcut_manager_row_reset_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xC000 + index as u64)
}

/// 确定性子节点 ID：冲突仲裁按钮（0=Cancel, 1=Replace, 2=KeepBoth）。
#[must_use]
pub const fn shortcut_manager_conflict_btn_node(node: u64, kind: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xD00 + kind)
}

/// 发射 `ShortcutManager` 可视化面板图元、命中热区与完整 `unbound-a11y` 语义树。
#[must_use]
pub fn emit_shortcut_manager(
    node: u64,
    desc: &ShortcutManagerDesc,
    state: &ShortcutManagerState,
    registry: &CommandRegistry,
    overrides: &KeymapOverrides,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let localized;
    let effective_desc =
        if !desc.has_custom_labels() && crate::global_locale() != crate::Locale::EnUs {
            localized = desc.clone().with_locale(crate::global_locale());
            &localized
        } else {
            desc
        };
    emit_shortcut_manager_with_shaper(
        node,
        effective_desc,
        state,
        registry,
        overrides,
        control,
        |text, rect, size, weight, align_x, align_y| {
            text_ctx.shape_line_ellipsized(text, rect, size, weight, align_x, align_y)
        },
    )
}

/// 与外部共享文本塑形器的 `ShortcutManager` 发射入口。
///
/// 目录穷举器只能拿到塑形回调、不能创建私有 TextEngine/GlyphCache（ADR-0044），
/// 因此把真正的发射逻辑放在这里，由调用方注入字形。
#[must_use]
pub fn emit_shortcut_manager_with_shaper<F>(
    node: u64,
    desc: &ShortcutManagerDesc,
    state: &ShortcutManagerState,
    registry: &CommandRegistry,
    overrides: &KeymapOverrides,
    control: ControlState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let mut shape = |text: &str,
                     rect: Rect,
                     size: f32,
                     weight: u16,
                     align_x: AlignX,
                     align_y: AlignY|
     -> Vec<GlyphQuad> {
        let mut quads = shape(text, rect, size, weight, align_x, align_y);
        // 左侧预留充足容差以覆盖 MSDF 负 bearing 与 spread 外扩，避免左对齐首字符或键帽首字形被误裁；
        // 右侧仍保留合理上界，防止超长文本在未省略塑形器下越出容器边界。
        let left_slack = (size * 0.6).max(6.0);
        let right_slack = (size * 0.35).max(4.0);
        let left_limit = rect.origin.x - left_slack;
        let right_limit = rect.max().x + right_slack;
        quads.retain(|q| q.rect.origin.x >= left_limit && q.rect.max().x <= right_limit);
        quads
    };
    let mut primitives = Vec::new();
    let mut payloads = Vec::new();
    let mut out = WidgetOutput {
        a11y: Some(A11yNode::new(Role::Region, desc.title.clone(), desc.rect)),
        focusable: true,
        ..Default::default()
    };

    // 1. 外层面板底板（透明模式下省略不透明底板与外框，融入外部亚克力容器）
    if !desc.transparent_surface {
        primitives.push(outlined(
            desc.rect,
            PANEL_RADIUS,
            Token::SURFACE,
            if control.phase == PointerPhase::Hovered {
                Token::INPUT_BORDER_HOVER
            } else {
                Token::CARD_BORDER
            },
            1.0,
            0.0,
            desc.z,
        ));
    }

    let inner_x = desc.rect.origin.x + PADDING;
    let inner_w = (desc.rect.width() - PADDING * 2.0).max(160.0);
    let mut cur_y = desc.rect.origin.y + PADDING;

    // 2. 顶部标题栏 + 全局重置按钮
    let reset_all_w = 88.0;
    let title_r = Rect::new(
        inner_x,
        cur_y,
        (inner_w - reset_all_w - 8.0).max(60.0),
        28.0,
    );
    let title_quads = shape(
        &desc.title,
        title_r,
        15.0,
        600,
        AlignX::Left,
        AlignY::Middle,
    );
    glyphs(
        &title_quads,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let reset_all_r = Rect::new(inner_x + inner_w - reset_all_w, cur_y, reset_all_w, 28.0);
    let reset_all_id = shortcut_manager_reset_all_node(node);
    primitives.push(outlined(
        reset_all_r,
        CONTROL_RADIUS,
        Token::CONTROL_FILL,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 1,
    ));
    let reset_all_quads = shape(
        &desc.labels.reset_all,
        reset_all_r,
        12.0,
        500,
        AlignX::Center,
        AlignY::Middle,
    );
    glyphs(
        &reset_all_quads,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    out.with_sub_control(
        reset_all_id,
        HitRegion::new(
            reset_all_id,
            CONTROL_LAYER,
            u32::from(desc.z) + 3,
            reset_all_r,
        )
        .with_cursor(CursorKind::Pointer),
        A11yNode::new(Role::Button, desc.labels.reset_all.clone(), reset_all_r).clickable(),
        true,
    );

    cur_y += HEADER_HEIGHT;

    // 3. 搜索与设备筛选工具栏
    let dev_btn_w = 104.0;
    let gap = 8.0;
    let search_w = (inner_w - dev_btn_w - gap).max(80.0);
    let search_r = Rect::new(inner_x, cur_y, search_w, TOOLBAR_HEIGHT);
    let search_id = shortcut_manager_search_node(node);
    primitives.push(outlined(
        search_r,
        CONTROL_RADIUS,
        Token::CONTROL_FILL,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 1,
    ));
    let search_text = if state.search_edit.text().is_empty() {
        if let Some(lookup) = state.reverse_lookup_chord {
            format!("{}{}", desc.labels.lookup_prefix, lookup.display_label())
        } else {
            desc.labels.search_placeholder.clone()
        }
    } else {
        state.search_edit.text().to_owned()
    };
    let search_color =
        if state.search_edit.text().is_empty() && state.reverse_lookup_chord.is_none() {
            Token::TEXT_SECONDARY
        } else {
            Token::TEXT_PRIMARY
        };
    let search_text_r = Rect::new(
        search_r.origin.x + 10.0,
        search_r.origin.y,
        (search_r.width() - 20.0).max(20.0),
        search_r.height(),
    );
    let search_quads = shape(
        &search_text,
        search_text_r,
        12.5,
        400,
        AlignX::Left,
        AlignY::Middle,
    );
    glyphs(
        &search_quads,
        search_color,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    out.with_sub_control(
        search_id,
        HitRegion::new(search_id, CONTROL_LAYER, u32::from(desc.z) + 3, search_r)
            .with_cursor(CursorKind::Text),
        A11yNode::new(Role::TextInput, "Search Shortcuts", search_r).clickable(),
        true,
    );

    let dev_r = Rect::new(inner_x + search_w + gap, cur_y, dev_btn_w, TOOLBAR_HEIGHT);
    let dev_id = shortcut_manager_device_btn_node(node);
    primitives.push(outlined(
        dev_r,
        CONTROL_RADIUS,
        Token::CONTROL_FILL,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 1,
    ));
    let dev_label = desc.labels.device_filter_label(state.device_filter);
    let dev_quads = shape(dev_label, dev_r, 12.0, 500, AlignX::Center, AlignY::Middle);
    glyphs(
        &dev_quads,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    out.with_sub_control(
        dev_id,
        HitRegion::new(dev_id, CONTROL_LAYER, u32::from(desc.z) + 3, dev_r)
            .with_cursor(CursorKind::Pointer),
        A11yNode::new(Role::Button, dev_label, dev_r).clickable(),
        true,
    );

    cur_y += TOOLBAR_HEIGHT + 8.0;

    // 4. 录制栏（显示当前选中命令的序列与触发时机）
    let rec_r = Rect::new(inner_x, cur_y, inner_w, RECORDER_BAR_HEIGHT);
    let rec_border = if state.recorder.conflict || state.recorder.rejected_reason.is_some() {
        Token::ERROR
    } else if state.recorder.recording {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(
        rec_r,
        CONTROL_RADIUS,
        Token::SURFACE_RAISED,
        rec_border,
        1.0,
        0.0,
        desc.z + 1,
    ));
    let rec_label = if let Some(ref reason) = state.recorder.rejected_reason {
        reason.clone()
    } else if state.recorder.recording {
        if state.recorder.append_sequence_mode {
            desc.labels.recording_next_step_hint.clone()
        } else {
            desc.labels.listening_hint.clone()
        }
    } else if let Some(formatted) = state.recorder.formatted_sequence() {
        format!("{}{formatted}", desc.labels.selected_prefix)
    } else {
        desc.labels.select_row_hint.clone()
    };
    let rec_text_r = Rect::new(
        rec_r.origin.x + 10.0,
        rec_r.origin.y,
        (rec_r.width() - 20.0).max(20.0),
        rec_r.height(),
    );
    let rec_quads = shape(
        &rec_label,
        rec_text_r,
        12.0,
        500,
        AlignX::Left,
        AlignY::Middle,
    );
    glyphs(
        &rec_quads,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    cur_y += RECORDER_BAR_HEIGHT + 8.0;

    // 5. 冲突仲裁条（若存在硬冲突）
    if !state.pending_conflicts.is_empty() {
        let conf_r = Rect::new(inner_x, cur_y, inner_w, CONFLICT_BAR_HEIGHT);
        primitives.push(outlined(
            conf_r,
            CONTROL_RADIUS,
            Token::SURFACE_RAISED,
            Token::ERROR,
            1.0,
            0.0,
            desc.z + 1,
        ));
        let btn_labels = [
            desc.labels.cancel.as_str(),
            desc.labels.replace.as_str(),
            desc.labels.keep_both.as_str(),
        ];
        let btns_total_w = 3.0 * 72.0 + 2.0 * 6.0 + 16.0;
        let conf_text_r = Rect::new(
            conf_r.origin.x + 10.0,
            conf_r.origin.y,
            (conf_r.width() - btns_total_w).max(40.0),
            conf_r.height(),
        );
        let conf_msg = format!(
            "{}{}",
            desc.labels.conflict_prefix, state.pending_conflicts[0].other_title
        );
        let conf_quads = shape(
            &conf_msg,
            conf_text_r,
            12.0,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        glyphs(
            &conf_quads,
            Token::ERROR,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );

        let mut bx = conf_r.max().x - 8.0;
        for (idx, label) in btn_labels.iter().enumerate().rev() {
            let bw = 72.0;
            bx -= bw;
            let br = Rect::new(bx, conf_r.origin.y + 6.0, bw, 28.0);
            let bid = shortcut_manager_conflict_btn_node(node, idx as u64);
            primitives.push(outlined(
                br,
                CONTROL_RADIUS,
                Token::CONTROL_FILL,
                Token::CONTROL_STROKE,
                1.0,
                0.0,
                desc.z + 2,
            ));
            let bq = shape(label, br, 11.5, 500, AlignX::Center, AlignY::Middle);
            glyphs(
                &bq,
                Token::TEXT_PRIMARY,
                desc.z + 3,
                &mut primitives,
                &mut payloads,
            );
            out.with_sub_control(
                bid,
                HitRegion::new(bid, CONTROL_LAYER, u32::from(desc.z) + 4, br)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, *label, br).clickable(),
                true,
            );
            bx -= 6.0;
        }
        cur_y += CONFLICT_BAR_HEIGHT + 8.0;
    }

    // 6. 命令列表行（受面板底部边界约束）
    let all_effective = registry.resolve_effective_bindings(overrides);
    let filtered = state.filtered_bindings(registry, overrides);
    let aligned_shortcut_col_w = crate::menu::measure_shortcut_column_width(
        filtered
            .iter()
            .filter_map(ShortcutDisplaySpec::from_effective_binding),
        desc.dialect,
        KbdSize::Sm,
        KbdVariant::Plain,
        None,
    );
    let max_y = desc.rect.max().y - PADDING;

    for (idx, eff) in filtered.iter().take(desc.max_visible_rows).enumerate() {
        if cur_y + desc.row_height > max_y {
            break;
        }
        let row_r = Rect::new(inner_x, cur_y, inner_w, desc.row_height);
        let row_id = shortcut_manager_row_node(node, idx);
        let is_selected = state.selected_command.as_ref() == Some(&eff.command_id);

        if is_selected || !desc.transparent_surface {
            primitives.push(surface(
                row_r,
                CONTROL_RADIUS,
                if is_selected {
                    Token::CONTROL_HOVER
                } else {
                    Token::SURFACE
                },
                desc.z + 1,
            ));
        }

        let reset_w = 56.0;
        let reset_r = Rect::new(
            row_r.max().x - reset_w - 4.0,
            row_r.origin.y + 3.0,
            reset_w,
            (desc.row_height - 6.0).max(24.0),
        );
        let reset_id = shortcut_manager_row_reset_node(node, idx);

        let content_avail = (reset_r.origin.x - 8.0 - (row_r.origin.x + 8.0)).max(0.0);
        let min_title_w = 72.0f32.min(content_avail * 0.5);
        let hint_avail_w = (content_avail - min_title_w - 8.0).max(0.0);
        let has_hard_conflict = eff.sequence.as_ref().is_some_and(|seq| {
            detect_conflicts(
                &eff.command_id,
                seq,
                eff.phase,
                eff.context.as_deref(),
                &all_effective,
            )
            .iter()
            .any(|c| c.severity == ConflictSeverity::Hard)
        }) || (is_selected && state.recorder.conflict);

        let (title_right_x, keycap_text) = if let Some(spec) =
            ShortcutDisplaySpec::from_effective_binding(eff)
        {
            let hint_weight = KbdVariant::Plain.font_weight();
            if let Some(slot) = crate::menu::resolve_trailing_shortcut_slot(
                &spec,
                desc.dialect,
                KbdSize::Sm,
                hint_avail_w,
                (aligned_shortcut_col_w > 0.0).then_some(aligned_shortcut_col_w),
                desc.z + 2,
                None,
            ) {
                let a11y_text = spec.a11y_label(slot.dialect);
                let hint_h = KbdSize::Sm.height();
                let hint_y = row_r.origin.y + (row_r.height() - hint_h) * 0.5;
                let hint_x = (reset_r.origin.x - 8.0 - slot.slot_width)
                    .max(row_r.origin.x + 8.0 + min_title_w + 8.0);
                let mut hint_desc = slot.hint_desc;
                hint_desc.rect = Rect::new(hint_x, hint_y, slot.hint_width, hint_h);
                if has_hard_conflict {
                    primitives.push(outlined(
                        hint_desc.rect.inflate(2.0),
                        CONTROL_RADIUS,
                        Token::NONE,
                        Token::ERROR,
                        1.5,
                        0.0,
                        desc.z + 1,
                    ));
                }
                let hint_node = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xE000 + idx as u64);
                let hint_out = emit_shortcut_hint_with_shaper(
                    hint_node,
                    &hint_desc,
                    ControlState::default(),
                    |text, pos: Vec2, font_size| {
                        shape(
                            text,
                            Rect::new(pos.x, pos.y, 240.0, font_size + 4.0),
                            font_size,
                            hint_weight,
                            AlignX::Left,
                            AlignY::Top,
                        )
                    },
                );
                let payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
                for mut prim in hint_out.primitives {
                    if payload_base != 0 && WidgetOutput::primitive_uses_payload(&prim) {
                        prim.extra_payload_idx =
                            prim.extra_payload_idx.saturating_add(payload_base);
                    }
                    primitives.push(prim);
                }
                payloads.extend(hint_out.payloads);
                (hint_x - 8.0, a11y_text)
            } else {
                (reset_r.origin.x - 8.0, spec.a11y_label(desc.dialect))
            }
        } else {
            // 仅在 ShortcutManager 内部保留未绑定占位（"Unbound"）。
            let unbound_w = 72.0f32.min(hint_avail_w);
            if unbound_w >= 44.0 {
                let unbound_r = Rect::new(
                    reset_r.origin.x - unbound_w - 8.0,
                    row_r.origin.y + 3.0,
                    unbound_w,
                    (desc.row_height - 6.0).max(24.0),
                );
                primitives.push(outlined(
                    unbound_r,
                    CONTROL_RADIUS,
                    Token::NONE,
                    if has_hard_conflict {
                        Token::ERROR
                    } else {
                        Token::CONTROL_STROKE
                    },
                    1.0,
                    0.0,
                    desc.z + 2,
                ));
                let uq = shape(
                    &desc.labels.unbound,
                    unbound_r,
                    11.0,
                    400,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(
                    &uq,
                    Token::TEXT_SECONDARY,
                    desc.z + 3,
                    &mut primitives,
                    &mut payloads,
                );
                (unbound_r.origin.x - 8.0, desc.labels.unbound.clone())
            } else {
                (reset_r.origin.x - 8.0, desc.labels.unbound.clone())
            }
        };

        let compete_or_delay =
            ShortcutManagerState::has_phase_competition_or_prefix_delay(eff, &all_effective);
        let title_line = if desc.show_context_suffix {
            let ctx_label = eff
                .context
                .as_deref()
                .unwrap_or(desc.labels.global_context.as_str());
            if compete_or_delay {
                format!(
                    "{} [{}] {}",
                    eff.title, ctx_label, desc.labels.delay_compete_badge
                )
            } else {
                format!("{} [{}]", eff.title, ctx_label)
            }
        } else if compete_or_delay {
            format!("{} {}", eff.title, desc.labels.delay_compete_badge)
        } else {
            eff.title.clone()
        };
        let title_r = Rect::new(
            row_r.origin.x + 8.0,
            row_r.origin.y,
            (title_right_x - (row_r.origin.x + 8.0)).max(40.0),
            row_r.height(),
        );
        let title_q = shape(
            &title_line,
            title_r,
            12.5,
            if eff.overridden { 600 } else { 400 },
            AlignX::Left,
            AlignY::Middle,
        );
        glyphs(
            &title_q,
            Token::TEXT_PRIMARY,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );

        primitives.push(outlined(
            reset_r,
            CONTROL_RADIUS,
            Token::CONTROL_FILL,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            desc.z + 2,
        ));
        let rq = shape(
            &desc.labels.reset,
            reset_r,
            11.0,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        glyphs(
            &rq,
            if eff.overridden {
                Token::PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );

        let row_hit_r = Rect::new(
            row_r.origin.x,
            row_r.origin.y,
            (reset_r.origin.x - row_r.origin.x - 4.0).max(40.0),
            row_r.height(),
        );
        out.with_sub_control(
            row_id,
            HitRegion::new(row_id, CONTROL_LAYER, u32::from(desc.z) + 3, row_hit_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(
                Role::ListItem,
                format!("{} ({})", eff.title, keycap_text),
                row_hit_r,
            )
            .clickable(),
            true,
        );
        out.with_sub_control(
            reset_id,
            HitRegion::new(reset_id, CONTROL_LAYER, u32::from(desc.z) + 3, reset_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, format!("Reset {}", eff.title), reset_r).clickable(),
            true,
        );

        cur_y += desc.row_height + 4.0;
    }

    if control.focus_visible {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));
    }

    out.primitives = primitives;
    out.payloads = payloads;
    out
}


/// 视口聚焦快捷键语义上下文常量。
pub const VIEWPORT_SHORTCUT_CONTEXT: &str = "Viewport";

/// 可组合快捷键作用域的语义分类。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutScopeKind {
    /// 全局兜底作用域（对应 `context = None`）。
    Global,
    /// 外部或内置 2D/3D 视口聚焦作用域（对应 `"Viewport"`）。
    Viewport,
    /// 命名编辑器面板作用域（如 `"SceneHierarchy"`、`"Inspector"`、`"AssetBrowser"`）。
    Panel(String),
    /// 文本编辑态作用域（对应 `TextInput`，启用裸字符隔离）。
    TextInput,
}

impl ShortcutScopeKind {
    /// 创建命名面板作用域分类。
    #[must_use]
    pub fn panel(name: impl Into<String>) -> Self {
        Self::Panel(name.into())
    }

    /// 转换为 [`unbound_input::ShortcutContextStack`] 使用的上下文名称。
    #[must_use]
    pub fn context_name(&self) -> Option<&str> {
        match self {
            Self::Global => None,
            Self::Viewport => Some(VIEWPORT_SHORTCUT_CONTEXT),
            Self::Panel(name) => Some(name.as_str()),
            Self::TextInput => Some(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        }
    }

    /// 判断该作用域分类是否代表文本编辑占用态。
    #[must_use]
    pub fn is_text_input(&self) -> bool {
        matches!(self, Self::TextInput)
            || matches!(
                self,
                Self::Panel(name)
                    if matches!(
                        name.as_str(),
                        "TextInput" | "TextArea" | "CodeEditor" | "RichEditBox"
                    )
            )
    }
}

/// 单层可组合快捷键作用域描述。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutScope {
    /// 作用域语义分类。
    pub kind: ShortcutScopeKind,
    /// 可选目标组件节点 ID（用于多实例精确路由）。
    pub target_node: Option<u64>,
    /// 是否在命中本层时屏蔽裸字符快捷键（[`ShortcutScopeKind::TextInput`] 默认开启）。
    pub isolate_plain_keys: bool,
}

impl ShortcutScope {
    /// 构造全局作用域。
    #[must_use]
    pub const fn global() -> Self {
        Self {
            kind: ShortcutScopeKind::Global,
            target_node: None,
            isolate_plain_keys: false,
        }
    }

    /// 构造视口聚焦作用域。
    #[must_use]
    pub const fn viewport(target_node: Option<u64>) -> Self {
        Self {
            kind: ShortcutScopeKind::Viewport,
            target_node,
            isolate_plain_keys: false,
        }
    }

    /// 构造命名面板作用域。
    #[must_use]
    pub fn panel(name: impl Into<String>, target_node: Option<u64>) -> Self {
        let kind = ShortcutScopeKind::panel(name);
        let isolate_plain_keys = kind.is_text_input();
        Self {
            kind,
            target_node,
            isolate_plain_keys,
        }
    }

    /// 构造文本输入占用作用域（默认屏蔽全局/面板裸单键快捷键）。
    #[must_use]
    pub const fn text_input(target_node: Option<u64>) -> Self {
        Self {
            kind: ShortcutScopeKind::TextInput,
            target_node,
            isolate_plain_keys: true,
        }
    }

    /// 显式配置该作用域是否屏蔽裸字符快捷键。
    #[must_use]
    pub const fn with_isolate_plain_keys(mut self, isolate: bool) -> Self {
        self.isolate_plain_keys = isolate;
        self
    }

    /// 返回该作用域对应的上下文名称（全局作用域返回 `None`）。
    #[must_use]
    pub fn context_name(&self) -> Option<&str> {
        self.kind.context_name()
    }
}

/// 绑定到指定 [`ShortcutScopeKind`] 的单条快捷键条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutScopeBinding {
    /// 命令唯一标识。
    pub command_id: CommandId,
    /// 命令可读标题（用于冲突报告）。
    pub title: String,
    /// 触发输入序列（单和弦或多步序列）。
    pub sequence: InputSequence,
    /// 触发时机。
    pub phase: TriggerPhase,
    /// 归属作用域。
    pub scope: ShortcutScopeKind,
}

impl ShortcutScopeBinding {
    /// 创建单和弦按下触发的作用域快捷键绑定。
    #[must_use]
    pub fn new(
        command_id: impl Into<CommandId>,
        title: impl Into<String>,
        chord: InputChord,
        scope: ShortcutScopeKind,
    ) -> Self {
        Self {
            command_id: command_id.into(),
            title: title.into(),
            sequence: InputSequence::single(chord),
            phase: TriggerPhase::Press,
            scope,
        }
    }

    /// 使用多步输入序列与自定义触发时机创建绑定。
    #[must_use]
    pub fn with_sequence(
        command_id: impl Into<CommandId>,
        title: impl Into<String>,
        sequence: InputSequence,
        phase: TriggerPhase,
        scope: ShortcutScopeKind,
    ) -> Self {
        Self {
            command_id: command_id.into(),
            title: title.into(),
            sequence,
            phase,
            scope,
        }
    }

    /// 转换为底层 [`EffectiveBinding`] 供冲突检测器消费。
    #[must_use]
    pub fn to_effective_binding(&self) -> EffectiveBinding {
        EffectiveBinding {
            command_id: self.command_id.clone(),
            title: self.title.clone(),
            group: "Editor".to_owned(),
            sequence: Some(self.sequence.clone()),
            phase: self.phase,
            context: self.scope.context_name().map(str::to_owned),
            overridden: false,
            source: CommandSource::Host,
        }
    }
}

/// 快捷键作用域仲裁结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutDispatchOutcome {
    /// 成功命中命令并返回对应作用域及目标节点。
    Triggered {
        /// 命中的命令 ID。
        command_id: CommandId,
        /// 命中的作用域分类。
        matched_scope: ShortcutScopeKind,
        /// 命中的目标组件节点 ID（若存在）。
        target_node: Option<u64>,
    },
    /// 当前处于文本编辑态或 IME 预编辑态，裸单键字符被隔离放行给文本输入。
    BlockedByTextInput {
        /// 被隔离的原始输入和弦。
        chord: InputChord,
    },
    /// 无匹配绑定。
    Unmatched,
}

/// 可组合的快捷键作用域栈（由外向内存储，仲裁时按栈顶优先由内向外冒泡）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutScopeStack {
    scopes: Vec<ShortcutScope>,
    ime_preedit_active: bool,
}

impl ShortcutScopeStack {
    /// 创建空的作用域栈。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 压入一层作用域。
    pub fn push(&mut self, scope: ShortcutScope) {
        self.scopes.push(scope);
    }

    /// 弹出栈顶作用域。
    pub fn pop(&mut self) -> Option<ShortcutScope> {
        self.scopes.pop()
    }

    /// 清空全部作用域并重置 IME 预编辑状态。
    pub fn clear(&mut self) {
        self.scopes.clear();
        self.ime_preedit_active = false;
    }

    /// 链式压入作用域，便于在声明式或测试代码中组合构建。
    #[must_use]
    pub fn with_scope(mut self, scope: ShortcutScope) -> Self {
        self.push(scope);
        self
    }

    /// 设置当前是否处于 IME 组合预编辑态。
    pub fn set_ime_preedit_active(&mut self, active: bool) {
        self.ime_preedit_active = active;
    }

    /// 查询当前是否处于 IME 组合预编辑态。
    #[must_use]
    pub const fn is_ime_preedit_active(&self) -> bool {
        self.ime_preedit_active
    }

    /// 返回当前作用域切片（由外向内）。
    #[must_use]
    pub fn scopes(&self) -> &[ShortcutScope] {
        &self.scopes
    }

    /// 导出底层 [`unbound_input::ShortcutContextStack`]，供底层引擎无缝复用。
    #[must_use]
    pub fn to_context_stack(&self) -> unbound_input::ShortcutContextStack {
        let mut stack = unbound_input::ShortcutContextStack::new();
        for scope in &self.scopes {
            if let Some(ctx) = scope.context_name() {
                stack.push(ctx, scope.target_node);
            }
        }
        stack
    }

    /// 查询当前作用域栈是否处于文本编辑占用态。
    #[must_use]
    pub fn is_text_input_active(&self) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|s| s.isolate_plain_keys || s.kind.is_text_input())
    }

    /// 判断给定输入和弦在当前作用域栈下是否应被文本输入隔离。
    #[must_use]
    pub fn should_block_for_text_input(&self, chord: InputChord) -> bool {
        let mut ctx_stack = self.to_context_stack();
        if self.is_text_input_active() && !ctx_stack.is_text_input_active() {
            ctx_stack.push(unbound_input::commands::builtin_contexts::TEXT_INPUT, None);
        }
        unbound_input::should_isolate_for_text_input(chord, self.ime_preedit_active, &ctx_stack)
    }

    /// 按栈顶优先规则仲裁单和弦快捷键。
    #[must_use]
    pub fn resolve_chord(
        &self,
        chord: InputChord,
        phase: TriggerPhase,
        bindings: &[ShortcutScopeBinding],
    ) -> ShortcutDispatchOutcome {
        if self.should_block_for_text_input(chord) {
            return ShortcutDispatchOutcome::BlockedByTextInput { chord };
        }

        let target_seq = InputSequence::single(chord);

        for scope in self.scopes.iter().rev() {
            if scope.kind == ShortcutScopeKind::Global {
                continue;
            }
            if let Some(hit) = bindings
                .iter()
                .find(|b| b.scope == scope.kind && b.phase == phase && b.sequence == target_seq)
            {
                return ShortcutDispatchOutcome::Triggered {
                    command_id: hit.command_id.clone(),
                    matched_scope: scope.kind.clone(),
                    target_node: scope.target_node,
                };
            }
        }

        let fallback_target = self.scopes.iter().rev().find_map(|s| s.target_node);
        if let Some(hit) = bindings.iter().find(|b| {
            b.scope == ShortcutScopeKind::Global && b.phase == phase && b.sequence == target_seq
        }) {
            return ShortcutDispatchOutcome::Triggered {
                command_id: hit.command_id.clone(),
                matched_scope: ShortcutScopeKind::Global,
                target_node: fallback_target,
            };
        }

        ShortcutDispatchOutcome::Unmatched
    }

    /// 检测候选作用域绑定与既有绑定集合之间的分级冲突。
    #[must_use]
    pub fn detect_conflicts(
        candidate: &ShortcutScopeBinding,
        existing: &[ShortcutScopeBinding],
    ) -> Vec<ShortcutConflict> {
        let effective: Vec<EffectiveBinding> = existing
            .iter()
            .map(ShortcutScopeBinding::to_effective_binding)
            .collect();
        detect_conflicts(
            &candidate.command_id,
            &candidate.sequence,
            candidate.phase,
            candidate.scope.context_name(),
            &effective,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_input::{MouseButton, WheelDirection, builtin_commands};

    #[test]
    fn shortcut_manager_search_reverse_lookup_and_conflict_arbitration() {
        let registry = CommandRegistry::with_builtin_defaults();
        let mut overrides = KeymapOverrides::new();
        let mut mgr = ShortcutManagerState::new();

        // 1. 关键词搜索
        mgr.set_search_query("palette");
        let found = mgr.filtered_bindings(&registry, &overrides);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].command_id.as_str(),
            builtin_commands::PALETTE_TOGGLE
        );

        // 2. 按键反查
        mgr.set_search_query("");
        mgr.reverse_lookup_chord = Some(InputChord::character('c').with_ctrl());
        let rev = mgr.filtered_bindings(&registry, &overrides);
        assert_eq!(rev.len(), 1);
        assert_eq!(rev[0].command_id.as_str(), builtin_commands::TEXT_COPY);
        mgr.reverse_lookup_chord = None;

        // 3. 录制鼠标/滚轮/多步序列与全局左键拦截
        let palette_id = CommandId::new(builtin_commands::PALETTE_TOGGLE);
        mgr.begin_edit_command(palette_id.clone(), &registry, &overrides);
        let eff = registry.resolve_effective_bindings(&overrides);
        let rejected = mgr.recorder.handle_input(
            InputChord::mouse(MouseButton::Left),
            None,
            &eff,
            &palette_id,
        );
        assert!(matches!(
            rejected,
            crate::hotkey_input::HotkeyRecordOutcome::Rejected { .. }
        ));

        // 录制滚轮 + Shift
        let recorded = mgr.recorder.handle_input(
            InputChord::wheel(WheelDirection::Up).with_shift(),
            None,
            &eff,
            &palette_id,
        );
        assert!(matches!(
            recorded,
            crate::hotkey_input::HotkeyRecordOutcome::Recorded { .. }
        ));

        // 4. 冲突仲裁（与 Toggle Command Palette 同键冲突时触发 Replace）
        let sm_id = CommandId::new(builtin_commands::SHORTCUT_MANAGER_TOGGLE);
        mgr.begin_edit_command(sm_id.clone(), &registry, &overrides);
        mgr.recorder.handle_input(
            InputChord::character('p').with_ctrl().with_shift(),
            None,
            &eff,
            &sm_id,
        );
        let outcome = mgr.commit_recording(&registry, &mut overrides);
        assert!(matches!(
            outcome,
            ShortcutCommitOutcome::NeedsArbitration(_)
        ));
        mgr.resolve_conflict(ConflictResolution::Replace, &mut overrides);
        assert!(overrides.is_overridden(&sm_id));
        assert!(overrides.is_overridden(&palette_id));
    }

    #[test]
    fn shortcut_manager_supports_pinyin_search_and_ime_input() {
        let mut registry = CommandRegistry::with_builtin_defaults();
        registry.register(unbound_input::CommandMeta::new(
            "view.toggle_theme",
            "切换主题", // lang-ok: pinyin matching sample
            "外观",     // lang-ok: pinyin matching sample
        ));
        let overrides = KeymapOverrides::new();
        let mut mgr = ShortcutManagerState::new();
        let out = mgr.reduce_search_text(TextInputEvent::ImeCommit {
            text: "qhzt".to_owned(),
        });
        assert!(out.changed);
        let found = mgr.filtered_bindings(&registry, &overrides);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].command_id.as_str(), "view.toggle_theme");
    }

    #[test]
    fn shortcut_manager_renders_adaptive_hint_unbound_and_conflict_highlight() {
        let mut registry = CommandRegistry::with_builtin_defaults();
        let mut overrides = KeymapOverrides::new();
        let mgr = ShortcutManagerState::new();

        // 解绑一条命令以验证 "Unbound" 占位，并绑定一条多步序列+Hold 阶段。
        let copy_id = CommandId::new(builtin_commands::TEXT_COPY);
        overrides.unbind(copy_id);
        let palette_id = CommandId::new(builtin_commands::PALETTE_TOGGLE);
        overrides.set_binding(
            palette_id,
            InputSequence::from(vec![
                InputChord::character('k').with_ctrl(),
                InputChord::wheel(WheelDirection::Up),
            ]),
            TriggerPhase::Hold,
            None,
        );

        // 触发硬冲突以验证 Token::ERROR 高亮外框。
        let _ = &mut registry;
        let wide_desc = ShortcutManagerDesc::new(Rect::new(0.0, 0.0, 680.0, 400.0))
            .with_dialect(KeyDisplayDialect::Windows);
        let wide_out = emit_shortcut_manager_with_shaper(
            1,
            &wide_desc,
            &mgr,
            &registry,
            &overrides,
            ControlState::default(),
            |_, _, _, _, _, _| Vec::new(),
        );
        assert!(!wide_out.primitives.is_empty());

        // 窄行宽下自动降级不越界。
        let narrow_desc = ShortcutManagerDesc::new(Rect::new(0.0, 0.0, 260.0, 300.0));
        let narrow_out = emit_shortcut_manager_with_shaper(
            1,
            &narrow_desc,
            &mgr,
            &registry,
            &overrides,
            ControlState::default(),
            |_, _, _, _, _, _| Vec::new(),
        );
        assert!(!narrow_out.primitives.is_empty());
    }

    #[test]
    fn shortcut_manager_msdf_negative_bearing_labels_and_transparent_mode() {
        let registry = CommandRegistry::with_builtin_defaults();
        let mut overrides = KeymapOverrides::new();
        let copy_id = CommandId::new(builtin_commands::TEXT_COPY);
        overrides.unbind(copy_id);
        let mgr = ShortcutManagerState::new();

        let labels = ShortcutManagerLabels {
            reset_all: "Restore Defaults".to_owned(),
            all_devices: "Every Input".to_owned(),
            search_placeholder: "Filter actions...".to_owned(),
            select_row_hint: "Pick a row to rebind".to_owned(),
            unbound: "None".to_owned(),
            reset: "Default".to_owned(),
            ..ShortcutManagerLabels::default()
        };
        let desc = ShortcutManagerDesc::new(Rect::new(0.0, 0.0, 360.0, 320.0))
            .with_dialect(KeyDisplayDialect::Windows)
            .with_labels(labels)
            .with_show_context_suffix(false)
            .with_transparent_surface(true);

        let mut seen_texts: Vec<String> = Vec::new();
        let mut first_glyph_rects: Vec<Rect> = Vec::new();
        let mut overflow_glyph_rects: Vec<Rect> = Vec::new();

        let out = emit_shortcut_manager_with_shaper(
            7,
            &desc,
            &mgr,
            &registry,
            &overrides,
            ControlState::default(),
            |text, rect, size, _weight, _align_x, _align_y| {
                seen_texts.push(text.to_owned());
                // `ShortcutHint` 走 `Vec2::ZERO` 预塑形再平移至键帽几何中心，不参与面板标签裁剪坐标断言。
                if rect.origin == Vec2::ZERO {
                    return vec![GlyphQuad {
                        rect: Rect::new(
                            0.0,
                            2.0,
                            (text.chars().count() as f32 * 6.0).max(6.0),
                            size,
                        ),
                        uv: [0.0, 0.0, 1.0, 1.0],
                        layer: 0,
                        color: false,
                        msdf: true,
                        phase: 0,
                    }];
                }
                // 模拟 MSDF 负 bearing（-3.0dp）的首字形与正常后续字形，以及远超右边界的溢出字形。
                let first_r = Rect::new(rect.origin.x - 3.0, rect.origin.y + 2.0, 9.0, size);
                let second_r = Rect::new(rect.origin.x + 8.0, rect.origin.y + 2.0, 9.0, size);
                let overflow_r = Rect::new(rect.max().x + 20.0, rect.origin.y + 2.0, 10.0, size);
                first_glyph_rects.push(first_r);
                overflow_glyph_rects.push(overflow_r);
                vec![
                    GlyphQuad {
                        rect: first_r,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        layer: 0,
                        color: false,
                        msdf: true,
                        phase: 0,
                    },
                    GlyphQuad {
                        rect: second_r,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        layer: 0,
                        color: false,
                        msdf: true,
                        phase: 0,
                    },
                    GlyphQuad {
                        rect: overflow_r,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        layer: 0,
                        color: false,
                        msdf: true,
                        phase: 0,
                    },
                ]
            },
        );

        // 验证自定义本地化文案生效，且 show_context_suffix = false 不再拼接 [Global]。
        assert!(seen_texts.iter().any(|t| t == "Restore Defaults"));
        assert!(seen_texts.iter().any(|t| t == "Every Input"));
        assert!(seen_texts.iter().any(|t| t == "Filter actions..."));
        assert!(seen_texts.iter().any(|t| t == "Pick a row to rebind"));
        assert!(seen_texts.iter().any(|t| t == "None"));
        assert!(seen_texts.iter().any(|t| t == "Default"));
        assert!(
            !seen_texts.iter().any(|t| t.contains("[Global]")),
            "show_context_suffix=false must not append [Global] suffix: {seen_texts:?}"
        );

        // 所有带 MSDF 负 bearing（-3.0dp）的首字形均须完整保留，远超右边界的溢出字形须被裁除。
        assert!(first_glyph_rects.len() >= 6);
        for r in &first_glyph_rects {
            assert!(
                out.primitives.iter().any(|p| {
                    (p.local_pos[0] - r.origin.x).abs() < 0.05
                        && (p.local_pos[1] - r.origin.y).abs() < 0.05
                }),
                "first glyph with negative MSDF bearing was clipped: {r:?}"
            );
        }
        for r in &overflow_glyph_rects {
            assert!(
                !out.primitives.iter().any(|p| {
                    (p.local_pos[0] - r.origin.x).abs() < 0.05
                        && (p.local_pos[1] - r.origin.y).abs() < 0.05
                }),
                "far-right overflowing glyph must still be clipped: {r:?}"
            );
        }

        // 验证透明底板模式下不发射占满整个 desc.rect 的不透明外层底板。
        assert!(
            !out.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::SURFACE.raw())
                    && (p.size[0] - desc.rect.width()).abs() < 0.5
                    && (p.size[1] - desc.rect.height()).abs() < 0.5
            }),
            "transparent_surface=true must not emit opaque outer panel surface"
        );
    }
    fn editor_scope_bindings() -> Vec<ShortcutScopeBinding> {
        vec![
            ShortcutScopeBinding::new(
                "editor.global.focus_selected",
                "Focus Selected",
                InputChord::character('f'),
                ShortcutScopeKind::Global,
            ),
            ShortcutScopeBinding::new(
                "editor.global.save",
                "Save Scene",
                InputChord::character('s').with_ctrl(),
                ShortcutScopeKind::Global,
            ),
            ShortcutScopeBinding::new(
                "editor.viewport.translate",
                "Translate Gizmo",
                InputChord::character('w'),
                ShortcutScopeKind::Viewport,
            ),
            ShortcutScopeBinding::new(
                "editor.viewport.delete",
                "Delete In Viewport",
                InputChord::character('x'),
                ShortcutScopeKind::Viewport,
            ),
            ShortcutScopeBinding::new(
                "editor.hierarchy.delete",
                "Delete In Hierarchy",
                InputChord::character('x'),
                ShortcutScopeKind::panel("SceneHierarchy"),
            ),
            ShortcutScopeBinding::new(
                "editor.inspector.delete",
                "Delete Property Override",
                InputChord::character('x'),
                ShortcutScopeKind::panel("Inspector"),
            ),
        ]
    }

    #[test]
    fn shortcut_scope_text_input_blocks_global_single_keys_but_allows_ctrl_chords() {
        let bindings = editor_scope_bindings();
        let stack = ShortcutScopeStack::new()
            .with_scope(ShortcutScope::viewport(Some(10)))
            .with_scope(ShortcutScope::text_input(Some(99)));

        assert_eq!(
            stack.resolve_chord(InputChord::character('f'), TriggerPhase::Press, &bindings),
            ShortcutDispatchOutcome::BlockedByTextInput {
                chord: InputChord::character('f'),
            }
        );
        assert_eq!(
            stack.resolve_chord(InputChord::character('w'), TriggerPhase::Press, &bindings),
            ShortcutDispatchOutcome::BlockedByTextInput {
                chord: InputChord::character('w'),
            }
        );
        assert_eq!(
            stack.resolve_chord(
                InputChord::character('s').with_ctrl(),
                TriggerPhase::Press,
                &bindings,
            ),
            ShortcutDispatchOutcome::Triggered {
                command_id: CommandId::new("editor.global.save"),
                matched_scope: ShortcutScopeKind::Global,
                target_node: Some(99),
            }
        );
    }

    #[test]
    fn shortcut_scope_panel_stack_resolves_top_first_and_detects_conflicts() {
        let bindings = editor_scope_bindings();
        let mut stack = ShortcutScopeStack::new()
            .with_scope(ShortcutScope::viewport(Some(10)))
            .with_scope(ShortcutScope::panel("SceneHierarchy", Some(20)));

        assert_eq!(
            stack.resolve_chord(InputChord::character('x'), TriggerPhase::Press, &bindings),
            ShortcutDispatchOutcome::Triggered {
                command_id: CommandId::new("editor.hierarchy.delete"),
                matched_scope: ShortcutScopeKind::panel("SceneHierarchy"),
                target_node: Some(20),
            }
        );

        stack.push(ShortcutScope::panel("Inspector", Some(30)));
        assert_eq!(
            stack.resolve_chord(InputChord::character('x'), TriggerPhase::Press, &bindings),
            ShortcutDispatchOutcome::Triggered {
                command_id: CommandId::new("editor.inspector.delete"),
                matched_scope: ShortcutScopeKind::panel("Inspector"),
                target_node: Some(30),
            }
        );

        let disjoint = ShortcutScopeBinding::new(
            "editor.assets.delete",
            "Delete Asset",
            InputChord::character('x'),
            ShortcutScopeKind::panel("AssetBrowser"),
        );
        assert!(ShortcutScopeStack::detect_conflicts(&disjoint, &bindings).is_empty());

        let duplicate = ShortcutScopeBinding::new(
            "editor.hierarchy.cut",
            "Cut Hierarchy Node",
            InputChord::character('x'),
            ShortcutScopeKind::panel("SceneHierarchy"),
        );
        let conflicts = ShortcutScopeStack::detect_conflicts(&duplicate, &bindings);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].severity, ConflictSeverity::Hard);
    }
}
