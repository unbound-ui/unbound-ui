//! 进程级拖拽互斥仲裁、开放式多形态载荷、起拖消歧与安全门控。
//!
//! 本模块纯逻辑、零平台与零渲染依赖，提供：
//! - 进程级唯一拖拽会话仲裁器 [`DragSessionArbitrator`]（杜绝数据拖拽与工作区拖拽串台）；
//! - 一等五类标准载荷 [`StandardPayload`] 与开放式多形态容器 [`DragPayload`]（支持自定义类型、降级提取与宿主覆写）；
//! - 延迟提交起拖消歧 [`DragSourceGate`]（默认 `5.0dp` 位移阈值、双击防抖门控与空白区 `MarqueeSelect` 框选消歧）；
//! - 桌面标准文件修饰键矩阵 [`resolve_file_drop_effect`]；
//! - 强类型投放协商 [`DropTarget`] / [`DropResponse`]；
//! - 基于单调墙钟时间戳的防误操作门控 [`HoldGate`]（`500ms` 首次 / `3500ms` 连拖窗内 `120ms` / 复制与外部拖入即时武装）；
//! - 数据拖拽悬停未激活标签页自动切页计时器 [`TabHoverActivateTimer`]（默认 `500ms`，非 `DataDrag` 强制静音）。

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::id::{ColorGroupId, NodeId, SlotId, WindowId};

pub use crate::drag_guard::{
    DEFAULT_GUARD_CHAIN_WINDOW_MS, DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS,
    DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS, DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
    DEFAULT_GUARD_DRAG_START_DP, DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS,
    DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS, DEFAULT_GUARD_INTENT_DISTANCE_DP,
    DEFAULT_GUARD_INTENT_MS, DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS,
    DEFAULT_GUARD_MUTATING_DWELL_MS, DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
    DEFAULT_GUARD_REORDER_DRAG_START_DP, DEFAULT_GUARD_REORDER_INTENT_MS,
    DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS, DEFAULT_GUARD_REVERSIBLE_DWELL_MS,
    DragGuardCancelReason, DragGuardConfig, DragGuardPhase, DragGuardPreset, DragGuardProfile,
    DragGuardSession, DragGuardVisualState, DropCommitGrant, DropCommitVerdict, DropTargetId,
    MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS, MIN_GUARD_DESTRUCTIVE_HOLD_MS,
    MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP, MIN_GUARD_DRAG_START_DP, MIN_GUARD_INTENT_DISTANCE_DP,
    MIN_GUARD_INTENT_MS, MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP, MIN_GUARD_TARGET_DWELL_MS,
};

/// 默认起拖位移阈值（单位：dp）。
pub const DEFAULT_DRAG_START_THRESHOLD_DP: f64 = 5.0;

/// 默认双击防抖窗口时长（单位：毫秒）。
pub const DEFAULT_DOUBLE_CLICK_GUARD_MS: u64 = 280;

/// 默认内部文件移动首次长按武装门控时长（单位：毫秒）。
pub const DEFAULT_HOLD_GATE_INITIAL_MS: u64 = 500;

/// 默认内部文件移动成功后的快速连拖记忆窗口（单位：毫秒）。
pub const DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS: u64 = 3500;

/// 默认快速连拖窗口内的加速武装门控时长（单位：毫秒）。
pub const DEFAULT_HOLD_GATE_CHAIN_MS: u64 = 120;

/// 默认数据拖拽悬停未激活标签页的切页延迟（单位：毫秒）。
pub const DEFAULT_TAB_HOVER_ACTIVATE_MS: u64 = 500;

/// 默认慢拖自动成组停留防误触仲裁时长（单位：毫秒）。
pub const DEFAULT_SLOW_DRAG_GROUP_DWELL_MS: u64 = 400;

/// 默认慢拖重排与成组热区沿主轴的两侧边缘比例（左/上 `25%` + 中间 `50%` + 右/下 `25%`）。
pub const DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO: f32 = 0.25;

// ============================================================================
// 1. 进程级拖拽互斥仲裁器
// ============================================================================

/// 进程级唯一激活的拖拽会话类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ActiveDragKind {
    /// 当前无任何活跃拖拽会话。
    #[default]
    None,
    /// 数据拖拽（进程内或操作系统外部拖入的文件、文本、URL、图像或自定义载荷）。
    DataDrag {
        /// 发起拖拽的源窗口；系统外部拖入时为 `None`。
        source_window: Option<WindowId>,
        /// 是否源自进程外部（例如操作系统文件管理器）。
        is_external: bool,
    },
    /// 工作区标签页拖拽（标签重排、分屏停靠、跨窗迁移或按住修饰键复制）。
    TabDrag {
        /// 发起拖拽的源窗口。
        source_window: WindowId,
        /// 被拖拽的标签槽位标识。
        slot_id: SlotId,
        /// 是否处于复制模式（例如按住 `Ctrl` 克隆标签）。
        duplicate: bool,
    },
    /// 顶层窗口外壳拖拽（移动窗口或停靠并入其他工作区窗口）。
    WindowDrag {
        /// 被拖拽的源窗口。
        source_window: WindowId,
        /// 是否允许该窗口停靠合并到其他窗口。
        dockable: bool,
    },
    /// 分屏分隔条拖拽（实时调整相邻窗格权重）。
    SplitResizeDrag {
        /// 所属窗口标识。
        window_id: WindowId,
        /// 分屏容器节点标识。
        split_id: NodeId,
        /// 被拖拽的分隔条索引。
        divider_index: usize,
    },
    /// 容器内二维橡皮筋框选会话（例如网格、瀑布流或数据表空白区拉框）。
    MarqueeSelect {
        /// 所属窗口标识。
        window_id: WindowId,
        /// 发起框选的区域或容器稳定标识。
        region_id: u64,
    },
    /// 正交可重排卡片/列表项拖拽会话（例如设置卡或自定义列表抓手拖拽排序）。
    ItemReorder {
        /// 所属窗口标识。
        window_id: WindowId,
        /// 所属可重排容器的稳定标识。
        list_id: u64,
        /// 被拖拽条目的稳定业务 ID（非列表索引）。
        item_id: u64,
    },
}

impl ActiveDragKind {
    /// 当前是否存在活跃拖拽会话。
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    /// 是否处于数据拖拽会话。
    #[must_use]
    pub const fn is_data_drag(self) -> bool {
        matches!(self, Self::DataDrag { .. })
    }

    /// 是否处于工作区结构拖拽会话（标签、窗口外壳或分屏分隔条）。
    #[must_use]
    pub const fn is_workspace_drag(self) -> bool {
        matches!(
            self,
            Self::TabDrag { .. } | Self::WindowDrag { .. } | Self::SplitResizeDrag { .. }
        )
    }

    /// 是否处于容器内二维橡皮筋框选会话。
    #[must_use]
    pub const fn is_marquee_select(self) -> bool {
        matches!(self, Self::MarqueeSelect { .. })
    }

    /// 是否处于可重排卡片/列表项拖拽会话。
    #[must_use]
    pub const fn is_item_reorder(self) -> bool {
        matches!(self, Self::ItemReorder { .. })
    }
}

/// 尝试开启新拖拽会话时发生的进程级互斥冲突。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragConflict {
    /// 当前已占据进程唯一槽位的活跃拖拽类别。
    pub active: ActiveDragKind,
    /// 本次试图抢占但被拒绝的拖拽类别。
    pub requested: ActiveDragKind,
}

impl fmt::Display for DragConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "drag session conflict: active={:?}, requested={:?}",
            self.active, self.requested
        )
    }
}

impl std::error::Error for DragConflict {}

/// 全进程唯一拖拽会话互斥仲裁器。
///
/// 同一时刻全进程严格仅允许存在一个非 [`ActiveDragKind::None`] 激活态：
/// - 工作区拖拽期间（`TabDrag` / `WindowDrag` / `SplitResizeDrag`）强制静默文件投放区；
/// - 数据拖拽期间（`DataDrag`）强制屏蔽工作区停靠预览与分屏合窗。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DragSessionArbitrator {
    active: ActiveDragKind,
    generation: u64,
}

impl DragSessionArbitrator {
    /// 创建处于空闲态的进程级仲裁器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active: ActiveDragKind::None,
            generation: 0,
        }
    }

    /// 返回当前激活的拖拽会话类别。
    #[must_use]
    pub const fn active(&self) -> ActiveDragKind {
        self.active
    }

    /// 当前是否存在活跃拖拽会话。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_active()
    }

    /// 返回会话代次计数（每次成功开启新会话递增）。
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// 尝试开启新的拖拽会话；若已有其他会话占据槽位则返回 [`DragConflict`]。
    pub fn try_begin(&mut self, kind: ActiveDragKind) -> Result<(), DragConflict> {
        if self.active.is_active() {
            return Err(DragConflict {
                active: self.active,
                requested: kind,
            });
        }
        if kind.is_active() {
            self.active = kind;
            self.generation = self.generation.saturating_add(1);
        }
        Ok(())
    }

    /// 结束与 `expected` 匹配的当前拖拽会话；若不匹配或当前空闲则返回 `false`。
    pub fn end(&mut self, expected: ActiveDragKind) -> bool {
        if expected.is_active() && self.active == expected {
            self.active = ActiveDragKind::None;
            true
        } else {
            false
        }
    }

    /// 开启容器内橡皮筋框选会话；若已有其他拖拽会话占据槽位则返回 [`DragConflict`]。
    pub fn begin_marquee_select(
        &mut self,
        window_id: WindowId,
        region_id: u64,
    ) -> Result<(), DragConflict> {
        self.try_begin(ActiveDragKind::MarqueeSelect {
            window_id,
            region_id,
        })
    }

    /// 正常结束与 `(window_id, region_id)` 匹配的框选会话；若不匹配或未激活则返回 `false`。
    pub fn finish_marquee_select(&mut self, window_id: WindowId, region_id: u64) -> bool {
        self.end(ActiveDragKind::MarqueeSelect {
            window_id,
            region_id,
        })
    }

    /// 取消当前活跃的框选会话（不影响其他拖拽类别），若实际释放了框选锁则返回 `true`。
    pub fn cancel_marquee_select(&mut self) -> bool {
        if self.active.is_marquee_select() {
            self.active = ActiveDragKind::None;
            true
        } else {
            false
        }
    }

    /// 开启可重排卡片/列表项拖拽会话；若已有其他拖拽会话占据槽位则返回 [`DragConflict`]。
    pub fn begin_item_reorder(
        &mut self,
        window_id: WindowId,
        list_id: u64,
        item_id: u64,
    ) -> Result<(), DragConflict> {
        self.try_begin(ActiveDragKind::ItemReorder {
            window_id,
            list_id,
            item_id,
        })
    }

    /// 正常结束与 `(window_id, list_id, item_id)` 匹配的可重排拖拽会话；若不匹配或未激活则返回 `false`。
    pub fn finish_item_reorder(&mut self, window_id: WindowId, list_id: u64, item_id: u64) -> bool {
        self.end(ActiveDragKind::ItemReorder {
            window_id,
            list_id,
            item_id,
        })
    }

    /// 取消当前活跃的可重排拖拽会话（不影响其他拖拽类别），若实际释放了锁则返回 `true`。
    pub fn cancel_item_reorder(&mut self) -> bool {
        if self.active.is_item_reorder() {
            self.active = ActiveDragKind::None;
            true
        } else {
            false
        }
    }

    /// 无条件强制取消当前拖拽会话（用于 `Esc`、窗口失焦或异常中断），返回先前的会话类别。
    pub fn force_cancel(&mut self) -> ActiveDragKind {
        let prev = self.active;
        self.active = ActiveDragKind::None;
        prev
    }

    /// 当前是否允许文件/数据投放区响应（仅 `None` 或 `DataDrag` 为真，工作区拖拽、框选与卡片重排期间强制静默）。
    #[must_use]
    pub const fn allows_file_drop_zone(&self) -> bool {
        matches!(
            self.active,
            ActiveDragKind::None | ActiveDragKind::DataDrag { .. }
        )
    }

    /// 当前是否允许工作区停靠与分屏预览（`DataDrag`、`MarqueeSelect` 与 `ItemReorder` 期间强制屏蔽）。
    #[must_use]
    pub const fn allows_workspace_docking(&self) -> bool {
        !matches!(
            self.active,
            ActiveDragKind::DataDrag { .. }
                | ActiveDragKind::MarqueeSelect { .. }
                | ActiveDragKind::ItemReorder { .. }
        )
    }

    /// 当前是否允许中键自动滚动（`MarqueeSelect` 与 `ItemReorder` 期间严格互斥禁止）。
    #[must_use]
    pub const fn allows_middle_auto_scroll(&self) -> bool {
        !matches!(
            self.active,
            ActiveDragKind::MarqueeSelect { .. } | ActiveDragKind::ItemReorder { .. }
        )
    }
}

// ============================================================================
// 2. 开放式多形态拖拽载荷
// ============================================================================

/// 图像拖拽载荷数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DragImageData {
    /// 图像像素宽度。
    pub width: u32,
    /// 图像像素高度。
    pub height: u32,
    /// 原始 RGBA8 像素或编码后的字节流（如 PNG/JPEG）。
    pub rgba_or_encoded_bytes: Vec<u8>,
    /// 图像载荷 MIME 类型（例如 `"image/rgba8"` 或 `"image/png"`）。
    pub mime: String,
}

/// 虚拟文件描述（用于延迟物化场景，如压缩包成员或远端对象）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualFileDesc {
    /// 虚拟文件名（含扩展名）。
    pub name: String,
    /// 可选预估字节大小提示。
    pub size_hint: Option<u64>,
    /// 可选 MIME 类型提示。
    pub mime: Option<String>,
}

/// 一等内置的五类标准拖拽载荷。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandardPayload {
    /// 本地文件系统路径列表。
    Files(Vec<PathBuf>),
    /// 纯文本内容。
    Text(String),
    /// URL 链接及可选标题。
    Url {
        /// 目标 URL 字符串。
        url: String,
        /// 可选链接标题。
        title: Option<String>,
    },
    /// 图像数据载荷。
    Image(DragImageData),
    /// 虚拟文件描述列表。
    VirtualFiles(Vec<VirtualFileDesc>),
}

