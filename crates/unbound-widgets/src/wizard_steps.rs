//! 迁移/配置向导进度步数组件（`WizardSteps`）。
//!
//! 与 [`crate::stepper`]（胶囊容器内的圆点）和 [`crate::step_bar_wizard`]（圆角方节点 +
//! 右侧同行标题 + 内容卡）不同，本组件是「一条连接线串联带下方居中标题的正圆节点」：
//!
//! - 已完成节点实心强调色 + 勾选标记，通往下一节点的连接线同步强调色；
//! - 当前节点实心强调色 + 32px 外环，标题升为 `14 / 600`；
//! - 未开始节点使用 `CONTROL_FILL` + 1px 描边与次级色序号；
//! - 失败节点使用 `ERROR` 实心 + 感叹号；运行中（存在 `Locked` 节点）整条 `0.5` 不透明度且不可命中；
//! - 全部状态只改图元字段（颜色 / 不透明度），图元数量在 24 态下严格恒定（ADR-0031 / Stable Shape）。
//!
//! 声明式挂载：实现 [`UiWidget`] 后可直接 `view.add(key, WizardStepsDesc::new(...))`；
//! 需要宿主自行排版文字时可调用 [`emit_wizard_steps_with_shaper`]，或直接传入已排版的
//! 标题字形调用 [`emit_wizard_steps`]。
//!
//! 无障碍：容器为 `Role::List`，每个节点按「可回跳 = `Role::Button`、静态 = `Role::ListItem`」
//! 映射，并携带 `position_in_set` / `size_of_set`；当前节点额外标记 `selected`，并由容器
//! `active_descendant` 指向它（AccessKit 0.25 尚未暴露 `aria-current`，这是其最近等价表达）。
//! 键盘：整条组件只占一个 Tab 停靠点，`←/→` 在可回跳节点间移动，`Enter/Space` 跳转，`Esc` 请求退出该组。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion, KeyChord, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    WidgetReduceOutcome,
};
use crate::primitive::{curve_stroke, outlined_exempt};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

/// 组件标准高度（逻辑像素）：节点 `2..26` + 标题 `34..52`。
pub const WIZARD_STEPS_HEIGHT: f32 = 56.0;
/// 节点正圆直径（逻辑像素）。
pub const WIZARD_STEP_NODE_DIAMETER: f32 = 24.0;
/// 当前节点外环直径（逻辑像素，`2px` 描边）。
pub const WIZARD_STEP_RING_DIAMETER: f32 = 32.0;
/// 外环描边宽度（逻辑像素）。
pub const WIZARD_STEP_RING_STROKE: f32 = 2.0;
/// 节点中心在组件内的垂直位置（逻辑像素）。
pub const WIZARD_STEP_NODE_CENTER_Y: f32 = 14.0;
/// 节点到标题的间距（逻辑像素）。
pub const WIZARD_STEP_TITLE_GAP: f32 = 6.0;
/// 标题行高（逻辑像素）。
pub const WIZARD_STEP_TITLE_HEIGHT: f32 = 18.0;
/// 非当前步标题字号（逻辑像素）。
pub const WIZARD_STEP_TITLE_SIZE: f32 = 12.0;
/// 当前步标题字号（逻辑像素）。
pub const WIZARD_STEP_TITLE_CURRENT_SIZE: f32 = 14.0;
/// 槽位命中区最小宽度（逻辑像素，满足 `≥32dp` 触屏热区）。
pub const WIZARD_STEP_HIT_MIN_WIDTH: f32 = 40.0;
/// 连接线厚度（逻辑像素）。
pub const WIZARD_STEP_CONNECTOR_THICKNESS: f32 = 2.0;
/// 连接线两端各让给「圆点 + 外环」的留白（逻辑像素）。
pub const WIZARD_STEP_CONNECTOR_CLEARANCE: f32 = 14.0;
/// 槽位内标题左右留白（逻辑像素）。
pub const WIZARD_STEP_TITLE_INSET: f32 = 8.0;
/// 单屏最多渲染的节点槽位（超出后按 [`WizardStepsOverflow`] 折叠）。
pub const WIZARD_STEPS_MAX_SLOTS: usize = 6;
/// 横向滚动模式下单个槽位的最小宽度（逻辑像素）。
pub const WIZARD_STEP_MIN_SLOT_WIDTH: f32 = 96.0;
/// 运行中（存在 `Locked` 节点）整条组件的统一不透明度。
pub const WIZARD_STEPS_LOCKED_OPACITY: f32 = 0.5;
/// 当前节点外环强调色不透明度。
pub const WIZARD_STEP_RING_OPACITY: f32 = 0.4;
/// 节点勾选/感叹号描边线宽（逻辑像素）。
pub const WIZARD_STEP_MARK_STROKE: f32 = 1.5;
/// 节点序号字号（逻辑像素）。
pub const WIZARD_STEP_NUMBER_SIZE: f32 = 12.0;

/// 单个向导步骤的状态（对齐设计规格 §2.2.2）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum WizardStepStatus {
    /// 已完成：实心强调 + 勾；连线到下一节点为强调色。
    Done,
    /// 当前：实心强调 + 外环；标题 `14 / 600`。
    #[default]
    Current,
    /// 未开始：`CONTROL_FILL` + 1px 描边；数字次级色。
    Upcoming,
    /// 失败：`ERROR` 实心 + 感叹号；仅执行页使用。
    Error,
    /// 运行中禁止回跳：整条 `opacity 0.5`，不可命中。
    Locked,
}

