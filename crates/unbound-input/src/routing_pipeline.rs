//! 统一输入路由单一全序仲裁管线（ADR-0163 深化版）。
//!
//! 本模块收拢跨 `unbound-input` 与 `unbound-app` 的单一仲裁契约，按严格全序阶段执行：
//! 1. [`InputRoutingStage::EngineTransient`]：引擎调试与瞬态拦截（DevTools、录制、拖拽取消）；
//! 2. [`InputRoutingStage::ModalTrap`]：模态焦点陷阱捕获 `Tab`/`Esc`；
//! 3. [`InputRoutingStage::ImeCapture`]：输入法预编辑组合态独占；
//! 4. [`InputRoutingStage::OverlaySession`]：非模态浮层会话（菜单/下拉/组合框）；
//! 5. [`InputRoutingStage::WidgetCommand`]：控件级命令派发；
//! 6. [`InputRoutingStage::FocusedControl`]：文本输入保护与聚焦控件消费；
//! 7. [`InputRoutingStage::ScopeCapture`]：作用域祖先链 `KeyCapturePolicy` 让渡；
//! 8. [`InputRoutingStage::NavOrRoving`]：框架导航与容器漫游（`Tab`/`F6`/方向键/翻页/激活）；
//! 9. [`InputRoutingStage::ShortcutScope`]：作用域快捷键栈匹配；
//! 10. [`InputRoutingStage::AppFallback`]：未消费后的应用兜底。
//!
//! 所有键盘决策通过 [`InputRoutingPipeline::plan`] 产出强类型 [`RoutingPlan`]，
//! 所有滚轮决策通过 [`InputRoutingPipeline::plan_wheel`] 产出强类型 [`WheelRoutingPlan`]。

use smallvec::SmallVec;

/// 统一输入路由管线的十级全序仲裁阶段。
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputRoutingStage {
    /// 第 1 级：引擎调试与瞬态拦截（DevTools、快捷键录制、拖拽取消）。
    EngineTransient,
    /// 第 2 级：模态焦点陷阱捕获（自动拦截 `Tab` / `Esc`，防穿透至底层页面）。
    ModalTrap,
    /// 第 3 级：输入法预编辑（IME）组合态独占。
    ImeCapture,
    /// 第 4 级：非模态浮层键盘会话（弹出菜单、气泡、下拉等）。
    OverlaySession,
    /// 第 5 级：控件级命令派发（Widget Command）。
    WidgetCommand,
    /// 第 6 级：聚焦控件消费与文本输入保护。
    FocusedControl,
    /// 第 7 级：作用域祖先链 `KeyCapturePolicy` 捕获让渡。
    ScopeCapture,
    /// 第 8 级：框架导航与容器漫游（`Tab` / `F6` / 方向键 / 翻页 / 激活）。
    NavOrRoving,
    /// 第 9 级：作用域快捷键栈匹配。
    ShortcutScope,
    /// 第 10 级：应用兜底广播。
    AppFallback,
}

impl InputRoutingStage {
    /// 十级全序仲裁阶段的严格有序清单（优先级从高到低）。
    pub const ALL: [Self; 10] = [
        Self::EngineTransient,
        Self::ModalTrap,
        Self::ImeCapture,
        Self::OverlaySession,
        Self::WidgetCommand,
        Self::FocusedControl,
        Self::ScopeCapture,
        Self::NavOrRoving,
        Self::ShortcutScope,
        Self::AppFallback,
    ];

    /// 返回当前阶段在单一全序管线中的优先级序位（`0` 为最高）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::EngineTransient => 0,
            Self::ModalTrap => 1,
            Self::ImeCapture => 2,
            Self::OverlaySession => 3,
            Self::WidgetCommand => 4,
            Self::FocusedControl => 5,
            Self::ScopeCapture => 6,
            Self::NavOrRoving => 7,
            Self::ShortcutScope => 8,
            Self::AppFallback => 9,
        }
    }
}

/// 参与全序仲裁管线的纯值按键语义分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoutedKeyKind {
    /// 无 `Ctrl`/`Alt`/`Meta` 修饰的 `Tab` / `Shift+Tab`。
    Tab,
    /// 无命令修饰键的 `Escape`。
    Escape,
    /// 方向键（`Left`/`Right`/`Up`/`Down`）。
    Arrow,
    /// 首尾跳转键（`Home`/`End`）。
    HomeEnd,
    /// 翻页导航键（`PageUp`/`PageDown`）。
    PageKey,
    /// 语义激活键（`Enter`/`Space`）。
    Activation,
    /// 区域地标切换键（`F6`/`Shift+F6`）。
    F6,
    /// 上下文菜单键（`ContextMenu` / `Shift+F10`）。
    ContextMenu,
    /// 文本编辑保护字符键（可打印字符、退格/删除等）。
    TextCharacter,
    /// 带 `Ctrl`/`Alt`/`Meta` 修饰的快捷键组合或功能键。
    ShortcutChord,
    /// 其余非上述分类按键。
    Other,
}

