//! 工作区宿主代理扩展契约（[`WorkspaceDelegate`]）。
//!
//! 宿主应用接入内置工作区引擎的唯一扩展 Trait：
//! - 仅需实现 [`WorkspaceDelegate::tab_meta`] 与 [`WorkspaceDelegate::render_content`]
//!   两个必填方法即可驱动完整工作区；
//! - 单例声明、克隆、关闭前拦截 `before_close`、状态快照与恢复、精确生命周期回调
//!   `on_lifecycle_event`、右键菜单扩展以及拖拽反馈胶囊定制均提供开箱即用的默认实现。

use unbound_abi::Edges;
use unbound_icons::FluentIcon;
use unbound_widgets::{DragFeedbackHudSpec, WidgetIcon};
use unbound_workspace::{
    ActiveDragKind, BeforeCloseContext, BeforeCloseHook, CloneProvider, CloseDecision,
    ClosedTabCapturePolicy, ClosedTabPayload, ContentId, NodeId as WorkspaceNodeId, SlotId,
    WindowId, Workspace, WorkspaceLifecycleEvent,
};

use crate::ViewBuilder;

/// 单个工作区标签的展示元数据（由 [`WorkspaceDelegate::tab_meta`] 提供）。
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceTabMeta {
    /// 标签显示标题。
    pub title: String,
    /// 可选内置矢量图标。
    pub icon: Option<FluentIcon>,
    /// 统一图标槽（支持矢量与外部纹理，优先于 `icon`）。
    pub widget_icon: WidgetIcon,
    /// 是否允许关闭该标签（为 `false` 时隐藏 `×` 关闭钮）。
    pub closable: bool,
    /// 可选悬停提示文案。
    pub tooltip: Option<String>,
    /// 可选徽标短文案。
    pub badge: Option<String>,
    /// 是否存在未保存修改标记。
    pub dirty: bool,
}

impl WorkspaceTabMeta {
    /// 使用标题构造默认可关闭的标签元数据。
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            widget_icon: WidgetIcon::None,
            closable: true,
            tooltip: None,
            badge: None,
            dirty: false,
        }
    }

    /// 设置标签内置矢量图标。
    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置标签统一图标槽。
    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }

    /// 设置标签是否可关闭。
    #[must_use]
    pub const fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// 设置悬停提示文案。
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// 设置角标短文案。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 标记是否存在未保存修改。
    #[must_use]
    pub const fn with_dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    /// 解析最终用于标签渲染的统一图标槽：
    /// 优先返回非空 `widget_icon`，为空时回退 `icon` 转换的矢量图标。
    #[must_use]
    pub fn resolved_widget_icon(&self) -> WidgetIcon {
        if self.widget_icon != WidgetIcon::None {
            self.widget_icon.clone()
        } else if let Some(icon) = self.icon {
            WidgetIcon::fluent(icon)
        } else {
            WidgetIcon::None
        }
    }
}

/// 渲染单个工作区页面内容时传递给 [`WorkspaceDelegate::render_content`] 的上下文。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspaceContentRenderContext {
    /// 当前所属窗口标识。
    pub window_id: WindowId,
    /// 当前所属标签组标识。
    pub group_id: WorkspaceNodeId,
    /// 当前标签槽位标识。
    pub slot_id: SlotId,
    /// 当前页面内容标识（同窗内始终作为稳定挂载键实现零重建）。
    pub content_id: ContentId,
    /// 所在窗格是否为当前窗口的聚焦窗格。
    pub is_focused_pane: bool,
    /// 当前所处嵌套工作台深度（顶层为 `0`）。
    pub nesting_depth: usize,
    /// 外层标题栏与祖先标签栏累计级联传入的顶部避让高度（dp）。
    pub top_inset: f32,
    /// 基于 `content_id` 派生的同窗稳定挂载键（跨组/分屏移动时恒定不变）。
    pub mount_key: u64,
}

/// 页面状态轻快照（用于关闭历史记录与会话持久化，零 GPU/平台句柄）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceContentSnapshot {
    /// 可选的不透明序列化业务状态。
    pub opaque_state: Option<String>,
    /// 可选图标逻辑键。
    pub icon_key: Option<String>,
    /// 历史捕获与隐私持久化策略（默认正常入栈且允许落盘）。
    pub capture_policy: ClosedTabCapturePolicy,
}