impl StandardPayload {
    /// 返回该标准载荷对应的 [`DragTypeId`]。
    #[must_use]
    pub const fn type_id(&self) -> DragTypeId {
        match self {
            Self::Files(_) => DragTypeId::Files,
            Self::Text(_) => DragTypeId::Text,
            Self::Url { .. } => DragTypeId::Url,
            Self::Image(_) => DragTypeId::Image,
            Self::VirtualFiles(_) => DragTypeId::VirtualFiles,
        }
    }
}

/// 载荷类型唯一标识：区分五类标准类型、自定义命名空间与 Rust 编译期 [`TypeId`]。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DragTypeId {
    /// 内置标准类型：本地文件列表。
    Files,
    /// 内置标准类型：纯文本。
    Text,
    /// 内置标准类型：URL。
    Url,
    /// 内置标准类型：图像。
    Image,
    /// 内置标准类型：虚拟文件列表。
    VirtualFiles,
    /// 自定义字符串命名空间（例如 `"app.asset/material"`）。
    CustomNamespace(String),
    /// 基于 Rust `TypeId` 的强类型自定义载荷标识。
    CustomType(TypeId),
}

impl DragTypeId {
    /// 构造自定义命名空间类型标识。
    #[must_use]
    pub fn custom_namespace(namespace: impl Into<String>) -> Self {
        Self::CustomNamespace(namespace.into())
    }

    /// 构造指定 Rust 类型的强类型载荷标识。
    #[must_use]
    pub fn of<T: Any + Send + Sync + 'static>() -> Self {
        Self::CustomType(TypeId::of::<T>())
    }

    /// 判断是否属于五类一等标准载荷类型之一。
    #[must_use]
    pub const fn is_standard(&self) -> bool {
        matches!(
            self,
            Self::Files | Self::Text | Self::Url | Self::Image | Self::VirtualFiles
        )
    }
}

/// 开放式多形态拖拽载荷容器。
///
/// 单次拖拽会话可同时挂载多种 [`StandardPayload`] 与任意 `Custom<T: Any + Send + Sync + 'static>`，
/// 支持按键读取、标准类型降级/下采样提取，以及宿主对内置类型处理的拦截覆写。
#[derive(Clone, Default)]
pub struct DragPayload {
    standards: HashMap<DragTypeId, StandardPayload>,
    customs: HashMap<DragTypeId, Arc<dyn Any + Send + Sync>>,
    host_overrides: HashMap<DragTypeId, Arc<dyn Any + Send + Sync>>,
}

impl fmt::Debug for DragPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragPayload")
            .field("standard_types", &self.standards.keys().collect::<Vec<_>>())
            .field("custom_types", &self.customs.keys().collect::<Vec<_>>())
            .field(
                "host_overrides",
                &self.host_overrides.keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl DragPayload {
    /// 创建空的多形态载荷容器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 便捷构造仅含文件列表的标准载荷。
    #[must_use]
    pub fn from_files(paths: Vec<PathBuf>) -> Self {
        Self::new().with_standard(StandardPayload::Files(paths))
    }

    /// 便捷构造仅含纯文本的标准载荷。
    #[must_use]
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::new().with_standard(StandardPayload::Text(text.into()))
    }

    /// 便捷构造仅含 URL 的标准载荷。
    #[must_use]
    pub fn from_url(url: impl Into<String>, title: Option<String>) -> Self {
        Self::new().with_standard(StandardPayload::Url {
            url: url.into(),
            title,
        })
    }

    /// 链式挂载一项标准载荷（同类型后者覆盖前者）。
    #[must_use]
    pub fn with_standard(mut self, payload: StandardPayload) -> Self {
        self.insert_standard(payload);
        self
    }

    /// 原地挂载一项标准载荷（同类型后者覆盖前者）。
    pub fn insert_standard(&mut self, payload: StandardPayload) {
        let key = payload.type_id();
        self.standards.insert(key, payload);
    }

    /// 链式挂载一项按 Rust [`TypeId`] 索引的强类型自定义载荷。
    #[must_use]
    pub fn with_custom<T: Any + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.insert_custom(value);
        self
    }

    /// 原地挂载一项按 Rust [`TypeId`] 索引的强类型自定义载荷。
    pub fn insert_custom<T: Any + Send + Sync + 'static>(&mut self, value: T) {
        self.customs.insert(DragTypeId::of::<T>(), Arc::new(value));
    }

    /// 链式挂载一项按自定义命名空间索引的载荷。
    #[must_use]
    pub fn with_namespaced<T: Any + Send + Sync + 'static>(
        mut self,
        namespace: impl Into<String>,
        value: T,
    ) -> Self {
        self.insert_namespaced(namespace, value);
        self
    }

    /// 原地挂载一项按自定义命名空间索引的载荷。
    pub fn insert_namespaced<T: Any + Send + Sync + 'static>(
        &mut self,
        namespace: impl Into<String>,
        value: T,
    ) {
        self.customs
            .insert(DragTypeId::custom_namespace(namespace), Arc::new(value));
    }

    /// 允许宿主为指定内置或自定义类型注册拦截覆写数据，而不破坏底层原始载荷。
    pub fn set_host_override<T: Any + Send + Sync + 'static>(
        &mut self,
        target_type: DragTypeId,
        override_value: T,
    ) {
        self.host_overrides
            .insert(target_type, Arc::new(override_value));
    }

    /// 读取宿主针对指定类型注册的拦截覆写数据。
    #[must_use]
    pub fn get_host_override<T: Any + Send + Sync + 'static>(
        &self,
        target_type: &DragTypeId,
    ) -> Option<&T> {
        self.host_overrides
            .get(target_type)
            .and_then(|v| v.downcast_ref::<T>())
    }

    /// 判断宿主是否针对指定类型挂载了拦截覆写。
    #[must_use]
    pub fn has_host_override(&self, target_type: &DragTypeId) -> bool {
        self.host_overrides.contains_key(target_type)
    }

    /// 移除宿主针对指定类型的拦截覆写。
    pub fn clear_host_override(&mut self, target_type: &DragTypeId) -> bool {
        self.host_overrides.remove(target_type).is_some()
    }

    /// 判断容器中是否直接包含指定类型标识（含标准类型与自定义类型）。
    #[must_use]
    pub fn contains(&self, ty: &DragTypeId) -> bool {
        self.standards.contains_key(ty) || self.customs.contains_key(ty)
    }

    /// 容器是否未挂载任何载荷。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.standards.is_empty() && self.customs.is_empty()
    }

    /// 列出容器内全部已挂载的类型标识。
    #[must_use]
    pub fn type_ids(&self) -> Vec<DragTypeId> {
        let mut out = Vec::with_capacity(self.standards.len() + self.customs.len());
        out.extend(self.standards.keys().cloned());
        out.extend(self.customs.keys().cloned());
        out
    }

    /// 按键读取标准载荷。
    #[must_use]
    pub fn get_standard(&self, ty: &DragTypeId) -> Option<&StandardPayload> {
        self.standards.get(ty)
    }

    /// 按 Rust 类型读取强类型自定义载荷。
    #[must_use]
    pub fn get_custom<T: Any + Send + Sync + 'static>(&self) -> Option<&T> {
        self.customs
            .get(&DragTypeId::of::<T>())
            .and_then(|v| v.downcast_ref::<T>())
    }

    /// 按命名空间字符串读取自定义载荷并向下转型为 `T`。
    #[must_use]
    pub fn get_namespaced<T: Any + Send + Sync + 'static>(&self, namespace: &str) -> Option<&T> {
        self.customs
            .get(&DragTypeId::CustomNamespace(namespace.to_owned()))
            .and_then(|v| v.downcast_ref::<T>())
    }

    /// 读取标准本地文件列表。
    #[must_use]
    pub fn files(&self) -> Option<&[PathBuf]> {
        match self.standards.get(&DragTypeId::Files) {
            Some(StandardPayload::Files(paths)) => Some(paths.as_slice()),
            _ => None,
        }
    }

    /// 读取标准纯文本。
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self.standards.get(&DragTypeId::Text) {
            Some(StandardPayload::Text(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    /// 读取标准 URL 与可选标题。
    #[must_use]
    pub fn url(&self) -> Option<(&str, Option<&str>)> {
        match self.standards.get(&DragTypeId::Url) {
            Some(StandardPayload::Url { url, title }) => Some((url.as_str(), title.as_deref())),
            _ => None,
        }
    }

    /// 读取标准图像载荷。
    #[must_use]
    pub fn image(&self) -> Option<&DragImageData> {
        match self.standards.get(&DragTypeId::Image) {
            Some(StandardPayload::Image(img)) => Some(img),
            _ => None,
        }
    }

    /// 读取标准虚拟文件描述列表。
    #[must_use]
    pub fn virtual_files(&self) -> Option<&[VirtualFileDesc]> {
        match self.standards.get(&DragTypeId::VirtualFiles) {
            Some(StandardPayload::VirtualFiles(files)) => Some(files.as_slice()),
            _ => None,
        }
    }

    /// 下采样/降级提取纯文本：优先原生 `Text`，其次依次从 `Url`、`Files`、`VirtualFiles` 降级生成。
    #[must_use]
    pub fn extract_text_fallback(&self) -> Option<String> {
        if let Some(text) = self.text() {
            return Some(text.to_owned());
        }
        if let Some((url, _)) = self.url() {
            return Some(url.to_owned());
        }
        if let Some(files) = self.files().filter(|f| !f.is_empty()) {
            let joined = files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(joined);
        }
        if let Some(vfiles) = self.virtual_files().filter(|f| !f.is_empty()) {
            let joined = vfiles
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(joined);
        }
        None
    }

    /// 下采样/降级提取 URL：优先原生 `Url`，其次将首个 `Files` 转为 `file://` URI 或从合规 `Text` 中提取。
    #[must_use]
    pub fn extract_url_fallback(&self) -> Option<String> {
        if let Some((url, _)) = self.url() {
            return Some(url.to_owned());
        }
        if let Some(files) = self.files() {
            if let Some(first) = files.first() {
                let normalized = first.to_string_lossy().replace('\\', "/");
                if normalized.starts_with('/') {
                    return Some(format!("file://{normalized}"));
                }
                return Some(format!("file:///{normalized}"));
            }
        }
        if let Some(text) = self.text() {
            let trimmed = text.trim();
            if trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.starts_with("file://")
            {
                return Some(trimmed.to_owned());
            }
        }
        None
    }

    /// 提取指定标准类型；若未精确命中则尝试安全降级提取（支持降级至 `Text` 与 `Url`）。
    #[must_use]
    pub fn extract_standard_with_fallback(&self, desired: &DragTypeId) -> Option<StandardPayload> {
        if let Some(exact) = self.standards.get(desired) {
            return Some(exact.clone());
        }
        match desired {
            DragTypeId::Text => self.extract_text_fallback().map(StandardPayload::Text),
            DragTypeId::Url => self
                .extract_url_fallback()
                .map(|url| StandardPayload::Url { url, title: None }),
            _ => None,
        }
    }
}

// ============================================================================
// 3. 起拖消歧（DragSourceGate）
// ============================================================================

/// 指针按下时的交互表面类型（用于区分常规起拖与空白区框选）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DragStartSurface {
    /// 按在可拖拽条目上，越过阈值后进入 `Committed` 拖拽态。
    #[default]
    DraggableItem,
    /// 按在列表/画布空白背景区，越过阈值后进入 `MarqueeSelect` 框选态。
    EmptySpace,
}

/// [`DragSourceGate`] 的内部状态机阶段。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragGatePhase {
    /// 空闲态，未按下指针。
    Idle,
    /// 已按下但尚未越过起拖阈值（此时松手必须保留单击，绝不吞事件）。
    Pending {
        /// 指针按下起点坐标 `[x, y]`（dp）。
        origin: [f64; 2],
        /// 按下命中的表面类型。
        surface: DragStartSurface,
        /// 按下时的单调墙钟时间戳（毫秒）。
        pressed_at_ms: u64,
        /// 本次按下的连续点击次数（`>= 2` 时启用双击防抖门控）。
        click_count: u8,
    },
    /// 已越过阈值，正式提交为拖拽会话。
    Committed {
        /// 起拖原点坐标 `[x, y]`（dp）。
        origin: [f64; 2],
        /// 最新指针坐标 `[x, y]`（dp）。
        current: [f64; 2],
    },
    /// 空白区越过阈值，进入矩形框选模式而非数据拖拽。
    MarqueeSelect {
        /// 框选起点坐标 `[x, y]`（dp）。
        origin: [f64; 2],
        /// 框选当前终点坐标 `[x, y]`（dp）。
        current: [f64; 2],
    },
}

/// 指针移动后 [`DragSourceGate::on_pointer_move`] 产出的消歧结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragMoveOutcome {
    /// 门控空闲，无活跃手势。
    Inactive,
    /// 仍处于 `Pending` 延迟提交阶段（位移未越阈值或处于双击防抖窗口内）。
    StillPending,
    /// 刚刚从 `Pending` 越过阈值提交为正式拖拽。
    CommittedDrag {
        /// 起拖原点坐标。
        origin: [f64; 2],
        /// 当前指针坐标。
        current: [f64; 2],
    },
    /// 已处于正式拖拽阶段并继续移动。
    Dragging {
        /// 起拖原点坐标。
        origin: [f64; 2],
        /// 当前指针坐标。
        current: [f64; 2],
    },
    /// 空白区刚刚越过阈值，启动框选。
    StartedMarquee {
        /// 框选起点坐标。
        origin: [f64; 2],
        /// 框选当前终点坐标。
        current: [f64; 2],
    },
    /// 已处于框选阶段并继续更新选区。
    UpdatingMarquee {
        /// 框选起点坐标。
        origin: [f64; 2],
        /// 框选当前终点坐标。
        current: [f64; 2],
    },
}

/// 指针松手后 [`DragSourceGate::on_pointer_up`] 产出的结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragReleaseOutcome {
    /// 门控原本即为空闲态。
    None,
    /// 在 `Pending` 阶段松手：未越起拖阈值，必须保留单击语义，绝不吞单击。
    PreserveClick,
    /// 结束一次已提交的正式拖拽。
    FinishDrag {
        /// 起拖原点坐标。
        origin: [f64; 2],
        /// 松手坐标。
        release: [f64; 2],
    },
    /// 结束一次空白区矩形框选。
    FinishMarquee {
        /// 框选起点坐标。
        origin: [f64; 2],
        /// 框选松手坐标。
        release: [f64; 2],
    },
}