/// 判定给定纯值键类在当前修饰键下是否属于受保护的文本编辑按键。
///
/// 供 `unbound-app::input_arbiter` 等薄 adapter 复用，避免重复维护判断表。
#[must_use]
pub const fn is_text_edit_protected_key_kind(
    kind: RoutedKeyKind,
    has_ctrl_or_meta: bool,
    has_alt: bool,
) -> bool {
    if has_ctrl_or_meta || has_alt {
        return false;
    }
    matches!(
        kind,
        RoutedKeyKind::TextCharacter
            | RoutedKeyKind::Activation
            | RoutedKeyKind::Arrow
            | RoutedKeyKind::HomeEnd
            | RoutedKeyKind::PageKey
    )
}

/// 统一输入路由仲裁在当前帧采样的状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputRoutingSnapshot {
    /// 是否处于引擎调试或瞬态拦截态（如 DevTools、快捷键录制、拖拽取消）。
    pub engine_transient_active: bool,
    /// 是否存在活跃模态焦点陷阱。
    pub modal_trap_active: bool,
    /// 活跃模态是否吸收 `Escape`（默认关闭或内置轻退模态设为 `true`）。
    pub modal_absorbs_escape: bool,
    /// 输入法是否处于组合预编辑态。
    pub ime_preedit_active: bool,
    /// 是否存在活跃的非模态浮层（弹出菜单、气泡、下拉等）。
    pub overlay_layer_active: bool,
    /// 栈顶浮层是否允许 `Escape` 轻退。
    pub overlay_escape_dismissible: bool,
    /// 当前是否存在可命中的控件级命令（Widget Command）。
    pub widget_command_active: bool,
    /// 当前焦点是否处于文本输入激活态。
    pub text_input_focused: bool,
    /// 当前聚焦控件是否声明参与并消费该按键。
    pub focused_control_active: bool,
    /// 作用域祖先链是否声明捕获当前按键（`KeyCapturePolicy`）。
    pub scope_capture_active: bool,
    /// 当前焦点是否处于导航/漫游作用域或存在可处理导航目标。
    pub nav_or_roving_active: bool,
    /// 作用域快捷键栈是否注册了至少一条绑定。
    pub shortcut_scope_active: bool,
    /// 当前命中的快捷键是否显式豁免于文本输入态阻断。
    pub shortcut_exempt_in_text_input: bool,
}

/// 单一全序仲裁管线产出的强类型路由计划。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoutingPlan {
    /// 首选执行阶段。
    pub primary: InputRoutingStage,
    /// 当首选阶段未实际消费事件时允许依次回落的后续阶段。
    pub fallback_chain: SmallVec<[InputRoutingStage; 4]>,
    /// 是否阻断未消费事件落入应用兜底（[`InputRoutingStage::AppFallback`]）。
    pub blocks_app_fallback: bool,
    /// 是否阻断随后的文本事件进入应用兜底。
    pub blocks_text_fallback: bool,
}

impl RoutingPlan {
    /// 是否允许执行指定阶段（首选阶段或回落链成员）。
    #[must_use]
    pub fn allows_stage(&self, stage: InputRoutingStage) -> bool {
        self.primary == stage || self.fallback_chain.contains(&stage)
    }

    /// 按全序优先级迭代本计划允许执行的全部阶段（`primary` 在前，随后为 `fallback_chain`）。
    pub fn stages(&self) -> impl Iterator<Item = InputRoutingStage> + '_ {
        core::iter::once(self.primary).chain(self.fallback_chain.iter().copied())
    }
}

/// 统一滚轮路由管线的七级全序阶段（Q3=A）。
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WheelRoutingStage {
    /// 第 1 级：引擎/调试/瞬态拦截（Exploded HUD、DevTools、AutoScroll）。
    EngineIntercept,
    /// 第 2 级：快捷键录制态捕获滚轮。
    HotkeyRecording,
    /// 第 3 级：滚轮快捷键匹配（未受覆盖层阻断且非 IME 组合态）。
    ShortcutMatch,
    /// 第 4 级：顶层遮挡校验后命中的 `HitRegion::CONSUME_WHEEL` / `PRE_DISPATCH_WHEEL`。
    /// 严格在 `resolve_wheel_occlusion`（顶层命中 `HitLayer` / `overlay_blocks_wheel`）之后执行。
    TopHitPolicyDispatch,
    /// 第 5 级：常规 `ScrollTarget` 平移（`Ctrl+滚轮` 时跳过本阶段）。
    ScrollTarget,
    /// 第 6 级：`router.wheel` 空间与逻辑父链冒泡。
    RouterWheelBubble,
    /// 第 7 级：全局 `step_ui_scale` 缩放兜底（仅 `Ctrl+滚轮`、未被消费且 `!overlay_blocks_wheel`）。
    UiScaleFallback,
}