impl WizardStepStatus {
    /// 英文状态词（用于无障碍名称；用户可见文案由应用层本地化）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Done => "Completed",
            Self::Current => "Current",
            Self::Upcoming => "Not started",
            Self::Error => "Failed",
            Self::Locked => "Locked while running",
        }
    }
}

/// 单个向导步骤。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardStep {
    /// 步骤标题（名词短语，不带编号与标点）。
    pub title: String,
    /// 步骤状态。
    pub status: WizardStepStatus,
}

impl WizardStep {
    /// 创建步骤条目。
    #[must_use]
    pub fn new(title: impl Into<String>, status: WizardStepStatus) -> Self {
        Self {
            title: title.into(),
            status,
        }
    }
}

/// 步骤数超过 [`WIZARD_STEPS_MAX_SLOTS`] 时的溢出策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum WizardStepsOverflow {
    /// 前 `MAX - 1` 个步骤 + 末尾 `+N` 摘要节点（默认，保持单屏定宽）。
    #[default]
    CompactTail,
    /// 保留全部步骤，槽位不低于 [`WIZARD_STEP_MIN_SLOT_WIDTH`] 并向外暴露横向滚动宽度。
    Scroll,
}

/// 逐槽位的命中与排版信息，供宿主精确塑形标题与接入自定义命中逻辑。
#[derive(Clone, Debug, PartialEq)]
pub struct WizardStepSlot {
    /// 对应 `desc.steps` 的下标；末尾 `+N` 摘要节点为 `None`。
    pub index: Option<usize>,
    /// 整个槽位矩形（含标题区，基础可点击范围）。
    pub slot_rect: Rect,
    /// 节点正圆矩形。
    pub node_rect: Rect,
    /// 当前节点外环矩形（始终存在，非当前步为透明）。
    pub ring_rect: Rect,
    /// 扩展后的命中区矩形（`≥ 40 × 56`）。
    pub hit_rect: Rect,
    /// 标题排版矩形（以节点中心水平居中）。
    pub title_rect: Rect,
    /// 通往下一节点的连接线矩形（最后一个槽位为 `None`）。
    pub connector_rect: Option<Rect>,
    /// 该槽位是否可回跳（`Done` 且未锁定）。
    pub interactive: bool,
    /// 槽位显示文本（普通步骤为标题，摘要节点为 `+N`）。
    pub label: String,
}

/// [`WizardStepsDesc`] 的纯几何布局结果。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WizardStepsLayout {
    /// 所有可见槽位（含摘要节点）。
    pub slots: Vec<WizardStepSlot>,
    /// 内容自然总宽；大于 `desc.rect.width()` 时宿主应提供横向滚动。
    pub content_width: f32,
    /// 被折叠进摘要节点的步骤数。
    pub hidden_steps: usize,
}

/// 向导步数组件描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct WizardStepsDesc {
    /// 组件边界矩形（高度通常取 [`WIZARD_STEPS_HEIGHT`]）。
    pub rect: Rect,
    /// 步骤列表。
    pub steps: Vec<WizardStep>,
    /// 无障碍容器标签。
    pub label: String,
    /// 溢出策略。
    pub overflow: WizardStepsOverflow,
    /// 窄屏紧凑模式：只渲染节点，标题交由单行摘要表达。
    pub compact: bool,
    /// 是否禁用整条组件（禁用态不接受命中与键盘）。
    pub disabled: bool,
    /// 基础绘制顺序键。
    pub z: u16,
}

impl WizardStepsDesc {
    /// 创建向导步数组件描述符。
    #[must_use]
    pub fn new(rect: Rect, steps: Vec<WizardStep>) -> Self {
        Self {
            rect,
            steps,
            label: "Wizard steps".to_owned(),
            overflow: WizardStepsOverflow::CompactTail,
            compact: false,
            disabled: false,
            z: 620,
        }
    }