/// 起拖消歧门控：`Pending → Committed` 延迟提交、双击防抖与空白区框选消歧。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragSourceGate {
    threshold_dp: f64,
    double_click_guard_ms: u64,
    phase: DragGatePhase,
}

impl Default for DragSourceGate {
    fn default() -> Self {
        Self::new()
    }
}

impl DragSourceGate {
    /// 使用默认 `5.0dp` 位移阈值与 `280ms` 双击防抖窗口创建起拖门控。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            threshold_dp: DEFAULT_DRAG_START_THRESHOLD_DP,
            double_click_guard_ms: DEFAULT_DOUBLE_CLICK_GUARD_MS,
            phase: DragGatePhase::Idle,
        }
    }

    /// 使用自定义位移阈值（dp）与双击防抖时长（ms）创建起拖门控。
    #[must_use]
    pub fn with_config(threshold_dp: f64, double_click_guard_ms: u64) -> Self {
        let clamped_threshold = if threshold_dp.is_finite() && threshold_dp > 0.0 {
            threshold_dp
        } else {
            DEFAULT_DRAG_START_THRESHOLD_DP
        };
        Self {
            threshold_dp: clamped_threshold,
            double_click_guard_ms,
            phase: DragGatePhase::Idle,
        }
    }

    /// 返回当前位移阈值（dp）。
    #[must_use]
    pub const fn threshold_dp(&self) -> f64 {
        self.threshold_dp
    }

    /// 返回当前双击防抖窗口时长（ms）。
    #[must_use]
    pub const fn double_click_guard_ms(&self) -> u64 {
        self.double_click_guard_ms
    }

    /// 返回当前状态机阶段。
    #[must_use]
    pub const fn phase(&self) -> DragGatePhase {
        self.phase
    }

    /// 记录指针按下事件，进入 `Pending` 延迟提交阶段。
    pub fn on_pointer_down(
        &mut self,
        origin: [f64; 2],
        surface: DragStartSurface,
        now_ms: u64,
        click_count: u8,
    ) {
        self.phase = DragGatePhase::Pending {
            origin,
            surface,
            pressed_at_ms: now_ms,
            click_count: click_count.max(1),
        };
    }

    /// 处理指针移动并根据位移阈值、双击防抖与表面类型推进状态机。
    pub fn on_pointer_move(&mut self, pos: [f64; 2], now_ms: u64) -> DragMoveOutcome {
        match self.phase {
            DragGatePhase::Idle => DragMoveOutcome::Inactive,
            DragGatePhase::Pending {
                origin,
                surface,
                pressed_at_ms,
                click_count,
            } => {
                // 双击（及以上）按下后的防抖窗口内屏蔽微小抖动，防止吞掉双击。
                if click_count >= 2
                    && now_ms.saturating_sub(pressed_at_ms) < self.double_click_guard_ms
                {
                    return DragMoveOutcome::StillPending;
                }
                let dx = pos[0] - origin[0];
                let dy = pos[1] - origin[1];
                let distance = dx.hypot(dy);
                if distance < self.threshold_dp {
                    return DragMoveOutcome::StillPending;
                }
                match surface {
                    DragStartSurface::DraggableItem => {
                        self.phase = DragGatePhase::Committed {
                            origin,
                            current: pos,
                        };
                        DragMoveOutcome::CommittedDrag {
                            origin,
                            current: pos,
                        }
                    }
                    DragStartSurface::EmptySpace => {
                        self.phase = DragGatePhase::MarqueeSelect {
                            origin,
                            current: pos,
                        };
                        DragMoveOutcome::StartedMarquee {
                            origin,
                            current: pos,
                        }
                    }
                }
            }
            DragGatePhase::Committed { origin, .. } => {
                self.phase = DragGatePhase::Committed {
                    origin,
                    current: pos,
                };
                DragMoveOutcome::Dragging {
                    origin,
                    current: pos,
                }
            }
            DragGatePhase::MarqueeSelect { origin, .. } => {
                self.phase = DragGatePhase::MarqueeSelect {
                    origin,
                    current: pos,
                };
                DragMoveOutcome::UpdatingMarquee {
                    origin,
                    current: pos,
                }
            }
        }
    }

    /// 处理指针释放事件并复位为空闲态；`Pending` 阶段松手必定返回 [`DragReleaseOutcome::PreserveClick`]。
    pub fn on_pointer_up(&mut self, pos: [f64; 2]) -> DragReleaseOutcome {
        let prev = self.phase;
        self.phase = DragGatePhase::Idle;
        match prev {
            DragGatePhase::Idle => DragReleaseOutcome::None,
            DragGatePhase::Pending { .. } => DragReleaseOutcome::PreserveClick,
            DragGatePhase::Committed { origin, .. } => DragReleaseOutcome::FinishDrag {
                origin,
                release: pos,
            },
            DragGatePhase::MarqueeSelect { origin, .. } => DragReleaseOutcome::FinishMarquee {
                origin,
                release: pos,
            },
        }
    }

    /// 取消当前手势并复位为空闲态。
    pub fn cancel(&mut self) {
        self.phase = DragGatePhase::Idle;
    }
}

// ============================================================================
// 4. 修饰键矩阵与标准文件操作推导
// ============================================================================

/// 拖拽期间相关的键盘修饰键状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DragModifiers {
    /// 是否按下 `Ctrl` 键。
    pub ctrl: bool,
    /// 是否按下 `Shift` 键。
    pub shift: bool,
    /// 是否按下 `Alt` 键。
    pub alt: bool,
}

impl DragModifiers {
    /// 无任何修饰键按下。
    pub const NONE: Self = Self {
        ctrl: false,
        shift: false,
        alt: false,
    };
}

/// 拖拽投放生效的操作语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DropEffect {
    /// 禁止或无操作。
    #[default]
    None,
    /// 复制（不删除源数据）。
    Copy,
    /// 移动（从源位置迁移至目标位置）。
    Move,
    /// 创建链接/快捷方式。
    Link,
}

impl DropEffect {
    /// 返回英文标准动作标签，供反馈胶囊与无障碍文本使用。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Copy => "Copy",
            Self::Move => "Move",
            Self::Link => "Link",
        }
    }
}

/// 根据标准桌面文件修饰键矩阵与是否同卷推导文件投放语义。
///
/// 规则：
/// - `Alt`（或 `Ctrl+Shift`）：[`DropEffect::Link`]；
/// - `Ctrl`：[`DropEffect::Copy`]；
/// - `Shift`：[`DropEffect::Move`]；
/// - 无修饰键：同卷 [`DropEffect::Move`]、跨卷 [`DropEffect::Copy`]。
#[must_use]
pub const fn resolve_file_drop_effect(modifiers: DragModifiers, same_volume: bool) -> DropEffect {
    if modifiers.alt || (modifiers.ctrl && modifiers.shift) {
        DropEffect::Link
    } else if modifiers.ctrl {
        DropEffect::Copy
    } else if modifiers.shift || same_volume {
        DropEffect::Move
    } else {
        DropEffect::Copy
    }
}

// ============================================================================
// 5. 强类型投放目标协商（DropTarget / DropResponse）
// ============================================================================

/// 传入 [`DropTarget::negotiate`] 的实时投放上下文。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropContext {
    /// 指针在目标局部坐标系下的位置 `[x, y]`。
    pub pointer: [f32; 2],
    /// 当前按下的键盘修饰键。
    pub modifiers: DragModifiers,
    /// 源与目标是否位于同一存储卷。
    pub same_volume: bool,
    /// 本次拖拽是否来自进程外部。
    pub is_external: bool,
}

/// 投放目标的风险与安全分级（强制由每个 [`DropResponse::Accept`] 显式声明，驱动分级停留门控）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DropSafetyClass {
    /// 高危破坏性落点（如回收站 Trash、覆盖删除等）：首次 `500ms` / 连拖 `200ms`，永不因 `Copy` 降档。
    Destructive,
    /// 变更持久状态的落点（如目录/文件列表/面包屑/标签栏移动）：首次 `120ms` / 连拖 `80ms`；
    /// 当实际推导语义为 [`DropEffect::Copy`] 时自动按 [`Self::Reversible`] 降档。
    Mutating,
    /// 低风险可逆落点（如复制、查看器打开、画布置入、收藏夹固定等）：首次 `60ms` / 连拖 `40ms`。
    Reversible,
    /// 交互菜单落点（右键拖拽或 `Alt` 拖拽松手弹出确认菜单）：`0ms` 停留豁免。
    InteractiveMenu,
}

/// 根据目标声明的 [`DropSafetyClass`] 与最终推导的 [`DropEffect`] 计算实际生效的安全分级。
///
/// 规则：修饰键或跨卷推导为 [`DropEffect::Copy`] 时，将 [`DropSafetyClass::Mutating`] 自动降档为
/// [`DropSafetyClass::Reversible`]；[`DropSafetyClass::Destructive`] 永不降档。
#[must_use]
pub const fn resolve_effective_safety(
    declared: DropSafetyClass,
    effect: DropEffect,
) -> DropSafetyClass {
    match (declared, effect) {
        (DropSafetyClass::Mutating, DropEffect::Copy) => DropSafetyClass::Reversible,
        _ => declared,
    }
}

/// 投放目标协商响应（类型不匹配返回 [`DropResponse::Ignore`]，构成第二道防串台防线）。
#[derive(Debug, Clone, PartialEq)]
pub enum DropResponse {
    /// 目标不接受当前载荷类型，静默忽略并允许事件继续透传。
    Ignore,
    /// 目标识别了载荷类型，但因业务约束拒绝接收（如只读目录、禁止自拖入）。
    Reject {
        /// 拒绝原因英文说明（用于反馈胶囊展示）。
        reason: String,
    },
    /// 目标接受该载荷并声明生效语义、高亮区域与落点安全分级。
    Accept {
        /// 协商确定的操作语义。
        effect: DropEffect,
        /// 目标展示名称（英文）。
        target_label: String,
        /// 可选视觉高亮区域 `[x, y, width, height]`。
        highlight_rect: Option<[f32; 4]>,
        /// 落点风险与安全分级（必填，由 [`DragGuardSession`] 驱动目标切换防抖与分级停留门控）。
        safety: DropSafetyClass,
    },
}

/// 可接收强类型拖拽载荷的投放目标契约。
pub trait DropTarget {
    /// 声明本目标关心的载荷类型列表；若载荷中无任意匹配项，前置守卫直接返回 [`DropResponse::Ignore`]。
    fn accepted_types(&self) -> &[DragTypeId];

    /// 基于当前载荷与上下文执行投放协商。
    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse;
}

/// 带类型隔离前置守卫的投放协商入口。
///
/// 当 `payload` 不包含 `target.accepted_types()` 中任何类型时，直接短路返回 [`DropResponse::Ignore`]，
/// 确保无关控件绝不会误收跨类型拖拽载荷。
#[must_use]
pub fn negotiate_drop_target(
    target: &dyn DropTarget,
    payload: &DragPayload,
    ctx: &DropContext,
) -> DropResponse {
    let accepted = target.accepted_types();
    if accepted.is_empty() || !accepted.iter().any(|ty| payload.contains(ty)) {
        return DropResponse::Ignore;
    }
    target.negotiate(payload, ctx)
}

// ============================================================================
// 6. 防误移动门控（HoldGate）
// ============================================================================

/// 内部移动防误操作长按门控。
///
/// 行为约定：
/// - 内部移动首次持续按住 `500ms` 后武装；
/// - 成功完成一次移动后，在 `3500ms` 快速连拖窗口内再次发起内部移动仅需 `120ms` 即可武装；
/// - 复制操作与外部拖入通过 [`HoldGate::arm_immediately`] 即时武装；
/// - 全程使用单调墙钟时间戳（`now_ms: u64`）计算差值，防止 OS 模态拖拽循环阻塞帧时钟导致计时器冻结。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldGate {
    initial_hold_ms: u64,
    chain_window_ms: u64,
    chain_hold_ms: u64,
    hold_started_at_ms: Option<u64>,
    last_move_completed_at_ms: Option<u64>,
    armed_immediately: bool,
    required_hold_ms: u64,
}

impl Default for HoldGate {
    fn default() -> Self {
        Self::new()
    }
}