impl WheelRoutingStage {
    /// 七级滚轮路由阶段的严格有序清单（优先级从高到低）。
    pub const ALL: [Self; 7] = [
        Self::EngineIntercept,
        Self::HotkeyRecording,
        Self::ShortcutMatch,
        Self::TopHitPolicyDispatch,
        Self::ScrollTarget,
        Self::RouterWheelBubble,
        Self::UiScaleFallback,
    ];

    /// 返回当前阶段在滚轮全序管线中的优先级序位（`0` 为最高）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::EngineIntercept => 0,
            Self::HotkeyRecording => 1,
            Self::ShortcutMatch => 2,
            Self::TopHitPolicyDispatch => 3,
            Self::ScrollTarget => 4,
            Self::RouterWheelBubble => 5,
            Self::UiScaleFallback => 6,
        }
    }
}

/// 嵌套浮层 / 滚动容器边界的硬停策略判定输入。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WheelBoundaryPolicy {
    /// 当前滚动目标是否声明 `overscroll-behavior: contain`。
    pub overscroll_contain: bool,
    /// 当前滚动目标是否位于模态 Portal 边界。
    pub is_modal_portal_boundary: bool,
}

impl WheelBoundaryPolicy {
    /// 构造边界硬停判定输入。
    #[must_use]
    pub const fn new(overscroll_contain: bool, is_modal_portal_boundary: bool) -> Self {
        Self {
            overscroll_contain,
            is_modal_portal_boundary,
        }
    }

    /// 是否应在滚动到达边界时硬停（禁止继续向外链式冒泡）。
    ///
    /// 严格遵循 Q3=A：仅当 `overscroll_behavior == Contain || is_modal_portal_boundary` 时硬停。
    #[must_use]
    pub const fn should_hard_stop(self) -> bool {
        self.overscroll_contain || self.is_modal_portal_boundary
    }
}

/// 滚轮路由在当前帧采样的纯值状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WheelRoutingSnapshot {
    /// 第 1 级：是否命中引擎调试 / 爆炸视图 HUD / 自动滚动拦截态。
    pub engine_intercept_active: bool,
    /// 第 2 级：是否存在处于录制态的快捷键录制控件。
    pub hotkey_recording: bool,
    /// 输入法是否处于组合预编辑态。
    pub ime_preedit_active: bool,
    /// 快捷键引擎是否注册了至少一条绑定。
    pub shortcuts_active: bool,
    /// `resolve_wheel_occlusion` 判定的顶层覆盖层阻断标记（`overlay_blocks_wheel`）。
    pub overlay_blocks_wheel: bool,
    /// 顶层命中区域是否携带 `HitPolicyFlags::CONSUME_WHEEL` 或 `PRE_DISPATCH_WHEEL`。
    pub top_hit_has_wheel_policy: bool,
    /// 顶层命中节点是否被 `resolve_wheel_occlusion` 判定为处于被遮挡下层。
    pub top_hit_occluded: bool,
    /// 是否按住 `Ctrl` 修饰键。
    pub ctrl_held: bool,
    /// 是否允许 `Ctrl+滚轮` 回落执行全局 `step_ui_scale`。
    pub ctrl_wheel_zoom_enabled: bool,
    /// 滚轮主轴是否存在非零纵向增量。
    pub has_vertical_delta: bool,
}

/// `InputRoutingPipeline::plan_wheel` 产出的强类型滚轮执行计划。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WheelRoutingPlan {
    /// 首选执行阶段。
    pub primary: WheelRoutingStage,
    /// 当首选阶段未实际消费事件时允许依次回落的后续阶段。
    pub fallback_chain: SmallVec<[WheelRoutingStage; 5]>,
    /// 顶层命中 `HitRegion::CONSUME_WHEEL` / `PRE_DISPATCH_WHEEL` 是否允许在本次事件中执行。
    pub allow_top_hit_policy: bool,
    /// 是否允许在未被消费时执行全局 `step_ui_scale` 缩放兜底。
    pub allow_ui_scale_fallback: bool,
}

impl WheelRoutingPlan {
    /// 是否允许执行指定滚轮阶段（首选阶段或回落链成员）。
    #[must_use]
    pub fn allows_stage(&self, stage: WheelRoutingStage) -> bool {
        self.primary == stage || self.fallback_chain.contains(&stage)
    }

