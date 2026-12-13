//! L2/L3 多窗虚拟桌面测试宿主（`VirtualDesktopHarness`）、虚拟桌面合成图与手势取证包。
//!
//! 落地 ADR-0052 第 1、2、5 条架构裁决：
//! 1. 包装真实 [`MultiWindowCoordinator`]、[`TestClock`]、[`GestureSessionManager`] 与
//!    [`VirtualPlatformDnD`]，同时支持纯 CPU L2 无头模式与 `offscreen` L3 多窗离屏 Vulkan 模式；
//! 2. 支持多块虚拟显示器工作区配置（不同分辨率、负坐标辅屏与 DPI 缩放）、真实多窗创建、
//!    [`WindowLaunchToken`] 配对、[`WindowRole`] / [`GhostPurpose`] 路由与空副窗延迟回收；
//! 3. 在 `offscreen` 特性下复用 `shared_offscreen_gpu()`，为每个活跃窗口按需创建独立离屏
//!    Vulkan 表面（绝不创建 OS 窗口或交换链），支持单窗渲染与按真实 Z 序合成的全景虚拟桌面图；
//! 4. 提供分阶段编号落盘的手势取证包（[`GestureEvidenceBundle`]），同时输出 `01_<label>.png`
//!    与 `01_<label>.json`（含 [`DragDiagnosticsSnapshot`] 与 [`DesktopCompositeMetadata`]）。

use std::fs;
use std::path::{Path, PathBuf};

#[cfg(feature = "offscreen")]
use rustc_hash::FxHashMap;
use unbound_math::Vec2;
use unbound_platform::{
    ExternalDropRejectReason, FileDragEffect, FloatingWindowPolicy, GhostPurpose,
    Modifiers as PlatformModifiers, MonitorWorkArea, PlatformApp, PlatformDragProbe, ScreenRect,
    SurfaceAlpha, VirtualPlatformDnD, WindowConfig, WindowId, WindowLaunchToken, WindowPosition,
    WindowRole, ZOrderHitTarget, ZOrderProbeFilter,
};
use unbound_widgets::{DockDropKind, DockDropSemantic, DockEdge, build_drag_hud_layout};
use unbound_workspace::{ActiveDragKind, DockCandidate, DockEdge as WorkspaceDockEdge};

use crate::clock::{ClockAdvanceReport, TestClock};
use crate::gesture::{
    DockCandidateSnapshot, DragDiagnosticsSnapshot, DragModifiersSnapshot, DragWindowSummary,
    DropNegotiationSnapshot, GesturePointerButton, SemanticAnchorTarget, StagedGestureAction,
};
use crate::gesture_session::{
    GestureSessionError, GestureSessionManager, GestureStepOutcome, GestureTermination,
};
use crate::multi_window::{MultiWindowCoordinator, MultiWindowFactory, WindowGeometry};
use crate::{
    AppKey, AppRuntime, Application, DirtyFlags, DragCoordinatorUpdate, DragProxyGhostState,
    FrameReport, Modifiers, TabDragPhase,
};

#[cfg(feature = "offscreen")]
use super::offscreen::{OffscreenInitError, OffscreenSurface, RgbaImage, shared_offscreen_gpu};

/// 默认虚拟桌面背景色（深中性灰，便于区分透明幽灵窗与不透明主/副窗）。
#[cfg(feature = "offscreen")]
const DESKTOP_BACKDROP_RGBA: [u8; 4] = [18, 18, 22, 255];

/// 默认主显示器物理尺寸（1920x1080，底部预留 40px 任务栏）。
fn default_primary_monitor() -> MonitorWorkArea {
    MonitorWorkArea {
        monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
        work_area: ScreenRect::new(0, 0, 1920, 1040),
        scale_factor: 1.0,
        is_primary: true,
    }
}

/// 虚拟显示器配置辅助构建器，用于快速构造多屏分辨率、负坐标与 DPI 缩放布局。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualMonitor {
    /// 显示器完整物理像素矩形。
    pub monitor_bounds: ScreenRect,
    /// 扣除系统任务栏/停靠栏后的工作区物理像素矩形。
    pub work_area: ScreenRect,
    /// 显示器 DPI 缩放因子（`1.0` 对应 96 DPI，`1.5` 对应 150%，`2.0` 对应 200%）。
    pub scale_factor: f64,
    /// 是否为主显示器。
    pub is_primary: bool,
}

impl VirtualMonitor {
    /// 创建无任务栏扣除的虚拟显示器配置（默认非主屏，DPI 1.0）。
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        let bounds = ScreenRect::new(x, y, width, height);
        Self {
            monitor_bounds: bounds,
            work_area: bounds,
            scale_factor: 1.0,
            is_primary: false,
        }
    }

    /// 标记为主显示器。
    #[must_use]
    pub const fn primary(mut self) -> Self {
        self.is_primary = true;
        self
    }

    /// 设置 DPI 缩放因子（非正或非有限值回退为 `1.0`）。
    #[must_use]
    pub fn with_scale_factor(mut self, scale_factor: f64) -> Self {
        self.scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        self
    }

    /// 设置显式工作区物理矩形。
    #[must_use]
    pub const fn with_work_area(mut self, work_area: ScreenRect) -> Self {
        self.work_area = work_area;
        self
    }

    /// 按底部任务栏高度自动扣除工作区高度。
    #[must_use]
    pub const fn with_bottom_taskbar(mut self, taskbar_height: u32) -> Self {
        let h = self.monitor_bounds.height.saturating_sub(taskbar_height);
        self.work_area = ScreenRect::new(
            self.monitor_bounds.x,
            self.monitor_bounds.y,
            self.monitor_bounds.width,
            h,
        );
        self
    }

    /// 转换为平台层 [`MonitorWorkArea`]。
    #[must_use]
    pub const fn into_work_area(self) -> MonitorWorkArea {
        MonitorWorkArea {
            monitor_bounds: self.monitor_bounds,
            work_area: self.work_area,
            scale_factor: self.scale_factor,
            is_primary: self.is_primary,
        }
    }
}

impl From<VirtualMonitor> for MonitorWorkArea {
    fn from(monitor: VirtualMonitor) -> Self {
        monitor.into_work_area()
    }
}

/// 虚拟桌面合成图中单个窗口的布局与 Z 序元数据。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopWindowCompositeEntry {
    /// 窗口唯一标识。
    pub id: u64,
    /// 窗口标题。
    pub title: String,
    /// 窗口角色（`"standard"`, `"floatingIsland"`, `"ghost"`）。
    pub role: String,
    /// 窗口用途（`"main"`, `"secondary"`, `"floatingIsland"`, `"tearOutPreview"`, `"dragProxy"`, `"custom"`）。
    pub purpose: String,
    /// 窗口在虚拟屏幕物理坐标系中的外框 `[x, y, width, height]`。
    pub bounds: [i32; 4],
    /// 窗口在全景合成画布中的像素区域 `[x, y, width, height]`。
    pub canvas_rect: [u32; 4],
    /// 窗口当前是否可见。
    pub visible: bool,
    /// 窗口在合成图中的 Z 序索引（从 `0` 开始，越大越靠前）。
    pub z_index: u32,
}

/// 虚拟桌面全景合成图的可序列化元数据。
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopCompositeMetadata {
    /// 合成画布总像素宽度。
    pub canvas_width: u32,
    /// 合成画布总像素高度。
    pub canvas_height: u32,
    /// 画布左上角对应的虚拟屏幕物理原点 X。
    pub origin_x: i32,
    /// 画布左上角对应的虚拟屏幕物理原点 Y。
    pub origin_y: i32,
    /// 按真实合成 Z 序排列的全部窗口元数据（从底到顶）。
    pub windows: Vec<DesktopWindowCompositeEntry>,
}

/// 虚拟桌面全景 Z 序合成图（`offscreen` 特性下可用）。
#[cfg(feature = "offscreen")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualDesktopComposite {
    /// 按虚拟屏幕坐标系与真实 Z 序合成的全景 RGBA8 图像。
    pub image: RgbaImage,
    /// 画布尺寸与各窗口外框、角色、用途、可见性及 Z 序元数据。
    pub metadata: DesktopCompositeMetadata,
}

/// 手势取证包中单个阶段的 JSON 元数据（落盘为 `01_<label>.json`）。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureEvidenceStageMetadata {
    /// 1 起始的阶段序号。
    pub index: usize,
    /// 阶段标签。
    pub label: String,
    /// 采样时的确定性时钟毫秒数。
    pub clock_ms: u64,
    /// 关联的 PNG 截图文件名（L2 纯无头模式下为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_file: Option<String>,
    /// 该阶段的完整只读拖拽诊断快照。
    pub snapshot: DragDiagnosticsSnapshot,
    /// 该阶段的虚拟桌面窗口外框与 Z 序元数据。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composite_metadata: Option<DesktopCompositeMetadata>,
}

/// 手势取证包中的单个采样阶段。
#[derive(Clone, Debug, PartialEq)]
pub struct GestureEvidenceStage {
    /// 可序列化阶段元数据与诊断快照。
    pub metadata: GestureEvidenceStageMetadata,
    /// L3 离屏渲染捕获的 RGBA8 图像（L2 模式或未启用离屏时为 `None`）。
    #[cfg(feature = "offscreen")]
    pub image: Option<RgbaImage>,
}

/// 分阶段手势取证包：按顺序记录编号步骤并支持一键落盘为 `01_<label>.png` + `01_<label>.json`。
#[derive(Clone, Debug, Default)]
pub struct GestureEvidenceBundle {
    stages: Vec<GestureEvidenceStage>,
}

