//! 动作录制与回放。
//!
//! 录下来的不是「在某坐标点了某下」，而是**语义动作序列**与**分阶段手势/时钟/虚拟拖拽事件**。
//! 因此它可以在界面微调之后继续回放——坐标会漂，语义不会。

use crate::action::SemanticAction;
use crate::assert::Assertion;
use crate::gesture::StagedGestureAction;
use crate::wait::WaitCondition;

/// 录制的步骤。
#[derive(Clone, Debug, PartialEq)]
pub enum RecordedStep {
    /// 执行一个语义动作。
    Action(SemanticAction),
    /// 等待某个条件。
    Wait(WaitCondition),
    /// 验证某个断言。
    Assert(Assertion),
    /// 场景标记（如「打开某页面」）。
    Marker(String),
}

impl RecordedStep {
    /// 步骤的简短名称。
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Action(action) => action.name(),
            Self::Wait(_) => "wait",
            Self::Assert(assertion) => assertion.name(),
            Self::Marker(_) => "marker",
        }
    }
}

/// 扩展录制事件：统一覆盖语义动作、分阶段手势、虚拟时钟推进与外部拖拽注入/中断。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecordedEvent {
    /// 原子语义动作。
    Semantic(SemanticAction),
    /// 分阶段有状态手势动作。
    StagedGesture(StagedGestureAction),
    /// 确定性虚拟时钟推进。
    ClockAdvance {
        /// 推进毫秒数。
        ms: u64,
    },
    /// 虚拟平台外部拖拽注入。
    DndInject {
        /// 注入类型（如 `"enter"`、`"move"`、`"drop"`、`"leave"`）。
        kind: String,
        /// 注入参数或载荷摘要。
        detail: String,
    },
    /// 虚拟平台系统级拖拽中断。
    DndInterrupt {
        /// 中断类型（如 `"alt-tab"`、`"capture-lost"`、`"right-click"`、`"lock"`）。
        kind: String,
    },
}

impl RecordedEvent {
    /// 事件的简短名称。
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Semantic(action) => action.name(),
            Self::StagedGesture(action) => action.name(),
            Self::ClockAdvance { .. } => "clock-advance",
            Self::DndInject { .. } => "dnd-inject",
            Self::DndInterrupt { .. } => "dnd-interrupt",
        }
    }
}

/// 动作序列。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionLog {
    steps: Vec<RecordedStep>,
    events: Vec<RecordedEvent>,
}

impl ActionLog {
    /// 空序列。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一步（若为语义动作，同步写入扩展事件流）。
    pub fn push(&mut self, step: RecordedStep) {
        if let RecordedStep::Action(ref action) = step {
            self.events.push(RecordedEvent::Semantic(action.clone()));
        }
        self.steps.push(step);
    }

    /// 录制一条语义动作（同步写入 `steps` 与 `events`，保持向后兼容）。
    pub fn record(&mut self, action: SemanticAction) {
        self.events.push(RecordedEvent::Semantic(action.clone()));
        self.steps.push(RecordedStep::Action(action));
    }

    /// 录制一条分阶段手势动作。
    pub fn record_gesture(&mut self, action: StagedGestureAction) {
        self.events.push(RecordedEvent::StagedGesture(action));
    }

    /// 录制一次虚拟时钟推进。
    pub fn record_clock_advance(&mut self, ms: u64) {
        self.events.push(RecordedEvent::ClockAdvance { ms });
    }

    /// 录制一次虚拟平台外部拖拽注入。
    pub fn record_dnd_inject(&mut self, kind: impl Into<String>, detail: impl Into<String>) {
        self.events.push(RecordedEvent::DndInject {
            kind: kind.into(),
            detail: detail.into(),
        });
    }

    /// 录制一次虚拟平台系统级拖拽中断。
    pub fn record_dnd_interrupt(&mut self, kind: impl Into<String>) {
        self.events
            .push(RecordedEvent::DndInterrupt { kind: kind.into() });
    }

    /// 追加一条扩展事件（若为 `Semantic`，同步追加至 `steps`）。
    pub fn push_event(&mut self, event: RecordedEvent) {
        if let RecordedEvent::Semantic(ref action) = event {
            self.steps.push(RecordedStep::Action(action.clone()));
        }
        self.events.push(event);
    }

    /// 全部步骤。
    #[must_use]
    pub fn steps(&self) -> &[RecordedStep] {
        &self.steps
    }

    /// 全部扩展录制事件。
    #[must_use]
    pub fn events(&self) -> &[RecordedEvent] {
        &self.events
    }

    /// 步骤数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// 扩展事件数量。
    #[must_use]
    pub fn events_len(&self) -> usize {
        self.events.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// 清空步骤与扩展事件。
    pub fn clear(&mut self) {
        self.steps.clear();
        self.events.clear();
    }

    /// 追加标记。
    pub fn mark(&mut self, marker: impl Into<String>) {
        self.steps.push(RecordedStep::Marker(marker.into()));
    }

    /// 生成人类可读的脚本。
    ///
    /// 这份文本可以直接贴进 issue 或交给另一个人复现——它描述的是**意图**，
    /// 不是鼠标轨迹。
    #[must_use]
    pub fn to_script(&self) -> String {
        Self::script_of(&self.steps)
    }

    /// 生成任意一段步骤的可读脚本。
    ///
    /// 最小复现剪枝产出的子序列也要能直接贴进 issue，因此脚本生成不能
    /// 只认「已经录好的那一份」。
    #[must_use]
    pub fn script_of(steps: &[RecordedStep]) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(steps.len() * 32);
        for (index, step) in steps.iter().enumerate() {
            let _ = write!(out, "{index:>3}. ");
            write_step(&mut out, step);
            out.push('\n');
        }
        out
    }
}

/// Writes a human-readable step description directly into `out`.
fn write_step(out: &mut String, step: &RecordedStep) {
    use std::fmt::Write as _;
    match step {
        RecordedStep::Action(action) => {
            let _ = write!(out, "action {} -> node {}", action.name(), action.target());
        }
        RecordedStep::Wait(condition) => {
            out.push_str("wait ");
            write_condition(out, condition);
        }
        RecordedStep::Assert(assertion) => {
            let _ = write!(out, "assert {}", assertion.name());
        }
        RecordedStep::Marker(marker) => {
            let _ = write!(out, "marker \"{marker}\"");
        }
    }
}

/// Writes a human-readable wait condition directly into `out`.
fn write_condition(out: &mut String, condition: &WaitCondition) {
    use std::fmt::Write as _;
    match condition {
        WaitCondition::NodeExists { .. } => out.push_str("node appears"),
        WaitCondition::NodeGone { .. } => out.push_str("node disappears"),
        WaitCondition::NodeState { node, predicates } => {
            let _ = write!(out, "node {node} satisfies [");
            for (i, predicate) in predicates.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(predicate.name());
            }
            out.push(']');
        }
        WaitCondition::Settled => out.push_str("interface settled"),
        WaitCondition::TextVisible { text } => {
            let _ = write!(out, "text \"{text}\" appears");
        }
    }
}