    /// 按全序优先级迭代本计划允许执行的全部滚轮阶段。
    pub fn stages(&self) -> impl Iterator<Item = WheelRoutingStage> + '_ {
        core::iter::once(self.primary).chain(self.fallback_chain.iter().copied())
    }
}

/// 无状态的统一输入路由单一全序仲裁管线。
#[derive(Clone, Copy, Debug, Default)]
pub struct InputRoutingPipeline;

impl InputRoutingPipeline {
    /// 判定按键类别是否属于框架导航/漫游阶段（第 8 级）候选集合。
    #[must_use]
    const fn is_nav_or_roving_key(key: RoutedKeyKind) -> bool {
        matches!(
            key,
            RoutedKeyKind::Tab
                | RoutedKeyKind::Arrow
                | RoutedKeyKind::HomeEnd
                | RoutedKeyKind::PageKey
                | RoutedKeyKind::Activation
                | RoutedKeyKind::F6
                | RoutedKeyKind::ContextMenu
        )
    }

    /// 判定按键类别在当前快照下是否允许进入作用域快捷键阶段（第 9 级）。
    #[must_use]
    const fn is_shortcut_scope_key(snapshot: &InputRoutingSnapshot, key: RoutedKeyKind) -> bool {
        if matches!(
            key,
            RoutedKeyKind::ShortcutChord | RoutedKeyKind::ContextMenu | RoutedKeyKind::F6
        ) {
            return true;
        }
        (!snapshot.text_input_focused || snapshot.shortcut_exempt_in_text_input)
            && matches!(
                key,
                RoutedKeyKind::TextCharacter
                    | RoutedKeyKind::Activation
                    | RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::Other
            )
    }