impl HoldGate {
    /// 使用默认参数（首次 `500ms` / 连拖窗口 `3500ms` / 连拖 `120ms`）创建门控。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            initial_hold_ms: DEFAULT_HOLD_GATE_INITIAL_MS,
            chain_window_ms: DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS,
            chain_hold_ms: DEFAULT_HOLD_GATE_CHAIN_MS,
            hold_started_at_ms: None,
            last_move_completed_at_ms: None,
            armed_immediately: false,
            required_hold_ms: DEFAULT_HOLD_GATE_INITIAL_MS,
        }
    }

    /// 使用自定义时长参数创建门控。
    #[must_use]
    pub const fn with_durations(
        initial_hold_ms: u64,
        chain_window_ms: u64,
        chain_hold_ms: u64,
    ) -> Self {
        Self {
            initial_hold_ms,
            chain_window_ms,
            chain_hold_ms,
            hold_started_at_ms: None,
            last_move_completed_at_ms: None,
            armed_immediately: false,
            required_hold_ms: initial_hold_ms,
        }
    }

    /// 在单调墙钟时刻 `now_ms` 启动一次内部移动长按门控。
    ///
    /// 若距离上次成功移动不超过 `chain_window_ms`（默认 `3500ms`），自动切换至 `chain_hold_ms`（默认 `120ms`）。
    pub fn begin_internal_move(&mut self, now_ms: u64) {
        let in_chain = self.in_fast_chain_window(now_ms);
        self.required_hold_ms = if in_chain {
            self.chain_hold_ms
        } else {
            self.initial_hold_ms
        };
        self.hold_started_at_ms = Some(now_ms);
        self.armed_immediately = false;
    }

    /// 复制模式与外部拖入调用：跳过长按等待，即时武装。
    pub fn arm_immediately(&mut self) {
        self.armed_immediately = true;
        self.required_hold_ms = 0;
        self.hold_started_at_ms = None;
    }

    /// 判断 `now_ms` 时刻是否处于上次成功移动后的快速连拖窗口内。
    #[must_use]
    pub const fn in_fast_chain_window(&self, now_ms: u64) -> bool {
        match self.last_move_completed_at_ms {
            Some(last) => now_ms.saturating_sub(last) <= self.chain_window_ms,
            None => false,
        }
    }

    /// 返回当前会话生效的门控所需时长（毫秒）。
    #[must_use]
    pub const fn required_duration_ms(&self) -> u64 {
        self.required_hold_ms
    }

    /// 判断在单调墙钟时刻 `now_ms` 门控是否已武装就绪。
    #[must_use]
    pub const fn is_armed(&self, now_ms: u64) -> bool {
        if self.armed_immediately {
            return true;
        }
        match self.hold_started_at_ms {
            Some(start) => now_ms.saturating_sub(start) >= self.required_hold_ms,
            None => false,
        }
    }

    /// 返回 `now_ms` 时刻的武装进度（`0.0..=1.0`），供反馈胶囊绘制进度条。
    #[must_use]
    pub fn progress(&self, now_ms: u64) -> f32 {
        if self.armed_immediately {
            return 1.0;
        }
        let Some(start) = self.hold_started_at_ms else {
            return 0.0;
        };
        if self.required_hold_ms == 0 {
            return 1.0;
        }
        let elapsed = now_ms.saturating_sub(start);
        (elapsed as f32 / self.required_hold_ms as f32).clamp(0.0, 1.0)
    }

    /// 记录一次内部移动成功完成，刷新 `3500ms` 快速连拖窗口并清空本次会话状态。
    pub fn record_move_completed(&mut self, now_ms: u64) {
        self.last_move_completed_at_ms = Some(now_ms);
        self.hold_started_at_ms = None;
        self.armed_immediately = false;
    }

    /// 重置当前拖拽会话的武装状态（保留连拖记忆窗口）。
    pub fn reset_session(&mut self) {
        self.hold_started_at_ms = None;
        self.armed_immediately = false;
    }

    /// 清空全部状态（含连拖历史时间戳）。
    pub fn reset_all(&mut self) {
        self.hold_started_at_ms = None;
        self.last_move_completed_at_ms = None;
        self.armed_immediately = false;
        self.required_hold_ms = self.initial_hold_ms;
    }
}

// ============================================================================
// 7. 数据拖拽悬停未激活 Tab 切页计时器
// ============================================================================

/// 正在被数据拖拽悬停的标签页目标标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabHoverTarget {
    /// 标签所在窗口标识。
    pub window_id: WindowId,
    /// 标签所属标签组节点标识。
    pub group_id: NodeId,
    /// 悬停命中的标签槽位标识。
    pub slot_id: SlotId,
}

/// 悬停未激活标签页满阈值后产出的切页事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabHoverActivated {
    /// 需切页的窗口标识。
    pub window_id: WindowId,
    /// 需切页的标签组节点标识。
    pub group_id: NodeId,
    /// 需激活的目标标签槽位标识。
    pub slot_id: SlotId,
}

/// 数据拖拽悬停未激活 Tab 切页计时器。
///
/// 仅当进程级仲裁器处于 [`ActiveDragKind::DataDrag`] 且光标停留在**未激活**标签页上时开始计时，
/// 悬停满 `delay_ms`（默认 `500ms`，可配置）后产出一次 [`TabHoverActivated`]；
/// 任何非 `DataDrag` 状态（如 `None`、`TabDrag`、`WindowDrag`、`SplitResizeDrag`）均强制静音并复位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabHoverActivateTimer {
    delay_ms: u64,
    hovered: Option<TabHoverTarget>,
    entered_at_ms: Option<u64>,
    fired: bool,
}

impl Default for TabHoverActivateTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl TabHoverActivateTimer {
    /// 使用默认 `500ms` 悬停延迟创建计时器。
    #[must_use]
    pub const fn new() -> Self {
        Self::with_delay_ms(DEFAULT_TAB_HOVER_ACTIVATE_MS)
    }

    /// 使用自定义悬停延迟（毫秒）创建计时器。
    #[must_use]
    pub const fn with_delay_ms(delay_ms: u64) -> Self {
        Self {
            delay_ms,
            hovered: None,
            entered_at_ms: None,
            fired: false,
        }
    }

    /// 返回当前配置的悬停触发延迟（毫秒）。
    #[must_use]
    pub const fn delay_ms(&self) -> u64 {
        self.delay_ms
    }

    /// 运行期更新悬停触发延迟（毫秒）。
    pub fn set_delay_ms(&mut self, delay_ms: u64) {
        self.delay_ms = delay_ms;
    }

    /// 返回当前正在计时的悬停标签目标。
    #[must_use]
    pub const fn current_target(&self) -> Option<TabHoverTarget> {
        self.hovered
    }

    /// 推进悬停计时器状态；仅在 `ActiveDragKind::DataDrag` 下对未激活标签计时，满阈产出一次切页事件。
    pub fn update(
        &mut self,
        active_drag: ActiveDragKind,
        target: Option<TabHoverTarget>,
        is_target_already_active: bool,
        now_ms: u64,
    ) -> Option<TabHoverActivated> {
        if !active_drag.is_data_drag() || is_target_already_active {
            self.reset();
            return None;
        }
        let Some(target) = target else {
            self.reset();
            return None;
        };
        if self.hovered != Some(target) {
            self.hovered = Some(target);
            self.entered_at_ms = Some(now_ms);
            self.fired = false;
            if self.delay_ms == 0 {
                self.fired = true;
                return Some(TabHoverActivated {
                    window_id: target.window_id,
                    group_id: target.group_id,
                    slot_id: target.slot_id,
                });
            }
            return None;
        }
        if !self.fired
            && self
                .entered_at_ms
                .is_some_and(|entered| now_ms.saturating_sub(entered) >= self.delay_ms)
        {
            self.fired = true;
            return Some(TabHoverActivated {
                window_id: target.window_id,
                group_id: target.group_id,
                slot_id: target.slot_id,
            });
        }
        None
    }

    /// 返回当前悬停计时进度（`0.0..=1.0`）。
    #[must_use]
    pub fn progress(&self, now_ms: u64) -> f32 {
        let Some(entered) = self.entered_at_ms else {
            return 0.0;
        };
        if self.fired || self.delay_ms == 0 {
            return 1.0;
        }
        let elapsed = now_ms.saturating_sub(entered);
        (elapsed as f32 / self.delay_ms as f32).clamp(0.0, 1.0)
    }

    /// 复位计时器状态。
    pub fn reset(&mut self) {
        self.hovered = None;
        self.entered_at_ms = None;
        self.fired = false;
    }
}

// ============================================================================
// 8. 慢拖自动成组纯逻辑状态机（25% / 50% / 25% + 400ms 防误触）
// ============================================================================

/// 标签栏主轴方向（水平标签栏沿 X 轴，垂直侧边标签栏沿 Y 轴镜像）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TabStripMainAxis {
    /// 水平标签栏（沿 X 轴划分 25% / 50% / 25%）。
    #[default]
    Horizontal,
    /// 垂直标签栏（沿 Y 轴镜像划分 25% / 50% / 25%）。
    Vertical,
}

/// 被悬停普通标签沿主轴划分的三段热区。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlowDragTabZone {
    /// 前置 `25%` 边缘区：插在目标标签之前（仅重排）。
    ReorderBefore,
    /// 中间 `50%` 成组热区：未分组互拖停留满 `400ms` 进入新建组预览态，未满则仅重排。
    GroupCenter,
    /// 后置 `25%` 边缘区：插在目标标签之后（仅重排）。
    ReorderAfter,
}

/// 慢拖状态机每帧输入的被悬停目标标签几何与归属快照。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SlowDragHoverTarget {
    /// 被悬停的目标标签槽位标识。
    pub slot_id: SlotId,
    /// 目标标签是否为固定标签（固定标签免疫成组，仅允许重排）。
    pub pinned: bool,
    /// 目标标签当前所属色彩组（若未分组则为 `None`）。
    pub color_group_id: Option<ColorGroupId>,
    /// 目标标签沿主轴的起点坐标（水平为 `x`，垂直为 `y`）。
    pub main_axis_start: f32,
    /// 目标标签沿主轴的尺寸（水平为 `width`，垂直为 `height`）。
    pub main_axis_extent: f32,
    /// 目标标签在所属标签组中的槽位索引。
    pub slot_index: usize,
}

/// 慢拖自动成组状态机的实时悬停意图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlowDragGroupIntent {
    /// 常规重排（快速掠过、两侧 25% 边缘区、未满 400ms、同组内拖拽或固定标签免疫）。
    Reorder {
        /// 建议插入的目标槽位索引。
        target_index: usize,
    },
    /// 成组或入组预览态（未分组互拖需满 `400ms`；拖入已有组免等待即时进入）。
    GroupPreview {
        /// 被悬停的目标标签槽位标识。
        target_slot_id: SlotId,
        /// 若目标标签已属于色彩组则为 `Some(id)`（松手入组），否则为 `None`（松手新建色彩组）。
        existing_color_group: Option<ColorGroupId>,
    },
    /// 已分组标签被拖至原色彩组外部（目标未分组），松手时将移出原色彩组。
    LeaveGroup {
        /// 被拖标签原先所属的色彩组标识。
        previous_color_group: ColorGroupId,
        /// 移出后建议插入的目标槽位索引。
        target_index: usize,
    },
}

/// 慢拖松手时的最终领域结算结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlowDragDropOutcome {
    /// 执行普通重排。
    Reorder {
        /// 被拖拽的标签槽位标识。
        dragged_slot_id: SlotId,
        /// 目标槽位索引。
        target_index: usize,
    },
    /// 用被拖标签与目标标签新建标签色彩组。
    FormNewColorGroup {
        /// 被拖拽的标签槽位标识。
        dragged_slot_id: SlotId,
        /// 被悬停的目标标签槽位标识。
        target_slot_id: SlotId,
    },
    /// 将被拖标签加入已有标签色彩组。
    JoinColorGroup {
        /// 被拖拽的标签槽位标识。
        dragged_slot_id: SlotId,
        /// 目标已有色彩组标识。
        color_group_id: ColorGroupId,
        /// 建议插入索引。
        target_index: usize,
    },
    /// 将被拖标签从原色彩组移出并重排至目标索引。
    LeaveColorGroup {
        /// 被拖拽的标签槽位标识。
        dragged_slot_id: SlotId,
        /// 原所属色彩组标识。
        previous_color_group: ColorGroupId,
        /// 移出后的目标槽位索引。
        target_index: usize,
    },
}

/// 标签慢拖自动成组纯逻辑状态机（零平台与零渲染依赖）。
///
/// 规则：
/// - 固定标签（无论被拖标签或目标标签为固定态）严格免疫成组，始终降级为重排；
/// - 同组内拖拽仅重排，不重复触发成组；
/// - 拖入已有组（未分组或他组标签拖到不同色彩组的目标）免除 `400ms` 等待，即时进入 [`SlowDragGroupIntent::GroupPreview`]；
/// - 已分组标签拖向未分组目标时免除等待，立即产出 [`SlowDragGroupIntent::LeaveGroup`]；
/// - 源与目标均为未分组且非固定时，沿标签栏主轴（水平 X 或垂直 Y 镜像）划分 `25% / 50% / 25%` 三段，
///   两侧 `25%` 边缘区仅触发重排，中间 `50%` 热区需连续停留满 `400ms`（可配置）才进入新建组预览态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlowDragGroupStateMachine {
    dragged_slot_id: SlotId,
    dragged_pinned: bool,
    dragged_color_group: Option<ColorGroupId>,
    axis: TabStripMainAxis,
    dwell_ms: u64,
    edge_ratio: f32,
    pending_target: Option<SlotId>,
    pending_since_ms: Option<u64>,
    last_target_index: usize,
    current_intent: Option<SlowDragGroupIntent>,
}

impl SlowDragGroupStateMachine {
    /// 为一次单标签拖拽会话创建慢拖自动成组状态机。
    #[must_use]
    pub const fn new(
        dragged_slot_id: SlotId,
        dragged_pinned: bool,
        dragged_color_group: Option<ColorGroupId>,
        axis: TabStripMainAxis,
    ) -> Self {
        Self {
            dragged_slot_id,
            dragged_pinned,
            dragged_color_group,
            axis,
            dwell_ms: DEFAULT_SLOW_DRAG_GROUP_DWELL_MS,
            edge_ratio: DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO,
            pending_target: None,
            pending_since_ms: None,
            last_target_index: 0,
            current_intent: None,
        }
    }

    /// 返回当前状态机绑定的被拖拽槽位标识。
    #[must_use]
    pub const fn dragged_slot_id(&self) -> SlotId {
        self.dragged_slot_id
    }

    /// 自定义慢拖成组停留防误触阈值（单位：毫秒）。
    #[must_use]
    pub const fn with_dwell_ms(mut self, dwell_ms: u64) -> Self {
        self.dwell_ms = dwell_ms;
        self
    }

    /// 自定义两侧重排边缘比例（自动钳制到 `0.0..=0.49`）。
    #[must_use]
    pub fn with_edge_ratio(mut self, edge_ratio: f32) -> Self {
        self.edge_ratio = if edge_ratio.is_finite() {
            edge_ratio.clamp(0.0, 0.49)
        } else {
            DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO
        };
        self
    }

    /// 按主轴坐标判定目标标签上的 `25% / 50% / 25%` 热区归属。
    #[must_use]
    pub fn classify_main_axis_zone(
        cursor_main: f32,
        tab_start: f32,
        tab_extent: f32,
        edge_ratio: f32,
    ) -> SlowDragTabZone {
        if !tab_extent.is_finite() || tab_extent <= 0.0 {
            return if cursor_main <= tab_start {
                SlowDragTabZone::ReorderBefore
            } else {
                SlowDragTabZone::ReorderAfter
            };
        }
        let ratio = if edge_ratio.is_finite() {
            edge_ratio.clamp(0.0, 0.49)
        } else {
            DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO
        };
        let normalized = (cursor_main - tab_start) / tab_extent;
        if normalized < ratio {
            SlowDragTabZone::ReorderBefore
        } else if normalized > 1.0 - ratio {
            SlowDragTabZone::ReorderAfter
        } else {
            SlowDragTabZone::GroupCenter
        }
    }