impl GestureEvidenceBundle {
    /// 创建空的手势取证包。
    #[must_use]
    pub const fn new() -> Self {
        Self { stages: Vec::new() }
    }

    /// 返回当前已记录的全部阶段列表。
    #[must_use]
    pub fn stages(&self) -> &[GestureEvidenceStage] {
        &self.stages
    }

    /// 返回已记录的阶段数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.stages.len()
    }

    /// 当前取证包是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stages.is_empty()
    }

    /// 清空全部已记录的阶段。
    pub fn clear(&mut self) {
        self.stages.clear();
    }

    /// 追加一个纯状态阶段（不含图像）。
    pub fn push_state_stage(
        &mut self,
        label: impl Into<String>,
        clock_ms: u64,
        snapshot: DragDiagnosticsSnapshot,
        composite_metadata: Option<DesktopCompositeMetadata>,
    ) -> &GestureEvidenceStage {
        let index = self.stages.len() + 1;
        let label = label.into();
        let stage = GestureEvidenceStage {
            metadata: GestureEvidenceStageMetadata {
                index,
                label,
                clock_ms,
                png_file: None,
                snapshot,
                composite_metadata,
            },
            #[cfg(feature = "offscreen")]
            image: None,
        };
        self.stages.push(stage);
        self.stages.last().expect("stage just pushed")
    }

    /// 追加一个带 RGBA8 图像的 L3 取证阶段。
    #[cfg(feature = "offscreen")]
    pub fn push_visual_stage(
        &mut self,
        label: impl Into<String>,
        clock_ms: u64,
        snapshot: DragDiagnosticsSnapshot,
        composite_metadata: Option<DesktopCompositeMetadata>,
        image: RgbaImage,
    ) -> &GestureEvidenceStage {
        let index = self.stages.len() + 1;
        let label = label.into();
        let png_file = Some(format!("{index:02}_{}.png", sanitize_stage_label(&label)));
        let stage = GestureEvidenceStage {
            metadata: GestureEvidenceStageMetadata {
                index,
                label,
                clock_ms,
                png_file,
                snapshot,
                composite_metadata,
            },
            image: Some(image),
        };
        self.stages.push(stage);
        self.stages.last().expect("stage just pushed")
    }

    /// 将全部取证阶段按编号顺序落盘到指定目录，返回写入的文件路径列表。
    ///
    /// 每个阶段写入 `{index:02}_{label}.json`；若携带离屏图像则同步写入 `{index:02}_{label}.png`。
    pub fn dump_to_dir(&self, dir: impl AsRef<Path>) -> Result<Vec<PathBuf>, String> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut written = Vec::new();
        for stage in &self.stages {
            let safe = sanitize_stage_label(&stage.metadata.label);
            let stem = format!("{:02}_{safe}", stage.metadata.index);
            let json_path = dir.join(format!("{stem}.json"));
            let json_text =
                serde_json::to_string_pretty(&stage.metadata).map_err(|e| e.to_string())?;
            fs::write(&json_path, json_text).map_err(|e| e.to_string())?;
            written.push(json_path);

            #[cfg(feature = "offscreen")]
            if let Some(ref img) = stage.image {
                let png_path = dir.join(format!("{stem}.png"));
                img.save_png(&png_path)?;
                written.push(png_path);
            }
        }
        Ok(written)
    }
}

/// 清理阶段标签中的非安全文件名字符。
fn sanitize_stage_label(label: &str) -> String {
    let cleaned: String = label
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "stage".to_owned()
    } else {
        cleaned
    }
}

/// 按真实桌面合成 Z 序为窗口分级：`Standard` → `FloatingIsland` → `Ghost(Custom)` → `Ghost(TearOutPreview)` → `Ghost(DragProxy)`。
const fn window_z_tier(role: WindowRole, purpose: Option<GhostPurpose>, focused: bool) -> u8 {
    match role {
        WindowRole::Standard => {
            if focused {
                1
            } else {
                0
            }
        }
        WindowRole::FloatingIsland => 2,
        WindowRole::Ghost => match purpose {
            Some(GhostPurpose::DragProxy) => 5,
            Some(GhostPurpose::TearOutPreview) => 4,
            Some(GhostPurpose::Custom(_)) | None => 3,
        },
    }
}

/// 将窗口角色格式化为稳定英文字符串。
const fn role_name(role: WindowRole) -> &'static str {
    match role {
        WindowRole::Standard => "standard",
        WindowRole::FloatingIsland => "floatingIsland",
        WindowRole::Ghost => "ghost",
    }
}

/// 将窗口角色与幽灵用途格式化为稳定英文用途标识。
const fn purpose_name(
    id: WindowId,
    primary_id: WindowId,
    role: WindowRole,
    ghost_purpose: Option<GhostPurpose>,
) -> &'static str {
    match role {
        WindowRole::Standard => {
            if id.0 == primary_id.0 {
                "main"
            } else {
                "secondary"
            }
        }
        WindowRole::FloatingIsland => "floatingIsland",
        WindowRole::Ghost => match ghost_purpose {
            Some(GhostPurpose::TearOutPreview) => "tearOutPreview",
            Some(GhostPurpose::DragProxy) => "dragProxy",
            Some(GhostPurpose::Custom(_)) | None => "custom",
        },
    }
}

/// 将运行时 [`Modifiers`] 转换为平台层 [`PlatformModifiers`]。
const fn to_platform_modifiers(m: Modifiers) -> PlatformModifiers {
    PlatformModifiers {
        shift: m.shift,
        control: m.ctrl,
        alt: m.alt,
        meta: m.meta,
    }
}

/// 将平台层 [`PlatformModifiers`] 转换为快照 [`DragModifiersSnapshot`]。
const fn from_platform_modifiers(m: PlatformModifiers) -> DragModifiersSnapshot {
    DragModifiersSnapshot {
        alt: m.alt,
        ctrl: m.control,
        shift: m.shift,
        meta: m.meta,
    }
}

/// 将控件层停靠热区类型格式化为稳定英文名称。
const fn widget_dock_zone_name(kind: DockDropKind) -> &'static str {
    match kind {
        DockDropKind::Edge(DockEdge::Left) => "left",
        DockDropKind::Edge(DockEdge::Right) => "right",
        DockDropKind::Edge(DockEdge::Top) => "top",
        DockDropKind::Edge(DockEdge::Bottom) => "bottom",
        DockDropKind::RootEdge(DockEdge::Left) => "rootLeft",
        DockDropKind::RootEdge(DockEdge::Right) => "rootRight",
        DockDropKind::RootEdge(DockEdge::Top) => "rootTop",
        DockDropKind::RootEdge(DockEdge::Bottom) => "rootBottom",
        DockDropKind::Center => "center",
        DockDropKind::Reorder { .. } => "tabBar",
        DockDropKind::Nest => "nest",
        DockDropKind::TearOut => "tearOut",
    }
}

/// 将工作区层停靠边缘格式化为稳定英文名称。
const fn workspace_edge_name(edge: WorkspaceDockEdge, root: bool) -> &'static str {
    match (edge, root) {
        (WorkspaceDockEdge::Left, false) => "left",
        (WorkspaceDockEdge::Right, false) => "right",
        (WorkspaceDockEdge::Top, false) => "top",
        (WorkspaceDockEdge::Bottom, false) => "bottom",
        (WorkspaceDockEdge::Left, true) => "rootLeft",
        (WorkspaceDockEdge::Right, true) => "rootRight",
        (WorkspaceDockEdge::Top, true) => "rootTop",
        (WorkspaceDockEdge::Bottom, true) => "rootBottom",
    }
}

/// 按源覆盖（Porter-Duff Source-Over）将单张窗口离屏图像合成到虚拟桌面全景画布。
#[cfg(feature = "offscreen")]
pub fn composite_rgba_layers(
    origin: (i32, i32),
    canvas_size: (u32, u32),
    layers: &[(&RgbaImage, ScreenRect)],
) -> RgbaImage {
    let cw = canvas_size.0.max(1);
    let ch = canvas_size.1.max(1);
    let mut rgba = vec![0u8; (cw as usize) * (ch as usize) * 4];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&DESKTOP_BACKDROP_RGBA);
    }

    for &(layer, rect) in layers {
        if layer.width == 0 || layer.height == 0 || rect.width == 0 || rect.height == 0 {
            continue;
        }
        let dst_x0 = rect.x - origin.0;
        let dst_y0 = rect.y - origin.1;
        let draw_w = layer.width.min(rect.width);
        let draw_h = layer.height.min(rect.height);

        for sy in 0..draw_h {
            let dy = dst_y0 + (sy as i32);
            if dy < 0 || dy >= (ch as i32) {
                continue;
            }
            for sx in 0..draw_w {
                let dx = dst_x0 + (sx as i32);
                if dx < 0 || dx >= (cw as i32) {
                    continue;
                }
                let src_idx = ((sy * layer.width + sx) * 4) as usize;
                let dst_idx = (((dy as u32) * cw + (dx as u32)) * 4) as usize;
                let sr = u32::from(layer.rgba[src_idx]);
                let sg = u32::from(layer.rgba[src_idx + 1]);
                let sb = u32::from(layer.rgba[src_idx + 2]);
                let sa = u32::from(layer.rgba[src_idx + 3]);

                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    rgba[dst_idx] = sr as u8;
                    rgba[dst_idx + 1] = sg as u8;
                    rgba[dst_idx + 2] = sb as u8;
                    rgba[dst_idx + 3] = 255;
                } else {
                    let inv_a = 255 - sa;
                    let dr = u32::from(rgba[dst_idx]);
                    let dg = u32::from(rgba[dst_idx + 1]);
                    let db = u32::from(rgba[dst_idx + 2]);
                    let da = u32::from(rgba[dst_idx + 3]);
                    rgba[dst_idx] = ((sr * sa + dr * inv_a + 127) / 255) as u8;
                    rgba[dst_idx + 1] = ((sg * sa + dg * inv_a + 127) / 255) as u8;
                    rgba[dst_idx + 2] = ((sb * sa + db * inv_a + 127) / 255) as u8;
                    rgba[dst_idx + 3] = (sa + (da * inv_a + 127) / 255).min(255) as u8;
                }
            }
        }
    }

    RgbaImage {
        width: cw,
        height: ch,
        rgba,
    }
}