    /// 按十级全序规则计算强类型 [`RoutingPlan`]。
    #[must_use]
    pub fn plan(snapshot: &InputRoutingSnapshot, key: RoutedKeyKind) -> RoutingPlan {
        // 第 1 级：引擎调试与瞬态拦截。
        if snapshot.engine_transient_active {
            return RoutingPlan {
                primary: InputRoutingStage::EngineTransient,
                fallback_chain: SmallVec::new(),
                blocks_app_fallback: true,
                blocks_text_fallback: true,
            };
        }

        // 第 2 级：模态焦点陷阱自动捕获 Tab / Esc，防穿透至底层页面。
        // 当模态内存在聚焦控件且按键为 Escape 时，允许 FocusedControl 冒泡链先消费 Escape（支持 Propagation::Stop），
        // 未消费时仍由模态浮层统一收口，严禁穿透至底层应用兜底。
        if snapshot.modal_trap_active
            && (matches!(key, RoutedKeyKind::Tab)
                || (matches!(key, RoutedKeyKind::Escape) && snapshot.modal_absorbs_escape))
        {
            let mut fallback = SmallVec::new();
            if matches!(key, RoutedKeyKind::Escape) && snapshot.focused_control_active {
                fallback.push(InputRoutingStage::FocusedControl);
            }
            return RoutingPlan {
                primary: InputRoutingStage::ModalTrap,
                fallback_chain: fallback,
                blocks_app_fallback: true,
                blocks_text_fallback: true,
            };
        }

        // 第 3 级：IME 组合预编辑态独占。
        if snapshot.ime_preedit_active {
            let captured = matches!(
                key,
                RoutedKeyKind::Tab
                    | RoutedKeyKind::Escape
                    | RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::Activation
                    | RoutedKeyKind::TextCharacter
            ) || (matches!(key, RoutedKeyKind::ShortcutChord)
                && !snapshot.shortcut_exempt_in_text_input);

            if captured {
                return RoutingPlan {
                    primary: InputRoutingStage::ImeCapture,
                    fallback_chain: SmallVec::new(),
                    blocks_app_fallback: true,
                    blocks_text_fallback: true,
                };
            }
        }

        // 第 4 级：非模态浮层会话优先处理浮层导航与轻退。
        if snapshot.overlay_layer_active
            && (matches!(
                key,
                RoutedKeyKind::Tab
                    | RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::Activation
            ) || (matches!(key, RoutedKeyKind::Escape) && snapshot.overlay_escape_dismissible))
        {
            return RoutingPlan {
                primary: InputRoutingStage::OverlaySession,
                fallback_chain: SmallVec::new(),
                blocks_app_fallback: true,
                blocks_text_fallback: matches!(key, RoutedKeyKind::Escape | RoutedKeyKind::Tab),
            };
        }

        // 判断文本输入聚焦态是否阻断非豁免快捷键。
        let text_blocks_shortcut = snapshot.text_input_focused
            && matches!(key, RoutedKeyKind::ShortcutChord)
            && !snapshot.shortcut_exempt_in_text_input;

        let nav_key = Self::is_nav_or_roving_key(key);
        let shortcut_key = Self::is_shortcut_scope_key(snapshot, key);

        // 第 5 级：控件级命令派发（非文本输入聚焦态下允许方向键、翻页键与重绑单键字符进入控件命令路由）。
        let widget_command_key = matches!(
            key,
            RoutedKeyKind::ShortcutChord | RoutedKeyKind::ContextMenu | RoutedKeyKind::Activation
        ) || (!snapshot.text_input_focused
            && matches!(
                key,
                RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::TextCharacter
            ));
        if snapshot.widget_command_active && !text_blocks_shortcut && widget_command_key {
            let mut fallback = SmallVec::new();
            if snapshot.focused_control_active || snapshot.text_input_focused {
                fallback.push(InputRoutingStage::FocusedControl);
            }
            if snapshot.scope_capture_active {
                fallback.push(InputRoutingStage::ScopeCapture);
            }
            if snapshot.nav_or_roving_active && nav_key {
                fallback.push(InputRoutingStage::NavOrRoving);
            }
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::WidgetCommand,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 6 级：文本输入保护与聚焦控件消费。
        let text_protected_hit = snapshot.text_input_focused
            && (is_text_edit_protected_key_kind(key, false, false) || text_blocks_shortcut);
        if text_protected_hit {
            let mut fallback = SmallVec::new();
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::FocusedControl,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: true,
            };
        }
        if snapshot.focused_control_active {
            let mut fallback = SmallVec::new();
            if snapshot.scope_capture_active {
                fallback.push(InputRoutingStage::ScopeCapture);
            }
            if snapshot.nav_or_roving_active && nav_key {
                fallback.push(InputRoutingStage::NavOrRoving);
            }
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::FocusedControl,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 7 级：作用域祖先链 KeyCapturePolicy 捕获让渡。
        if snapshot.scope_capture_active {
            let mut fallback = SmallVec::new();
            if snapshot.nav_or_roving_active && nav_key {
                fallback.push(InputRoutingStage::NavOrRoving);
            }
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::ScopeCapture,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 8 级：框架导航与容器漫游。
        if snapshot.nav_or_roving_active && nav_key {
            let mut fallback = SmallVec::new();
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::NavOrRoving,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 9 级：作用域快捷键栈匹配（无文本输入保护时允许单键、激活键与翻页全局快捷键）。
        if snapshot.shortcut_scope_active && shortcut_key {
            let mut fallback = SmallVec::new();
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::ShortcutScope,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 10 级：应用兜底广播。
        RoutingPlan {
            primary: InputRoutingStage::AppFallback,
            fallback_chain: SmallVec::new(),
            blocks_app_fallback: false,
            blocks_text_fallback: false,
        }
    }

    /// 按七级全序规则（Q3=A）计算强类型 [`WheelRoutingPlan`]。
    ///
    /// 优先级保证：
    /// 1. `EngineIntercept` 抢占全部阶段；
    /// 2. `resolve_wheel_occlusion`（`top_hit_occluded` / `overlay_blocks_wheel`）先于 `HitRegion::CONSUME_WHEEL`；
    /// 3. `Ctrl+滚轮` 跳过 `ScrollTarget` 平移直接进入 `RouterWheelBubble`；
    /// 4. 仅当未被消费、`!overlay_blocks_wheel`、`ctrl_held`、`ctrl_wheel_zoom_enabled` 且 `has_vertical_delta`
    ///    时才落入 `UiScaleFallback`（`step_ui_scale`）。
    #[must_use]
    pub fn plan_wheel(snapshot: &WheelRoutingSnapshot) -> WheelRoutingPlan {
        if snapshot.engine_intercept_active {
            return WheelRoutingPlan {
                primary: WheelRoutingStage::EngineIntercept,
                fallback_chain: SmallVec::new(),
                allow_top_hit_policy: false,
                allow_ui_scale_fallback: false,
            };
        }

        let allow_top_hit_policy = snapshot.top_hit_has_wheel_policy
            && !snapshot.top_hit_occluded
            && !snapshot.overlay_blocks_wheel;
        let allow_ui_scale_fallback = snapshot.ctrl_held
            && snapshot.ctrl_wheel_zoom_enabled
            && snapshot.has_vertical_delta
            && !snapshot.overlay_blocks_wheel;

        let mut stages: SmallVec<[WheelRoutingStage; 6]> = SmallVec::new();
        if snapshot.hotkey_recording {
            stages.push(WheelRoutingStage::HotkeyRecording);
        }
        if snapshot.shortcuts_active
            && !snapshot.ime_preedit_active
            && !snapshot.overlay_blocks_wheel
        {
            stages.push(WheelRoutingStage::ShortcutMatch);
        }
        if allow_top_hit_policy {
            stages.push(WheelRoutingStage::TopHitPolicyDispatch);
        }
        if !snapshot.ctrl_held {
            stages.push(WheelRoutingStage::ScrollTarget);
        }
        stages.push(WheelRoutingStage::RouterWheelBubble);
        if allow_ui_scale_fallback {
            stages.push(WheelRoutingStage::UiScaleFallback);
        }

        let mut iter = stages.into_iter();
        let primary = iter.next().unwrap_or(WheelRoutingStage::RouterWheelBubble);
        let fallback_chain: SmallVec<[WheelRoutingStage; 5]> = iter.collect();
        WheelRoutingPlan {
            primary,
            fallback_chain,
            allow_top_hit_policy,
            allow_ui_scale_fallback,
        }
    }

    /// 判定 `AppEvent::Text` 是否允许进入应用兜底：仅在未被焦点控件消费时放行。
    #[must_use]
    pub const fn should_deliver_text_to_app_fallback(widget_consumed: bool) -> bool {
        !widget_consumed
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage, RoutedKeyKind,
        WheelBoundaryPolicy, WheelRoutingSnapshot, WheelRoutingStage,
        is_text_edit_protected_key_kind,
    };

    #[test]
    fn stages_are_strictly_ordered() {
        assert_eq!(
            InputRoutingStage::ALL,
            [
                InputRoutingStage::EngineTransient,
                InputRoutingStage::ModalTrap,
                InputRoutingStage::ImeCapture,
                InputRoutingStage::OverlaySession,
                InputRoutingStage::WidgetCommand,
                InputRoutingStage::FocusedControl,
                InputRoutingStage::ScopeCapture,
                InputRoutingStage::NavOrRoving,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );
        for (idx, stage) in InputRoutingStage::ALL.iter().enumerate() {
            assert_eq!(usize::from(stage.priority_rank()), idx);
        }
        assert_eq!(
            WheelRoutingStage::ALL,
            [
                WheelRoutingStage::EngineIntercept,
                WheelRoutingStage::HotkeyRecording,
                WheelRoutingStage::ShortcutMatch,
                WheelRoutingStage::TopHitPolicyDispatch,
                WheelRoutingStage::ScrollTarget,
                WheelRoutingStage::RouterWheelBubble,
                WheelRoutingStage::UiScaleFallback,
            ]
        );
        for (idx, stage) in WheelRoutingStage::ALL.iter().enumerate() {
            assert_eq!(usize::from(stage.priority_rank()), idx);
        }
    }

    #[test]
    fn engine_transient_preempts_all_other_stages() {
        let snap = InputRoutingSnapshot {
            engine_transient_active: true,
            modal_trap_active: true,
            modal_absorbs_escape: true,
            ime_preedit_active: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            widget_command_active: true,
            text_input_focused: true,
            focused_control_active: true,
            scope_capture_active: true,
            nav_or_roving_active: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: true,
        };
        let plan = InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape);
        assert_eq!(plan.primary, InputRoutingStage::EngineTransient);
        assert!(plan.allows_stage(InputRoutingStage::EngineTransient));
        assert!(!plan.allows_stage(InputRoutingStage::ModalTrap));
        assert!(plan.blocks_app_fallback);
        assert!(plan.blocks_text_fallback);
        assert!(plan.fallback_chain.is_empty());
        assert_eq!(
            plan.stages().collect::<Vec<_>>(),
            vec![InputRoutingStage::EngineTransient]
        );
    }

    #[test]
    fn modal_trap_captures_tab_and_escape_before_ime_and_overlay() {
        let snap = InputRoutingSnapshot {
            modal_trap_active: true,
            modal_absorbs_escape: true,
            ime_preedit_active: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: true,
            ..InputRoutingSnapshot::default()
        };
        let tab_plan = InputRoutingPipeline::plan(&snap, RoutedKeyKind::Tab);
        assert_eq!(tab_plan.primary, InputRoutingStage::ModalTrap);
        assert!(tab_plan.allows_stage(InputRoutingStage::ModalTrap));
        assert!(!tab_plan.allows_stage(InputRoutingStage::OverlaySession));
        assert!(!tab_plan.allows_stage(InputRoutingStage::AppFallback));
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape).primary,
            InputRoutingStage::ModalTrap
        );
    }

    #[test]
    fn ime_preedit_preempts_overlay_session_and_blocks_non_exempt_chords() {
        let snap = InputRoutingSnapshot {
            ime_preedit_active: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        for key in [
            RoutedKeyKind::Escape,
            RoutedKeyKind::Tab,
            RoutedKeyKind::Arrow,
            RoutedKeyKind::ShortcutChord,
        ] {
            let plan = InputRoutingPipeline::plan(&snap, key);
            assert_eq!(plan.primary, InputRoutingStage::ImeCapture);
            assert!(!plan.allows_stage(InputRoutingStage::OverlaySession));
            assert!(!plan.allows_stage(InputRoutingStage::ShortcutScope));
            assert!(plan.blocks_app_fallback);
            assert!(plan.blocks_text_fallback);
        }
    }

    #[test]
    fn overlay_session_captures_before_focused_text_input_when_ime_inactive() {
        let snap = InputRoutingSnapshot {
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        let esc_plan = InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape);
        assert_eq!(esc_plan.primary, InputRoutingStage::OverlaySession);
        assert!(esc_plan.allows_stage(InputRoutingStage::OverlaySession));
        assert!(!esc_plan.allows_stage(InputRoutingStage::FocusedControl));
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Arrow).primary,
            InputRoutingStage::OverlaySession
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::TextCharacter).primary,
            InputRoutingStage::FocusedControl
        );
    }