    /// 设置无障碍容器标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置溢出策略。
    #[must_use]
    pub const fn with_overflow(mut self, overflow: WizardStepsOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// 设置窄屏紧凑模式。
    #[must_use]
    pub const fn with_compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// 设置禁用态。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 运行中锁定：存在任一 `Locked` 步骤时整条组件降为 `0.5` 且不可命中。
    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.status == WizardStepStatus::Locked)
    }

    /// 当前步骤下标（首个 `Current`；没有时退回首个非 `Done` 步骤）。
    #[must_use]
    pub fn current_index(&self) -> Option<usize> {
        self.steps
            .iter()
            .position(|step| step.status == WizardStepStatus::Current)
            .or_else(|| {
                self.steps
                    .iter()
                    .position(|step| step.status != WizardStepStatus::Done)
            })
    }

    /// 指定步骤是否可回跳（`Done` 且整条未锁定）。
    #[must_use]
    pub fn step_is_interactive(&self, index: usize) -> bool {
        !self.is_locked()
            && self
                .steps
                .get(index)
                .is_some_and(|step| step.status == WizardStepStatus::Done)
    }

    /// 已完成的步骤数量。
    #[must_use]
    pub fn completed_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.status == WizardStepStatus::Done)
            .count()
    }

    /// 窄屏单行摘要，如 `3/4 Confirm & Review`。
    #[must_use]
    pub fn compact_summary(&self) -> String {
        let total = self.steps.len();
        if total == 0 {
            return String::new();
        }
        let current = self.current_index().unwrap_or(0).min(total - 1);
        let title = self
            .steps
            .get(current)
            .map_or("", |step| step.title.as_str());
        format!("{}/{} {title}", current + 1, total)
    }

    /// 计算纯几何布局（槽位、节点、命中区、标题与连接线）。
    #[must_use]
    pub fn layout(&self) -> WizardStepsLayout {
        let total = self.steps.len();
        let budget = match (total, self.overflow) {
            (0, _) => 0,
            (n, _) if n <= WIZARD_STEPS_MAX_SLOTS => n,
            (_, WizardStepsOverflow::CompactTail) => WIZARD_STEPS_MAX_SLOTS,
            (n, WizardStepsOverflow::Scroll) => n,
        };
        if budget == 0 {
            return WizardStepsLayout::default();
        }
        let hidden_steps = if total > budget && self.overflow == WizardStepsOverflow::CompactTail {
            total.saturating_sub(budget - 1)
        } else {
            0
        };
        let natural_slot = (self.rect.width() / budget as f32).max(0.0);
        let slot_width = if self.overflow == WizardStepsOverflow::Scroll {
            natural_slot.max(WIZARD_STEP_MIN_SLOT_WIDTH)
        } else {
            natural_slot
        };
        let content_width = slot_width * budget as f32;
        let center_y = self.rect.origin.y + WIZARD_STEP_NODE_CENTER_Y;
        let ring_radius = WIZARD_STEP_RING_DIAMETER * 0.5;
        let node_radius = WIZARD_STEP_NODE_DIAMETER * 0.5;

        let mut slots = Vec::with_capacity(budget);
        for slot_index in 0..budget {
            let slot_x = self.rect.origin.x + slot_index as f32 * slot_width;
            let slot_rect = Rect::new(
                slot_x,
                self.rect.origin.y,
                slot_width,
                self.rect.height().min(WIZARD_STEPS_HEIGHT),
            );
            let center_x = slot_x + slot_width * 0.5;
            let node_rect = Rect::new(
                center_x - node_radius,
                center_y - node_radius,
                WIZARD_STEP_NODE_DIAMETER,
                WIZARD_STEP_NODE_DIAMETER,
            );
            let ring_rect = Rect::new(
                center_x - ring_radius,
                center_y - ring_radius,
                WIZARD_STEP_RING_DIAMETER,
                WIZARD_STEP_RING_DIAMETER,
            );
            let hit_width = slot_width.max(WIZARD_STEP_HIT_MIN_WIDTH);
            let hit_rect = Rect::new(
                center_x - hit_width * 0.5,
                self.rect.origin.y,
                hit_width,
                WIZARD_STEPS_HEIGHT,
            );
            let title_width = (slot_width - WIZARD_STEP_TITLE_INSET * 2.0).max(0.0);
            let title_rect = Rect::new(
                center_x - title_width * 0.5,
                center_y + node_radius + WIZARD_STEP_TITLE_GAP,
                title_width,
                WIZARD_STEP_TITLE_HEIGHT,
            );

            // 末尾槽位在步骤溢出时折叠为 `+N` 摘要节点。
            let is_summary = hidden_steps > 0 && slot_index + 1 == budget;
            let index = if is_summary { None } else { Some(slot_index) };
            let label = if is_summary {
                format!("+{hidden_steps}")
            } else {
                self.steps
                    .get(slot_index)
                    .map_or_else(String::new, |step| step.title.clone())
            };
            let interactive = index.is_some_and(|idx| self.step_is_interactive(idx));

            let connector_rect = (slot_index + 1 < budget).then(|| {
                let start = center_x + WIZARD_STEP_CONNECTOR_CLEARANCE;
                let end = slot_x + slot_width + slot_width * 0.5 - WIZARD_STEP_CONNECTOR_CLEARANCE;
                Rect::new(
                    start,
                    center_y - WIZARD_STEP_CONNECTOR_THICKNESS * 0.5,
                    (end - start).max(0.0),
                    WIZARD_STEP_CONNECTOR_THICKNESS,
                )
            });

            slots.push(WizardStepSlot {
                index,
                slot_rect,
                node_rect,
                ring_rect,
                hit_rect,
                title_rect,
                connector_rect,
                interactive,
                label,
            });
        }

        WizardStepsLayout {
            slots,
            content_width,
            hidden_steps,
        }
    }

    /// 与设计规格对齐的默认样例（4 步、当前第 3 步），供展台与稳定性探针复用。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                WizardStep::new("Source & Scan", WizardStepStatus::Done),
                WizardStep::new("Target & Policy", WizardStepStatus::Done),
                WizardStep::new("Confirm & Review", WizardStepStatus::Current),
                WizardStep::new("Run & Report", WizardStepStatus::Upcoming),
            ],
        )
    }
}

/// 单条步骤的逐节点交互态（悬停 / 按下 / 键盘游标），由 [`WizardStepsState`] 驱动。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WizardStepInteraction {
    /// 指针悬停的可回跳步骤下标。
    pub hovered: Option<usize>,
    /// 指针按下的可回跳步骤下标。
    pub pressed: Option<usize>,
    /// 键盘游标所在的可回跳步骤下标。
    pub focused: Option<usize>,
}

impl WizardStepInteraction {
    /// 设置悬停步骤。
    #[must_use]
    pub const fn with_hovered(mut self, hovered: Option<usize>) -> Self {
        self.hovered = hovered;
        self
    }