    /// 返回当前已仲裁出的悬停意图。
    #[must_use]
    pub const fn current_intent(&self) -> Option<SlowDragGroupIntent> {
        self.current_intent
    }

    /// 当前是否正处于成组或入组预览态。
    #[must_use]
    pub const fn is_group_preview_active(&self) -> bool {
        matches!(
            self.current_intent,
            Some(SlowDragGroupIntent::GroupPreview { .. })
        )
    }

    /// 返回当前距离成组停留阈值武装还剩余的毫秒数（未计时或已武装时返回 `None` / `Some(0)`）。
    #[must_use]
    pub fn remaining_dwell_ms(&self, now_ms: u64) -> Option<u64> {
        let start = self.pending_since_ms?;
        let elapsed = now_ms.saturating_sub(start);
        Some(self.dwell_ms.saturating_sub(elapsed))
    }

    /// 重置悬停计时与当前意图（如指针离开标签栏或拖拽取消时调用）。
    pub fn reset(&mut self) {
        self.pending_target = None;
        self.pending_since_ms = None;
        self.current_intent = None;
    }

    /// 根据当前指针坐标、被悬停目标标签快照与单调毫秒时间戳推进状态机。
    pub fn update(
        &mut self,
        cursor_x: f32,
        cursor_y: f32,
        hovered: Option<SlowDragHoverTarget>,
        now_ms: u64,
    ) -> Option<SlowDragGroupIntent> {
        let Some(target) = hovered else {
            self.reset();
            return None;
        };
        if target.slot_id == self.dragged_slot_id {
            self.reset();
            return None;
        }

        let cursor_main = match self.axis {
            TabStripMainAxis::Horizontal => cursor_x,
            TabStripMainAxis::Vertical => cursor_y,
        };
        let zone = Self::classify_main_axis_zone(
            cursor_main,
            target.main_axis_start,
            target.main_axis_extent,
            self.edge_ratio,
        );
        let reorder_index = match zone {
            SlowDragTabZone::ReorderBefore => target.slot_index,
            SlowDragTabZone::GroupCenter | SlowDragTabZone::ReorderAfter => {
                target.slot_index.saturating_add(1)
            }
        };
        self.last_target_index = reorder_index;

        // 固定标签（源或目标）严格免疫成组，始终仅执行普通重排。
        if self.dragged_pinned || target.pinned {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        // 与目标标签已在同一色彩组内：仅做组内重排，不重复触发成组。
        if self.dragged_color_group.is_some() && self.dragged_color_group == target.color_group_id {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        // 拖入已有色彩组（未分组或他组标签拖入不同组）：免除 400ms dwell，立即进入入组预览态。
        if let Some(existing_cg) = target.color_group_id {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::GroupPreview {
                target_slot_id: target.slot_id,
                existing_color_group: Some(existing_cg),
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        // 源已分组且目标未分组（color_group_id != Some(prev_cg)）：免除 dwell，立即产出脱离原组意图。
        if let Some(prev_cg) = self.dragged_color_group {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::LeaveGroup {
                previous_color_group: prev_cg,
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        // 源与目标均为未分组且非固定：维持主轴 25% / 50% / 25% 热区与 400ms dwell 防误触。
        if zone != SlowDragTabZone::GroupCenter {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        if self.pending_target != Some(target.slot_id) {
            self.pending_target = Some(target.slot_id);
            self.pending_since_ms = Some(now_ms);
        }

        let elapsed = now_ms.saturating_sub(self.pending_since_ms.unwrap_or(now_ms));
        let intent = if elapsed >= self.dwell_ms {
            SlowDragGroupIntent::GroupPreview {
                target_slot_id: target.slot_id,
                existing_color_group: None,
            }
        } else {
            SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            }
        };
        self.current_intent = Some(intent);
        self.current_intent
    }

    /// 在松手时刻将当前悬停意图结算为最终领域动作。
    #[must_use]
    pub const fn resolve_drop(&self) -> Option<SlowDragDropOutcome> {
        let Some(intent) = self.current_intent else {
            return None;
        };
        Some(match intent {
            SlowDragGroupIntent::Reorder { target_index } => SlowDragDropOutcome::Reorder {
                dragged_slot_id: self.dragged_slot_id,
                target_index,
            },
            SlowDragGroupIntent::LeaveGroup {
                previous_color_group,
                target_index,
            } => SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id: self.dragged_slot_id,
                previous_color_group,
                target_index,
            },
            SlowDragGroupIntent::GroupPreview {
                target_slot_id,
                existing_color_group: None,
            } => SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id: self.dragged_slot_id,
                target_slot_id,
            },
            SlowDragGroupIntent::GroupPreview {
                existing_color_group: Some(color_group_id),
                ..
            } => SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id: self.dragged_slot_id,
                color_group_id,
                target_index: self.last_target_index,
            },
        })
    }
}

// ============================================================================
// 9. 框架级单源全局拖拽状态与载荷摘要模型（ADR-0062 零磁盘 I/O）
// ============================================================================

/// 拖拽载荷中单个本地路径条目的分类（零磁盘 I/O 纯内存标记）。
///
/// 统一收敛 OS 外部异步探盘结果与应用内 0-ms 精确声明：
/// - 应用内发起数据拖拽时可直接声明 [`Self::Directory`] / [`Self::File`]；
/// - OS 外部拖入首帧 0-ms 标为 [`Self::Unknown`]，待后台限时 `symlink_metadata` 探测完成后原地回填。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragEntryKind {
    /// 本地目录（非符号链接）。
    Directory,
    /// 本地常规文件（非符号链接）。
    File,
    /// 符号链接（不穿透目标，避免网络盘或断链阻塞）。
    Symlink,
    /// 尚未完成探测、超时、超上限、权限不足或无法判定的未知项目。
    #[default]
    Unknown,
}

/// 从路径字符串中纯内存提取归一化小写、无前导点的扩展名（兼容 POSIX `/` 与 Windows `\`，零磁盘 I/O）。
#[must_use]
fn extract_normalized_extension(path: &std::path::Path) -> Option<String> {
    let raw_name = path.to_str()?.rsplit(['/', '\\']).next()?;
    let ext = std::path::Path::new(raw_name).extension()?.to_str()?;
    let trimmed = ext.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

/// 从路径字符串中纯内存提取末段展示名（兼容 POSIX `/` 与 Windows `\`，零磁盘 I/O）。
#[must_use]
fn extract_path_label(path: &std::path::Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let last = trimmed
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty())
        .unwrap_or(trimmed);
    if last.is_empty() {
        None
    } else {
        Some(last.to_owned())
    }
}

/// 归一化待匹配的扩展名字符串（去除首尾空白与前导点并转小写）。
#[must_use]
fn normalize_extension_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

/// 拖拽载荷中的单个本地路径条目元数据（零磁盘 I/O）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DragPathEntry {
    /// 原始本地路径。
    pub path: PathBuf,
    /// 条目类型（目录 / 常规文件 / 符号链接 / 未知）。
    pub kind: DragEntryKind,
    /// 归一化小写、无前导点的文件扩展名（例如 `"png"`、`"rs"`；目录或无扩展名时为 `None`）。
    pub extension: Option<String>,
}

impl DragPathEntry {
    /// 构造指定路径与类型的条目，并按纯字符串规则自动提取归一化扩展名（目录固定为 `None`）。
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, kind: DragEntryKind) -> Self {
        let path = path.into();
        let extension = if kind == DragEntryKind::Directory {
            None
        } else {
            extract_normalized_extension(&path)
        };
        Self {
            path,
            kind,
            extension,
        }
    }

    /// 便捷构造已知为常规文件的路径条目。
    #[must_use]
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DragEntryKind::File)
    }

    /// 便捷构造已知为目录的路径条目。
    #[must_use]
    pub fn directory(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DragEntryKind::Directory)
    }

    /// 便捷构造尚未探测类型的路径条目（`DragEntryKind::Unknown`）。
    #[must_use]
    pub fn unknown(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DragEntryKind::Unknown)
    }

    /// 判断当前条目扩展名是否命中给定扩展名白名单（白名单为空时放行）。
    #[must_use]
    pub fn matches_extension<S: AsRef<str>>(&self, accept_extensions: &[S]) -> bool {
        if accept_extensions.is_empty() {
            return true;
        }
        let Some(ext) = self.extension.as_deref() else {
            return false;
        };
        accept_extensions.iter().any(|candidate| {
            normalize_extension_token(candidate.as_ref()).is_some_and(|norm| norm == ext)
        })
    }
}

/// 下游投放目标针对当前全局拖拽载荷的纯逻辑兼容性判定结果。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DropAcceptance {
    /// 载荷与目标约束完全兼容，可立即亮起阶段 1 引导并接受投放。
    Compatible,
    /// OS 外部异步探盘尚未完成，暂按乐观兼容处理（阶段 1 亮起引导，探测完成后再最终裁决）。
    Optimistic,
    /// 载荷已知与目标不兼容，附带可读拒绝原因（阶段 1 保持静默，悬停时再显式展示）。
    Incompatible(String),
}

impl DropAcceptance {
    /// 是否明确兼容。
    #[must_use]
    pub const fn is_compatible(&self) -> bool {
        matches!(self, Self::Compatible)
    }

    /// 是否处于异步探测未完成前的乐观兼容态。
    #[must_use]
    pub const fn is_optimistic(&self) -> bool {
        matches!(self, Self::Optimistic)
    }

    /// 是否允许在阶段 1 亮起主动投放引导（`Compatible` 或 `Optimistic`）。
    #[must_use]
    pub const fn allows_standby(&self) -> bool {
        matches!(self, Self::Compatible | Self::Optimistic)
    }

    /// 是否已知不兼容。
    #[must_use]
    pub const fn is_incompatible(&self) -> bool {
        matches!(self, Self::Incompatible(_))
    }

    /// 返回不兼容时的拒绝原因（兼容或乐观兼容时返回 `None`）。
    #[must_use]
    pub fn incompatible_reason(&self) -> Option<&str> {
        match self {
            Self::Incompatible(reason) => Some(reason.as_str()),
            Self::Compatible | Self::Optimistic => None,
        }
    }
}

/// 当前活跃数据拖拽的结构化只读载荷摘要（纯内存、零磁盘 I/O）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DragPayloadSummary {
    /// 拖拽载荷条目总数（含文件、虚拟文件或其他载荷的聚合计数）。
    pub total_count: usize,
    /// 本地路径条目列表（含路径、条目类型与归一化扩展名）。
    pub files: Vec<DragPathEntry>,
    /// 仅当 OS 外部后台探盘尚未完成时为 `true`。
    pub probe_pending: bool,
    /// 是否处于 Windows 管理员提权降级悬停态（`WM_DROPFILES` 阶段不可读载荷细节）。
    pub elevated_mode: bool,
    /// 是否包含纯文本载荷。
    pub has_text: bool,
    /// 是否包含 URL 载荷。
    pub has_url: bool,
    /// 是否包含图像载荷。
    pub has_image: bool,
    /// 是否包含虚拟文件载荷。
    pub has_virtual_files: bool,
    /// 载荷携带的 MIME 类型列表。
    pub mime_types: Vec<String>,
    /// 载荷携带的自定义字符串命名空间列表。
    pub custom_namespaces: Vec<String>,
    /// 载荷携带的 Rust 强类型自定义载荷 [`TypeId`] 列表。
    pub custom_type_ids: Vec<TypeId>,
    /// 面向展示的主标签（如首项文件名/目录名或业务自定义标题）。
    pub primary_label: Option<String>,
}

impl DragPayloadSummary {
    /// 创建空的只读载荷摘要。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 从已知路径条目列表构造摘要（零磁盘 I/O）。
    #[must_use]
    pub fn from_files(entries: impl IntoIterator<Item = DragPathEntry>) -> Self {
        let files: Vec<DragPathEntry> = entries.into_iter().collect();
        let total_count = files.len();
        let primary_label = files.first().and_then(|e| extract_path_label(&e.path));
        Self {
            total_count,
            files,
            primary_label,
            ..Self::default()
        }
    }

    /// 便捷构造单个已知目录的载荷摘要（零磁盘 I/O）。
    #[must_use]
    pub fn from_directory(path: impl Into<PathBuf>) -> Self {
        Self::from_files([DragPathEntry::directory(path)])
    }