/// 内部窗口排序条目（用于确定性 Z 序计算与合成）。
struct OrderedWindowRecord {
    id: WindowId,
    title: String,
    role: WindowRole,
    ghost_purpose: Option<GhostPurpose>,
    bounds: ScreenRect,
    visible: bool,
    focused: bool,
    z_order: u32,
}

/// L2/L3 多窗虚拟桌面测试宿主。
///
/// 包装真实 [`MultiWindowCoordinator`]、[`TestClock`]、[`GestureSessionManager`] 与
/// [`VirtualPlatformDnD`]，在零 OS 窗口前提下完整驱动多屏多窗生命周期、有状态分阶段手势、
/// 跨窗停靠与幽灵窗路由、跨权限拖放模拟、虚拟桌面 Z 序合成图与手势取证包。
pub struct VirtualDesktopHarness<A: Application> {
    coordinator: MultiWindowCoordinator<A>,
    clock: TestClock,
    gestures: GestureSessionManager,
    virtual_dnd: VirtualPlatformDnD,
    monitors: Vec<MonitorWorkArea>,
    primary_window_id: WindowId,
    active_window_id: WindowId,
    next_window_id: u64,
    nesting_breadcrumb: Vec<String>,
    dock_candidate_override: Option<DockCandidateSnapshot>,
    drop_negotiation_override: Option<DropNegotiationSnapshot>,
    hud_text_override: Option<String>,
    hud_position_override: Option<[f32; 2]>,
    evidence: GestureEvidenceBundle,
    #[cfg(feature = "offscreen")]
    offscreen_enabled: bool,
    #[cfg(feature = "offscreen")]
    offscreen_surfaces: FxHashMap<WindowId, OffscreenSurface>,
}

impl<A: Application> VirtualDesktopHarness<A> {
    /// 创建纯 CPU L2 无头多窗虚拟桌面测试宿主（默认 1920x1080 单主屏、虚拟时钟、Medium IL）。
    #[must_use]
    pub fn new<F>(primary_config: WindowConfig, factory: F) -> Self
    where
        F: MultiWindowFactory<A> + 'static,
    {
        let primary_id = WindowId(1);
        let default_monitors = vec![default_primary_monitor()];
        let mut coordinator = MultiWindowCoordinator::new(primary_config.clone(), factory);
        coordinator.set_headless_work_areas(default_monitors.clone());
        coordinator.register_headless_window(primary_id, primary_config);
        coordinator.simulate_window_focus_event(primary_id, true);

        Self {
            coordinator,
            clock: TestClock::virtual_default(),
            gestures: GestureSessionManager::new().with_window_id(primary_id.0),
            virtual_dnd: VirtualPlatformDnD::medium_il(),
            monitors: default_monitors,
            primary_window_id: primary_id,
            active_window_id: primary_id,
            next_window_id: 2,
            nesting_breadcrumb: Vec::new(),
            dock_candidate_override: None,
            drop_negotiation_override: None,
            hud_text_override: None,
            hud_position_override: None,
            evidence: GestureEvidenceBundle::new(),
            #[cfg(feature = "offscreen")]
            offscreen_enabled: false,
            #[cfg(feature = "offscreen")]
            offscreen_surfaces: FxHashMap::default(),
        }
    }

    /// 快捷创建指定主窗尺寸的 L2 无头多窗虚拟桌面测试宿主。
    #[must_use]
    pub fn new_with_size<F>(width: u32, height: u32, factory: F) -> Self
    where
        F: MultiWindowFactory<A> + 'static,
    {
        let config = WindowConfig {
            title: "Main".to_owned(),
            width: width.max(1),
            height: height.max(1),
            position: WindowPosition::Physical { x: 0, y: 0 },
            ..WindowConfig::default()
        };
        Self::new(config, factory)
    }

    /// 尝试创建启用 L3 多窗离屏 Vulkan 渲染模式的虚拟桌面测试宿主。
    ///
    /// 复用进程级 `shared_offscreen_gpu()`；环境中无可用 Vulkan 硬件或软光栅设备时返回 `Err` 供测试跳过。
    #[cfg(feature = "offscreen")]
    pub fn try_new_offscreen<F>(
        primary_config: WindowConfig,
        factory: F,
    ) -> Result<Self, OffscreenInitError>
    where
        F: MultiWindowFactory<A> + 'static,
    {
        let _ = shared_offscreen_gpu()?;
        let mut harness = Self::new(primary_config, factory);
        harness.offscreen_enabled = true;
        Ok(harness)
    }

    /// 创建启用 L3 多窗离屏 Vulkan 渲染模式的虚拟桌面测试宿主；无可用设备时直接 panic。
    #[cfg(feature = "offscreen")]
    #[must_use]
    pub fn new_offscreen<F>(primary_config: WindowConfig, factory: F) -> Self
    where
        F: MultiWindowFactory<A> + 'static,
    {
        Self::try_new_offscreen(primary_config, factory)
            .unwrap_or_else(|err| panic!("VirtualDesktopHarness::new_offscreen failed: {err}"))
    }

    /// 在已有宿主上按需开启 L3 多窗离屏 Vulkan 渲染模式。
    #[cfg(feature = "offscreen")]
    pub fn enable_offscreen(&mut self) -> Result<(), OffscreenInitError> {
        let _ = shared_offscreen_gpu()?;
        self.offscreen_enabled = true;
        Ok(())
    }

    /// 返回当前是否已启用 L3 多窗离屏 Vulkan 渲染模式。
    #[cfg(feature = "offscreen")]
    #[must_use]
    pub const fn is_offscreen_enabled(&self) -> bool {
        self.offscreen_enabled
    }

    /// 配置多块虚拟显示器工作区（支持不同分辨率、负坐标辅屏与 DPI 缩放，链式构造）。
    #[must_use]
    pub fn with_monitors<I>(mut self, monitors: I) -> Self
    where
        I: IntoIterator<Item = MonitorWorkArea>,
    {
        self.set_monitors(monitors);
        self
    }

    /// 运行期替换虚拟显示器工作区列表，并同步刷新协调器工作区与各窗口 DPI 缩放。
    pub fn set_monitors<I>(&mut self, monitors: I)
    where
        I: IntoIterator<Item = MonitorWorkArea>,
    {
        let list: Vec<MonitorWorkArea> = monitors.into_iter().collect();
        self.monitors = if list.is_empty() {
            vec![default_primary_monitor()]
        } else {
            list
        };
        self.coordinator
            .set_headless_work_areas(self.monitors.clone());
        self.sync_window_scales_from_monitors();
    }

    /// 返回当前已配置的虚拟显示器工作区列表。
    #[must_use]
    pub fn monitors(&self) -> &[MonitorWorkArea] {
        &self.monitors
    }

    /// 返回当前虚拟显示器列表对应的 [`unbound_platform::MonitorBounds`] 快照，可直接传入多屏拓扑求解器。
    #[must_use]
    pub fn monitor_bounds(&self) -> Vec<unbound_platform::MonitorBounds> {
        self.monitors
            .iter()
            .map(|m| unbound_platform::MonitorBounds {
                monitor_rect: m.monitor_bounds,
                work_area: m.work_area,
                scale_factor: m.scale_factor,
                is_primary: m.is_primary,
            })
            .collect()
    }

    /// 在无头模式下注入平台能力矩阵（用于测试 Win32 / X11 / Wayland 能力差异与降级路径）。
    pub fn set_capabilities(&mut self, caps: unbound_platform::FloatingWindowCapabilities) {
        self.coordinator.set_headless_capabilities(caps);
    }

    /// 查询指定窗口当前的屏幕物理外框矩形。
    #[must_use]
    pub fn window_outer_rect(&self, id: WindowId) -> Option<ScreenRect> {
        self.coordinator.window_outer_rect(id)
    }

    /// 查询指定窗口当前是否处于最大化状态。
    #[must_use]
    pub fn is_window_maximized(&self, id: WindowId) -> bool {
        self.coordinator.is_maximized(id)
    }

    /// 查询指定窗口在非最大化普通状态下的物理外框矩形。
    #[must_use]
    pub fn window_normal_bounds(&self, id: WindowId) -> Option<ScreenRect> {
        self.coordinator.window_normal_bounds(id)
    }

    /// 查询指定窗口当前生效的最小逻辑尺寸约束。
    #[must_use]
    pub fn window_min_size(&self, id: WindowId) -> Option<(u32, u32)> {
        self.coordinator.window_min_size(id)
    }

    /// 查询指定窗口当前生效的最大逻辑尺寸约束（`None` 表示对应轴无限制）。
    #[must_use]
    pub fn window_max_size(&self, id: WindowId) -> Option<(Option<u32>, Option<u32>)> {
        self.coordinator.window_max_size(id)
    }