    /// 设置按下步骤。
    #[must_use]
    pub const fn with_pressed(mut self, pressed: Option<usize>) -> Self {
        self.pressed = pressed;
        self
    }

    /// 设置键盘游标步骤。
    #[must_use]
    pub const fn with_focused(mut self, focused: Option<usize>) -> Self {
        self.focused = focused;
        self
    }
}

/// [`WizardStepsDesc`] 的持久化交互状态（声明式挂载时由运行时的控件状态池持有）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WizardStepsState {
    hovered: Option<usize>,
    pressed: Option<usize>,
    /// 键盘游标：`None` 表示尚未进入该组，进入后落在首个可回跳节点。
    keyboard_cursor: Option<usize>,
    /// 宿主需消费的一次性退出请求（`Esc`）。
    exit_requested: bool,
    /// 最近一次被激活的步骤（供宿主观察）。
    last_activated: Option<usize>,
}

impl WizardStepsState {
    /// 创建默认状态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hovered: None,
            pressed: None,
            keyboard_cursor: None,
            exit_requested: false,
            last_activated: None,
        }
    }

    /// 当前悬停步骤。
    #[must_use]
    pub const fn hovered(&self) -> Option<usize> {
        self.hovered
    }

    /// 当前按下步骤。
    #[must_use]
    pub const fn pressed(&self) -> Option<usize> {
        self.pressed
    }

    /// 当前键盘游标步骤。
    #[must_use]
    pub const fn keyboard_cursor(&self) -> Option<usize> {
        self.keyboard_cursor
    }

    /// 最近一次被激活的步骤。
    #[must_use]
    pub const fn last_activated(&self) -> Option<usize> {
        self.last_activated
    }

    /// 取出并清除一次性退出请求。
    pub fn take_exit_request(&mut self) -> bool {
        core::mem::take(&mut self.exit_requested)
    }

    /// 转换为发射所需的逐节点交互态。
    #[must_use]
    pub fn interaction(&self) -> WizardStepInteraction {
        WizardStepInteraction {
            hovered: self.hovered,
            pressed: self.pressed,
            focused: self.keyboard_cursor,
        }
    }

    fn interactive_indices(desc: &WizardStepsDesc) -> Vec<usize> {
        (0..desc.steps.len())
            .filter(|&index| desc.step_is_interactive(index))
            .collect()
    }

    fn move_cursor(&mut self, candidates: &[usize], forward: bool) -> WizardStepsKeyOutcome {
        let current_pos = self
            .keyboard_cursor
            .and_then(|cursor| candidates.iter().position(|&idx| idx == cursor));
        let next_pos = match (current_pos, forward) {
            (Some(pos), true) => (pos + 1).min(candidates.len() - 1),
            (Some(pos), false) => pos.saturating_sub(1),
            (None, true) => 0,
            (None, false) => candidates.len() - 1,
        };
        self.keyboard_cursor = Some(candidates[next_pos]);
        WizardStepsKeyOutcome::Moved(candidates[next_pos])
    }

    fn activate_cursor(&mut self, candidates: &[usize]) -> WizardStepsKeyOutcome {
        let target = self
            .keyboard_cursor
            .filter(|cursor| candidates.contains(cursor))
            .unwrap_or(candidates[0]);
        self.last_activated = Some(target);
        WizardStepsKeyOutcome::Activated(target)
    }

    fn exit_group(&mut self) -> WizardStepsKeyOutcome {
        self.keyboard_cursor = None;
        self.exit_requested = true;
        WizardStepsKeyOutcome::ExitGroup
    }

    /// 归约内置导航命令（`NAV_LEFT` / `NAV_RIGHT` / `NAV_CONFIRM` / `NAV_CANCEL`）。
    pub fn reduce_command(
        &mut self,
        desc: &WizardStepsDesc,
        id: &unbound_input::commands::CommandId,
    ) -> WizardStepsKeyOutcome {
        use unbound_input::commands::builtin_commands as bc;
        let candidates = Self::interactive_indices(desc);
        if candidates.is_empty() {
            return WizardStepsKeyOutcome::Ignored;
        }
        match id.as_str() {
            bc::NAV_LEFT => self.move_cursor(&candidates, false),
            bc::NAV_RIGHT => self.move_cursor(&candidates, true),
            bc::NAV_CONFIRM => self.activate_cursor(&candidates),
            bc::NAV_CANCEL => self.exit_group(),
            _ => WizardStepsKeyOutcome::Ignored,
        }
    }

    /// 归约键盘输入；返回是否消费该事件。
    ///
    /// `←/→` 在可回跳节点间移动游标，`Enter/Space` 激活游标节点，`Esc` 请求退出该组。
    pub fn reduce_key(&mut self, desc: &WizardStepsDesc, chord: KeyChord) -> WizardStepsKeyOutcome {
        let candidates = Self::interactive_indices(desc);
        if candidates.is_empty() {
            return WizardStepsKeyOutcome::Ignored;
        }
        // shortcut-gate: allow: 兼容旧版直接按键调用，命令化入口为 reduce_command
        match chord.key {
            KeyName::Named("ArrowLeft") | KeyName::Named("ArrowRight") => {
                let forward = matches!(chord.key, KeyName::Named("ArrowRight"));
                self.move_cursor(&candidates, forward)
            }
            KeyName::Named("Enter") | KeyName::Named("Space") | KeyName::Char(' ') => {
                self.activate_cursor(&candidates)
            }
            KeyName::Named("Escape") => self.exit_group(),
            _ => WizardStepsKeyOutcome::Ignored,
        }
    }
}