    /// 从多形态 [`DragPayload`] 零 I/O 提取结构化只读载荷摘要。
    ///
    /// 由于 [`StandardPayload::Files`] 仅携带路径列表且框架禁止同步读盘，
    /// 提取出的文件条目默认标为 [`DragEntryKind::Unknown`]；若业务方已知条目类型，
    /// 推荐使用 [`Self::from_files`] 或 [`Self::from_directory`] 精确标注。
    #[must_use]
    pub fn from_drag_payload(payload: &DragPayload) -> Self {
        let mut summary = Self::new();
        if let Some(paths) = payload.files() {
            summary.files = paths
                .iter()
                .map(|p| DragPathEntry::unknown(p.clone()))
                .collect();
            summary.total_count = summary.files.len();
            summary.primary_label = summary
                .files
                .first()
                .and_then(|entry| extract_path_label(&entry.path));
        }
        if let Some(text) = payload.text() {
            summary.has_text = true;
            if summary.primary_label.is_none() {
                let first_line = text.lines().next().unwrap_or(text).trim();
                if !first_line.is_empty() {
                    summary.primary_label = Some(first_line.to_owned());
                }
            }
        }
        if let Some((url, title)) = payload.url() {
            summary.has_url = true;
            if summary.primary_label.is_none() {
                let label = title.filter(|t| !t.trim().is_empty()).unwrap_or(url);
                if !label.trim().is_empty() {
                    summary.primary_label = Some(label.trim().to_owned());
                }
            }
        }
        if let Some(img) = payload.image() {
            summary.has_image = true;
            if !img.mime.trim().is_empty() {
                summary.mime_types.push(img.mime.clone());
            }
        }
        if let Some(vfs) = payload.virtual_files() {
            summary.has_virtual_files = !vfs.is_empty();
            if summary.total_count == 0 {
                summary.total_count = vfs.len();
            }
            if summary.primary_label.is_none() {
                summary.primary_label = vfs.first().map(|vf| vf.name.clone());
            }
            for vf in vfs {
                if let Some(mime) = vf.mime.as_deref().map(str::trim).filter(|m| !m.is_empty())
                    && !summary
                        .mime_types
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(mime))
                {
                    summary.mime_types.push(mime.to_owned());
                }
            }
        }
        for ty in payload.type_ids() {
            match ty {
                DragTypeId::CustomNamespace(ns) => {
                    if !summary
                        .custom_namespaces
                        .iter()
                        .any(|existing| existing == &ns)
                    {
                        summary.custom_namespaces.push(ns);
                    }
                }
                DragTypeId::CustomType(tid) => {
                    if !summary.custom_type_ids.contains(&tid) {
                        summary.custom_type_ids.push(tid);
                    }
                }
                DragTypeId::Files
                | DragTypeId::Text
                | DragTypeId::Url
                | DragTypeId::Image
                | DragTypeId::VirtualFiles => {}
            }
        }
        if summary.total_count == 0
            && (summary.has_text
                || summary.has_url
                || summary.has_image
                || summary.has_virtual_files
                || !summary.custom_namespaces.is_empty()
                || !summary.custom_type_ids.is_empty())
        {
            summary.total_count = 1;
        }
        summary
    }

    /// 链式设置主展示标签。
    #[must_use]
    pub fn with_primary_label(mut self, label: impl Into<String>) -> Self {
        self.primary_label = Some(label.into());
        self
    }

    /// 链式追加自定义字符串命名空间标签（自动去重）。
    #[must_use]
    pub fn with_custom_namespace(mut self, namespace: impl Into<String>) -> Self {
        let ns = namespace.into();
        if !self
            .custom_namespaces
            .iter()
            .any(|existing| existing == &ns)
        {
            self.custom_namespaces.push(ns);
        }
        if self.total_count == 0 {
            self.total_count = 1;
        }
        self
    }

    /// 链式追加强类型自定义载荷 [`TypeId`]（自动去重）。
    #[must_use]
    pub fn with_custom_type<T: Any + Send + Sync + 'static>(mut self) -> Self {
        let tid = TypeId::of::<T>();
        if !self.custom_type_ids.contains(&tid) {
            self.custom_type_ids.push(tid);
        }
        if self.total_count == 0 {
            self.total_count = 1;
        }
        self
    }

    /// 链式追加 MIME 类型标签（ASCII 大小写不敏感去重）。
    #[must_use]
    pub fn with_mime_type(mut self, mime: impl Into<String>) -> Self {
        let mime = mime.into();
        if !mime.trim().is_empty()
            && !self
                .mime_types
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&mime))
        {
            self.mime_types.push(mime);
        }
        self
    }

    /// 链式设置后台异步探盘挂起标志。
    #[must_use]
    pub const fn with_probe_pending(mut self, pending: bool) -> Self {
        self.probe_pending = pending;
        self
    }

    /// 链式设置提权降级悬停标志。
    #[must_use]
    pub const fn with_elevated_mode(mut self, elevated: bool) -> Self {
        self.elevated_mode = elevated;
        self
    }

    /// 当前载荷摘要是否为空（不包含任何路径、标准载荷或自定义类型）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total_count == 0
            && self.files.is_empty()
            && !self.has_text
            && !self.has_url
            && !self.has_image
            && !self.has_virtual_files
            && self.custom_namespaces.is_empty()
            && self.custom_type_ids.is_empty()
    }

    /// 是否包含本地路径条目。
    #[must_use]
    pub fn has_files(&self) -> bool {
        !self.files.is_empty()
    }

    /// 若恰好携带单个本地路径条目则返回其引用，否则返回 `None`。
    #[must_use]
    pub fn single_file(&self) -> Option<&DragPathEntry> {
        if self.files.len() == 1 && self.total_count <= 1 {
            self.files.first()
        } else {
            None
        }
    }

    /// 是否包含指定的自定义命名空间标识。
    #[must_use]
    pub fn has_custom_namespace(&self, namespace: &str) -> bool {
        self.custom_namespaces
            .iter()
            .any(|existing| existing == namespace)
    }

    /// 是否包含指定 Rust 类型的自定义载荷 [`TypeId`]。
    #[must_use]
    pub fn has_custom_type<T: Any + Send + Sync + 'static>(&self) -> bool {
        let tid = TypeId::of::<T>();
        self.custom_type_ids.contains(&tid)
    }

    /// 是否包含指定 MIME 类型（ASCII 大小写不敏感）。
    #[must_use]
    pub fn has_mime_type(&self, mime: &str) -> bool {
        self.mime_types
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(mime))
    }

    /// 判断摘要中的所有本地路径条目是否均命中给定扩展名白名单。
    ///
    /// - 无本地路径时返回 `false`；
    /// - 存在本地路径且白名单为空时返回 `true`；
    /// - 存在本地路径且白名单非空时要求全部条目的归一化扩展名均命中白名单。
    #[must_use]
    pub fn matches_extension<S: AsRef<str>>(&self, accept_extensions: &[S]) -> bool {
        if self.files.is_empty() {
            return false;
        }
        if accept_extensions.is_empty() {
            return true;
        }
        self.files
            .iter()
            .all(|entry| entry.matches_extension(accept_extensions))
    }
}

/// 框架级单一事实源的全局拖拽只读状态快照（纯内存、零磁盘 I/O）。
///
/// 统一汇流 OS 外部拖入（含后台异步探盘回填）与进程内数据拖拽（以及工作区/框选/重排互斥态），
/// 每次任意状态变更均单调递增 [`Self::generation`] 以驱动 `MemoContextStamp` 失效与首帧重绘。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlobalDragState {
    /// 当前活跃的进程级拖拽会话类别。
    pub kind: ActiveDragKind,
    /// 单调递增的全局拖拽状态世代号。
    pub generation: u64,
    /// 数据拖拽期间的结构化只读载荷摘要（非 `DataDrag` 时为 `None`）。
    pub payload: Option<DragPayloadSummary>,
    /// 当前光标在窗口逻辑坐标系中的位置（若可用）。
    pub cursor: Option<[f32; 2]>,
    /// 当前协商或激活的投放效果。
    pub effect: DropEffect,
    /// 窗口级防误触拖拽守卫的当前生命周期阶段。
    pub guard_phase: DragGuardPhase,
    /// 当前光标命中的最顶层投放目标根键（若有）。
    pub hovered_target: Option<u64>,
}