impl Default for WorkspaceContentSnapshot {
    fn default() -> Self {
        Self {
            opaque_state: None,
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::normal(),
        }
    }
}

impl WorkspaceContentSnapshot {
    /// 创建常规可持久化状态快照。
    #[must_use]
    pub fn persistable(opaque_state: impl Into<String>) -> Self {
        Self {
            opaque_state: Some(opaque_state.into()),
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::normal(),
        }
    }

    /// 创建仅内存临时快照（隐私页豁免落盘）。
    #[must_use]
    pub fn ephemeral(opaque_state: Option<String>) -> Self {
        Self {
            opaque_state,
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::ephemeral(),
        }
    }

    /// 创建无痕快照（完全跳过关闭历史栈且不落盘）。
    #[must_use]
    pub const fn incognito() -> Self {
        Self {
            opaque_state: None,
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::incognito(),
        }
    }
}

/// 标签右键菜单的宿主扩展动作描述。
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceMenuAction {
    /// 动作唯一英文标识符。
    pub id: String,
    /// 菜单展示文案。
    pub label: String,
    /// 是否可点击启用。
    pub enabled: bool,
    /// 在该条目之前是否插入分隔线。
    pub separator_before: bool,
    /// 可选右侧快捷键提示字符串（经 `MenuItem::with_shortcut` 解析为 `ShortcutHint`）。
    pub shortcut: Option<String>,
    /// 可选前置图标（默认 [`WidgetIcon::None`]）。
    pub icon: WidgetIcon,
    /// 可选二级子菜单扩展项列表。
    pub children: Vec<WorkspaceMenuAction>,
}

impl WorkspaceMenuAction {
    /// 创建启用的菜单扩展项。
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            enabled: true,
            separator_before: false,
            shortcut: None,
            icon: WidgetIcon::None,
            children: Vec::new(),
        }
    }

    /// 设置是否启用。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 设置是否在条目之前插入分隔线。
    #[must_use]
    pub const fn with_separator_before(mut self, separator_before: bool) -> Self {
        self.separator_before = separator_before;
        self
    }

    /// 设置可选右侧快捷键提示字符串。
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// 设置可选前置图标（支持 `FluentIcon`、`FluentColorIcon`、`DuotonePreset`、`IconSource` 或 `WidgetIcon`）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 设置二级子菜单扩展项列表。
    #[must_use]
    pub fn with_children(mut self, children: Vec<WorkspaceMenuAction>) -> Self {
        self.children = children;
        self
    }
}

/// 触发标签右键上下文菜单时传递的上下文信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabContextMenuContext {
    /// 所属窗口标识。
    pub window_id: WindowId,
    /// 所属标签组标识。
    pub group_id: WorkspaceNodeId,
    /// 目标槽位标识。
    pub slot_id: SlotId,
    /// 若为普通页面槽位则为对应 `ContentId`；嵌套工作台槽位为 `None`。
    pub content_id: Option<ContentId>,
    /// 是否为嵌套工作台槽位。
    pub is_nested: bool,
    /// 是否处于固定区。
    pub pinned: bool,
}

/// 触发标签栏 `+` 新建按钮或 `+ | v` 附属下拉按钮菜单时传递的上下文信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabAddMenuContext {
    /// 所属窗口标识。
    pub window_id: WindowId,
    /// 所属标签组标识。
    pub group_id: WorkspaceNodeId,
    /// 当前是否处于垂直标签栏模式。
    pub is_vertical_tabs: bool,
}

/// 定制无焦点拖拽反馈胶囊（`DragFeedbackHud`）时的上下文信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragHudCustomizeContext {
    /// 当前进程级激活的拖拽会话类别。
    pub active_drag: ActiveDragKind,
    /// 可选关联槽位标识。
    pub slot_id: Option<SlotId>,
    /// 可选关联内容标识。
    pub content_id: Option<ContentId>,
}

/// 标准标签页内容区水平外边距（`dp`）。
pub const STANDARD_TAB_CONTENT_INSET_X: f32 = 24.0;

/// 标准标签页内容区垂直外边距（`dp`）。
pub const STANDARD_TAB_CONTENT_INSET_Y: f32 = 20.0;