/// [`WizardStepsState::reduce_key`] 的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WizardStepsKeyOutcome {
    /// 键盘游标移动到指定可回跳步骤。
    Moved(usize),
    /// 激活指定步骤（宿主应执行跳转）。
    Activated(usize),
    /// 请求退出该键盘组。
    ExitGroup,
    /// 未处理。
    Ignored,
}

/// 返回指定步骤的确定性子节点键。
#[must_use]
pub const fn wizard_step_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xE00 + index as u64)
}

/// 把不透明度写入图元（保持 24 态图元数恒定）。
fn apply_opacity(primitive: &mut GpuPrimitiveInstance, opacity: f32) {
    primitive.z_and_opacity =
        GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), opacity.clamp(0.0, 1.0));
}

/// 发射向导步数组件（不排字：序号与标题由调用方改用 [`emit_wizard_steps_with_shaper`]）。
#[must_use]
pub fn emit_wizard_steps(
    node: u64,
    desc: &WizardStepsDesc,
    state: ControlState,
    interaction: WizardStepInteraction,
) -> WidgetOutput {
    emit_wizard_steps_with_shaper(node, desc, state, interaction, |_, _, _, _| {
        Vec::<GlyphQuad>::new()
    })
}

/// 发射向导步数组件，并通过排版回调在节点与标题矩形内塑形序号/标题文字。
///
/// 回调签名：`(text, rect, font_size, font_weight) -> 已排版字形`。
#[must_use]
pub fn emit_wizard_steps_with_shaper<F>(
    node: u64,
    desc: &WizardStepsDesc,
    state: ControlState,
    interaction: WizardStepInteraction,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, u16) -> Vec<GlyphQuad>,
{
    let layout = desc.layout();
    let locked = desc.is_locked();
    let disabled = state.disabled || desc.disabled;
    let global_opacity = if locked {
        WIZARD_STEPS_LOCKED_OPACITY
    } else {
        1.0
    };
    let base_z = desc.z;

    let slot_count = layout.slots.len();
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(slot_count * 5 + 4);
    let mut payloads = Vec::new();

    // 1. 连接线：已完成段用强调色，其余用 `CONTROL_STROKE`；始终按槽位预算发射以保持形状恒定。
    for slot in &layout.slots {
        let Some(connector) = slot.connector_rect else {
            continue;
        };
        let done = slot
            .index
            .and_then(|idx| desc.steps.get(idx))
            .is_some_and(|step| step.status == WizardStepStatus::Done);
        let color = if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if done {
            Token::PRIMARY
        } else {
            Token::CONTROL_STROKE
        };
        let mut prim = crate::primitive::surface(connector, 1.0, color, base_z);
        apply_opacity(&mut prim, global_opacity);
        primitives.push(prim);
    }

    // 2. 节点、外环、勾选/感叹号标记（每槽固定 1 底板 + 1 外环 + 2 描边）。
    let mut glyph_quads: Vec<(GlyphQuad, Token)> = Vec::new();
    for slot in &layout.slots {
        let status = slot
            .index
            .and_then(|idx| desc.steps.get(idx))
            .map_or(WizardStepStatus::Upcoming, |step| step.status);
        let hovered = interaction.hovered == slot.index && slot.interactive;
        let pressed = interaction.pressed == slot.index && slot.interactive;

        let (fill, border) = if disabled {
            (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
        } else {
            match status {
                WizardStepStatus::Done => {
                    if pressed {
                        (Token::PRIMARY_PRESSED, Token::PRIMARY)
                    } else if hovered {
                        (Token::PRIMARY_HOVER, Token::PRIMARY)
                    } else {
                        (Token::PRIMARY, Token::PRIMARY)
                    }
                }
                WizardStepStatus::Current | WizardStepStatus::Locked => {
                    (Token::PRIMARY, Token::PRIMARY)
                }
                WizardStepStatus::Error => (Token::ERROR, Token::ERROR),
                WizardStepStatus::Upcoming => {
                    if hovered {
                        (Token::CONTROL_HOVER, Token::CONTROL_STROKE)
                    } else {
                        (Token::CONTROL_FILL, Token::CONTROL_STROKE)
                    }
                }
            }
        };

        let mut node_prim = outlined_exempt(
            slot.node_rect,
            WIZARD_STEP_NODE_DIAMETER * 0.5,
            fill,
            border,
            1.0,
            0.0,
            base_z + 2,
        );
        apply_opacity(&mut node_prim, global_opacity);
        primitives.push(node_prim);

        let mut ring_prim = outlined_exempt(
            slot.ring_rect,
            WIZARD_STEP_RING_DIAMETER * 0.5,
            Token::NONE,
            Token::PRIMARY,
            WIZARD_STEP_RING_STROKE,
            0.0,
            base_z + 1,
        );
        let ring_opacity = if disabled || status != WizardStepStatus::Current {
            0.0
        } else {
            global_opacity * WIZARD_STEP_RING_OPACITY
        };
        apply_opacity(&mut ring_prim, ring_opacity);
        primitives.push(ring_prim);

        // 标记固定两条描边：已完成画勾、失败画感叹号，其余透明。
        let marker_color = if disabled {
            Token::TEXT_DISABLED
        } else if status == WizardStepStatus::Error {
            Token::ON_ERROR
        } else {
            Token::ON_PRIMARY
        };
        let center = Vec2::new(
            slot.node_rect.origin.x + slot.node_rect.width() * 0.5,
            slot.node_rect.origin.y + slot.node_rect.height() * 0.5,
        );
        let mark_opacity = if matches!(status, WizardStepStatus::Done | WizardStepStatus::Error) {
            global_opacity
        } else {
            0.0
        };
        let mark_start = primitives.len();
        if status == WizardStepStatus::Error {
            curve_stroke(
                [center.x, center.y - 4.5],
                [center.x, center.y + 0.5],
                WIZARD_STEP_MARK_STROKE,
                marker_color,
                base_z + 3,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [center.x, center.y + 3.5],
                [center.x + 0.1, center.y + 3.6],
                WIZARD_STEP_MARK_STROKE,
                marker_color,
                base_z + 3,
                &mut primitives,
                &mut payloads,
            );
        } else {
            curve_stroke(
                [center.x - 3.5, center.y],
                [center.x - 1.0, center.y + 2.5],
                WIZARD_STEP_MARK_STROKE,
                marker_color,
                base_z + 3,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [center.x - 1.0, center.y + 2.5],
                [center.x + 3.5, center.y - 2.5],
                WIZARD_STEP_MARK_STROKE,
                marker_color,
                base_z + 3,
                &mut primitives,
                &mut payloads,
            );
        }
        for prim in &mut primitives[mark_start..] {
            apply_opacity(prim, mark_opacity);
        }

        // 3. 序号/摘要文字：已完成与失败由勾/感叹号替代。
        let show_number = !matches!(status, WizardStepStatus::Done | WizardStepStatus::Error);
        if show_number && !slot.label.is_empty() {
            let number = match slot.index {
                Some(idx) => (idx + 1).to_string(),
                None => slot.label.clone(),
            };
            let weight = 600;
            let quads = if desc.compact && slot.index.is_some() {
                Vec::new()
            } else {
                shape(&number, slot.node_rect, WIZARD_STEP_NUMBER_SIZE, weight)
            };
            let color = if disabled || locked {
                Token::TEXT_DISABLED
            } else if status == WizardStepStatus::Current {
                Token::ON_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            glyph_quads.extend(quads.into_iter().map(|quad| (quad, color)));
        }

        // 4. 标题文字（窄屏紧凑模式交由单行摘要表达）。
        if !desc.compact && slot.index.is_some() && !slot.label.is_empty() {
            let is_current = status == WizardStepStatus::Current;
            let size = if is_current {
                WIZARD_STEP_TITLE_CURRENT_SIZE
            } else {
                WIZARD_STEP_TITLE_SIZE
            };
            let weight = if is_current { 600 } else { 400 };
            let quads = shape(&slot.label, slot.title_rect, size, weight);
            let color = if disabled || locked {
                Token::TEXT_DISABLED
            } else if is_current || hovered {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            glyph_quads.extend(quads.into_iter().map(|quad| (quad, color)));
        }
    }

    // 序号与标题按颜色分组发射，避免逐段切换令牌造成额外图元。
    let mut index = 0;
    while index < glyph_quads.len() {
        let color = glyph_quads[index].1;
        let start = index;
        while index < glyph_quads.len() && glyph_quads[index].1 == color {
            index += 1;
        }
        let quads: Vec<GlyphQuad> = glyph_quads[start..index].iter().map(|(q, _)| *q).collect();
        crate::primitive::glyphs_with_opacity(
            &quads,
            color,
            global_opacity,
            base_z + 4,
            &mut primitives,
            &mut payloads,
        );
    }

    let focus_visual = (state.focus_visible && !disabled && !locked).then(|| {
        let rect = interaction
            .focused
            .or_else(|| desc.current_index())
            .and_then(|idx| {
                layout
                    .slots
                    .iter()
                    .find(|slot| slot.index == Some(idx))
                    .map(|slot| slot.hit_rect)
            })
            .unwrap_or(desc.rect);
        crate::FocusVisualSpec::standard(rect, 4.0)
    });

    let current_node_key = desc.current_index().map(|idx| wizard_step_node(node, idx));
    let mut container = A11yNode::new(Role::List, desc.label.clone(), desc.rect)
        .disabled(disabled || locked)
        .with_description(desc.compact_summary())
        .with_live(Live::Polite);
    if let Some(key) = current_node_key {
        container = container.with_active_descendant(key);
    }

    let hit = (!disabled && !locked).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
            .with_cursor(CursorKind::Default)
    });

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(container),
        focusable: !disabled && !locked,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }

    let total_steps = desc.steps.len();
    for slot in &layout.slots {
        let Some(step_index) = slot.index else {
            continue;
        };
        let step = &desc.steps[step_index];
        let state_word = step.status.label();
        let name = format!("Step {}, {}, {}", step_index + 1, step.title, state_word);
        let mut node_a11y = A11yNode::new(
            if slot.interactive {
                Role::Button
            } else {
                Role::ListItem
            },
            name,
            slot.hit_rect,
        )
        .with_position_in_set(step_index + 1, total_steps)
        .disabled(disabled || locked);
        if step.status == WizardStepStatus::Current {
            node_a11y = node_a11y.selected(true);
        }
        if slot.interactive {
            node_a11y = node_a11y.clickable();
            out.with_sub_control(
                wizard_step_node(node, step_index),
                HitRegion::new(
                    wizard_step_node(node, step_index),
                    CONTROL_LAYER,
                    u32::from(base_z) + 1,
                    slot.hit_rect,
                )
                .with_shape(Shape::Rounded {
                    radii: [4.0; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
                node_a11y,
                false,
            );
        } else {
            out.sub_a11y
                .push((wizard_step_node(node, step_index), node_a11y));
        }
    }

    out
}

impl UiWidget for WizardStepsDesc {
    type State = WizardStepsState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup { orientation: unbound_input::RovingOrientation::Horizontal, activation: unbound_input::RovingActivation::ManualActivate };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let count = match (self.steps.len(), self.overflow) {
            (0, _) => 1,
            (n, _) if n <= WIZARD_STEPS_MAX_SLOTS => n,
            (_, WizardStepsOverflow::CompactTail) => WIZARD_STEPS_MAX_SLOTS,
            (n, WizardStepsOverflow::Scroll) => n,
        };
        let measured = self.steps.iter().fold(0.0_f32, |acc, step| {
            acc.max(
                text_ctx
                    .measure_line(&step.title, WIZARD_STEP_TITLE_SIZE, 400)
                    .x,
            )
        });
        let slot = (measured + WIZARD_STEP_TITLE_INSET * 2.0)
            .max(WIZARD_STEP_HIT_MIN_WIDTH)
            .max(WIZARD_STEP_MIN_SLOT_WIDTH.min(measured + 24.0));
        Vec2::new(
            self.rect.width().max(slot * count as f32),
            WIZARD_STEPS_HEIGHT,
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let layout = self.layout();
        match event {
            WidgetInputEvent::PointerMove { pos } => {
                state.hovered = layout
                    .slots
                    .iter()
                    .find(|slot| slot.interactive && slot.slot_rect.contains_point(*pos))
                    .and_then(|slot| slot.index);
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                if let Some(slot) = layout
                    .slots
                    .iter()
                    .find(|slot| slot.interactive && slot.slot_rect.contains_point(*pos))
                {
                    state.pressed = slot.index;
                    state.keyboard_cursor = slot.index;
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::PointerUp { pos, .. } => {
                let pressed = state.pressed.take();
                let hit = layout
                    .slots
                    .iter()
                    .find(|slot| slot.interactive && slot.slot_rect.contains_point(*pos))
                    .and_then(|slot| slot.index);
                match (pressed, hit) {
                    (Some(a), Some(b)) if a == b => {
                        state.last_activated = Some(b);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(b))
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            WidgetInputEvent::Command { id, .. } => match state.reduce_command(self, id) {
                WizardStepsKeyOutcome::Moved(_) | WizardStepsKeyOutcome::ExitGroup => {
                    WidgetReduceOutcome::consumed()
                }
                WizardStepsKeyOutcome::Activated(index) => {
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(index))
                }
                WizardStepsKeyOutcome::Ignored => WidgetReduceOutcome::ignored(),
            },
            // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
            WidgetInputEvent::KeyDown(chord)
                if matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' ')) =>
            {
                match state.reduce_key(self, *chord) {
                    WizardStepsKeyOutcome::Activated(index) => {
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(index))
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_wizard_steps_with_shaper(
            node,
            &desc,
            control,
            state.interaction(),
            |text, target, size, weight| {
                text_ctx.shape_line_ellipsized(
                    text,
                    target,
                    size,
                    weight,
                    AlignX::Center,
                    AlignY::Middle,
                )
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::PointerPhase;

    use super::*;

    fn desc() -> WizardStepsDesc {
        WizardStepsDesc::default_parity(Rect::new(0.0, 0.0, 1000.0, WIZARD_STEPS_HEIGHT))
    }

    #[test]
    fn layout_centers_nodes_and_titles_on_quarter_slots() {
        let layout = desc().layout();
        assert_eq!(layout.slots.len(), 4);
        assert!((layout.content_width - 1000.0).abs() < 0.01);
        let first = &layout.slots[0];
        assert!((first.node_rect.origin.x + first.node_rect.width() * 0.5 - 125.0).abs() < 0.01);
        assert!(first.hit_rect.width() >= WIZARD_STEP_HIT_MIN_WIDTH);
        assert!(first.hit_rect.height() >= 32.0);
        assert!(first.title_rect.width() <= 250.0 - WIZARD_STEP_TITLE_INSET * 2.0 + 0.01);
        // 连接线在相邻中心之间，两侧各让出 14px。
        let conn = first.connector_rect.expect("connector");
        assert!((conn.origin.x - (125.0 + 14.0)).abs() < 0.01);
    }

    #[test]
    fn only_done_steps_are_interactive_and_locked_disables_everything() {
        let d = desc();
        assert_eq!(d.completed_count(), 2);
        assert!(d.step_is_interactive(0));
        assert!(d.step_is_interactive(1));
        assert!(!d.step_is_interactive(2));
        assert!(!d.step_is_interactive(3));

        let mut locked = d.clone();
        locked.steps[3].status = WizardStepStatus::Locked;
        assert!(locked.is_locked());
        assert!(!locked.step_is_interactive(0));
        let out = emit_wizard_steps(
            1,
            &locked,
            ControlState::default(),
            WizardStepInteraction::default(),
        );
        assert!(out.hit.is_none());
        assert!(!out.focusable);
    }

    #[test]
    fn overflow_folds_tail_into_summary_and_scroll_keeps_all_slots() {
        let many: Vec<WizardStep> = (0..9)
            .map(|i| WizardStep::new(format!("Step {i}"), WizardStepStatus::Upcoming))
            .collect();
        let compact = WizardStepsDesc::new(Rect::new(0.0, 0.0, 600.0, 56.0), many.clone());
        let layout = compact.layout();
        assert_eq!(layout.slots.len(), WIZARD_STEPS_MAX_SLOTS);
        assert_eq!(layout.hidden_steps, 9 - (WIZARD_STEPS_MAX_SLOTS - 1));
        assert_eq!(layout.slots.last().unwrap().label, "+4");
        assert!(layout.slots.last().unwrap().index.is_none());

        let scroll = WizardStepsDesc::new(Rect::new(0.0, 0.0, 600.0, 56.0), many)
            .with_overflow(WizardStepsOverflow::Scroll);
        let layout = scroll.layout();
        assert_eq!(layout.slots.len(), 9);
        assert!(layout.content_width >= WIZARD_STEP_MIN_SLOT_WIDTH * 9.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let d = desc();
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(
                            emit_wizard_steps_with_shaper(
                                1,
                                &d,
                                state,
                                WizardStepInteraction::default(),
                                |_, _, _, _| Vec::new(),
                            )
                            .primitives
                            .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn a11y_exposes_list_children_set_positions_and_current_marker() {
        let out = emit_wizard_steps(
            7,
            &desc(),
            ControlState::default(),
            WizardStepInteraction::default(),
        );
        let container = out.a11y.as_ref().expect("container a11y");
        assert_eq!(container.role, Role::List);
        assert_eq!(container.live, Some(Live::Polite));
        assert_eq!(container.active_descendant, Some(wizard_step_node(7, 2)));

        let current = out
            .sub_a11y
            .iter()
            .find(|(key, _)| *key == wizard_step_node(7, 2))
            .map(|(_, node)| node)
            .expect("current step a11y");
        assert_eq!(current.role, Role::ListItem);
        assert!(current.selected);
        assert_eq!(current.pos_in_set, Some(3));
        assert_eq!(current.size_of_set, Some(4));
        assert!(current.label.contains("Current"));

        // 可回跳节点是 Button，且全部子控件都不单独占用 Tab 停靠点。
        assert!(out.sub_hits.iter().all(|hit| hit.node != 7));
        assert_eq!(out.focus_emits.len(), 1);
    }

    #[test]
    fn keyboard_moves_between_done_steps_and_escape_exits() {
        let d = desc();
        let mut state = WizardStepsState::new();
        let right = KeyChord::new(KeyName::Named("ArrowRight"));
        assert_eq!(state.reduce_key(&d, right), WizardStepsKeyOutcome::Moved(0));
        assert_eq!(state.reduce_key(&d, right), WizardStepsKeyOutcome::Moved(1));
        // 末尾保持不越界。
        assert_eq!(state.reduce_key(&d, right), WizardStepsKeyOutcome::Moved(1));
        let left = KeyChord::new(KeyName::Named("ArrowLeft"));
        assert_eq!(state.reduce_key(&d, left), WizardStepsKeyOutcome::Moved(0));

        let enter = KeyChord::new(KeyName::Named("Enter"));
        assert_eq!(
            state.reduce_key(&d, enter),
            WizardStepsKeyOutcome::Activated(0)
        );
        assert_eq!(state.last_activated(), Some(0));

        let esc = KeyChord::new(KeyName::Named("Escape"));
        assert_eq!(state.reduce_key(&d, esc), WizardStepsKeyOutcome::ExitGroup);
        assert!(state.take_exit_request());
        assert!(!state.take_exit_request());
    }

    #[test]
    fn command_pipeline_moves_activates_and_exits_with_list_context() {
        use unbound_input::commands::{CommandId, builtin_commands as bc, builtin_contexts};

        let d = desc();
        let out = emit_wizard_steps(
            11,
            &d,
            ControlState::default(),
            WizardStepInteraction::default(),
        );
        assert_eq!(out.focus_emits.len(), 1);
        assert!(matches!(
            &out.focus_emits[0],
            crate::FocusEmit::Node(node) if node.shortcut_context == Some(builtin_contexts::LIST)
        ));

        let mut state = WizardStepsState::new();
        assert_eq!(
            state.reduce_command(&d, &CommandId::new(bc::NAV_RIGHT)),
            WizardStepsKeyOutcome::Moved(0)
        );
        assert_eq!(
            state.reduce_command(&d, &CommandId::new(bc::NAV_RIGHT)),
            WizardStepsKeyOutcome::Moved(1)
        );
        assert_eq!(
            state.reduce_command(&d, &CommandId::new(bc::NAV_LEFT)),
            WizardStepsKeyOutcome::Moved(0)
        );
        assert_eq!(
            state.reduce_command(&d, &CommandId::new(bc::NAV_CONFIRM)),
            WizardStepsKeyOutcome::Activated(0)
        );
        assert_eq!(
            state.reduce_command(&d, &CommandId::new(bc::NAV_CANCEL)),
            WizardStepsKeyOutcome::ExitGroup
        );
        assert!(state.take_exit_request());
    }

    #[test]
    fn compact_summary_reports_current_step_over_total() {
        let d = desc();
        assert_eq!(d.compact_summary(), "3/4 Confirm & Review");
    }
}