    #[test]
    fn widget_command_scope_capture_nav_shortcut_and_fallback_order() {
        let cmd_snap = InputRoutingSnapshot {
            widget_command_active: true,
            focused_control_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        let cmd_plan = InputRoutingPipeline::plan(&cmd_snap, RoutedKeyKind::ShortcutChord);
        assert_eq!(cmd_plan.primary, InputRoutingStage::WidgetCommand);
        assert_eq!(
            cmd_plan.fallback_chain.as_slice(),
            &[
                InputRoutingStage::FocusedControl,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );
        assert_eq!(
            cmd_plan.stages().collect::<Vec<_>>(),
            vec![
                InputRoutingStage::WidgetCommand,
                InputRoutingStage::FocusedControl,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );

        let scope_snap = InputRoutingSnapshot {
            scope_capture_active: true,
            nav_or_roving_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        let scope_plan = InputRoutingPipeline::plan(&scope_snap, RoutedKeyKind::Arrow);
        assert_eq!(scope_plan.primary, InputRoutingStage::ScopeCapture);
        assert_eq!(
            scope_plan.fallback_chain.as_slice(),
            &[
                InputRoutingStage::NavOrRoving,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );

        let nav_snap = InputRoutingSnapshot {
            nav_or_roving_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&nav_snap, RoutedKeyKind::PageKey).primary,
            InputRoutingStage::NavOrRoving
        );
        let f6_plan = InputRoutingPipeline::plan(&nav_snap, RoutedKeyKind::F6);
        assert_eq!(f6_plan.primary, InputRoutingStage::NavOrRoving);
        assert_eq!(
            f6_plan.fallback_chain.as_slice(),
            &[
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );

        let shortcut_snap = InputRoutingSnapshot {
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&shortcut_snap, RoutedKeyKind::ContextMenu).primary,
            InputRoutingStage::ShortcutScope
        );

        let empty = InputRoutingSnapshot::default();
        let fallback_plan = InputRoutingPipeline::plan(&empty, RoutedKeyKind::Other);
        assert_eq!(fallback_plan.primary, InputRoutingStage::AppFallback);
        assert!(!fallback_plan.blocks_app_fallback);
        assert!(!fallback_plan.blocks_text_fallback);
    }

    #[test]
    fn text_input_blocks_non_exempt_shortcuts_only() {
        let focused = InputRoutingSnapshot {
            text_input_focused: true,
            widget_command_active: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: false,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&focused, RoutedKeyKind::TextCharacter).primary,
            InputRoutingStage::FocusedControl
        );
        let blocked_chord = InputRoutingPipeline::plan(&focused, RoutedKeyKind::ShortcutChord);
        assert_eq!(blocked_chord.primary, InputRoutingStage::FocusedControl);
        assert!(blocked_chord.blocks_text_fallback);
        assert!(!blocked_chord.allows_stage(InputRoutingStage::ShortcutScope));

        let exempt = InputRoutingSnapshot {
            widget_command_active: false,
            shortcut_exempt_in_text_input: true,
            ..focused
        };
        assert_eq!(
            InputRoutingPipeline::plan(&exempt, RoutedKeyKind::ShortcutChord).primary,
            InputRoutingStage::ShortcutScope
        );
    }

    #[test]
    fn plan_wheel_enforces_engine_occlusion_consume_ctrl_and_scale_order() {
        // 1. EngineIntercept preempts everything.
        let engine_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            engine_intercept_active: true,
            hotkey_recording: true,
            shortcuts_active: true,
            top_hit_has_wheel_policy: true,
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert_eq!(engine_plan.primary, WheelRoutingStage::EngineIntercept);
        assert!(!engine_plan.allow_top_hit_policy);
        assert!(!engine_plan.allow_ui_scale_fallback);
        assert!(engine_plan.fallback_chain.is_empty());

        // 2. Occlusion / overlay_blocks_wheel takes precedence over HitRegion::CONSUME_WHEEL.
        let occluded_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            shortcuts_active: true,
            top_hit_has_wheel_policy: true,
            top_hit_occluded: true,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!occluded_plan.allow_top_hit_policy);
        assert!(!occluded_plan.allows_stage(WheelRoutingStage::TopHitPolicyDispatch));
        assert_eq!(occluded_plan.primary, WheelRoutingStage::ShortcutMatch);

        let overlay_blocked_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            shortcuts_active: true,
            overlay_blocks_wheel: true,
            top_hit_has_wheel_policy: true,
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!overlay_blocked_plan.allow_top_hit_policy);
        assert!(!overlay_blocked_plan.allow_ui_scale_fallback);
        assert!(!overlay_blocked_plan.allows_stage(WheelRoutingStage::ShortcutMatch));
        assert!(!overlay_blocked_plan.allows_stage(WheelRoutingStage::ScrollTarget));
        assert_eq!(
            overlay_blocked_plan.primary,
            WheelRoutingStage::RouterWheelBubble
        );

        // 3. Normal wheel executes HotkeyRecording > ShortcutMatch > TopHitPolicyDispatch > ScrollTarget > RouterWheelBubble.
        let normal_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            hotkey_recording: true,
            shortcuts_active: true,
            top_hit_has_wheel_policy: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert_eq!(
            normal_plan.stages().collect::<Vec<_>>(),
            vec![
                WheelRoutingStage::HotkeyRecording,
                WheelRoutingStage::ShortcutMatch,
                WheelRoutingStage::TopHitPolicyDispatch,
                WheelRoutingStage::ScrollTarget,
                WheelRoutingStage::RouterWheelBubble,
            ]
        );
        assert!(normal_plan.allow_top_hit_policy);
        assert!(!normal_plan.allow_ui_scale_fallback);

        // 4. Ctrl+wheel skips ScrollTarget straight to RouterWheelBubble, then falls back to UiScaleFallback.
        let ctrl_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!ctrl_plan.allows_stage(WheelRoutingStage::ScrollTarget));
        assert!(ctrl_plan.allow_ui_scale_fallback);
        assert_eq!(
            ctrl_plan.stages().collect::<Vec<_>>(),
            vec![
                WheelRoutingStage::RouterWheelBubble,
                WheelRoutingStage::UiScaleFallback,
            ]
        );

        // 5. Horizontal Ctrl+wheel or disabled zoom does not enter UiScaleFallback.
        let no_vert = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: false,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!no_vert.allow_ui_scale_fallback);
        assert!(!no_vert.allows_stage(WheelRoutingStage::UiScaleFallback));
    }

    #[test]
    fn wheel_boundary_policy_hard_stops_only_for_contain_or_modal_portal() {
        assert!(!WheelBoundaryPolicy::new(false, false).should_hard_stop());
        assert!(WheelBoundaryPolicy::new(true, false).should_hard_stop());
        assert!(WheelBoundaryPolicy::new(false, true).should_hard_stop());
        assert!(WheelBoundaryPolicy::new(true, true).should_hard_stop());
    }

    #[test]
    fn text_edit_protected_key_kind_respects_modifiers() {
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::TextCharacter,
            false,
            false
        ));
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::Arrow,
            false,
            false
        ));
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::HomeEnd,
            false,
            false
        ));
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::PageKey,
            false,
            false
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::TextCharacter,
            true,
            false
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::Arrow,
            false,
            true
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::Tab,
            false,
            false
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::Escape,
            false,
            false
        ));
    }

    #[test]
    fn app_fallback_text_only_delivered_when_widget_did_not_consume() {
        assert!(InputRoutingPipeline::should_deliver_text_to_app_fallback(
            false
        ));
        assert!(!InputRoutingPipeline::should_deliver_text_to_app_fallback(
            true
        ));
    }
    #[test]
    fn unfocused_single_key_and_page_global_shortcuts_route_to_shortcut_scope() {
        let snap = InputRoutingSnapshot {
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        for kind in [
            RoutedKeyKind::TextCharacter,
            RoutedKeyKind::Activation,
            RoutedKeyKind::PageKey,
            RoutedKeyKind::Arrow,
            RoutedKeyKind::HomeEnd,
        ] {
            let plan = InputRoutingPipeline::plan(&snap, kind);
            assert_eq!(
                plan.primary,
                InputRoutingStage::ShortcutScope,
                "kind={kind:?}"
            );
            assert_eq!(
                plan.fallback_chain.as_slice(),
                &[InputRoutingStage::AppFallback]
            );
            assert!(!plan.blocks_app_fallback);
        }
    }
}