    /// 配置手势会话租约超时时长（毫秒，链式构造）。
    #[must_use]
    pub fn with_gesture_lease_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.gestures.set_lease_timeout_ms(timeout_ms);
        self
    }

    /// 返回主窗口 ID。
    #[must_use]
    pub const fn primary_window_id(&self) -> WindowId {
        self.primary_window_id
    }

    /// 返回当前默认手势路由目标窗口 ID。
    #[must_use]
    pub const fn active_window_id(&self) -> WindowId {
        self.active_window_id
    }

    /// 切换默认手势路由目标窗口（窗口不存在时返回 `false`）。
    pub fn set_active_window(&mut self, id: WindowId) -> bool {
        if self.coordinator.registry().get(id).is_none() {
            return false;
        }
        self.active_window_id = id;
        true
    }

    /// 只读借用内部 [`MultiWindowCoordinator`]。
    #[must_use]
    pub const fn coordinator(&self) -> &MultiWindowCoordinator<A> {
        &self.coordinator
    }

    /// 可变借用内部 [`MultiWindowCoordinator`]。
    pub fn coordinator_mut(&mut self) -> &mut MultiWindowCoordinator<A> {
        &mut self.coordinator
    }

    /// 只读借用确定性测试时钟 [`TestClock`]。
    #[must_use]
    pub const fn clock(&self) -> &TestClock {
        &self.clock
    }

    /// 可变借用确定性测试时钟 [`TestClock`]。
    pub fn clock_mut(&mut self) -> &mut TestClock {
        &mut self.clock
    }

    /// 只读借用有状态手势会话管理器 [`GestureSessionManager`]。
    #[must_use]
    pub const fn gesture_manager(&self) -> &GestureSessionManager {
        &self.gestures
    }

    /// 可变借用有状态手势会话管理器 [`GestureSessionManager`]。
    pub fn gesture_manager_mut(&mut self) -> &mut GestureSessionManager {
        &mut self.gestures
    }

    /// 访问绑定的虚拟平台拖拽注入器 [`VirtualPlatformDnD`]。
    #[must_use]
    pub const fn virtual_dnd(&self) -> &VirtualPlatformDnD {
        &self.virtual_dnd
    }

    /// 只读借用指定窗口的 [`AppRuntime`]。
    #[must_use]
    pub fn runtime(&self, id: WindowId) -> Option<&AppRuntime<A>> {
        self.coordinator.registry().get(id).map(|ctx| &ctx.runtime)
    }

    /// 可变借用指定窗口的 [`AppRuntime`]。
    pub fn runtime_mut(&mut self, id: WindowId) -> Option<&mut AppRuntime<A>> {
        self.coordinator
            .registry_mut()
            .get_mut(id)
            .map(|ctx| &mut ctx.runtime)
    }

    /// 只读借用主窗口 [`AppRuntime`]。
    #[must_use]
    pub fn primary_runtime(&self) -> &AppRuntime<A> {
        self.runtime(self.primary_window_id)
            .expect("primary window must remain registered")
    }

    /// 可变借用主窗口 [`AppRuntime`]。
    pub fn primary_runtime_mut(&mut self) -> &mut AppRuntime<A> {
        self.runtime_mut(self.primary_window_id)
            .expect("primary window must remain registered")
    }

    /// 返回当前全部已注册窗口的 ID 列表（按注册顺序）。
    #[must_use]
    pub fn window_ids(&self) -> Vec<WindowId> {
        self.coordinator
            .registry()
            .iter()
            .map(|slot| slot.id)
            .collect()
    }

    /// 返回当前全部已注册窗口的屏幕几何快照。
    /// 按 Z 序探测屏幕坐标下最顶层的可见窗口，自动跳过指定被拖窗口（ADR-0054）。
    #[must_use]
    pub fn top_window_excluding(&self, skip: WindowId, screen_pos: (i32, i32)) -> Option<WindowId> {
        let mut geoms = self.window_geometries();
        // 按活跃/后注册窗口优先（顶层在前）探测
        geoms.reverse();
        let pt = Vec2::new(screen_pos.0 as f32, screen_pos.1 as f32);
        for g in geoms {
            if g.id == skip {
                continue;
            }
            if g.contains_screen_vec2(pt) {
                return Some(g.id);
            }
        }
        None
    }

    /// 将浏览器式实时 Tab 拖拽动作直接落盘到虚拟桌面多窗宿主（实时建真窗 / 坐标跟踪 / 立即回收）。
    pub fn apply_live_tab_drag_action(
        &mut self,
        action: &unbound_workspace::LiveTabDragAction,
        window_map: &mut std::collections::HashMap<unbound_workspace::WindowId, WindowId>,
        mut make_config: impl FnMut(
            unbound_workspace::WindowId,
            unbound_workspace::LayoutRect,
        ) -> WindowConfig,
    ) -> Option<WindowId> {
        self.coordinator.clear_drag_feedback_hud();
        self.coordinator.close_drag_proxy_ghost_window();
        match action {
            unbound_workspace::LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                new_window_bounds,
                ..
            } => {
                let mut cfg = make_config(*new_window_id, *new_window_bounds);
                cfg.ghost_purpose = None;
                let plat_id = self.open_window(cfg);
                self.set_window_screen_origin(
                    plat_id,
                    (
                        new_window_bounds.x.round() as i32,
                        new_window_bounds.y.round() as i32,
                    ),
                );
                window_map.insert(*new_window_id, plat_id);
                self.step_frame(1.0 / 60.0);
                Some(plat_id)
            }
            unbound_workspace::LiveTabDragAction::StartedSingleTabWindowMove {
                window_id,
                window_bounds,
                ..
            }
            | unbound_workspace::LiveTabDragAction::MovedLiveWindow {
                window_id,
                new_bounds: window_bounds,
                ..
            } => {
                if let Some(&plat_id) = window_map.get(window_id) {
                    self.set_window_screen_origin(
                        plat_id,
                        (
                            window_bounds.x.round() as i32,
                            window_bounds.y.round() as i32,
                        ),
                    );
                }
                None
            }
            unbound_workspace::LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                ..
            }
            | unbound_workspace::LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                ..
            } => {
                if let Some(plat_id) = window_map.remove(destroyed_window_id) {
                    let _ = self.close_window(plat_id);
                }
                None
            }
            unbound_workspace::LiveTabDragAction::RolledBack {
                destroyed_temp_windows,
                ..
            } => {
                for ws_win_id in destroyed_temp_windows {
                    if let Some(plat_id) = window_map.remove(ws_win_id) {
                        let _ = self.close_window(plat_id);
                    }
                }
                None
            }
            unbound_workspace::LiveTabDragAction::None
            | unbound_workspace::LiveTabDragAction::ReorderedInTabStrip { .. }
            | unbound_workspace::LiveTabDragAction::CommittedInPlace { .. } => None,
        }
    }

    pub fn window_geometries(&self) -> Vec<WindowGeometry> {
        self.coordinator.all_window_geometries()
    }

    /// 查询指定窗口角色。
    #[must_use]
    pub fn window_role(&self, id: WindowId) -> Option<WindowRole> {
        self.coordinator.window_role(id)
    }

    /// 查询指定幽灵窗用途标识。
    #[must_use]
    pub fn ghost_purpose(&self, id: WindowId) -> Option<GhostPurpose> {
        self.coordinator.ghost_purpose(id)
    }

    /// 查询归属指定 [`GhostPurpose`] 的全部幽灵窗 ID。
    #[must_use]
    pub fn ghosts_by_purpose(&self, purpose: GhostPurpose) -> Vec<WindowId> {
        self.coordinator.ghosts_by_purpose(purpose)
    }

    /// 返回当前活跃的跨屏拖拽代理幽灵窗状态（若有）。
    #[must_use]
    pub fn drag_proxy_ghost(&self) -> Option<&DragProxyGhostState> {
        self.coordinator.drag_proxy_ghost()
    }

    /// 通过真实 [`WindowLaunchToken`] 配对流程打开一扇新窗口（支持标准副窗、幽灵窗与浮岛）。
    pub fn open_window(&mut self, config: WindowConfig) -> WindowId {
        self.open_window_with_token(config).0
    }

    /// 通过真实 [`WindowLaunchToken`] 配对流程打开新窗口，同时返回配对令牌。
    pub fn open_window_with_token(
        &mut self,
        mut config: WindowConfig,
    ) -> (WindowId, WindowLaunchToken) {
        let token = config
            .launch_token
            .unwrap_or_else(|| self.coordinator.allocate_launch_token());
        config.launch_token = Some(token);
        self.coordinator.queue_window(config);

        // 通过真实 take_pending_window_by_token -> register_headless_window_by_token 精确按令牌配对。
        let popped = self
            .coordinator
            .take_pending_window_by_token(token)
            .expect("just queued window request");
        let id = self.allocate_window_id();
        let paired = self
            .coordinator
            .register_headless_window_by_token(id, token);
        if paired.is_none() {
            self.coordinator.register_headless_window(id, popped);
        }
        self.sync_single_window_scale_from_monitors(id);
        (id, token)
    }

    /// 便捷创建指定 [`GhostPurpose`] 的幽灵窗（无激活、置顶、穿透、透明表面）。
    pub fn spawn_ghost_window(
        &mut self,
        purpose: GhostPurpose,
        title: impl Into<String>,
        bounds: ScreenRect,
    ) -> WindowId {
        let config = WindowConfig {
            title: title.into(),
            width: bounds.width.max(1),
            height: bounds.height.max(1),
            visible: true,
            decorations: false,
            surface_alpha: SurfaceAlpha::PreMultiplied,
            position: WindowPosition::Physical {
                x: bounds.x,
                y: bounds.y,
            },
            role: WindowRole::Ghost,
            floating_policy: FloatingWindowPolicy::ghost_with_purpose(purpose),
            ghost_purpose: Some(purpose),
            ..WindowConfig::default()
        };
        self.open_window(config)
    }

    /// 便捷创建悬浮浮岛窗口（`WindowRole::FloatingIsland`）。
    pub fn spawn_floating_island(
        &mut self,
        title: impl Into<String>,
        bounds: ScreenRect,
    ) -> WindowId {
        let config = WindowConfig {
            title: title.into(),
            width: bounds.width.max(1),
            height: bounds.height.max(1),
            visible: true,
            decorations: false,
            surface_alpha: SurfaceAlpha::PreMultiplied,
            position: WindowPosition::Physical {
                x: bounds.x,
                y: bounds.y,
            },
            role: WindowRole::FloatingIsland,
            floating_policy: FloatingWindowPolicy::floating_island_default(),
            ghost_purpose: None,
            ..WindowConfig::default()
        };
        self.open_window(config)
    }

    /// 更新指定窗口在屏幕物理坐标系中的左上角原点并同步对应显示器 DPI 缩放。
    pub fn set_window_screen_origin(&mut self, id: WindowId, origin: (i32, i32)) -> bool {
        let ok = self.coordinator.set_window_screen_origin(id, origin);
        if ok {
            self.sync_single_window_scale_from_monitors(id);
        }
        ok
    }

    /// 显式设置指定窗口的操作系统 DPI 缩放比例。
    pub fn set_window_os_scale(&mut self, id: WindowId, os_scale: f32) -> bool {
        self.coordinator.set_window_os_scale(id, os_scale)
    }

    /// 模拟指定窗口获取焦点（`no_activate` 浮窗会自动保持非激活）。
    pub fn focus_window(&mut self, id: WindowId) {
        self.coordinator.simulate_window_focus_event(id, true);
        if self.coordinator.focused_window_id() == Some(id) {
            self.active_window_id = id;
        }
    }

    /// 预约帧尾回收空副窗（禁止用于回收主窗口）。
    pub fn schedule_empty_secondary_close(&mut self, id: WindowId) -> bool {
        if id == self.primary_window_id {
            return false;
        }
        self.coordinator.schedule_deferred_window_close(id)
    }

    /// 立即关闭指定窗口并回收其离屏渲染表面。
    pub fn close_window(&mut self, id: WindowId) -> bool {
        let closed = self.coordinator.close_window(id);
        if closed {
            self.prune_closed_window_state();
        }
        closed
    }

    /// 排空全部窗口命令、按 [`WindowLaunchToken`] 具象化待建窗口并执行帧尾延迟关窗回收。
    ///
    /// 返回本次新具象化创建的窗口 ID 列表。
    pub fn pump_pending_windows(&mut self) -> Vec<WindowId> {
        let existing_ids = self.window_ids();
        for id in existing_ids {
            let _ = self.coordinator.route_window_commands(id);
        }

        let mut spawned = Vec::new();
        while let Some(config) = PlatformApp::take_window_request(&mut self.coordinator) {
            let id = self.allocate_window_id();
            if let Some(token) = config.launch_token {
                if self
                    .coordinator
                    .register_headless_window_by_token(id, token)
                    .is_none()
                {
                    self.coordinator.register_headless_window(id, config);
                }
            } else {
                self.coordinator.register_headless_window(id, config);
            }
            self.sync_single_window_scale_from_monitors(id);
            spawned.push(id);
        }

        let _ = self.coordinator.drain_deferred_window_closes();
        self.prune_closed_window_state();
        spawned
    }

    /// 推进所有已注册窗口一帧，并自动排空待建窗队列与帧尾空副窗回收。
    pub fn step_frame(&mut self, dt: f32) -> Vec<(WindowId, DirtyFlags, FrameReport)> {
        let ids = self.window_ids();
        let mut reports = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some((dirty, mut report)) = self.coordinator.step_headless_frame(id, dt) {
                if !report.atlas_uploads.is_empty() {
                    let uploads = core::mem::take(&mut report.atlas_uploads);
                    if let Some(ctx) = self.coordinator.registry_mut().get_mut(id) {
                        ctx.runtime.requeue_atlas_uploads(uploads);
                    }
                }
                reports.push((id, dirty, report));
            }
        }
        let _ = self.pump_pending_windows();
        reports
    }

    /// 以固定帧步长（`1.0 / 60.0` 秒）确定性推进 `ms` 毫秒并逐帧驱动全部窗口，绝不调用 `sleep`。
    pub fn advance_ms(&mut self, ms: u64) -> ClockAdvanceReport {
        let mut step_dts = Vec::new();
        let report = self.clock.advance_ms_with(ms, |dt| step_dts.push(dt));
        for dt in step_dts {
            for (id, _, frame_report) in self.step_frame(dt) {
                if !frame_report.atlas_uploads.is_empty() {
                    if let Some(ctx) = self.coordinator.registry_mut().get_mut(id) {
                        ctx.runtime
                            .requeue_atlas_uploads(frame_report.atlas_uploads);
                    }
                }
            }
        }
        report
    }

    /// 执行一条分阶段有状态手势动作，全链路穿透真实 [`AppRuntime`] 与多窗坐标映射。
    pub fn gesture(
        &mut self,
        action: StagedGestureAction,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        match action {
            StagedGestureAction::Begin { target, button } => {
                self.gesture_begin_with_button(target, button)
            }
            StagedGestureAction::Move { target, steps } => self.gesture_move(target, steps),
            StagedGestureAction::Hover { ms } => self.gesture_hover(ms),
            StagedGestureAction::Modifier {
                alt,
                ctrl,
                shift,
                meta,
            } => self.gesture_modifier(Modifiers {
                shift,
                ctrl,
                alt,
                meta,
            }),
            StagedGestureAction::Key { key, pressed } => self.gesture_key(&key, pressed),
            StagedGestureAction::Wheel { dx, dy } => self.gesture_wheel(dx, dy),
            StagedGestureAction::Status => Ok(self.gesture_status()),
            StagedGestureAction::Commit => self.gesture_commit(),
            StagedGestureAction::Cancel => self.gesture_cancel(),
        }
    }

    /// 开启有状态手势会话（左键默认）。
    pub fn gesture_begin(
        &mut self,
        target: SemanticAnchorTarget,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gesture_begin_with_button(target, GesturePointerButton::Left)
    }

    /// 使用指定鼠标按键开启有状态手势会话。
    pub fn gesture_begin_with_button(
        &mut self,
        target: SemanticAnchorTarget,
        button: GesturePointerButton,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let target_window = self.target_window_for(&target);
        self.active_window_id = target_window;

        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(target_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures
                .begin(&target, button, &mut ctx.runtime, &mut self.clock)?
        };

        if button == GesturePointerButton::Left {
            self.virtual_dnd.set_left_button_down(true);
        }
        self.sync_dnd_pointer_from_local(target_window, outcome.pointer);
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 在活跃手势会话中按分段步数平滑移动指针至目标（支持同窗锚点、跨窗锚点与窗外相对坐标）。
    pub fn gesture_move(
        &mut self,
        target: SemanticAnchorTarget,
        steps: usize,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mapped_target = self.map_target_into_window(&target, session_window)?;

        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures
                .move_to(&mapped_target, steps, &mut ctx.runtime, &mut self.clock)?
        };

        if self.coordinator.active_cross_window_drag_route().is_some() {
            let dt = (outcome.advanced_ms as f32) / 1000.0;
            let _ = self.coordinator.process_cross_window_drag_move(
                session_window,
                outcome.pointer,
                dt,
            );
        }

        self.sync_dnd_pointer_from_local(session_window, outcome.pointer);
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 在活跃手势会话中保持当前落点悬停并推进确定性时钟 `ms` 毫秒（同步推进其余窗口，绝不 `sleep`）。
    pub fn gesture_hover(&mut self, ms: u64) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures.hover(ms, &mut ctx.runtime, &mut self.clock)?
        };

        let frame_dt = self.clock.frame_dt_secs();
        let other_ids: Vec<WindowId> = self
            .window_ids()
            .into_iter()
            .filter(|&id| id != session_window)
            .collect();
        for _ in 0..outcome.frames_stepped {
            for id in &other_ids {
                if let Some((_, frame_report)) = self.coordinator.step_headless_frame(*id, frame_dt)
                {
                    if !frame_report.atlas_uploads.is_empty() {
                        if let Some(ctx) = self.coordinator.registry_mut().get_mut(*id) {
                            ctx.runtime
                                .requeue_atlas_uploads(frame_report.atlas_uploads);
                        }
                    }
                }
            }
        }
        if self.coordinator.active_cross_window_drag_route().is_some() {
            let _ = self.coordinator.process_cross_window_drag_move(
                session_window,
                outcome.pointer,
                (ms as f32) / 1000.0,
            );
        }

        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 在活跃手势会话中切换键盘修饰键状态并同步至 [`VirtualPlatformDnD`]。
    pub fn gesture_modifier(
        &mut self,
        modifiers: Modifiers,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures
                .set_modifiers(modifiers, &mut ctx.runtime, &mut self.clock)?
        };
        self.virtual_dnd
            .set_modifiers(to_platform_modifiers(modifiers));
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 在活跃手势会话中派发按键事件。
    pub fn gesture_key(
        &mut self,
        key: &str,
        pressed: bool,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures
                .key(key, pressed, &mut ctx.runtime, &mut self.clock)?
        };
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 在活跃手势会话中派发滚轮增量。
    pub fn gesture_wheel(
        &mut self,
        dx: f32,
        dy: f32,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures
                .wheel(dx, dy, &mut ctx.runtime, &mut self.clock)?
        };
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 严格只读采样当前多窗手势状态，绝不结束手势也不触发 `settle`。
    #[must_use]
    pub fn gesture_status(&self) -> GestureStepOutcome {
        let session_window = self.current_gesture_window();
        let mut outcome = if let Some(ctx) = self.coordinator.registry().get(session_window) {
            self.gestures.status(&ctx.runtime)
        } else {
            GestureStepOutcome {
                session_id: self
                    .gestures
                    .active_session()
                    .map(|s| s.session_id().to_owned()),
                action: "status",
                pointer: Vec2::ZERO,
                dirty: DirtyFlags::NONE,
                advanced_ms: 0,
                frames_stepped: 0,
                preempted_orphan: None,
                snapshot: DragDiagnosticsSnapshot::default(),
            }
        };
        outcome.snapshot = self.drag_snapshot();
        outcome
    }

    /// 提交当前活跃手势并释放指针。
    pub fn gesture_commit(&mut self) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures.commit(&mut ctx.runtime, &mut self.clock)?
        };
        self.virtual_dnd.set_left_button_down(false);
        self.virtual_dnd.set_modifiers(PlatformModifiers::default());
        if self.coordinator.active_cross_window_drag_route().is_some() {
            let _ = self.coordinator.finish_cross_window_drag(false);
        }
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 显式取消当前活跃手势并执行安全回滚。
    pub fn gesture_cancel(&mut self) -> Result<GestureStepOutcome, GestureSessionError> {
        let session_window = self.current_gesture_window();
        let mut outcome = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(session_window)
                .ok_or(GestureSessionError::NoActiveSession)?;
            self.gestures.cancel(&mut ctx.runtime, &mut self.clock)?
        };
        self.virtual_dnd.set_left_button_down(false);
        self.virtual_dnd.set_modifiers(PlatformModifiers::default());
        let _ = self.coordinator.force_cancel_drag_session();
        let _ = self.pump_pending_windows();
        outcome.snapshot = self.drag_snapshot();
        Ok(outcome)
    }

    /// 轮询活跃手势租约超时并在过期时自动回滚。
    pub fn poll_gesture_lease(&mut self) -> Option<GestureTermination> {
        let session_window = self.current_gesture_window();
        let term = {
            let ctx = self.coordinator.registry_mut().get_mut(session_window)?;
            self.gestures.poll_lease(&mut ctx.runtime, &mut self.clock)
        };
        if term.is_some() {
            self.virtual_dnd.set_left_button_down(false);
            let _ = self.coordinator.force_cancel_drag_session();
            let _ = self.pump_pending_windows();
        }
        term
    }

    /// 模拟真机物理鼠标按下事件以抢占取消活跃手势会话。
    pub fn preempt_gesture_by_physical_pointer_down(&mut self) -> Option<GestureTermination> {
        let session_window = self.current_gesture_window();
        let term = {
            let ctx = self.coordinator.registry_mut().get_mut(session_window)?;
            self.gestures
                .on_physical_pointer_down(&mut ctx.runtime, &mut self.clock)
        };
        if term.is_some() {
            self.virtual_dnd.set_left_button_down(false);
            let _ = self.coordinator.force_cancel_drag_session();
            let _ = self.pump_pending_windows();
        }
        term
    }

    /// 模拟真机物理按键事件（`Esc` 时抢占取消活跃手势会话）。
    pub fn preempt_gesture_by_physical_key_down(
        &mut self,
        key: AppKey,
    ) -> Option<GestureTermination> {
        let session_window = self.current_gesture_window();
        let term = {
            let ctx = self.coordinator.registry_mut().get_mut(session_window)?;
            self.gestures
                .on_physical_key_down(key, &mut ctx.runtime, &mut self.clock)
        };
        if term.is_some() {
            self.virtual_dnd.set_left_button_down(false);
            let _ = self.coordinator.force_cancel_drag_session();
            let _ = self.pump_pending_windows();
        }
        term
    }

    /// 同步设置诊断快照中的嵌套工作台面包屑路径。
    pub fn set_nesting_breadcrumb(&mut self, breadcrumb: Vec<String>) {
        self.nesting_breadcrumb = breadcrumb;
    }

    /// 同步设置诊断快照中的停靠预测候选覆盖值。
    pub fn set_dock_candidate(&mut self, candidate: Option<DockCandidateSnapshot>) {
        self.dock_candidate_override = candidate;
    }

    /// 同步设置诊断快照中的落点协商结果覆盖值。
    pub fn set_drop_negotiation(&mut self, negotiation: Option<DropNegotiationSnapshot>) {
        self.drop_negotiation_override = negotiation;
    }

    /// 清除全部显式诊断覆盖字段。
    pub fn clear_diagnostic_overrides(&mut self) {
        self.nesting_breadcrumb.clear();
        self.dock_candidate_override = None;
        self.drop_negotiation_override = None;
        self.hud_text_override = None;
        self.hud_position_override = None;
    }

    /// 将 [`crate::WorkspaceDragCoordinator`] 的单步更新同步到虚拟桌面诊断快照与幽灵窗。
    pub fn sync_workspace_drag_update(&mut self, update: &DragCoordinatorUpdate) {
        self.nesting_breadcrumb = update
            .breadcrumb
            .as_ref()
            .map(|bc| bc.segments.clone())
            .unwrap_or_default();

        self.dock_candidate_override = match &update.tab_phase {
            Some(TabDragPhase::LiveDockPreview {
                target_window_id,
                hit,
                ..
            }) => {
                let (zone, target_node) = match hit.candidate {
                    DockCandidate::TabBarInsert {
                        target_group_id, ..
                    } => ("tabBar".to_owned(), Some(target_group_id.raw())),
                    DockCandidate::Nest {
                        target_group_id, ..
                    } => ("nest".to_owned(), Some(target_group_id.raw())),
                    DockCandidate::EdgeSplit {
                        target_group_id,
                        edge,
                        ..
                    } => (
                        workspace_edge_name(edge, false).to_owned(),
                        Some(target_group_id.raw()),
                    ),
                    DockCandidate::RootEdge { edge, .. } => {
                        (workspace_edge_name(edge, true).to_owned(), None)
                    }
                    DockCandidate::CenterMerge {
                        target_group_id, ..
                    } => ("center".to_owned(), Some(target_group_id.raw())),
                    DockCandidate::NoOp => ("noOp".to_owned(), None),
                    DockCandidate::TearOut => ("tearOut".to_owned(), None),
                    DockCandidate::UpgradeToWindowMove { .. } => {
                        ("upgradeToWindowMove".to_owned(), None)
                    }
                };
                Some(DockCandidateSnapshot {
                    target_window: Some(target_window_id.raw()),
                    target_node,
                    zone,
                    preview_bounds: None,
                })
            }
            Some(TabDragPhase::TearOutPreview { outline_rect }) => Some(DockCandidateSnapshot {
                target_window: None,
                target_node: None,
                zone: "tearOut".to_owned(),
                preview_bounds: Some([
                    outline_rect.x as f32,
                    outline_rect.y as f32,
                    (outline_rect.x + outline_rect.width) as f32,
                    (outline_rect.y + outline_rect.height) as f32,
                ]),
            }),
            Some(TabDragPhase::SameGroupReorder {
                window_id,
                group_id,
                ..
            }) => Some(DockCandidateSnapshot {
                target_window: Some(window_id.raw()),
                target_node: Some(group_id.raw()),
                zone: "tabBar".to_owned(),
                preview_bounds: None,
            }),
            Some(TabDragPhase::UpgradedToWindowMove { window_id, .. }) => {
                Some(DockCandidateSnapshot {
                    target_window: Some(window_id.raw()),
                    target_node: None,
                    zone: "upgradeToWindowMove".to_owned(),
                    preview_bounds: None,
                })
            }
            None => None,
        };

        if let Some(ref directive) = update.ghost_directive {
            self.hud_text_override = directive
                .hud_layout
                .as_ref()
                .map(|hud| {
                    if let Some(ref sec) = hud.secondary_label {
                        format!("{} | {}", hud.primary_label, sec)
                    } else {
                        hud.primary_label.clone()
                    }
                })
                .or_else(|| Some(directive.title.clone()));
            self.hud_position_override = Some([directive.rect.x as f32, directive.rect.y as f32]);
        } else {
            self.hud_text_override = None;
            self.hud_position_override = None;
        }
    }

    /// 采集完整多窗只读 [`DragDiagnosticsSnapshot`]，绝不结束活跃手势或抹掉瞬态预览。
    #[must_use]
    pub fn drag_snapshot(&self) -> DragDiagnosticsSnapshot {
        let ordered = self.ordered_windows();
        let session_window = self.current_gesture_window();

        let pointer_screen_vec = if let Some(session) = self.gestures.active_session() {
            self.coordinator
                .local_to_screen_physical(WindowId(session.window_id()), session.pointer())
                .unwrap_or(session.pointer())
        } else if let Some(route) = self.coordinator.active_cross_window_drag_route() {
            route.screen_physical
        } else {
            let (cx, cy) = self.virtual_dnd.cursor_screen();
            if cx != 0 || cy != 0 {
                Vec2::new(cx as f32, cy as f32)
            } else if let Some(ctx) = self.coordinator.registry().get(session_window) {
                ctx.local_to_screen_physical(ctx.runtime.context().pointer)
            } else {
                Vec2::ZERO
            }
        };

        let probe_x = pointer_screen_vec.x.round() as i32;
        let probe_y = pointer_screen_vec.y.round() as i32;
        let filter = ZOrderProbeFilter::for_current_process();
        let z_hit = self
            .virtual_dnd
            .probe_topmost_window_at_point(probe_x, probe_y, &filter);
        let occluded_by_external = self.virtual_dnd.is_occluded_by_external()
            || matches!(z_hit, ZOrderHitTarget::ExternalWindow { .. });

        let (hit_window, hit_local) = if occluded_by_external {
            (None, None)
        } else if let Some((win_id, local)) =
            self.coordinator.hit_test_screen_window(pointer_screen_vec)
        {
            (Some(win_id.0), Some([local.x, local.y]))
        } else {
            (None, None)
        };

        let active_drag_kind = match self.coordinator.active_drag_kind() {
            ActiveDragKind::DataDrag { .. } => Some("data".to_owned()),
            ActiveDragKind::TabDrag { .. } => Some("tab".to_owned()),
            ActiveDragKind::WindowDrag { .. } => Some("window".to_owned()),
            ActiveDragKind::SplitResizeDrag { .. } => Some("splitter".to_owned()),
            ActiveDragKind::MarqueeSelect { .. } => Some("marquee".to_owned()),
            ActiveDragKind::None => {
                let is_dragging = self
                    .coordinator
                    .registry()
                    .get(session_window)
                    .is_some_and(|ctx| ctx.runtime.router().pointer().is_dragging());
                if is_dragging {
                    Some("pointer".to_owned())
                } else if self.gestures.is_active() {
                    Some("gesturePending".to_owned())
                } else {
                    None
                }
            }
        };

        let modifiers = self
            .gestures
            .active_session()
            .map(|s| DragModifiersSnapshot::from(s.modifiers()))
            .unwrap_or_else(|| from_platform_modifiers(self.virtual_dnd.modifiers()));

        let dock_candidate = self.dock_candidate_override.clone().or_else(|| {
            let route = self.coordinator.active_cross_window_drag_route()?;
            if let Some(ref target) = route.target {
                let rect = target.preview_rect;
                let preview_bounds = if rect.is_empty() {
                    None
                } else {
                    Some([
                        rect.origin.x,
                        rect.origin.y,
                        rect.origin.x + rect.size.x,
                        rect.origin.y + rect.size.y,
                    ])
                };
                Some(DockCandidateSnapshot {
                    target_window: target.window_id,
                    target_node: target.pane_id,
                    zone: widget_dock_zone_name(target.kind).to_owned(),
                    preview_bounds,
                })
            } else if route.tear_out {
                Some(DockCandidateSnapshot {
                    target_window: None,
                    target_node: None,
                    zone: "tearOut".to_owned(),
                    preview_bounds: None,
                })
            } else {
                None
            }
        });

        let drop_negotiation = self.drop_negotiation_override.clone().or_else(|| {
            if occluded_by_external {
                let feedback = self.virtual_dnd.probe_external_drag_feedback(
                    (probe_x, probe_y),
                    self.virtual_dnd.current_process_integrity(),
                    FileDragEffect::None,
                    &filter,
                );
                let (decision, reason) = match feedback.reject_reason {
                    Some(ExternalDropRejectReason::UipiElevationBlocked) => {
                        ("reject".to_owned(), Some("uipiElevationBlocked".to_owned()))
                    }
                    Some(ExternalDropRejectReason::TargetRejected) => {
                        ("reject".to_owned(), Some("targetRejected".to_owned()))
                    }
                    None => ("accept".to_owned(), None),
                };
                Some(DropNegotiationSnapshot {
                    decision,
                    effect: Some("none".to_owned()),
                    reason,
                })
            } else if let Some(route) = self.coordinator.active_cross_window_drag_route() {
                route.target.as_ref().map(|target| {
                    let decision = match target.semantic {
                        DockDropSemantic::Allowed | DockDropSemantic::NestArmed => "accept",
                        DockDropSemantic::Blocked => "reject",
                    };
                    DropNegotiationSnapshot {
                        decision: decision.to_owned(),
                        effect: Some("move".to_owned()),
                        reason: if target.hint.is_empty() {
                            None
                        } else {
                            Some(target.hint.clone())
                        },
                    }
                })
            } else {
                None
            }
        });

        let (hud_text, hud_position) =
            if self.hud_text_override.is_some() || self.hud_position_override.is_some() {
                (self.hud_text_override.clone(), self.hud_position_override)
            } else if let Some(spec) = self.coordinator.active_drag_hud() {
                let layout = build_drag_hud_layout(spec);
                let pos = self
                    .coordinator
                    .drag_proxy_ghost()
                    .map(|g| [g.outer_rect.x as f32, g.outer_rect.y as f32]);
                (Some(layout.primary_label), pos)
            } else if let Some(ghost) = self.coordinator.drag_proxy_ghost() {
                if ghost.visible {
                    (
                        Some(ghost.title.clone()),
                        Some([ghost.outer_rect.x as f32, ghost.outer_rect.y as f32]),
                    )
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

        let windows = ordered
            .iter()
            .map(|rec| DragWindowSummary {
                id: rec.id.0,
                title: rec.title.clone(),
                purpose: purpose_name(rec.id, self.primary_window_id, rec.role, rec.ghost_purpose)
                    .to_owned(),
                bounds: [
                    rec.bounds.x as f32,
                    rec.bounds.y as f32,
                    (rec.bounds.x + rec.bounds.width as i32) as f32,
                    (rec.bounds.y + rec.bounds.height as i32) as f32,
                ],
                z_order: rec.z_order,
                visible: rec.visible,
                focused: rec.focused,
            })
            .collect();

        DragDiagnosticsSnapshot {
            session_id: self
                .gestures
                .active_session()
                .map(|s| s.session_id().to_owned()),
            active_drag_kind,
            pointer_screen: [pointer_screen_vec.x, pointer_screen_vec.y],
            hit_window,
            hit_local,
            occluded_by_external,
            modifiers,
            nesting_breadcrumb: self.nesting_breadcrumb.clone(),
            dock_candidate,
            drop_negotiation,
            hud_text,
            hud_position,
            windows,
        }
    }

    /// 计算当前虚拟桌面合成图的画布边界与全部窗口 Z 序元数据（L2 与 L3 均可用）。
    #[must_use]
    pub fn desktop_composite_metadata(&self) -> DesktopCompositeMetadata {
        let ordered = self.ordered_windows();
        let (origin_x, origin_y, canvas_width, canvas_height) =
            self.compute_composite_canvas(&ordered);
        let windows = ordered
            .iter()
            .map(|rec| {
                let cx = (rec.bounds.x - origin_x).max(0) as u32;
                let cy = (rec.bounds.y - origin_y).max(0) as u32;
                DesktopWindowCompositeEntry {
                    id: rec.id.0,
                    title: rec.title.clone(),
                    role: role_name(rec.role).to_owned(),
                    purpose: purpose_name(
                        rec.id,
                        self.primary_window_id,
                        rec.role,
                        rec.ghost_purpose,
                    )
                    .to_owned(),
                    bounds: [
                        rec.bounds.x,
                        rec.bounds.y,
                        rec.bounds.width as i32,
                        rec.bounds.height as i32,
                    ],
                    canvas_rect: [cx, cy, rec.bounds.width, rec.bounds.height],
                    visible: rec.visible,
                    z_index: rec.z_order,
                }
            })
            .collect();

        DesktopCompositeMetadata {
            canvas_width,
            canvas_height,
            origin_x,
            origin_y,
            windows,
        }
    }

    /// 在 L3 离屏 Vulkan 模式下渲染指定单窗并返回 RGBA8 图像（按需创建窗口独立离屏表面）。
    #[cfg(feature = "offscreen")]
    pub fn render_window(&mut self, id: WindowId) -> Result<RgbaImage, String> {
        if !self.offscreen_enabled {
            self.enable_offscreen().map_err(|e| e.to_string())?;
        }
        let (width, height) = {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(id)
                .ok_or_else(|| format!("window {} not found", id.0))?;
            let phys = ctx.runtime.context().physical_viewport();
            let mut bounds = ctx.outer_bounds();
            let phys_w = phys.x.round() as u32;
            let phys_h = phys.y.round() as u32;
            if phys_w > 0 && phys_h > 0 && (bounds.width != phys_w || bounds.height != phys_h) {
                bounds.width = phys_w;
                bounds.height = phys_h;
                ctx.set_outer_bounds(bounds);
            }
            (bounds.width.max(1), bounds.height.max(1))
        };

        if !self.offscreen_surfaces.contains_key(&id) {
            let ctx = self
                .coordinator
                .registry_mut()
                .get_mut(id)
                .ok_or_else(|| format!("window {} not found", id.0))?;
            let surface = OffscreenSurface::try_new(width, height, &mut ctx.runtime)
                .map_err(|e| e.to_string())?;
            self.offscreen_surfaces.insert(id, surface);
        }

        let surface = self
            .offscreen_surfaces
            .get_mut(&id)
            .ok_or_else(|| format!("offscreen surface missing for window {}", id.0))?;
        surface.resize(width, height)?;
        let ctx = self
            .coordinator
            .registry_mut()
            .get_mut(id)
            .ok_or_else(|| format!("window {} not found", id.0))?;
        surface.render_runtime(&mut ctx.runtime)
    }

    /// 在 L3 离屏 Vulkan 模式下按虚拟屏幕坐标系与真实 Z 序合成全部可见窗口，返回全景图与元数据。
    #[cfg(feature = "offscreen")]
    pub fn render_desktop_composite(&mut self) -> Result<VirtualDesktopComposite, String> {
        let metadata = self.desktop_composite_metadata();
        let mut rendered_layers: Vec<(RgbaImage, ScreenRect)> = Vec::new();
        for entry in &metadata.windows {
            if !entry.visible {
                continue;
            }
            let win_id = WindowId(entry.id);
            let image = self.render_window(win_id)?;
            let rect = ScreenRect::new(
                entry.bounds[0],
                entry.bounds[1],
                entry.bounds[2].max(1) as u32,
                entry.bounds[3].max(1) as u32,
            );
            rendered_layers.push((image, rect));
        }

        let layer_refs: Vec<(&RgbaImage, ScreenRect)> = rendered_layers
            .iter()
            .map(|(img, rect)| (img, *rect))
            .collect();
        let image = composite_rgba_layers(
            (metadata.origin_x, metadata.origin_y),
            (metadata.canvas_width, metadata.canvas_height),
            &layer_refs,
        );

        Ok(VirtualDesktopComposite { image, metadata })
    }

    /// 捕获当前交互阶段快照并追加到内部手势取证包。
    ///
    /// L2 无头模式下记录诊断快照与桌面元数据；L3 离屏模式启用时同步渲染虚拟桌面全景合成图。
    pub fn capture_stage(
        &mut self,
        label: impl Into<String>,
    ) -> Result<&GestureEvidenceStage, String> {
        let label = label.into();
        let clock_ms = self.clock.now_ms();
        let snapshot = self.drag_snapshot();

        #[cfg(feature = "offscreen")]
        if self.offscreen_enabled {
            let composite = self.render_desktop_composite()?;
            return Ok(self.evidence.push_visual_stage(
                label,
                clock_ms,
                snapshot,
                Some(composite.metadata),
                composite.image,
            ));
        }

        let composite_metadata = Some(self.desktop_composite_metadata());
        Ok(self
            .evidence
            .push_state_stage(label, clock_ms, snapshot, composite_metadata))
    }

    /// 在 L3 离屏模式下捕获指定单窗图像与当前诊断快照并追加到手势取证包。
    #[cfg(feature = "offscreen")]
    pub fn capture_window_stage(
        &mut self,
        window_id: WindowId,
        label: impl Into<String>,
    ) -> Result<&GestureEvidenceStage, String> {
        let label = label.into();
        let clock_ms = self.clock.now_ms();
        let snapshot = self.drag_snapshot();
        let composite_metadata = Some(self.desktop_composite_metadata());
        let image = self.render_window(window_id)?;
        Ok(self
            .evidence
            .push_visual_stage(label, clock_ms, snapshot, composite_metadata, image))
    }

    /// 只读借用内部手势取证包 [`GestureEvidenceBundle`]。
    #[must_use]
    pub const fn evidence_bundle(&self) -> &GestureEvidenceBundle {
        &self.evidence
    }

    /// 可变借用内部手势取证包 [`GestureEvidenceBundle`]。
    pub fn evidence_bundle_mut(&mut self) -> &mut GestureEvidenceBundle {
        &mut self.evidence
    }

    /// 将手势取证包按编号顺序落盘到指定目录（`01_<label>.png` + `01_<label>.json`）。
    pub fn dump_evidence_bundle(&self, dir: impl AsRef<Path>) -> Result<Vec<PathBuf>, String> {
        self.evidence.dump_to_dir(dir)
    }

    fn allocate_window_id(&mut self) -> WindowId {
        let id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1).max(2);
        id
    }

    fn current_gesture_window(&self) -> WindowId {
        self.gestures
            .active_session()
            .map(|s| WindowId(s.window_id()))
            .filter(|id| self.coordinator.registry().get(*id).is_some())
            .unwrap_or(self.active_window_id)
    }

    fn target_window_for(&self, target: &SemanticAnchorTarget) -> WindowId {
        let requested = match target {
            SemanticAnchorTarget::Node { window, .. } => window.map(WindowId),
            SemanticAnchorTarget::OutsideWindow { window, .. }
            | SemanticAnchorTarget::RawWindowPoint { window, .. } => Some(WindowId(*window)),
        };
        requested
            .filter(|id| self.coordinator.registry().get(*id).is_some())
            .unwrap_or(self.active_window_id)
    }

    fn map_target_into_window(
        &self,
        target: &SemanticAnchorTarget,
        session_window: WindowId,
    ) -> Result<SemanticAnchorTarget, GestureSessionError> {
        let target_window = self.target_window_for(target);
        if target_window == session_window {
            return Ok(target.clone());
        }
        let other_ctx = self
            .coordinator
            .registry()
            .get(target_window)
            .ok_or(GestureSessionError::NoActiveSession)?;
        let local_in_other = self.gestures.resolve_target(target, &other_ctx.runtime)?;
        let screen_physical = self
            .coordinator
            .local_to_screen_physical(target_window, local_in_other)
            .unwrap_or(local_in_other);
        let local_in_session = self
            .coordinator
            .screen_physical_to_window_local(session_window, screen_physical)
            .unwrap_or(screen_physical);
        Ok(SemanticAnchorTarget::raw_window_point(
            session_window.0,
            local_in_session.x,
            local_in_session.y,
        ))
    }

    fn sync_dnd_pointer_from_local(&self, window_id: WindowId, local: Vec2) {
        let screen = self
            .coordinator
            .local_to_screen_physical(window_id, local)
            .unwrap_or(local);
        let sx = screen.x.round() as i32;
        let sy = screen.y.round() as i32;
        self.virtual_dnd.set_cursor_screen((sx, sy));
        if let Some((hit_id, _)) = self.coordinator.hit_test_screen_window(screen) {
            if let Some(bounds) = self.coordinator.outer_bounds(hit_id) {
                self.virtual_dnd
                    .set_hovered_app_window_with_rect(Some(hit_id.0 as isize), bounds);
            } else {
                self.virtual_dnd
                    .set_hovered_app_window(Some(hit_id.0 as isize));
            }
        } else {
            self.virtual_dnd.set_hovered_app_window(None);
        }
    }

    fn sync_window_scales_from_monitors(&mut self) {
        let ids = self.window_ids();
        for id in ids {
            self.sync_single_window_scale_from_monitors(id);
        }
    }

    fn sync_single_window_scale_from_monitors(&mut self, id: WindowId) {
        let Some(bounds) = self.coordinator.outer_bounds(id) else {
            return;
        };
        let cx = i64::from(bounds.x) + i64::from(bounds.width) / 2;
        let cy = i64::from(bounds.y) + i64::from(bounds.height) / 2;
        if let Some(monitor) = self.monitors.iter().find(|m| {
            let b = m.monitor_bounds;
            cx >= i64::from(b.x)
                && cx < i64::from(b.x) + i64::from(b.width)
                && cy >= i64::from(b.y)
                && cy < i64::from(b.y) + i64::from(b.height)
        }) {
            let scale = monitor.scale_factor as f32;
            if scale.is_finite() && scale > 0.0 {
                let _ = self.coordinator.set_window_os_scale(id, scale);
            }
        }
    }

    fn prune_closed_window_state(&mut self) {
        #[cfg(feature = "offscreen")]
        {
            let alive: Vec<WindowId> = self.window_ids();
            self.offscreen_surfaces.retain(|id, _| alive.contains(id));
        }
        if self
            .coordinator
            .registry()
            .get(self.active_window_id)
            .is_none()
        {
            self.active_window_id = self
                .coordinator
                .registry()
                .primary()
                .unwrap_or(self.primary_window_id);
        }
    }

    fn ordered_windows(&self) -> Vec<OrderedWindowRecord> {
        let focused_id = self.coordinator.focused_window_id();
        let mut records: Vec<(u8, usize, OrderedWindowRecord)> = self
            .coordinator
            .registry()
            .iter()
            .enumerate()
            .map(|(idx, slot)| {
                let id = slot.id;
                let role = self
                    .coordinator
                    .window_role(id)
                    .unwrap_or(slot.context.config.role);
                let ghost_purpose = self.coordinator.ghost_purpose(id);
                let bounds = self
                    .coordinator
                    .outer_bounds(id)
                    .unwrap_or_else(|| slot.context.outer_bounds());
                let visible = self.coordinator.window_visible(id).unwrap_or(slot.visible);
                let focused = focused_id == Some(id);
                let tier = window_z_tier(role, ghost_purpose, focused);
                (
                    tier,
                    idx,
                    OrderedWindowRecord {
                        id,
                        title: slot.context.config.title.clone(),
                        role,
                        ghost_purpose,
                        bounds,
                        visible,
                        focused,
                        z_order: 0,
                    },
                )
            })
            .collect();

        records.sort_by_key(|(tier, idx, _)| (*tier, *idx));
        records
            .into_iter()
            .enumerate()
            .map(|(z, (_, _, mut rec))| {
                rec.z_order = z as u32;
                rec
            })
            .collect()
    }

    fn compute_composite_canvas(&self, ordered: &[OrderedWindowRecord]) -> (i32, i32, u32, u32) {
        let mut min_x = i64::MAX;
        let mut min_y = i64::MAX;
        let mut max_x = i64::MIN;
        let mut max_y = i64::MIN;

        for rec in ordered {
            if !rec.visible || rec.bounds.is_empty() {
                continue;
            }
            let x0 = i64::from(rec.bounds.x);
            let y0 = i64::from(rec.bounds.y);
            let x1 = x0 + i64::from(rec.bounds.width);
            let y1 = y0 + i64::from(rec.bounds.height);
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x1);
            max_y = max_y.max(y1);
        }

        if min_x >= max_x || min_y >= max_y {
            let fallback = self
                .monitors
                .first()
                .map_or(ScreenRect::new(0, 0, 1280, 720), |m| m.monitor_bounds);
            return (
                fallback.x,
                fallback.y,
                fallback.width.max(1),
                fallback.height.max(1),
            );
        }

        let width = (max_x - min_x).clamp(1, i64::from(u32::MAX)) as u32;
        let height = (max_y - min_y).clamp(1, i64::from(u32::MAX)) as u32;
        (min_x as i32, min_y as i32, width, height)
    }
}