/// 标签页内容区统一内边距语义档位。
///
/// 由工作区外壳统一施加在 `TabSlotKind::Page` 内容容器上，避免各业务页面各自手写
/// 像素边距导致风格割裂；同时支持全幅面贴边工作台显式声明 [`Self::Flush`]。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TabContentInset {
    /// 框架统一标准页面边距（水平 `24.0dp`、垂直 `20.0dp`）。
    #[default]
    Standard,
    /// 零边距贴边布局（适用于文件浏览、无限画布、媒体查看器等全幅面工作台）。
    Flush,
    /// 特殊嵌入式场景显式自定义边距。
    Custom(Edges),
}

impl TabContentInset {
    /// 返回标准页面边距对应的 [`Edges`] 值。
    #[inline]
    #[must_use]
    pub const fn standard_edges() -> Edges {
        Edges::xy(STANDARD_TAB_CONTENT_INSET_X, STANDARD_TAB_CONTENT_INSET_Y)
    }

    /// 解析为最终施加到标签页内容容器上的 [`Edges`]。
    #[inline]
    #[must_use]
    pub const fn resolve(self) -> Edges {
        match self {
            Self::Standard => Self::standard_edges(),
            Self::Flush => Edges::ZERO,
            Self::Custom(edges) => edges,
        }
    }

    /// 判断当前档位是否解析为零边距。
    #[inline]
    #[must_use]
    pub fn is_flush(self) -> bool {
        let e = self.resolve();
        e.left == 0.0 && e.top == 0.0 && e.right == 0.0 && e.bottom == 0.0
    }
}

/// 内置工作区宿主代理契约。
///
/// 仅 [`Self::tab_meta`] 与 [`Self::render_content`] 两项为必填方法，
/// 其余单例、克隆、关闭前拦截、状态快照、生命周期回调、右键菜单扩展与胶囊定制均提供默认实现。
pub trait WorkspaceDelegate {
    /// 返回指定内容页面的标签展示元数据（必填）。
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta;

    /// 在已绑定同窗稳定 `ContentId` 挂载作用域的 `ViewBuilder` 中渲染页面内容（必填）。
    fn render_content(
        &mut self,
        content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    );

    /// 返回指定内容页面的内容区边距覆写（返回 `None` 时沿用 `WorkspaceShellConfig::default_content_inset`）。
    fn content_inset(&self, _content_id: ContentId) -> Option<TabContentInset> {
        None
    }

    /// 判断指定内容是否为全局单例（单例禁止克隆且恢复时优先跳转激活，默认 `false`）。
    fn is_singleton(&self, _content_id: ContentId) -> bool {
        false
    }

    /// 返回全局单例内容的稳定去重键（默认 `None`）。
    fn singleton_key(&self, _content_id: ContentId) -> Option<String> {
        None
    }

    /// 判断指定内容是否允许克隆（默认非单例均允许）。
    fn can_clone(&self, content_id: ContentId) -> bool {
        !self.is_singleton(content_id)
    }

    /// 克隆指定内容并返回新分配的 `ContentId`（默认返回 `None` 表示宿主未提供克隆实现）。
    fn clone_content(&mut self, _content_id: ContentId) -> Option<ContentId> {
        None
    }

    /// 创建默认新页面内容（用于点击 `+` 新建或 `LastTabPolicy::ReplaceWithDefault`，默认 `None`）。
    fn create_default_content(&mut self) -> Option<ContentId> {
        None
    }

    /// 关闭标签前拦截钩子（用于未保存修改提示或防误关，默认放行 [`CloseDecision::Allow`]）。
    fn before_close(&mut self, _ctx: &BeforeCloseContext) -> CloseDecision {
        CloseDecision::Allow
    }

    /// 导出页面轻快照（用于关闭历史与持久化，默认返回 `None`）。
    fn snapshot_state(&self, _content_id: ContentId) -> Option<WorkspaceContentSnapshot> {
        None
    }

    /// 从关闭历史轻快照重建业务页面并返回新 `ContentId`（默认返回 `None`）。
    fn restore_from_snapshot(&mut self, _payload: &ClosedTabPayload) -> Option<ContentId> {
        None
    }

    /// 精准内容生命周期事件回调（替代全树孤儿扫描，默认空实现）。
    fn on_lifecycle_event(&mut self, _event: &WorkspaceLifecycleEvent) {}