impl GlobalDragState {
    /// 创建处于空闲态的全局拖拽状态快照。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kind: ActiveDragKind::None,
            generation: 0,
            payload: None,
            cursor: None,
            effect: DropEffect::None,
            guard_phase: DragGuardPhase::Idle,
            hovered_target: None,
        }
    }

    /// 当前是否存在任意活跃拖拽会话。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.kind.is_active()
    }

    /// 当前是否处于数据拖拽会话（含进程内数据拖拽与 OS 外部拖入）。
    #[must_use]
    pub const fn is_data_drag(&self) -> bool {
        self.kind.is_data_drag()
    }

    /// 当前是否处于 OS 外部拖入会话。
    #[must_use]
    pub const fn is_external_drag(&self) -> bool {
        matches!(
            self.kind,
            ActiveDragKind::DataDrag {
                is_external: true,
                ..
            }
        )
    }

    /// 当前是否处于进程内数据拖拽会话。
    #[must_use]
    pub const fn is_in_app_data_drag(&self) -> bool {
        matches!(
            self.kind,
            ActiveDragKind::DataDrag {
                is_external: false,
                ..
            }
        )
    }

    /// 当前是否处于工作区结构拖拽会话（`TabDrag` / `WindowDrag` / `SplitResizeDrag`）。
    #[must_use]
    pub const fn is_workspace_drag(&self) -> bool {
        self.kind.is_workspace_drag()
    }

    /// 返回当前活跃的拖拽会话类别。
    #[must_use]
    pub const fn active_kind(&self) -> ActiveDragKind {
        self.kind
    }

    /// 返回当前全局拖拽状态单调递增世代号。
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// 只读访问当前数据拖拽载荷摘要（非 `DataDrag` 时为 `None`）。
    #[must_use]
    pub const fn payload(&self) -> Option<&DragPayloadSummary> {
        self.payload.as_ref()
    }

    /// 返回当前光标在窗口逻辑坐标系中的位置。
    #[must_use]
    pub const fn cursor(&self) -> Option<[f32; 2]> {
        self.cursor
    }

    /// 返回当前协商或激活的投放效果。
    #[must_use]
    pub const fn effect(&self) -> DropEffect {
        self.effect
    }

    /// 返回窗口级防误触守卫的当前生命周期阶段。
    #[must_use]
    pub const fn guard_phase(&self) -> DragGuardPhase {
        self.guard_phase
    }

    /// 返回当前光标命中的最顶层投放目标根键。
    #[must_use]
    pub const fn hovered_target(&self) -> Option<u64> {
        self.hovered_target
    }

    /// 当前是否允许数据投放区亮起主动引导态（仅 `DataDrag` 允许，其余拖拽类别强制静默）。
    #[must_use]
    pub const fn allows_data_drop_guidance(&self) -> bool {
        self.is_data_drag()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CustomAssetToken {
        asset_id: u64,
        tag: String,
    }

    struct FileFolderTarget {
        accepted: Vec<DragTypeId>,
        read_only: bool,
        label: String,
    }

    impl DropTarget for FileFolderTarget {
        fn accepted_types(&self) -> &[DragTypeId] {
            &self.accepted
        }

        fn negotiate(&self, _payload: &DragPayload, ctx: &DropContext) -> DropResponse {
            if self.read_only {
                return DropResponse::Reject {
                    reason: "Target folder is read-only".to_owned(),
                };
            }
            let effect = resolve_file_drop_effect(ctx.modifiers, ctx.same_volume);
            DropResponse::Accept {
                effect,
                target_label: self.label.clone(),
                highlight_rect: Some([10.0, 20.0, 200.0, 120.0]),
                safety: if effect == DropEffect::Copy {
                    DropSafetyClass::Reversible
                } else {
                    DropSafetyClass::Mutating
                },
            }
        }
    }

    #[test]
    fn arbitrator_enforces_process_wide_mutex_and_channel_isolation() {
        let mut arb = DragSessionArbitrator::new();
        assert_eq!(arb.active(), ActiveDragKind::None);
        assert!(arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());

        let tab_drag = ActiveDragKind::TabDrag {
            source_window: WindowId::new(1),
            slot_id: SlotId::new(42),
            duplicate: false,
        };
        assert_eq!(arb.try_begin(tab_drag), Ok(()));
        assert_eq!(arb.generation(), 1);
        // 工作区拖拽期间强制静默文件投放区，仍允许工作区停靠。
        assert!(!arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());

        // 另一拖拽类别试图抢占必须返回冲突错误。
        let data_drag = ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        let err = arb.try_begin(data_drag).expect_err("must reject conflict");
        assert_eq!(err.active, tab_drag);
        assert_eq!(err.requested, data_drag);

        // 非持有方不能结束当前会话。
        assert!(!arb.end(data_drag));
        assert_eq!(arb.active(), tab_drag);

        // 持有方正常结束后，允许数据拖拽接管并屏蔽工作区停靠。
        assert!(arb.end(tab_drag));
        assert_eq!(arb.try_begin(data_drag), Ok(()));
        assert_eq!(arb.generation(), 2);
        assert!(arb.allows_file_drop_zone());
        assert!(!arb.allows_workspace_docking());

        // 强制取消应立刻复位并释放槽位。
        assert_eq!(arb.force_cancel(), data_drag);
        assert_eq!(arb.active(), ActiveDragKind::None);

        // 分屏调整与整窗拖拽同样静默文件投放区。
        let split_drag = ActiveDragKind::SplitResizeDrag {
            window_id: WindowId::new(1),
            split_id: NodeId::new(7),
            divider_index: 0,
        };
        assert_eq!(arb.try_begin(split_drag), Ok(()));
        assert!(!arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.end(split_drag));

        let win_drag = ActiveDragKind::WindowDrag {
            source_window: WindowId::new(2),
            dockable: true,
        };
        assert_eq!(arb.try_begin(win_drag), Ok(()));
        assert!(!arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.allows_middle_auto_scroll());
    }

    #[test]
    fn arbitrator_marquee_select_blocks_drop_zone_docking_and_middle_autoscroll() {
        let mut arb = DragSessionArbitrator::new();
        assert!(arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.allows_middle_auto_scroll());

        assert!(arb.begin_marquee_select(WindowId::new(1), 42).is_ok());
        assert_eq!(
            arb.active(),
            ActiveDragKind::MarqueeSelect {
                window_id: WindowId::new(1),
                region_id: 42,
            }
        );
        assert!(arb.active().is_marquee_select());
        assert!(!arb.allows_file_drop_zone());
        assert!(!arb.allows_workspace_docking());
        assert!(!arb.allows_middle_auto_scroll());

        let conflict = arb
            .try_begin(ActiveDragKind::DataDrag {
                source_window: None,
                is_external: true,
            })
            .unwrap_err();
        assert!(conflict.active.is_marquee_select());

        assert!(!arb.finish_marquee_select(WindowId::new(1), 99));
        assert!(arb.finish_marquee_select(WindowId::new(1), 42));
        assert_eq!(arb.active(), ActiveDragKind::None);
        assert!(arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.allows_middle_auto_scroll());

        assert!(arb.begin_marquee_select(WindowId::new(2), 7).is_ok());
        assert!(arb.cancel_marquee_select());
        assert_eq!(arb.active(), ActiveDragKind::None);
        assert!(!arb.cancel_marquee_select());
    }

    #[test]
    fn polymorphic_payload_supports_mixed_types_fallbacks_and_host_overrides() {
        let mut payload = DragPayload::new()
            .with_standard(StandardPayload::Files(vec![
                PathBuf::from("/tmp/alpha.png"),
                PathBuf::from("/tmp/beta.png"),
            ]))
            .with_standard(StandardPayload::Image(DragImageData {
                width: 2,
                height: 2,
                rgba_or_encoded_bytes: vec![255; 16],
                mime: "image/rgba8".to_owned(),
            }))
            .with_standard(StandardPayload::VirtualFiles(vec![VirtualFileDesc {
                name: "archive_entry.txt".to_owned(),
                size_hint: Some(1024),
                mime: Some("text/plain".to_owned()),
            }]))
            .with_custom(CustomAssetToken {
                asset_id: 99,
                tag: "hero".to_owned(),
            })
            .with_namespaced("app.material/slot", 7_u32);

        assert!(payload.contains(&DragTypeId::Files));
        assert!(payload.contains(&DragTypeId::Image));
        assert!(payload.contains(&DragTypeId::VirtualFiles));
        assert!(payload.contains(&DragTypeId::of::<CustomAssetToken>()));
        assert!(payload.contains(&DragTypeId::custom_namespace("app.material/slot")));
        assert!(!payload.contains(&DragTypeId::Text));

        assert_eq!(payload.files().map(<[PathBuf]>::len), Some(2));
        assert_eq!(payload.image().map(|i| (i.width, i.height)), Some((2, 2)));
        assert_eq!(
            payload.get_custom::<CustomAssetToken>(),
            Some(&CustomAssetToken {
                asset_id: 99,
                tag: "hero".to_owned(),
            })
        );
        assert_eq!(
            payload.get_namespaced::<u32>("app.material/slot"),
            Some(&7_u32)
        );

        // 下采样降级提取：无原生 Text/Url 时可从 Files 降级生成。
        assert_eq!(
            payload.extract_text_fallback().as_deref(),
            Some("/tmp/alpha.png\n/tmp/beta.png")
        );
        assert_eq!(
            payload.extract_url_fallback().as_deref(),
            Some("file:///tmp/alpha.png")
        );
        assert_eq!(
            payload.extract_standard_with_fallback(&DragTypeId::Text),
            Some(StandardPayload::Text(
                "/tmp/alpha.png\n/tmp/beta.png".to_owned()
            ))
        );

        // 挂载原生 Url 后优先返回原生值。
        payload.insert_standard(StandardPayload::Url {
            url: "https://example.com/item".to_owned(),
            title: Some("Example Item".to_owned()),
        });
        assert_eq!(
            payload.extract_url_fallback().as_deref(),
            Some("https://example.com/item")
        );
        assert_eq!(
            payload.extract_text_fallback().as_deref(),
            Some("https://example.com/item")
        );

        // 宿主拦截覆写内置类型处理，但不破坏原始 Files 载荷。
        payload.set_host_override(DragTypeId::Files, "custom-host-file-handler".to_owned());
        assert!(payload.has_host_override(&DragTypeId::Files));
        assert_eq!(
            payload
                .get_host_override::<String>(&DragTypeId::Files)
                .map(String::as_str),
            Some("custom-host-file-handler")
        );
        assert_eq!(payload.files().map(<[PathBuf]>::len), Some(2));
    }

    #[test]
    fn drag_source_gate_preserves_click_guards_double_click_and_separates_marquee() {
        let mut gate = DragSourceGate::new();
        assert_eq!(gate.threshold_dp(), 5.0);

        // 1. 未越 5.0dp 阈值松手：必须返回 PreserveClick，绝不吞单击。
        gate.on_pointer_down([100.0, 100.0], DragStartSurface::DraggableItem, 1000, 1);
        assert_eq!(
            gate.on_pointer_move([103.0, 103.0], 1016),
            DragMoveOutcome::StillPending
        );
        assert_eq!(
            gate.on_pointer_up([103.0, 103.0]),
            DragReleaseOutcome::PreserveClick
        );
        assert_eq!(gate.phase(), DragGatePhase::Idle);

        // 2. 越过 5.0dp 阈值：延迟提交进入 Committed。
        gate.on_pointer_down([100.0, 100.0], DragStartSurface::DraggableItem, 2000, 1);
        assert_eq!(
            gate.on_pointer_move([105.0, 100.0], 2016),
            DragMoveOutcome::CommittedDrag {
                origin: [100.0, 100.0],
                current: [105.0, 100.0],
            }
        );
        assert_eq!(
            gate.on_pointer_move([120.0, 110.0], 2032),
            DragMoveOutcome::Dragging {
                origin: [100.0, 100.0],
                current: [120.0, 110.0],
            }
        );
        assert_eq!(
            gate.on_pointer_up([120.0, 110.0]),
            DragReleaseOutcome::FinishDrag {
                origin: [100.0, 100.0],
                release: [120.0, 110.0],
            }
        );

        // 3. 双击防抖窗口内，即使位移超过 5dp 也不误触发拖拽；过窗后正常提交。
        gate.on_pointer_down([50.0, 50.0], DragStartSurface::DraggableItem, 3000, 2);
        assert_eq!(
            gate.on_pointer_move([60.0, 50.0], 3100),
            DragMoveOutcome::StillPending
        );
        assert_eq!(
            gate.on_pointer_move([60.0, 50.0], 3300),
            DragMoveOutcome::CommittedDrag {
                origin: [50.0, 50.0],
                current: [60.0, 50.0],
            }
        );
        gate.cancel();

        // 4. 空白区越阈值进入 MarqueeSelect 框选而非数据拖拽。
        gate.on_pointer_down([10.0, 10.0], DragStartSurface::EmptySpace, 4000, 1);
        assert_eq!(
            gate.on_pointer_move([20.0, 25.0], 4016),
            DragMoveOutcome::StartedMarquee {
                origin: [10.0, 10.0],
                current: [20.0, 25.0],
            }
        );
        assert_eq!(
            gate.on_pointer_up([40.0, 50.0]),
            DragReleaseOutcome::FinishMarquee {
                origin: [10.0, 10.0],
                release: [40.0, 50.0],
            }
        );
    }

    #[test]
    fn file_drop_effect_matrix_matches_desktop_semantics() {
        // 无修饰：同卷移动、跨卷复制。
        assert_eq!(
            resolve_file_drop_effect(DragModifiers::NONE, true),
            DropEffect::Move
        );
        assert_eq!(
            resolve_file_drop_effect(DragModifiers::NONE, false),
            DropEffect::Copy
        );
        // Ctrl：复制。
        assert_eq!(
            resolve_file_drop_effect(
                DragModifiers {
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
                true,
            ),
            DropEffect::Copy
        );
        // Shift：移动。
        assert_eq!(
            resolve_file_drop_effect(
                DragModifiers {
                    ctrl: false,
                    shift: true,
                    alt: false,
                },
                false,
            ),
            DropEffect::Move
        );
        // Alt：链接。
        assert_eq!(
            resolve_file_drop_effect(
                DragModifiers {
                    ctrl: false,
                    shift: false,
                    alt: true,
                },
                true,
            ),
            DropEffect::Link
        );
    }

    #[test]
    fn drop_target_negotiate_isolates_mismatched_types_and_reports_reject_or_accept() {
        let folder = FileFolderTarget {
            accepted: vec![DragTypeId::Files],
            read_only: false,
            label: "Assets".to_owned(),
        };
        let ctx = DropContext {
            pointer: [30.0, 40.0],
            modifiers: DragModifiers::NONE,
            same_volume: true,
            is_external: false,
        };

        // 文本载荷与文件投放区类型不匹配 -> Ignore（第二道防串台防线）。
        let text_payload = DragPayload::from_text("hello");
        assert_eq!(
            negotiate_drop_target(&folder, &text_payload, &ctx),
            DropResponse::Ignore
        );

        // 文件载荷匹配 -> Accept（内部移动声明 Mutating 安全分级）。
        let file_payload = DragPayload::from_files(vec![PathBuf::from("photo.jpg")]);
        assert_eq!(
            negotiate_drop_target(&folder, &file_payload, &ctx),
            DropResponse::Accept {
                effect: DropEffect::Move,
                target_label: "Assets".to_owned(),
                highlight_rect: Some([10.0, 20.0, 200.0, 120.0]),
                safety: DropSafetyClass::Mutating,
            }
        );

        // 只读目标 -> Reject。
        let readonly_folder = FileFolderTarget {
            accepted: vec![DragTypeId::Files],
            read_only: true,
            label: "System".to_owned(),
        };
        assert_eq!(
            negotiate_drop_target(&readonly_folder, &file_payload, &ctx),
            DropResponse::Reject {
                reason: "Target folder is read-only".to_owned(),
            }
        );
    }

    #[test]
    fn hold_gate_uses_monotonic_wall_clock_for_500ms_3500ms_120ms_and_immediate_arm() {
        let mut gate = HoldGate::new();

        // 首次内部移动：500ms 门控，单调墙钟时间戳跳变兜底防止模态循环冻结。
        gate.begin_internal_move(10_000);
        assert_eq!(gate.required_duration_ms(), 500);
        assert!(!gate.is_armed(10_250));
        assert!((gate.progress(10_250) - 0.5).abs() < 1e-5);
        assert!(!gate.is_armed(10_499));
        assert!(gate.is_armed(10_500));
        assert_eq!(gate.progress(10_600), 1.0);

        // 完成一次移动后，在 3500ms 内再次内部移动进入 120ms 快速连拖窗口。
        gate.record_move_completed(10_600);
        assert!(gate.in_fast_chain_window(12_000));
        gate.begin_internal_move(12_000);
        assert_eq!(gate.required_duration_ms(), 120);
        assert!(!gate.is_armed(12_119));
        assert!(gate.is_armed(12_120));

        // 超过 3500ms 后恢复 500ms 首次门控。
        gate.record_move_completed(12_200);
        assert!(!gate.in_fast_chain_window(15_701));
        gate.begin_internal_move(15_701);
        assert_eq!(gate.required_duration_ms(), 500);
        assert!(!gate.is_armed(16_200));
        assert!(gate.is_armed(16_201));

        // 复制或外部拖入调用 arm_immediately() 即时武装。
        gate.reset_session();
        gate.arm_immediately();
        assert!(gate.is_armed(16_201));
        assert_eq!(gate.progress(16_201), 1.0);
    }

    #[test]
    fn tab_hover_activate_timer_fires_at_500ms_only_for_inactive_tabs_during_data_drag() {
        let mut timer = TabHoverActivateTimer::new();
        let data_drag = ActiveDragKind::DataDrag {
            source_window: Some(WindowId::new(1)),
            is_external: false,
        };
        let tab_drag = ActiveDragKind::TabDrag {
            source_window: WindowId::new(1),
            slot_id: SlotId::new(1),
            duplicate: false,
        };
        let target = TabHoverTarget {
            window_id: WindowId::new(1),
            group_id: NodeId::new(10),
            slot_id: SlotId::new(2),
        };

        // 非 DataDrag（None / TabDrag）必须完全静音。
        assert_eq!(
            timer.update(ActiveDragKind::None, Some(target), false, 1000),
            None
        );
        assert_eq!(timer.update(tab_drag, Some(target), false, 1600), None);
        assert_eq!(timer.current_target(), None);

        // 已激活标签页不应触发切页。
        assert_eq!(timer.update(data_drag, Some(target), true, 2000), None);
        assert_eq!(timer.current_target(), None);

        // DataDrag 悬停未激活标签页：499ms 未触发，500ms 精确触发一次，之后不重复触发。
        assert_eq!(timer.update(data_drag, Some(target), false, 3000), None);
        assert_eq!(timer.update(data_drag, Some(target), false, 3499), None);
        assert_eq!(
            timer.update(data_drag, Some(target), false, 3500),
            Some(TabHoverActivated {
                window_id: WindowId::new(1),
                group_id: NodeId::new(10),
                slot_id: SlotId::new(2),
            })
        );
        assert_eq!(timer.update(data_drag, Some(target), false, 4000), None);

        // 切换到另一个未激活标签页后重新开始计时。
        let other = TabHoverTarget {
            window_id: WindowId::new(1),
            group_id: NodeId::new(10),
            slot_id: SlotId::new(3),
        };
        assert_eq!(timer.update(data_drag, Some(other), false, 4100), None);
        assert_eq!(
            timer.update(data_drag, Some(other), false, 4600),
            Some(TabHoverActivated {
                window_id: WindowId::new(1),
                group_id: NodeId::new(10),
                slot_id: SlotId::new(3),
            })
        );
    }

    #[test]
    fn slow_drag_zone_classification_splits_25_50_25_on_horizontal_and_vertical_axes() {
        // 水平标签 [100.0, 200.0]（宽 100）：<125 为前 25%，125..=175 为中 50%，>175 为后 25%。
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(124.9, 100.0, 100.0, 0.25),
            SlowDragTabZone::ReorderBefore
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(125.0, 100.0, 100.0, 0.25),
            SlowDragTabZone::GroupCenter
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(150.0, 100.0, 100.0, 0.25),
            SlowDragTabZone::GroupCenter
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(175.0, 100.0, 100.0, 0.25),
            SlowDragTabZone::GroupCenter
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(175.1, 100.0, 100.0, 0.25),
            SlowDragTabZone::ReorderAfter
        );
    }

    #[test]
    fn slow_drag_requires_400ms_center_dwell_and_prevents_fast_pass_accidental_grouping() {
        let mut sm = SlowDragGroupStateMachine::new(
            SlotId::new(1),
            false,
            None,
            TabStripMainAxis::Horizontal,
        );
        let target = SlowDragHoverTarget {
            slot_id: SlotId::new(2),
            pinned: false,
            color_group_id: None,
            main_axis_start: 100.0,
            main_axis_extent: 100.0,
            slot_index: 1,
        };

        // 左侧 25% 重排区：即使停留很久也仅重排，不触发成组预览。
        assert_eq!(
            sm.update(110.0, 16.0, Some(target), 1_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 1 })
        );
        assert_eq!(
            sm.update(110.0, 16.0, Some(target), 2_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 1 })
        );
        assert!(!sm.is_group_preview_active());

        // 进入中间 50% 成组热区：未满 400ms 仅重排（防误触）。
        assert_eq!(
            sm.update(150.0, 16.0, Some(target), 2_100),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert_eq!(sm.remaining_dwell_ms(2_499), Some(1));
        assert_eq!(
            sm.update(150.0, 16.0, Some(target), 2_499),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert_eq!(
            sm.resolve_drop(),
            Some(SlowDragDropOutcome::Reorder {
                dragged_slot_id: SlotId::new(1),
                target_index: 2,
            })
        );

        // 满 400ms 进入成组预览态，松手生成 FormNewColorGroup。
        assert_eq!(
            sm.update(150.0, 16.0, Some(target), 2_500),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: SlotId::new(2),
                existing_color_group: None,
            })
        );
        assert!(sm.is_group_preview_active());
        assert_eq!(
            sm.resolve_drop(),
            Some(SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id: SlotId::new(1),
                target_slot_id: SlotId::new(2),
            })
        );

        // 滑出到右侧 25% 边缘区立即退出成组预览态，恢复重排。
        assert_eq!(
            sm.update(190.0, 16.0, Some(target), 2_550),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert!(!sm.is_group_preview_active());
    }

    #[test]
    fn slow_drag_vertical_mirror_pinned_immunity_and_join_leave_group_transitions() {
        // 1. 垂直标签栏沿 Y 轴镜像 + 拖入已有组：免除 400ms dwell，进入目标热区即刻进入入组预览态并结算为 JoinColorGroup。
        let mut vertical_sm = SlowDragGroupStateMachine::new(
            SlotId::new(10),
            false,
            None,
            TabStripMainAxis::Vertical,
        );
        let grouped_target = SlowDragHoverTarget {
            slot_id: SlotId::new(11),
            pinned: false,
            color_group_id: Some(ColorGroupId::new(7)),
            main_axis_start: 200.0,
            main_axis_extent: 40.0,
            slot_index: 3,
        };
        assert_eq!(
            vertical_sm.update(20.0, 202.0, Some(grouped_target), 500),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: SlotId::new(11),
                existing_color_group: Some(ColorGroupId::new(7)),
            })
        );
        assert_eq!(vertical_sm.remaining_dwell_ms(500), None);
        assert_eq!(
            vertical_sm.resolve_drop(),
            Some(SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id: SlotId::new(10),
                color_group_id: ColorGroupId::new(7),
                target_index: 3,
            })
        );

        // 1b. 他组标签拖入已有组：同样免 dwell 即刻进入目标组预览。
        let mut cross_group_sm = SlowDragGroupStateMachine::new(
            SlotId::new(12),
            false,
            Some(ColorGroupId::new(3)),
            TabStripMainAxis::Horizontal,
        );
        assert_eq!(
            cross_group_sm.update(10.0, 220.0, Some(grouped_target), 500),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: SlotId::new(11),
                existing_color_group: Some(ColorGroupId::new(7)),
            })
        );
        assert_eq!(cross_group_sm.remaining_dwell_ms(500), None);

        // 1c. 同组内拖拽：仅重排，不触发 GroupPreview 或 LeaveGroup。
        let mut same_group_sm = SlowDragGroupStateMachine::new(
            SlotId::new(13),
            false,
            Some(ColorGroupId::new(7)),
            TabStripMainAxis::Vertical,
        );
        assert_eq!(
            same_group_sm.update(20.0, 220.0, Some(grouped_target), 500),
            Some(SlowDragGroupIntent::Reorder { target_index: 4 })
        );
        assert_eq!(
            same_group_sm.update(20.0, 220.0, Some(grouped_target), 2_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 4 })
        );
        assert!(!same_group_sm.is_group_preview_active());

        // 2. 固定标签严格免疫成组（无论是源固定还是目标固定）。
        let mut pinned_source_sm = SlowDragGroupStateMachine::new(
            SlotId::new(1),
            true,
            None,
            TabStripMainAxis::Horizontal,
        );
        let ungrouped_target = SlowDragHoverTarget {
            slot_id: SlotId::new(2),
            pinned: false,
            color_group_id: None,
            main_axis_start: 0.0,
            main_axis_extent: 100.0,
            slot_index: 1,
        };
        let _ = pinned_source_sm.update(50.0, 10.0, Some(ungrouped_target), 0);
        assert_eq!(
            pinned_source_sm.update(50.0, 10.0, Some(ungrouped_target), 1_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert!(!pinned_source_sm.is_group_preview_active());

        let mut regular_over_pinned = SlowDragGroupStateMachine::new(
            SlotId::new(3),
            false,
            None,
            TabStripMainAxis::Horizontal,
        );
        let pinned_target = SlowDragHoverTarget {
            slot_id: SlotId::new(1),
            pinned: true,
            color_group_id: None,
            main_axis_start: 0.0,
            main_axis_extent: 40.0,
            slot_index: 0,
        };
        let _ = regular_over_pinned.update(20.0, 10.0, Some(pinned_target), 0);
        assert_eq!(
            regular_over_pinned.update(20.0, 10.0, Some(pinned_target), 1_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 1 })
        );
        assert!(!regular_over_pinned.is_group_preview_active());

        // 3. 已分组标签拖到组外（边缘区或中心停留超 400ms）：免 dwell 立即产出 LeaveGroup -> LeaveColorGroup。
        let mut leave_sm = SlowDragGroupStateMachine::new(
            SlotId::new(20),
            false,
            Some(ColorGroupId::new(5)),
            TabStripMainAxis::Horizontal,
        );
        assert_eq!(
            leave_sm.update(10.0, 10.0, Some(ungrouped_target), 100),
            Some(SlowDragGroupIntent::LeaveGroup {
                previous_color_group: ColorGroupId::new(5),
                target_index: 1,
            })
        );
        assert_eq!(leave_sm.remaining_dwell_ms(100), None);
        assert_eq!(
            leave_sm.update(50.0, 10.0, Some(ungrouped_target), 1_000),
            Some(SlowDragGroupIntent::LeaveGroup {
                previous_color_group: ColorGroupId::new(5),
                target_index: 2,
            })
        );
        assert_eq!(
            leave_sm.resolve_drop(),
            Some(SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id: SlotId::new(20),
                previous_color_group: ColorGroupId::new(5),
                target_index: 2,
            })
        );
    }

    #[test]
    fn window_layout_commits_slow_drag_form_join_and_leave_color_group_outcomes() {
        let mut layout = crate::WindowLayout::new(
            WindowId::new(1),
            true,
            crate::ContentId::new(1),
            crate::WorkspacePolicy::default(),
        );
        let gid = layout.focused_group_id();
        let s1 = layout.root().find_group(gid).unwrap().slots[0].id;
        let s2 = layout
            .add_tab(gid, crate::ContentId::new(2), false)
            .unwrap();
        let s3 = layout
            .add_tab(gid, crate::ContentId::new(3), false)
            .unwrap();

        // 1. 慢拖成组：s1 + s2 合并为新建色彩组。
        let cg_id = layout
            .apply_slow_drag_drop_outcome(
                gid,
                SlowDragDropOutcome::FormNewColorGroup {
                    dragged_slot_id: s1,
                    target_slot_id: s2,
                },
                "Focus",
                crate::TabGroupColor::Teal,
            )
            .unwrap()
            .expect("must create new color group");
        let g = layout.root().find_group(gid).unwrap();
        assert_eq!(g.find_slot(s1).unwrap().color_group_id, Some(cg_id));
        assert_eq!(g.find_slot(s2).unwrap().color_group_id, Some(cg_id));

        // 2. 慢拖入组：s3 并入已有色彩组。
        let joined = layout
            .apply_slow_drag_drop_outcome(
                gid,
                SlowDragDropOutcome::JoinColorGroup {
                    dragged_slot_id: s3,
                    color_group_id: cg_id,
                    target_index: 2,
                },
                "Unused",
                crate::TabGroupColor::Blue,
            )
            .unwrap();
        assert_eq!(joined, Some(cg_id));
        assert_eq!(
            layout
                .root()
                .find_group(gid)
                .unwrap()
                .find_slot(s3)
                .unwrap()
                .color_group_id,
            Some(cg_id)
        );

        // 3. 拖出色彩组：s3 移出色彩组并重排。
        let left = layout
            .apply_slow_drag_drop_outcome(
                gid,
                SlowDragDropOutcome::LeaveColorGroup {
                    dragged_slot_id: s3,
                    previous_color_group: cg_id,
                    target_index: 2,
                },
                "Unused",
                crate::TabGroupColor::Blue,
            )
            .unwrap();
        assert_eq!(left, None);
        assert_eq!(
            layout
                .root()
                .find_group(gid)
                .unwrap()
                .find_slot(s3)
                .unwrap()
                .color_group_id,
            None
        );
    }

    #[test]
    fn drag_path_entry_normalizes_extension_and_omits_directory_extension() {
        let img = DragPathEntry::file("/assets/Hero.PNG");
        assert_eq!(img.kind, DragEntryKind::File);
        assert_eq!(img.extension.as_deref(), Some("png"));
        assert!(img.matches_extension(&["png", "jpg"]));
        assert!(img.matches_extension(&[".PNG"]));
        assert!(!img.matches_extension(&["svg"]));
        assert!(img.matches_extension::<&str>(&[]));

        let dir = DragPathEntry::directory("C:\\Workspace\\v1.2");
        assert_eq!(dir.kind, DragEntryKind::Directory);
        assert_eq!(dir.extension, None);
        assert!(!dir.matches_extension(&["2"]));
        assert!(dir.matches_extension::<&str>(&[]));

        let win_no_ext = DragPathEntry::file(r"C:\Workspace\v1.2\README");
        assert_eq!(win_no_ext.kind, DragEntryKind::File);
        assert_eq!(win_no_ext.extension, None);

        let win_with_ext = DragPathEntry::file(r"C:\Workspace\v1.2\notes.MD");
        assert_eq!(win_with_ext.extension.as_deref(), Some("md"));

        let win_trailing_sep = DragPathEntry::unknown(r"C:\Workspace\v1.2\");
        assert_eq!(win_trailing_sep.extension, None);
    }

    #[test]
    fn drag_payload_summary_constructors_and_query_helpers_work() {
        let dir_summary = DragPayloadSummary::from_directory("Z:\\Assets\\references");
        assert_eq!(dir_summary.total_count, 1);
        assert_eq!(dir_summary.files.len(), 1);
        assert_eq!(dir_summary.primary_label.as_deref(), Some("references"));
        assert_eq!(
            dir_summary.single_file().map(|e| e.kind),
            Some(DragEntryKind::Directory)
        );
        assert!(!dir_summary.probe_pending);
        assert!(!dir_summary.elevated_mode);

        let files_summary = DragPayloadSummary::from_files([
            DragPathEntry::file("/tmp/a.png"),
            DragPathEntry::file("/tmp/b.JPG"),
        ])
        .with_custom_namespace("app.asset/image")
        .with_custom_type::<CustomAssetToken>()
        .with_mime_type("image/png");
        assert_eq!(files_summary.total_count, 2);
        assert!(files_summary.single_file().is_none());
        assert!(files_summary.has_files());
        assert!(files_summary.has_custom_namespace("app.asset/image"));
        assert!(!files_summary.has_custom_namespace("app.asset/audio"));
        assert!(files_summary.has_custom_type::<CustomAssetToken>());
        assert!(!files_summary.has_custom_type::<u32>());
        assert!(files_summary.has_mime_type("IMAGE/PNG"));
        assert!(files_summary.matches_extension(&["png", "jpg"]));
        assert!(!files_summary.matches_extension(&["png"]));
    }

    #[test]
    fn drag_payload_summary_from_drag_payload_extracts_standard_and_custom_metadata() {
        let payload = DragPayload::from_files(vec![PathBuf::from("/data/doc.pdf")])
            .with_standard(StandardPayload::Text("fallback text".to_owned()))
            .with_standard(StandardPayload::Url {
                url: "https://example.com".to_owned(),
                title: Some("Example".to_owned()),
            })
            .with_standard(StandardPayload::Image(DragImageData {
                width: 16,
                height: 16,
                rgba_or_encoded_bytes: vec![0; 4],
                mime: "image/png".to_owned(),
            }))
            .with_namespaced("app.doc/item", 42_u64)
            .with_custom(CustomAssetToken {
                asset_id: 7,
                tag: "hero".to_owned(),
            });

        let summary = DragPayloadSummary::from_drag_payload(&payload);
        assert_eq!(summary.total_count, 1);
        assert_eq!(summary.files.len(), 1);
        assert_eq!(summary.files[0].kind, DragEntryKind::Unknown);
        assert_eq!(summary.files[0].extension.as_deref(), Some("pdf"));
        assert_eq!(summary.primary_label.as_deref(), Some("doc.pdf"));
        assert!(summary.has_text);
        assert!(summary.has_url);
        assert!(summary.has_image);
        assert!(!summary.has_virtual_files);
        assert!(summary.has_mime_type("image/png"));
        assert!(summary.has_custom_namespace("app.doc/item"));
        assert!(summary.has_custom_type::<CustomAssetToken>());
        assert!(summary.matches_extension(&["pdf"]));
    }

    #[test]
    fn drop_acceptance_and_global_drag_state_helpers_enforce_invariants() {
        assert!(DropAcceptance::Compatible.is_compatible());
        assert!(DropAcceptance::Compatible.allows_standby());
        assert!(DropAcceptance::Optimistic.is_optimistic());
        assert!(DropAcceptance::Optimistic.allows_standby());
        let rej = DropAcceptance::Incompatible("requires directory".to_owned());
        assert!(rej.is_incompatible());
        assert!(!rej.allows_standby());
        assert_eq!(rej.incompatible_reason(), Some("requires directory"));

        let idle = GlobalDragState::new();
        assert!(!idle.is_active());
        assert!(!idle.is_data_drag());
        assert!(!idle.allows_data_drop_guidance());
        assert_eq!(idle.generation(), 0);

        let in_app = GlobalDragState {
            kind: ActiveDragKind::DataDrag {
                source_window: Some(WindowId::new(1)),
                is_external: false,
            },
            generation: 3,
            payload: Some(DragPayloadSummary::from_directory("/work/refs")),
            cursor: Some([120.0, 240.0]),
            effect: DropEffect::Copy,
            guard_phase: DragGuardPhase::Arming,
            hovered_target: Some(99),
        };
        assert!(in_app.is_active());
        assert!(in_app.is_data_drag());
        assert!(in_app.is_in_app_data_drag());
        assert!(!in_app.is_external_drag());
        assert!(in_app.allows_data_drop_guidance());
        assert_eq!(in_app.hovered_target(), Some(99));

        let tab_drag = GlobalDragState {
            kind: ActiveDragKind::TabDrag {
                source_window: WindowId::new(1),
                slot_id: SlotId::new(2),
                duplicate: false,
            },
            generation: 4,
            ..GlobalDragState::new()
        };
        assert!(tab_drag.is_active());
        assert!(tab_drag.is_workspace_drag());
        assert!(!tab_drag.is_data_drag());
        assert!(!tab_drag.allows_data_drop_guidance());
    }
}