    /// 为标签右键菜单追加自定义扩展项（默认无扩展项）。
    fn tab_context_menu_items(&self, _ctx: &TabContextMenuContext) -> Vec<WorkspaceMenuAction> {
        Vec::new()
    }

    /// 响应标签右键菜单中宿主自定义扩展项的点击（默认空实现）。
    fn on_context_menu_action(&mut self, _action_id: &str, _ctx: &TabContextMenuContext) {}

    /// 为标签栏 `+` 新建按钮提供下拉菜单项（默认空列表；返回空时壳层回退调用 [`Self::create_default_content`]）。
    fn add_tab_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
        Vec::new()
    }

    /// 响应标签栏 `+` 新建按钮下拉菜单中条目的点击（默认空实现）。
    fn on_add_tab_menu_action(&mut self, _action_id: &str, _ctx: &TabAddMenuContext) {}

    /// 为标签栏 `+ | v` 附属下拉按钮提供菜单项（默认空列表；返回空时点击不弹出空白菜单）。
    fn add_dropdown_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
        Vec::new()
    }

    /// 响应标签栏 `+ | v` 附属下拉按钮菜单中条目的点击（默认空实现）。
    fn on_add_dropdown_action(&mut self, _action_id: &str, _ctx: &TabAddMenuContext) {}

    /// 定制拖拽反馈胶囊规格（默认直接沿用框架生成的 `default_spec`）。
    fn customize_drag_hud(
        &self,
        _ctx: &DragHudCustomizeContext,
        default_spec: DragFeedbackHudSpec,
    ) -> DragFeedbackHudSpec {
        default_spec
    }

    /// 判断宿主是否提供「整理标签页」能力（默认 `false`，对应菜单项隐藏）。
    fn can_organize_tabs(&self) -> bool {
        false
    }

    /// 由宿主按自身业务规则或外部服务整理指定标签组内的标签（框架不绑定任何特定 AI 服务）。
    fn organize_tabs(&mut self, _group_id: WorkspaceNodeId, _workspace: &mut Workspace) -> bool {
        false
    }

    /// 根据当前激活页面派生窗口标题（非融合态或系统任务栏标题使用）。
    fn window_title(&self, active_content: Option<ContentId>) -> String {
        active_content
            .map(|cid| self.tab_meta(cid).title)
            .unwrap_or_else(|| "Workspace".to_owned())
    }
}

/// 将 [`WorkspaceDelegate`] 适配为 `unbound_workspace::BeforeCloseHook` 的轻量桥接器。
pub struct DelegateCloseHook<'a, D: WorkspaceDelegate> {
    delegate: &'a mut D,
}

impl<'a, D: WorkspaceDelegate> DelegateCloseHook<'a, D> {
    /// 构造关闭拦截桥接器。
    pub fn new(delegate: &'a mut D) -> Self {
        Self { delegate }
    }
}

impl<D: WorkspaceDelegate> BeforeCloseHook for DelegateCloseHook<'_, D> {
    fn before_close(&mut self, ctx: &BeforeCloseContext) -> CloseDecision {
        self.delegate.before_close(ctx)
    }
}

/// 将 [`WorkspaceDelegate`] 适配为 `unbound_workspace::CloneProvider` 的轻量桥接器。
pub struct DelegateCloneProvider<'a, D: WorkspaceDelegate> {
    delegate: &'a mut D,
    fallback_next_id: u64,
}

impl<'a, D: WorkspaceDelegate> DelegateCloneProvider<'a, D> {
    /// 构造克隆提供者桥接器（`fallback_start_id` 仅在宿主 `clone_content` 返回 `None` 时兜底）。
    pub fn new(delegate: &'a mut D, fallback_start_id: u64) -> Self {
        Self {
            delegate,
            fallback_next_id: fallback_start_id.max(1),
        }
    }
}

impl<D: WorkspaceDelegate> CloneProvider for DelegateCloneProvider<'_, D> {
    fn is_singleton(&self, content_id: ContentId) -> bool {
        self.delegate.is_singleton(content_id) || !self.delegate.can_clone(content_id)
    }

    fn clone_content(&mut self, content_id: ContentId) -> ContentId {
        if let Some(cloned) = self.delegate.clone_content(content_id) {
            return cloned;
        }
        let id = ContentId::new(self.fallback_next_id);
        self.fallback_next_id = self.fallback_next_id.saturating_add(1);
        id
    }
}
