//! 自绘 Fluent 托盘上下文菜单宿主、声明式菜单树映射、DPI 屏内避让定位与交互状态机。

use unbound_gpu::atlas::{AtlasKind, AtlasUpload};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance};
use unbound_icons::{FluentIcon, IconAtlas, IconAtlasFormat};
use unbound_math::{Rect, Vec2};
use unbound_platform::{
    FloatingWindowPolicy, ScreenRect, SurfaceAlpha, TrayCustomMenuRequest, TrayId, TrayMenuAnchor,
    TrayMenuIcon, TrayMenuId, TrayMenuModel, TrayMenuNode, TrayMenuRequestId, TrayThemeMode,
    WindowConfig, WindowId, WindowLaunchToken, WindowRole,
};
use unbound_text::{AtlasTarget, GlyphCache, TextEngine};
use unbound_theme::ThemeKind;
use unbound_theme::typography::font_size;
use unbound_widgets::context_menu::{
    ContextClose, ContextKey, ContextMenuKeyAction, ContextMenuState,
};
use unbound_widgets::menu::{
    CONTEXT_MENU_ITEM_HEIGHT, MENU_PANEL_PADDING, MENU_SEPARATOR_HEIGHT, MenuDesc, MenuItem,
    emit_menu_with_text_ctx, measure_menu_width,
};
use unbound_widgets::shell::WidgetIcon;
use unbound_widgets::{
    ControlState, PointerPhase, SurfaceContext, SurfaceOverride, SurfaceStyle, TextCtx,
};

use crate::tray::ManagedTrayHost;

/// 自绘托盘菜单最小逻辑宽度（dp）。
const TRAY_MENU_MIN_WIDTH: f32 = 180.0;
/// 自绘托盘菜单最大逻辑宽度（dp）。
const TRAY_MENU_MAX_WIDTH: f32 = 360.0;
/// 自绘托盘菜单相对任务栏/锚点边缘的呼吸间距（dp）。
const TRAY_MENU_ANCHOR_GAP_DP: f32 = 6.0;
/// 子菜单展开态顶部合成返回头所占行数（第 0 行为返回项，第 1 行为分隔线）。
const SUBMENU_HEADER_ROWS: usize = 2;
/// 菜单面板在图元发射器中的确定性节点键。
const TRAY_MENU_NODE_KEY: u64 = 0x5452_4159_4D45_4E55;
/// 菜单锚点虚拟节点键。
const TRAY_MENU_ANCHOR_KEY: u64 = 0x5452_4159_414E_4348;

/// 最近一次托盘上下文菜单呈现的实际结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayMenuPresentationOutcome {
    /// 宿主成功认领并通过自绘 Fluent 菜单呈现。
    Custom,
    /// 因退票、认领超时或策略降级，回退至平台原生常规菜单。
    NativeFallback,
    /// 主线程心跳停滞，0ms 短路直弹平台原生急救菜单。
    NativeRescue,
}

/// 宿主尝试呈现单条 [`TrayCustomMenuRequest`] 的执行结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TrayCustomMenuPresentResult {
    /// 成功认领并打开自绘菜单，返回计算得到的屏幕物理像素弹窗矩形。
    PresentedCustom {
        /// 自绘弹窗在虚拟桌面中的物理像素矩形。
        popup_rect: ScreenRect,
    },
    /// 认领时票据已超时或被更新的请求作废，静默放弃且绝不打开自绘窗。
    SupersededOrTimedOut,
    /// 弹窗表面或渲染准备失败，已立即退票回退至原生菜单（0ms 回退）。
    RejectedToNative,
}

/// 与 [`MenuItem`] 树同构的旁路命令索引节点。
#[derive(Clone, Debug, PartialEq, Eq)]
struct TrayMappedNode {
    command_id: Option<TrayMenuId>,
    children: Vec<TrayMappedNode>,
}

/// 由 [`TrayMenuModel`] 转换得到的控件菜单树及任意层级命令反查表。
#[derive(Clone, Debug, PartialEq)]
pub struct TrayMappedMenu {
    items: Vec<MenuItem>,
    nodes: Vec<TrayMappedNode>,
}

impl TrayMappedMenu {
    /// 返回转换后的顶层 [`MenuItem`] 列表。
    #[must_use]
    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    /// 根据当前打开的子菜单路径 `path` 与行索引 `index` 反查对应的 [`TrayMenuId`]。
    ///
    /// - 顶层菜单传入 `path = &[]`；
    /// - 任意层级嵌套子菜单传入从根开始的索引路径 `path` 与当前层级行索引 `index`。
    #[must_use]
    pub fn resolve_command_id(&self, path: &[usize], index: usize) -> Option<TrayMenuId> {
        let mut level: &[TrayMappedNode] = &self.nodes;
        for &step in path {
            level = &level.get(step)?.children;
        }
        level.get(index)?.command_id
    }

    /// 估算顶层菜单在给定缩放比下的合理逻辑尺寸（dp）。
    ///
    /// 高度严格依据 [`CONTEXT_MENU_ITEM_HEIGHT`]、[`MENU_SEPARATOR_HEIGHT`] 与
    /// [`MENU_PANEL_PADDING`] 求和；宽度结合标签、快捷键与子菜单箭头估算并钳制在
    /// `180.0..=360.0` 之间。
    #[must_use]
    pub fn measure_logical_size(&self, scale_factor: f32) -> Vec2 {
        let _ = normalize_scale(scale_factor);
        measure_items_logical_size(&self.items)
    }
}

/// 将托盘菜单节点可选图标 [`TrayMenuIcon`] 转换为自绘菜单控件 [`WidgetIcon`]。
fn map_tray_menu_icon(icon: Option<&TrayMenuIcon>) -> WidgetIcon {
    match icon {
        Some(TrayMenuIcon::Fluent(fluent)) => WidgetIcon::fluent(*fluent),
        Some(TrayMenuIcon::Rgba(frame)) if frame.is_valid() => {
            WidgetIcon::inline_rgba(frame.width, frame.height, frame.rgba.clone())
        }
        Some(TrayMenuIcon::ThemeName(name)) => {
            let trimmed = name.trim();
            if let Some(pascal) = trimmed.strip_prefix("fluent:") {
                FluentIcon::from_name(pascal).map_or(WidgetIcon::None, WidgetIcon::fluent)
            } else {
                WidgetIcon::None
            }
        }
        Some(TrayMenuIcon::Rgba(_)) | None => WidgetIcon::None,
    }
}

/// 递归将 [`TrayMenuNode`] 列表映射为 [`MenuItem`] 与命令反查节点列表。
fn map_nodes(nodes: &[TrayMenuNode]) -> (Vec<MenuItem>, Vec<TrayMappedNode>) {
    let mut items = Vec::with_capacity(nodes.len());
    let mut mapped = Vec::with_capacity(nodes.len());

    for node in nodes {
        match node {
            TrayMenuNode::Action {
                id,
                label,
                enabled,
                shortcut_hint,
                icon,
            } => {
                let mut item = MenuItem::action(label.clone())
                    .with_widget_icon(map_tray_menu_icon(icon.as_ref()));
                if let Some(shortcut) = shortcut_hint {
                    item = item.with_shortcut(shortcut.clone());
                }
                if !enabled {
                    item = item.disabled();
                }
                items.push(item);
                mapped.push(TrayMappedNode {
                    command_id: Some(*id),
                    children: Vec::new(),
                });
            }
            TrayMenuNode::CheckItem {
                id,
                label,
                enabled,
                checked,
                shortcut_hint,
                icon,
            } => {
                let mut item = MenuItem::action(label.clone())
                    .checked(*checked)
                    .with_widget_icon(map_tray_menu_icon(icon.as_ref()));
                if let Some(shortcut) = shortcut_hint {
                    item = item.with_shortcut(shortcut.clone());
                }
                if !enabled {
                    item = item.disabled();
                }
                items.push(item);
                mapped.push(TrayMappedNode {
                    command_id: Some(*id),
                    children: Vec::new(),
                });
            }
            TrayMenuNode::RadioItem {
                id,
                label,
                enabled,
                checked,
                shortcut_hint,
                icon,
                ..
            } => {
                let mut item = MenuItem::action(label.clone())
                    .with_radio(*checked)
                    .with_widget_icon(map_tray_menu_icon(icon.as_ref()));
                if let Some(shortcut) = shortcut_hint {
                    item = item.with_shortcut(shortcut.clone());
                }
                if !enabled {
                    item = item.disabled();
                }
                items.push(item);
                mapped.push(TrayMappedNode {
                    command_id: Some(*id),
                    children: Vec::new(),
                });
            }
            TrayMenuNode::Submenu {
                id,
                label,
                enabled,
                icon,
                children,
            } => {
                let (child_items, child_nodes) = map_nodes(children);
                let mut item = MenuItem::action(label.clone())
                    .with_widget_icon(map_tray_menu_icon(icon.as_ref()))
                    .with_submenu(child_items);
                if !enabled {
                    item = item.disabled();
                }
                items.push(item);
                mapped.push(TrayMappedNode {
                    command_id: Some(*id),
                    children: child_nodes,
                });
            }
            TrayMenuNode::Separator => {
                items.push(MenuItem::separator());
                mapped.push(TrayMappedNode {
                    command_id: None,
                    children: Vec::new(),
                });
            }
        }
    }

    (items, mapped)
}

/// 将声明式 [`TrayMenuModel`] 完整映射为自绘菜单树 [`TrayMappedMenu`]。
#[must_use]
pub fn build_tray_menu_tree(model: &TrayMenuModel) -> TrayMappedMenu {
    let (items, nodes) = map_nodes(&model.items);
    TrayMappedMenu { items, nodes }
}

/// 计算给定 [`MenuItem`] 列表对应的逻辑菜单尺寸（dp）。
fn measure_items_logical_size(items: &[MenuItem]) -> Vec2 {
    let width = measure_menu_width(items, TRAY_MENU_MIN_WIDTH, TRAY_MENU_MAX_WIDTH);
    let mut rows_height = 0.0;
    for item in items {
        if item.separator {
            rows_height += MENU_SEPARATOR_HEIGHT;
        } else {
            rows_height += CONTEXT_MENU_ITEM_HEIGHT;
        }
    }

    let total_height = if rows_height > 0.0 {
        MENU_PANEL_PADDING * 2.0 + rows_height
    } else {
        MENU_PANEL_PADDING * 2.0 + CONTEXT_MENU_ITEM_HEIGHT
    };

    Vec2::new(width, total_height)
}

/// 将托盘菜单外观主题模式与主程序当前 [`ThemeKind`] 解析为实际生效的 [`ThemeKind`]。
#[must_use]
pub const fn resolve_tray_theme_kind(mode: TrayThemeMode, app_theme: ThemeKind) -> ThemeKind {
    match mode {
        TrayThemeMode::Light => ThemeKind::Light,
        TrayThemeMode::Dark => ThemeKind::Dark,
        TrayThemeMode::HighContrast => ThemeKind::HighContrast,
        TrayThemeMode::System => app_theme,
    }
}

/// 将主程序 [`SurfaceContext`] 与托盘主题模式安全收敛为独立浮岛托盘菜单专用 [`SurfaceContext`]。
///
/// - 独立浮岛托盘窗无 DWM 后景模糊，将 [`SurfaceStyle::Acrylic`] 与 [`SurfaceStyle::Translucent`]
///   收敛为 [`SurfaceStyle::Solid`]（100% 不透明 `ACRYLIC_FALLBACK` + `1px FLYOUT_STROKE`），杜绝透底；
/// - 保留 [`SurfaceStyle::Flat`]（扁平无阴影 + `CARD_BORDER`）；
/// - 处于 [`ThemeKind::HighContrast`] 或系统关闭透明效果（`!system_transparency_enabled`）时强制收敛为 [`SurfaceStyle::Solid`]。
#[must_use]
pub const fn resolve_tray_surface_context(
    app_surface_ctx: SurfaceContext,
    theme: TrayThemeMode,
) -> SurfaceContext {
    let resolved_theme = resolve_tray_theme_kind(theme, app_surface_ctx.theme);
    let resolved_style = if matches!(resolved_theme, ThemeKind::HighContrast)
        || !app_surface_ctx.system_transparency_enabled
    {
        SurfaceStyle::Solid
    } else {
        match app_surface_ctx.style {
            SurfaceStyle::Flat => SurfaceStyle::Flat,
            SurfaceStyle::Solid | SurfaceStyle::Acrylic | SurfaceStyle::Translucent => {
                SurfaceStyle::Solid
            }
        }
    };
    SurfaceContext {
        theme: resolved_theme,
        style: resolved_style,
        system_transparency_enabled: app_surface_ctx.system_transparency_enabled,
        corner: app_surface_ctx.corner,
        supports_backdrop: false,
    }
}

/// 同步已打开自绘托盘菜单的主题与表面上下文，返回是否需要标记脏并唤醒预热窗重绘。
pub(crate) fn sync_open_tray_menu_appearance_state(
    tray_menu_host: &mut TrayCustomMenuHost,
    last_surface_ctx: Option<SurfaceContext>,
    surface_ctx: SurfaceContext,
    theme_changed: bool,
) -> bool {
    if !tray_menu_host.is_open() {
        return false;
    }
    let theme_updated =
        theme_changed || last_surface_ctx.is_some_and(|prev| prev.theme != surface_ctx.theme);
    let mut dirty = theme_updated || last_surface_ctx != Some(surface_ctx);
    if theme_updated {
        let tray_mode = crate::tray::tray_theme_mode_from_kind(surface_ctx.theme);
        if tray_menu_host.sync_theme(tray_mode) {
            dirty = true;
        }
    }
    dirty
}

const MAX_TRAY_MENU_POPUP_EXTENT_PX: u32 = 16_384;

/// 归一化显示器 DPI 缩放因子（非有限或越界时回退至 `1.0`）。
#[inline]
fn normalize_scale(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.25 && scale_factor <= 16.0 {
        scale_factor
    } else {
        1.0
    }
}

#[inline]
fn sanitize_logical_extent_to_px(logical: f32, scale: f32) -> u32 {
    if !logical.is_finite() || logical <= 0.0 {
        return 1;
    }
    let scaled = (f64::from(logical) * f64::from(scale)).ceil();
    if !scaled.is_finite() || scaled <= 1.0 {
        return 1;
    }
    scaled.min(f64::from(MAX_TRAY_MENU_POPUP_EXTENT_PX)) as u32
}

/// 按显示器 DPI 与工作区几何计算自绘托盘菜单在屏幕物理坐标系中的弹出矩形。
///
/// - 优先以 `anchor.icon_rect` 作为锚点，根据图标相对工作区的方位自动向工作区内侧展开；
/// - 若无 `icon_rect` 则退回 `anchor.cursor_pos`；
/// - 若提供非空 `anchor.work_area`，最终矩形严格裁剪在工作区内部（不越界、不遮挡任务栏，兼容多屏负坐标）。
#[must_use]
pub fn compute_tray_menu_popup_rect(anchor: &TrayMenuAnchor, logical_size: Vec2) -> ScreenRect {
    let scale = normalize_scale(anchor.scale_factor);
    let raw_w = sanitize_logical_extent_to_px(logical_size.x, scale);
    let raw_h = sanitize_logical_extent_to_px(logical_size.y, scale);

    let work = anchor.work_area.filter(|rect| !rect.is_empty());
    let (popup_w, popup_h) = if let Some(wa) = work {
        (raw_w.min(wa.width).max(1), raw_h.min(wa.height).max(1))
    } else {
        (raw_w.max(1), raw_h.max(1))
    };

    let pw = i64::from(popup_w);
    let ph = i64::from(popup_h);
    let gap = (TRAY_MENU_ANCHOR_GAP_DP * scale).round().max(0.0) as i64;

    let (mut x, mut y) = if let Some(icon) = anchor.icon_rect.filter(|rect| !rect.is_empty()) {
        let icon_x = i64::from(icon.x);
        let icon_y = i64::from(icon.y);
        let icon_w = i64::from(icon.width);
        let icon_h = i64::from(icon.height);
        let icon_cx = icon_x + icon_w / 2;
        let icon_cy = icon_y + icon_h / 2;

        if let Some(wa) = work {
            let wa_top = i64::from(wa.y);
            let wa_bottom = wa_top + i64::from(wa.height);
            let wa_mid_y = wa_top + i64::from(wa.height) / 2;

            let initial_x = icon_cx - pw / 2;
            let initial_y = if icon_y >= wa_bottom || icon_cy >= wa_mid_y {
                // 图标位于底部任务栏或工作区下半部：留出呼吸间距向上展开。
                icon_y.min(wa_bottom) - ph - gap
            } else {
                // 图标位于顶部任务栏或工作区上半部：留出呼吸间距向下展开。
                (icon_y + icon_h).max(wa_top) + gap
            };
            (initial_x, initial_y)
        } else {
            (icon_x, icon_y - ph - gap)
        }
    } else {
        let cx = i64::from(anchor.cursor_pos.0);
        let cy = i64::from(anchor.cursor_pos.1);
        if let Some(wa) = work {
            let wa_right = i64::from(wa.x) + i64::from(wa.width);
            let wa_bottom = i64::from(wa.y) + i64::from(wa.height);
            let initial_x = if cx + pw > wa_right { cx - pw } else { cx };
            let initial_y = if cy + ph > wa_bottom { cy - ph } else { cy };
            (initial_x, initial_y)
        } else {
            (cx, cy)
        }
    };

    if let Some(wa) = work {
        let min_x = i64::from(wa.x);
        let max_x = (i64::from(wa.x) + i64::from(wa.width) - pw).max(min_x);
        let min_y = i64::from(wa.y);
        let max_y = (i64::from(wa.y) + i64::from(wa.height) - ph).max(min_y);
        x = x.clamp(min_x, max_x);
        y = y.clamp(min_y, max_y);
    }

    let clamped_x = x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let clamped_y = y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    ScreenRect::new(clamped_x, clamped_y, popup_w, popup_h)
}

/// 自绘托盘菜单单帧渲染载荷，供窗口运行器上传至预热弹窗 Surface。
#[derive(Clone, Debug)]
pub struct TrayMenuRenderFrame {
    /// 待提交的 GPU 图元实例列表。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 待提交的辅助载荷列表。
    pub payloads: Vec<GpuPayload>,
    /// 本帧新光栅化的字形图集上传批次。
    pub atlas_uploads: Vec<AtlasUpload>,
    /// 当前面板的逻辑尺寸（dp）。
    pub logical_size: Vec2,
    /// 当前面板的 DPI 缩放因子。
    pub scale_factor: f32,
    /// 当前菜单外观主题模式。
    pub theme: TrayThemeMode,
}

/// 活跃自绘托盘菜单会话状态。
#[derive(Clone, Debug)]
struct ActiveTrayMenuSession {
    tray_id: TrayId,
    request_id: TrayMenuRequestId,
    anchor: TrayMenuAnchor,
    mapped_menu: TrayMappedMenu,
    menu_desc: MenuDesc,
    context_state: ContextMenuState,
    popup_rect: ScreenRect,
    theme: TrayThemeMode,
    scale_factor: f32,
    /// 子菜单展开态下顶部「返回上一级」行是否处于悬停状态。
    back_row_hovered: bool,
}

impl ActiveTrayMenuSession {
    /// 获取当前已展开子菜单所属父级条目的标题（用于渲染顶部返回头）。
    fn current_parent_label(&self) -> Option<&str> {
        let mut level: &[MenuItem] = &self.menu_desc.items;
        let mut label: Option<&str> = None;
        for &step in &self.context_state.menu.open_path {
            let item = level.get(step)?;
            label = Some(item.label.as_str());
            level = item.submenu.as_deref()?;
        }
        label
    }

    /// 构造当前聚焦层级（顶层或最内层已展开子菜单）对应的 [`MenuDesc`]，便于渲染与命中测试。
    ///
    /// - 独立自绘弹窗禁用内嵌 Dual-Kawase 亚克力半透明叠色（`backdrop_blur = 0.0`），确保底板 100% 不透明无透底；
    /// - 子菜单按实际条目高度精确收缩，并在顶部合成可点击的「‹ 父级标题」返回行与分隔线。
    fn current_level_desc(&self) -> MenuDesc {
        if self.context_state.menu.open_path.is_empty() {
            self.menu_desc.clone()
        } else {
            let parent_label = self.current_parent_label().unwrap_or("Back");
            let sub_items = self.context_state.menu.open_items(&self.menu_desc);
            let mut items = Vec::with_capacity(sub_items.len() + SUBMENU_HEADER_ROWS);
            items.push(
                MenuItem::action(parent_label)
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::ChevronLeft)),
            );
            items.push(MenuItem::separator());
            items.extend_from_slice(sub_items);
            let size = measure_items_logical_size(&items);
            MenuDesc::context_menu(Rect::new(0.0, 0.0, size.x, size.y), items)
                .with_backdrop_blur(0.0)
        }
    }

    /// 仅计算当前活动层级逻辑尺寸，避免为弹窗几何计算克隆整棵 `MenuDesc` 树。
    fn current_level_logical_size(&self) -> Vec2 {
        if self.context_state.menu.open_path.is_empty() {
            self.menu_desc.rect.size
        } else {
            self.current_level_desc().rect.size
        }
    }

    /// 依据当前活动层级尺寸重新计算屏幕物理像素弹窗矩形，确保子菜单增减条目后精确适配高度。
    fn recompute_popup_rect(&mut self) {
        let size = self.current_level_logical_size();
        self.popup_rect = compute_tray_menu_popup_rect(&self.anchor, size);
    }
}

/// 自绘 Fluent 托盘上下文菜单宿主状态机。
///
/// 统一协调预热隐藏弹窗生命周期、认领票据互斥仲裁、指针与键盘交互归约及首帧图元发射。
#[derive(Clone, Debug, Default)]
pub struct TrayCustomMenuHost {
    session: Option<ActiveTrayMenuSession>,
    prewarmed_window_id: Option<WindowId>,
    prewarm_requested: bool,
    prewarm_launch_token: Option<WindowLaunchToken>,
    last_outcome: Option<TrayMenuPresentationOutcome>,
}

impl TrayCustomMenuHost {
    /// 创建处于关闭态的自绘托盘菜单宿主。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 判断当前是否应当惰性预热隐藏托盘菜单原生窗。
    #[must_use]
    pub const fn should_prewarm(&self, has_live_tray: bool, supports_custom_menu: bool) -> bool {
        has_live_tray
            && supports_custom_menu
            && self.prewarmed_window_id.is_none()
            && !self.prewarm_requested
    }

    /// 构造预热隐藏托盘菜单窗的极轻量配置（默认不可见、无边框、预乘透明、置顶且跳过任务栏）。
    #[must_use]
    pub fn prewarm_window_config() -> WindowConfig {
        WindowConfig {
            title: "Unbound Tray Menu".to_owned(),
            width: 220,
            height: 160,
            resizable: false,
            decorations: false,
            min_width: 1,
            min_height: 1,
            visible: false,
            surface_alpha: SurfaceAlpha::PreMultiplied,
            backdrop: None,
            role: WindowRole::FloatingIsland,
            floating_policy: FloatingWindowPolicy {
                no_activate: false,
                always_on_top: true,
                skip_taskbar: true,
                click_through: false,
                draggable: false,
                ghost_purpose: None,
            },
            ghost_purpose: None,
            launch_token: None,
            ..WindowConfig::default()
        }
    }

    /// 标记预热建窗请求已发出并记录配对令牌。
    pub fn mark_prewarm_requested(&mut self, token: WindowLaunchToken) {
        self.prewarm_requested = true;
        self.prewarm_launch_token = Some(token);
    }

    /// 返回当前等待匹配的预热建窗令牌（若有）。
    #[must_use]
    pub const fn prewarm_launch_token(&self) -> Option<WindowLaunchToken> {
        self.prewarm_launch_token
    }

    /// 返回是否已发出预热建窗请求但尚未绑定原生窗。
    #[must_use]
    pub const fn is_prewarm_pending(&self) -> bool {
        self.prewarm_requested && self.prewarmed_window_id.is_none()
    }

    /// 绑定已创建完成的预热托盘菜单原生窗口标识。
    pub fn bind_prewarmed_window(&mut self, window_id: WindowId) {
        self.prewarmed_window_id = Some(window_id);
        self.prewarm_requested = false;
        self.prewarm_launch_token = None;
    }

    /// 若关闭的窗口正是预热托盘菜单窗，则解绑并自动关闭当前活动会话。
    pub fn unbind_prewarmed_window(&mut self, window_id: WindowId) -> bool {
        if self.prewarmed_window_id == Some(window_id) {
            self.prewarmed_window_id = None;
            self.prewarm_requested = false;
            self.prewarm_launch_token = None;
            self.session = None;
            true
        } else {
            false
        }
    }

    /// 返回已绑定的预热托盘菜单窗标识（若有）。
    #[must_use]
    pub const fn prewarmed_window_id(&self) -> Option<WindowId> {
        self.prewarmed_window_id
    }

    /// 判断给定窗口标识是否为本宿主绑定的托盘菜单窗。
    #[must_use]
    pub fn is_prewarmed_window(&self, window_id: WindowId) -> bool {
        self.prewarmed_window_id == Some(window_id)
    }

    /// 处理一条来自托盘后端的 [`TrayCustomMenuRequest`]。
    ///
    /// 执行严格四步协议：
    /// 1. 映射菜单树、估算逻辑尺寸并计算 DPI 屏内避让物理矩形；
    /// 2. 执行 `prepare_surface`；若失败立即调用 `host.reject_custom_menu`（0ms 原生回退）；
    /// 3. 调用 `host.claim_custom_menu`；若返回 `false`（已超时或被新请求作废）静默放弃，绝不打开自绘窗；
    /// 4. 认领成功后打开会话并记录 [`TrayMenuPresentationOutcome::Custom`]。
    pub fn present_request(
        &mut self,
        host: &ManagedTrayHost,
        request: TrayCustomMenuRequest,
        prepare_surface: impl FnOnce(ScreenRect, &MenuDesc, TrayThemeMode) -> Result<(), String>,
    ) -> TrayCustomMenuPresentResult {
        let scale_factor = normalize_scale(request.anchor.scale_factor);
        let mapped_menu = build_tray_menu_tree(&request.menu);
        let logical_size = mapped_menu.measure_logical_size(scale_factor);
        let popup_rect = compute_tray_menu_popup_rect(&request.anchor, logical_size);
        let menu_desc = MenuDesc::context_menu(
            Rect::new(0.0, 0.0, logical_size.x, logical_size.y),
            mapped_menu.items().to_vec(),
        )
        .with_backdrop_blur(0.0);

        if prepare_surface(popup_rect, &menu_desc, request.theme).is_err() {
            let _ = host.reject_custom_menu(request.tray_id, request.request_id);
            self.session = None;
            self.last_outcome = Some(TrayMenuPresentationOutcome::NativeFallback);
            host.record_presentation_outcome(TrayMenuPresentationOutcome::NativeFallback);
            return TrayCustomMenuPresentResult::RejectedToNative;
        }

        if !host.claim_custom_menu(request.tray_id, request.request_id) {
            self.session = None;
            self.last_outcome = Some(TrayMenuPresentationOutcome::NativeFallback);
            host.record_presentation_outcome(TrayMenuPresentationOutcome::NativeFallback);
            return TrayCustomMenuPresentResult::SupersededOrTimedOut;
        }

        let mut context_state = ContextMenuState::new();
        context_state.open_at(Vec2::ZERO, request.tray_id.raw(), None);
        self.session = Some(ActiveTrayMenuSession {
            tray_id: request.tray_id,
            request_id: request.request_id,
            anchor: request.anchor,
            mapped_menu,
            menu_desc,
            context_state,
            popup_rect,
            theme: request.theme,
            scale_factor,
            back_row_hovered: false,
        });
        self.last_outcome = Some(TrayMenuPresentationOutcome::Custom);
        host.record_presentation_outcome(TrayMenuPresentationOutcome::Custom);
        TrayCustomMenuPresentResult::PresentedCustom { popup_rect }
    }

    /// 归约托盘菜单窗内的指针移动（仅更新悬停高亮，不因路过子菜单项而劫持替换整个菜单），返回视觉状态是否变化。
    pub fn handle_pointer_move(&mut self, logical_pos: Vec2) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let prev_highlighted = session.context_state.menu.highlighted;
        let prev_back_hovered = session.back_row_hovered;

        if session.context_state.menu.open_path.is_empty() {
            session.back_row_hovered = false;
            session.context_state.menu.highlighted =
                session.menu_desc.item_at(logical_pos).filter(|&index| {
                    session
                        .menu_desc
                        .items
                        .get(index)
                        .is_some_and(MenuItem::selectable)
                });
        } else {
            let level_desc = session.current_level_desc();
            match level_desc.item_at(logical_pos) {
                Some(0) => {
                    session.back_row_hovered = true;
                    session.context_state.menu.highlighted = None;
                }
                Some(index) if index >= SUBMENU_HEADER_ROWS => {
                    session.back_row_hovered = false;
                    session.context_state.menu.highlighted = level_desc
                        .items
                        .get(index)
                        .is_some_and(MenuItem::selectable)
                        .then_some(index - SUBMENU_HEADER_ROWS);
                }
                _ => {
                    session.back_row_hovered = false;
                    session.context_state.menu.highlighted = None;
                }
            }
        }

        session.context_state.menu.highlighted != prev_highlighted
            || session.back_row_hovered != prev_back_hovered
    }

    /// 指针离开托盘菜单窗时清空悬停高亮，返回视觉状态是否变化。
    pub fn handle_pointer_leave(&mut self) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let changed = session.context_state.menu.highlighted.is_some() || session.back_row_hovered;
        session.context_state.menu.highlighted = None;
        session.back_row_hovered = false;
        changed
    }

    /// 归约托盘菜单窗内的鼠标左键点击。
    ///
    /// - 子菜单展开态点击顶部返回行（第 0 行）时逐级收起子菜单并返回上一级；
    /// - 命中可选叶子命令项时立即关闭会话、通过 `host.dispatch_custom_menu_command` 派发命令并返回 `Some(TrayMenuId)`；
    /// - 命中带子菜单的条目时展开子菜单并保持打开；
    /// - 点击面板外区域时立即关闭会话并返回 `None`。
    pub fn handle_pointer_click(
        &mut self,
        host: &ManagedTrayHost,
        logical_pos: Vec2,
    ) -> Option<TrayMenuId> {
        let session = self.session.as_mut()?;
        let in_submenu = !session.context_state.menu.open_path.is_empty();
        let level_desc = session.current_level_desc();
        let Some(index) = level_desc.item_at(logical_pos) else {
            self.dismiss();
            return None;
        };
        if in_submenu {
            if index == 0 {
                let _ = session.context_state.menu.collapse();
                session.back_row_hovered = false;
                session.recompute_popup_rect();
                return None;
            }
            if index < SUBMENU_HEADER_ROWS {
                return None;
            }
        }
        let item = level_desc.items.get(index)?;
        if !item.selectable() {
            return None;
        }
        let real_index = if in_submenu {
            index - SUBMENU_HEADER_ROWS
        } else {
            index
        };
        if item.has_submenu() {
            session.context_state.menu.open_path.push(real_index);
            session.context_state.menu.highlighted = None;
            session.back_row_hovered = false;
            let _ = session
                .context_state
                .menu
                .move_highlight(&session.menu_desc, true);
            session.recompute_popup_rect();
            return None;
        }

        let path = session.context_state.menu.open_path.clone();
        let tray_id = session.tray_id;
        let command_id = session.mapped_menu.resolve_command_id(&path, real_index);
        self.session = None;
        if let Some(menu_id) = command_id {
            let _ = host.dispatch_custom_menu_command(tray_id, menu_id);
        }
        command_id
    }

    /// 归约托盘菜单窗内的键盘导航与激活按键。
    ///
    /// - `Up` / `Down`：跳过分隔线与禁用项循环高亮；
    /// - `Right`：展开当前高亮项的子菜单并自动高亮首个可选项；
    /// - `Left` / `Escape`：逐级收起子菜单，若已在顶层则关闭整个菜单；
    /// - `Enter`：若高亮项含子菜单则展开子菜单，否则关闭会话并派发命令。
    pub fn handle_key(&mut self, host: &ManagedTrayHost, key: ContextKey) -> Option<TrayMenuId> {
        let session = self.session.as_mut()?;
        session.back_row_hovered = false;
        match session
            .context_state
            .handle_keyboard_session(&session.menu_desc, key)
        {
            ContextMenuKeyAction::SubmenuOpened { .. }
            | ContextMenuKeyAction::SubmenuClosed { .. } => {
                session.recompute_popup_rect();
                None
            }
            ContextMenuKeyAction::Activated {
                open_path,
                item_index,
            } => {
                let tray_id = session.tray_id;
                let command_id = session
                    .mapped_menu
                    .resolve_command_id(&open_path, item_index);
                self.session = None;
                if let Some(menu_id) = command_id {
                    let _ = host.dispatch_custom_menu_command(tray_id, menu_id);
                }
                command_id
            }
            ContextMenuKeyAction::Dismissed => {
                self.session = None;
                None
            }
            ContextMenuKeyAction::Moved(_) | ContextMenuKeyAction::Ignored => None,
        }
    }

    /// 弹窗失焦时立即关闭当前活动自绘菜单会话。
    pub fn handle_focus_lost(&mut self) -> bool {
        self.dismiss()
    }

    /// 主动关闭当前活动自绘菜单会话；若原本处于打开态则返回 `true`。
    pub fn dismiss(&mut self) -> bool {
        if let Some(mut session) = self.session.take() {
            session.context_state.close(ContextClose::ClickOutside);
            true
        } else {
            false
        }
    }

    /// 返回自绘菜单当前是否处于打开状态。
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// 返回当前活动菜单所属的托盘实例标识。
    #[must_use]
    pub fn active_tray_id(&self) -> Option<TrayId> {
        self.session.as_ref().map(|s| s.tray_id)
    }

    /// 返回当前活动菜单对应的认领票据标识。
    #[must_use]
    pub fn active_request_id(&self) -> Option<TrayMenuRequestId> {
        self.session.as_ref().map(|s| s.request_id)
    }

    /// 返回当前活动菜单的屏幕物理像素弹窗矩形。
    #[must_use]
    pub fn active_popup_rect(&self) -> Option<ScreenRect> {
        self.session.as_ref().map(|s| s.popup_rect)
    }

    /// 返回当前活动菜单的顶层描述符只读引用。
    #[must_use]
    pub fn active_desc(&self) -> Option<&MenuDesc> {
        self.session.as_ref().map(|s| &s.menu_desc)
    }

    /// 返回当前活动菜单的上下文状态机只读引用。
    #[must_use]
    pub fn active_state(&self) -> Option<&ContextMenuState> {
        self.session.as_ref().map(|s| &s.context_state)
    }

    /// 返回当前活动菜单的主题模式。
    #[must_use]
    pub fn active_theme(&self) -> Option<TrayThemeMode> {
        self.session.as_ref().map(|s| s.theme)
    }

    /// 同步更新当前活动菜单会话的外观主题模式；若会话处于打开态且主题发生变化则返回 `true`。
    pub fn sync_theme(&mut self, theme: TrayThemeMode) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        if session.theme != theme {
            session.theme = theme;
            true
        } else {
            false
        }
    }

    /// 返回当前活动菜单生效的 DPI 缩放因子。
    #[must_use]
    pub fn active_scale_factor(&self) -> Option<f32> {
        self.session.as_ref().map(|s| s.scale_factor)
    }

    /// 返回最近一次菜单呈现结果记录。
    #[must_use]
    pub const fn last_outcome(&self) -> Option<TrayMenuPresentationOutcome> {
        self.last_outcome
    }

    /// 为指定 [`MenuDesc`] 与 [`ContextMenuState`] 生成一帧 GPU 图元、底板与图标/字形上传计划。
    ///
    /// 该纯构建辅助无需已打开的活动会话，供运行器在 `present_request` 的 `prepare_surface` 闭包中
    /// （即 `claim_custom_menu` 之前）完成首帧预渲染与失败退票判定。
    #[expect(clippy::too_many_arguments)]
    pub fn build_render_frame_for(
        level_desc: &MenuDesc,
        context_state: &ContextMenuState,
        theme: TrayThemeMode,
        surface_ctx: SurfaceContext,
        scale_factor: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
        icon_atlas: &mut IconAtlas,
        atlas_clock: u64,
    ) -> TrayMenuRenderFrame {
        Self::build_render_frame_inner(
            level_desc,
            context_state,
            theme,
            surface_ctx,
            scale_factor,
            0,
            false,
            text_engine,
            glyph_cache,
            icon_atlas,
            atlas_clock,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn build_render_frame_inner(
        level_desc: &MenuDesc,
        context_state: &ContextMenuState,
        theme: TrayThemeMode,
        surface_ctx: SurfaceContext,
        scale_factor: f32,
        header_rows: usize,
        back_row_hovered: bool,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
        icon_atlas: &mut IconAtlas,
        atlas_clock: u64,
    ) -> TrayMenuRenderFrame {
        let scale_factor = normalize_scale(scale_factor);
        let tray_surface_ctx = resolve_tray_surface_context(surface_ctx, theme);
        let high_contrast = tray_surface_ctx.theme == ThemeKind::HighContrast;
        // 显式透传收敛后的托盘表面风格（`Solid` 或 `Flat`），避免 `menu.rs` 在 `backdrop_blur <= 0.0` 时将 `Flat` 覆盖回 `Solid`。
        let effective_desc = if level_desc.surface_override.is_none() {
            level_desc
                .clone()
                .with_surface_override(SurfaceOverride::Style(tray_surface_ctx.style))
        } else {
            level_desc.clone()
        };

        let mut level_state = context_state.menu.clone();
        // `level_desc` 已经切片到当前活动层级，发射时将 `open_path` 置空并将高亮索引偏移过合成返回头。
        level_state.open_path.clear();
        level_state.highlighted = level_state.highlighted.map(|idx| idx + header_rows);

        glyph_cache.begin_frame(atlas_clock);
        let mut text_ctx = TextCtx {
            engine: text_engine,
            cache: glyph_cache,
            atlas_clock,
            raster_scale: scale_factor,
            caret_blink_visible: true,
        };

        let row_phases: Vec<PointerPhase> = effective_desc
            .items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                if item.separator {
                    return PointerPhase::Idle;
                }
                if header_rows > 0 && idx == 0 {
                    if back_row_hovered {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    }
                } else if !item.disabled && level_state.highlighted == Some(idx) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                }
            })
            .collect();

        let (mut output, _) = emit_menu_with_text_ctx(
            TRAY_MENU_NODE_KEY,
            TRAY_MENU_ANCHOR_KEY,
            &effective_desc,
            &level_state,
            ControlState::default(),
            &row_phases,
            font_size::BODY,
            &mut text_ctx,
        );

        // 推进独立 `IconAtlas` 帧时钟并解析菜单项前导图标、勾选/单选与子菜单指示器延迟图标流。
        icon_atlas.begin_frame(atlas_clock);
        let mut tray_transforms = vec![unbound_gpu::GpuTransform::IDENTITY];
        crate::resolve_widget_output_icons(
            &mut output,
            icon_atlas,
            &mut text_ctx,
            &mut tray_transforms,
            None,
            scale_factor,
            high_contrast,
        );

        // 解析 `output.surfaces` 底板并前置至图元列表头部（与 `SceneCollector::push_with_owner` 一致）；
        // 独立浮岛弹窗维持零外扩几何，强制清空阴影避免透明窗边缘硬裁切出半截阴影脏边。
        if !output.surfaces.is_empty() {
            let mut surface_primitives = Vec::with_capacity(output.surfaces.len() * 2);
            for mut chrome in output.surfaces.drain(..) {
                if chrome.node == 0 {
                    chrome.node = TRAY_MENU_NODE_KEY;
                }
                chrome.elevation_shadow = 0.0;
                let resolved = chrome.resolve(tray_surface_ctx.with_supports_backdrop(false));
                debug_assert!(resolved.backdrop.is_none());
                surface_primitives.extend(resolved.primitives);
            }
            if !surface_primitives.is_empty() {
                surface_primitives.extend(output.primitives);
                output.primitives = surface_primitives;
            }
        }

        let glyph_updates = glyph_cache.take_updates();
        let uploaded_glyphs = !glyph_updates.is_empty();
        let mut atlas_uploads: Vec<AtlasUpload> = glyph_updates
            .into_iter()
            .map(|update| AtlasUpload {
                kind: match update.target {
                    AtlasTarget::Coverage => AtlasKind::R8,
                    AtlasTarget::Color => AtlasKind::Rgba8,
                },
                layer: update.layer,
                x: update.x,
                y: update.y,
                width: update.width,
                height: update.height,
                data: update.data,
            })
            .collect();
        if glyph_cache.note_upload_and_maybe_trim_cpu_raster(
            uploaded_glyphs,
            unbound_text::GlyphCache::DEFAULT_CPU_RASTER_IDLE_TRIM_FRAMES,
        ) {
            let _ = text_engine.shrink_cache_idle();
        }
        for upload in icon_atlas.take_pending_uploads() {
            let kind = match upload.format {
                IconAtlasFormat::R8 => AtlasKind::R8,
                IconAtlasFormat::Rgba8 => AtlasKind::Rgba8,
            };
            atlas_uploads.push(AtlasUpload {
                kind,
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        }

        TrayMenuRenderFrame {
            primitives: output.primitives,
            payloads: output.payloads,
            atlas_uploads,
            logical_size: effective_desc.rect.size,
            scale_factor,
            theme,
        }
    }

    /// 使用 [`emit_menu_with_text_ctx`] 与 `unbound_text` / `unbound_icons` 为当前活动菜单生成一帧 GPU 图元与图集上传计划。
    pub fn build_render_frame(
        &self,
        surface_ctx: SurfaceContext,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
        icon_atlas: &mut IconAtlas,
        atlas_clock: u64,
    ) -> Option<TrayMenuRenderFrame> {
        let session = self.session.as_ref()?;
        let level_desc = session.current_level_desc();
        let header_rows = if session.context_state.menu.open_path.is_empty() {
            0
        } else {
            SUBMENU_HEADER_ROWS
        };
        Some(Self::build_render_frame_inner(
            &level_desc,
            &session.context_state,
            session.theme,
            surface_ctx,
            session.scale_factor,
            header_rows,
            session.back_row_hovered,
            text_engine,
            glyph_cache,
            icon_atlas,
            atlas_clock,
        ))
    }

    /// 便捷入口：发射当前活动菜单的 GPU 图元与图集上传批次（委托至 [`Self::build_render_frame`]）。
    pub fn emit_active_menu_primitives(
        &self,
        surface_ctx: SurfaceContext,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
        icon_atlas: &mut IconAtlas,
        atlas_clock: u64,
    ) -> Option<TrayMenuRenderFrame> {
        self.build_render_frame(
            surface_ctx,
            text_engine,
            glyph_cache,
            icon_atlas,
            atlas_clock,
        )
    }
}

/// 兜底系统托盘的标准脱困与诊断动作（替代侵入式原生卡死弹窗，由独立零锁托盘线程随时响应）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayRescueAction {
    /// 正常重启应用。
    RestartNormal,
    /// 隔离当前异常页面后重启。
    RestartIsolateActivePage,
    /// 以安全模式重启（跳过非必要插件/恢复页）。
    RestartSafeMode,
    /// 打开崩溃与诊断日志目录。
    OpenCrashDirectory,
    /// 一键导出完整诊断包。
    ExportDiagnosticBundle,
    /// 退出应用。
    Quit,
}

impl TrayRescueAction {
    /// 返回稳定的托盘菜单项 ID 字符串。
    #[must_use]
    pub const fn menu_id(self) -> &'static str {
        match self {
            Self::RestartNormal => "rescue.restart_normal",
            Self::RestartIsolateActivePage => "rescue.restart_isolate_page",
            Self::RestartSafeMode => "rescue.restart_safe_mode",
            Self::OpenCrashDirectory => "rescue.open_crash_dir",
            Self::ExportDiagnosticBundle => "rescue.export_diagnostic_bundle",
            Self::Quit => "rescue.quit",
        }
    }

    /// 从托盘菜单项 ID 反向解析脱困动作。
    #[must_use]
    pub fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            "rescue.restart_normal" => Some(Self::RestartNormal),
            "rescue.restart_isolate_page" => Some(Self::RestartIsolateActivePage),
            "rescue.restart_safe_mode" => Some(Self::RestartSafeMode),
            "rescue.open_crash_dir" => Some(Self::OpenCrashDirectory),
            "rescue.export_diagnostic_bundle" => Some(Self::ExportDiagnosticBundle),
            "rescue.quit" => Some(Self::Quit),
            _ => None,
        }
    }
}

/// 按指定 [`unbound_i18n::Locale`] 构造兜底系统托盘的标准脱困与诊断菜单项列表（全 7 语种）。
#[must_use]
pub(crate) fn build_standard_rescue_tray_menu_for_locale(
    locale: unbound_i18n::Locale,
) -> Vec<(TrayRescueAction, &'static str)> {
    let copy = crate::i18n::AppDialogStrings::for_locale(locale);
    vec![
        (
            TrayRescueAction::RestartNormal,
            copy.tray_rescue_restart_normal,
        ),
        (
            TrayRescueAction::RestartIsolateActivePage,
            copy.tray_rescue_restart_isolate_page,
        ),
        (
            TrayRescueAction::RestartSafeMode,
            copy.tray_rescue_restart_safe_mode,
        ),
        (
            TrayRescueAction::OpenCrashDirectory,
            copy.tray_rescue_open_crash_dir,
        ),
        (
            TrayRescueAction::ExportDiagnosticBundle,
            copy.tray_rescue_export_diagnostic_bundle,
        ),
        (TrayRescueAction::Quit, copy.tray_rescue_quit),
    ]
}

/// 构造兜底系统托盘的标准脱困与诊断菜单项列表（中/英双语兼容入口）。
#[must_use]
pub fn build_standard_rescue_tray_menu(is_zh: bool) -> Vec<(TrayRescueAction, &'static str)> {
    let locale = if is_zh {
        unbound_i18n::Locale::ZhCn
    } else {
        unbound_i18n::Locale::EnUs
    };
    build_standard_rescue_tray_menu_for_locale(locale)
}

#[cfg(test)]
mod tests {
    use super::{
        CONTEXT_MENU_ITEM_HEIGHT, MENU_PANEL_PADDING, MENU_SEPARATOR_HEIGHT, TrayCustomMenuHost,
        TrayCustomMenuPresentResult, TrayMenuPresentationOutcome, build_tray_menu_tree,
        compute_tray_menu_popup_rect,
    };
    use std::sync::Arc;
    use unbound_icons::FluentIcon;
    use unbound_math::Vec2;
    use unbound_platform::{
        MockTrayBackend, ScreenRect, TrayConfig, TrayMenuAnchor, TrayMenuIcon, TrayMenuId,
        TrayMenuModel, TrayMenuNode, TrayRgbaFrame,
    };
    use unbound_widgets::ContextKey;
    use unbound_widgets::shell::WidgetIcon;

    use crate::tray::ManagedTrayHost;

    #[test]
    fn build_tray_menu_tree_maps_all_variants_and_resolves_nested_ids() {
        let model = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show Window").with_shortcut_hint("Ctrl+Shift+S"),
            TrayMenuNode::check_item(2, "Auto Sync", true),
            TrayMenuNode::separator(),
            TrayMenuNode::submenu(
                10,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(11, "Light", "theme", false),
                    TrayMenuNode::radio_item(12, "Dark", "theme", true).with_enabled(false),
                ],
            ),
            TrayMenuNode::action(99, "Quit"),
        ]);

        let mapped = build_tray_menu_tree(&model);
        assert_eq!(mapped.items().len(), 5);
        assert_eq!(mapped.items()[0].label, "Show Window");
        assert_eq!(mapped.items()[0].shortcut, "Ctrl+Shift+S");
        assert!(!mapped.items()[0].disabled);
        assert_eq!(mapped.items()[1].checked, Some(true));
        assert!(mapped.items()[2].separator);
        assert!(mapped.items()[3].has_submenu());
        let sub = mapped.items()[3].submenu.as_deref().unwrap_or(&[]);
        assert_eq!(sub.len(), 2);
        assert_eq!(sub[0].radio, Some(false));
        assert_eq!(sub[0].checked, None);
        assert!(!sub[0].selected);
        assert_eq!(sub[1].radio, Some(true));
        assert_eq!(sub[1].checked, None);
        assert!(!sub[1].selected);
        assert!(sub[1].disabled);

        assert_eq!(mapped.resolve_command_id(&[], 0), Some(TrayMenuId(1)));
        assert_eq!(mapped.resolve_command_id(&[], 1), Some(TrayMenuId(2)));
        assert_eq!(mapped.resolve_command_id(&[], 2), None);
        assert_eq!(mapped.resolve_command_id(&[3], 0), Some(TrayMenuId(11)));
        assert_eq!(mapped.resolve_command_id(&[3], 1), Some(TrayMenuId(12)));
        assert_eq!(mapped.resolve_command_id(&[], 4), Some(TrayMenuId(99)));
    }

    #[test]
    fn compute_popup_rect_clamps_within_bottom_top_and_negative_monitors() {
        let size = Vec2::new(220.0, 140.0);

        // 右下角任务栏 + 1.5x DPI
        let bottom_anchor = TrayMenuAnchor::new((1850, 1060))
            .with_icon_rect(ScreenRect::new(1820, 1044, 32, 32))
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .with_scale_factor(1.5);
        let bottom_rect = compute_tray_menu_popup_rect(&bottom_anchor, size);
        assert!(bottom_rect.x >= 0);
        assert!(bottom_rect.y >= 0);
        assert!(bottom_rect.x + bottom_rect.width as i32 <= 1920);
        assert!(bottom_rect.y + bottom_rect.height as i32 <= 1040);

        // 顶部任务栏
        let top_anchor = TrayMenuAnchor::new((1800, 20))
            .with_icon_rect(ScreenRect::new(1784, 4, 32, 32))
            .with_work_area(ScreenRect::new(0, 48, 1920, 1032))
            .with_scale_factor(1.0);
        let top_rect = compute_tray_menu_popup_rect(&top_anchor, size);
        assert!(top_rect.y >= 48);
        assert!(top_rect.y + top_rect.height as i32 <= 1080);

        // 左侧负坐标副屏
        let neg_anchor = TrayMenuAnchor::new((-100, 1050))
            .with_icon_rect(ScreenRect::new(-120, 1044, 32, 32))
            .with_work_area(ScreenRect::new(-1920, 0, 1920, 1040))
            .with_scale_factor(1.25);
        let neg_rect = compute_tray_menu_popup_rect(&neg_anchor, size);
        assert!(neg_rect.x >= -1920);
        assert!(neg_rect.x + neg_rect.width as i32 <= 0);
        assert!(neg_rect.y >= 0);
        assert!(neg_rect.y + neg_rect.height as i32 <= 1040);
    }

    #[test]
    fn host_keyboard_submenu_navigation_dispatches_and_closes() {
        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show"),
            TrayMenuNode::submenu(
                10,
                "Mode",
                vec![
                    TrayMenuNode::radio_item(11, "Light", "mode", true),
                    TrayMenuNode::radio_item(12, "Dark", "mode", false),
                ],
            ),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Host Test").with_menu(menu))
            .expect("mount tray");

        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((400, 400)))
                .is_some()
        );
        let requests = tray_host.drain_custom_menu_requests();
        assert_eq!(requests.len(), 1);

        let mut custom_host = TrayCustomMenuHost::new();
        let outcome =
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(()));
        assert!(matches!(
            outcome,
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));
        assert!(custom_host.is_open());
        assert_eq!(
            tray_host.last_presentation_outcome(),
            Some(TrayMenuPresentationOutcome::Custom)
        );

        // Down -> "Show" -> Down -> "Mode" -> Right -> 进入子菜单首项 "Light" -> Down -> "Dark" -> Enter 派发 12
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Down), None);
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Down), None);
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Right), None);
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Down), None);
        assert_eq!(
            custom_host.handle_key(&tray_host, ContextKey::Enter),
            Some(TrayMenuId(12))
        );
        assert!(!custom_host.is_open());
    }

    #[test]
    fn submenu_expand_collapse_recomputes_popup_rect_and_clears_highlight_on_unselectable() {
        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show"),
            TrayMenuNode::submenu(
                10,
                "Profiles",
                vec![
                    TrayMenuNode::action(11, "Default"),
                    TrayMenuNode::separator(),
                    TrayMenuNode::action(12, "Disabled Item").with_enabled(false),
                    TrayMenuNode::action(13, "Work"),
                    TrayMenuNode::action(14, "Gaming"),
                    TrayMenuNode::action(15, "Studio"),
                ],
            ),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Submenu Rect Test").with_menu(menu))
            .expect("mount tray");

        let anchor = TrayMenuAnchor::new((1850, 1050))
            .with_icon_rect(ScreenRect::new(1820, 1044, 32, 32))
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .with_scale_factor(1.0);
        assert!(backend.simulate_context_menu(tray_id, anchor).is_some());
        let requests = tray_host.drain_custom_menu_requests();
        assert_eq!(requests.len(), 1);

        let mut custom_host = TrayCustomMenuHost::new();
        let outcome =
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(()));
        assert!(matches!(
            outcome,
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));
        let top_rect = custom_host.active_popup_rect().expect("top popup_rect");

        // Down -> "Show", Down -> "Profiles", Right -> 展开 6 项子菜单，高度必须增长且仍在工作区内
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Down), None);
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Down), None);
        assert_eq!(custom_host.handle_key(&tray_host, ContextKey::Right), None);
        let sub_rect = custom_host.active_popup_rect().expect("sub popup_rect");
        assert!(sub_rect.height > top_rect.height);
        assert!(sub_rect.y >= 0);
        assert!(sub_rect.y + sub_rect.height as i32 <= 1040);

        // 子菜单首项已被高亮；移至面板外应清空高亮为 None
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            Some(0)
        );
        assert!(custom_host.handle_pointer_move(Vec2::new(-10.0, -10.0)));
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            None
        );

        // 第 0 行为合成返回头：悬停返回头不应误高亮子菜单第 0 项
        let back_header_y = MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT * 0.5;
        assert!(custom_host.handle_pointer_move(Vec2::new(24.0, back_header_y)));
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            None
        );
        // 移至子菜单真实首项 "Default"（位于返回头 + 分隔线 + 顶边距之后）
        let first_sub_item_y = MENU_PANEL_PADDING
            + CONTEXT_MENU_ITEM_HEIGHT
            + MENU_SEPARATOR_HEIGHT
            + CONTEXT_MENU_ITEM_HEIGHT * 0.5;
        assert!(custom_host.handle_pointer_move(Vec2::new(24.0, first_sub_item_y)));
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            Some(0)
        );
        // 第 2 个真实项为分隔线，移入后高亮清空
        let sub_separator_y = MENU_PANEL_PADDING
            + CONTEXT_MENU_ITEM_HEIGHT * 2.0
            + MENU_SEPARATOR_HEIGHT
            + MENU_SEPARATOR_HEIGHT * 0.5;
        assert!(custom_host.handle_pointer_move(Vec2::new(24.0, sub_separator_y)));
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            None
        );

        // 点击顶部返回头应平滑收起子菜单并恢复至顶层尺寸
        assert_eq!(
            custom_host.handle_pointer_click(&tray_host, Vec2::new(24.0, back_header_y)),
            None
        );
        assert!(custom_host.is_open());
        let collapsed_rect = custom_host
            .active_popup_rect()
            .expect("collapsed popup_rect");
        assert_eq!(collapsed_rect, top_rect);
    }

    #[test]
    fn tray_menu_hover_does_not_hijack_submenu_and_short_submenu_shrinks_without_blank_void() {
        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Hide to Tray"),
            TrayMenuNode::action(2, "Quick Jump"),
            TrayMenuNode::submenu(
                10,
                "Appearance",
                vec![
                    TrayMenuNode::radio_item(11, "Dark Mode", "theme", false),
                    TrayMenuNode::radio_item(12, "Light Mode", "theme", true),
                    TrayMenuNode::radio_item(13, "Follow System", "theme", false),
                ],
            ),
            TrayMenuNode::check_item(3, "Privacy Mask", true).with_shortcut_hint("Ctrl+Alt+L"),
            TrayMenuNode::separator(),
            TrayMenuNode::action(4, "Quit App").with_shortcut_hint("Ctrl+Q"),
            TrayMenuNode::action(5, "Extra Item A"),
            TrayMenuNode::action(6, "Extra Item B"),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Shrink & Hover Test").with_menu(menu))
            .expect("mount tray");

        let anchor = TrayMenuAnchor::new((1850, 1050))
            .with_icon_rect(ScreenRect::new(1820, 1044, 32, 32))
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .with_scale_factor(1.0);
        assert!(backend.simulate_context_menu(tray_id, anchor).is_some());
        let requests = tray_host.drain_custom_menu_requests();

        let mut custom_host = TrayCustomMenuHost::new();
        let outcome =
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(()));
        assert!(matches!(
            outcome,
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));
        // 顶层菜单必须禁用半透明亚克力叠色（backdrop_blur == 0.0）防止桌面透底
        assert_eq!(
            custom_host.active_desc().expect("top desc").backdrop_blur(),
            0.0
        );
        let top_rect = custom_host.active_popup_rect().expect("top rect");
        // 任务栏上方保留呼吸间距（不紧贴 1040）
        assert!(top_rect.y + (top_rect.height as i32) < 1040);

        // 鼠标路过第 2 项 "Appearance"（子菜单）：只高亮，绝不劫持展开子菜单
        let submenu_row_center = custom_host
            .active_desc()
            .expect("top desc")
            .item_rect(2)
            .center();
        assert!(custom_host.handle_pointer_move(submenu_row_center));
        assert!(
            custom_host
                .active_state()
                .expect("state")
                .menu
                .open_path
                .is_empty()
        );
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            Some(2)
        );

        // 鼠标离开菜单后高亮清空
        assert!(custom_host.handle_pointer_leave());
        assert_eq!(
            custom_host.active_state().and_then(|s| s.menu.highlighted),
            None
        );

        // 点击 "Appearance" 展开 3 项子菜单：高度必须严格小于 8 项顶层菜单（杜绝底部大片空白）
        assert_eq!(
            custom_host.handle_pointer_click(&tray_host, submenu_row_center),
            None
        );
        assert_eq!(
            custom_host.active_state().expect("state").menu.open_path,
            vec![2]
        );
        let sub_rect = custom_host.active_popup_rect().expect("sub rect");
        assert!(
            sub_rect.height < top_rect.height,
            "3-item submenu ({}) should shrink below 8-item parent ({})",
            sub_rect.height,
            top_rect.height
        );
    }

    #[test]
    fn tray_menu_isolated_glyph_cache_uploads_all_glyphs_even_after_main_window_prewarm() {
        let mut text_engine = unbound_text::TextEngine::new();
        let mut main_glyph_cache = unbound_text::GlyphCache::new();
        let mut tray_glyph_cache = unbound_text::GlyphCache::new();
        let mut main_icon_atlas = unbound_icons::IconAtlas::new();
        let mut tray_icon_atlas = unbound_icons::IconAtlas::new();
        let surface_ctx = unbound_widgets::SurfaceContext::default();

        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Appearance"),
            TrayMenuNode::check_item(2, "Privacy Mask", true).with_shortcut_hint("Ctrl+Alt+L"),
            TrayMenuNode::action(3, "Quit App").with_shortcut_hint("Ctrl+Q"),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Glyph Isolation Test").with_menu(menu))
            .expect("mount tray");

        let anchor = TrayMenuAnchor::new((400, 400)).with_scale_factor(1.0);
        assert!(backend.simulate_context_menu(tray_id, anchor).is_some());
        let requests = tray_host.drain_custom_menu_requests();
        let mut custom_host = TrayCustomMenuHost::new();
        assert!(matches!(
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(())),
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));

        // 模拟主窗口已经提前光栅化并消费了相同字符与图标的图集更新
        let _main_frame = custom_host
            .build_render_frame(
                surface_ctx,
                &mut text_engine,
                &mut main_glyph_cache,
                &mut main_icon_atlas,
                1,
            )
            .expect("main prewarm frame");
        let stale_second_frame = custom_host
            .build_render_frame(
                surface_ctx,
                &mut text_engine,
                &mut main_glyph_cache,
                &mut main_icon_atlas,
                2,
            )
            .expect("main second frame");
        assert!(
            stale_second_frame.atlas_uploads.is_empty(),
            "shared main cache already holds glyphs so no new uploads would be emitted"
        );

        // 独立托盘字形缓存必须仍为所有字形产出非空图集上传，杜绝托盘窗缺字
        let tray_frame = custom_host
            .build_render_frame(
                surface_ctx,
                &mut text_engine,
                &mut tray_glyph_cache,
                &mut tray_icon_atlas,
                1,
            )
            .expect("tray frame");
        assert!(
            !tray_frame.atlas_uploads.is_empty(),
            "isolated tray glyph cache must emit atlas uploads for its own AtlasSet"
        );
    }

    #[test]
    fn build_tray_menu_tree_forwards_icons_for_all_node_kinds_and_maps_radio() {
        let rgba_frame = TrayRgbaFrame::new(2, 2, vec![255; 16]);
        let model = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Settings").with_icon(FluentIcon::Settings),
            TrayMenuNode::check_item(2, "Auto Sync", true)
                .with_icon(TrayMenuIcon::ThemeName("fluent:Sync".to_owned())),
            TrayMenuNode::submenu(
                3,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(4, "Light", "theme", false).with_icon(FluentIcon::Sun),
                    TrayMenuNode::radio_item(5, "Dark", "theme", true)
                        .with_icon(TrayMenuIcon::Rgba(rgba_frame)),
                ],
            )
            .with_icon(TrayMenuIcon::fluent(FluentIcon::Palette)),
            TrayMenuNode::action(6, "Unknown Theme Icon")
                .with_icon(TrayMenuIcon::ThemeName("freedesktop-only".to_owned())),
        ]);

        let mapped = build_tray_menu_tree(&model);
        let items = mapped.items();
        assert_eq!(items.len(), 4);
        assert_eq!(
            items[0].widget_icon,
            WidgetIcon::fluent(FluentIcon::Settings)
        );
        assert_eq!(items[1].checked, Some(true));
        assert_eq!(items[1].radio, None);
        assert_eq!(items[1].widget_icon, WidgetIcon::fluent(FluentIcon::Sync));
        assert_eq!(
            items[2].widget_icon,
            WidgetIcon::fluent(FluentIcon::Palette)
        );
        assert_eq!(items[3].widget_icon, WidgetIcon::None);

        let sub = items[2].submenu.as_deref().expect("theme submenu");
        assert_eq!(sub.len(), 2);
        assert_eq!(sub[0].radio, Some(false));
        assert_eq!(sub[0].checked, None);
        assert_eq!(sub[0].widget_icon, WidgetIcon::fluent(FluentIcon::Sun));
        assert_eq!(sub[1].radio, Some(true));
        assert_eq!(sub[1].checked, None);
        assert_eq!(
            sub[1].widget_icon,
            WidgetIcon::inline_rgba(2, 2, vec![255; 16])
        );
    }

    #[test]
    fn tray_menu_render_frame_prepends_opaque_shadowless_surface_and_follows_style() {
        use unbound_gpu::data::PrimType;
        use unbound_platform::TrayThemeMode;
        use unbound_theme::{ThemeKind, Token};
        use unbound_widgets::{SurfaceContext, SurfaceStyle};

        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show Window"),
            TrayMenuNode::action(2, "Quit"),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Surface Test").with_menu(menu))
            .expect("mount tray");
        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((300, 300)))
                .is_some()
        );
        let requests = tray_host.drain_custom_menu_requests();
        let mut custom_host = TrayCustomMenuHost::new();
        assert!(matches!(
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(())),
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));

        let mut text_engine = unbound_text::TextEngine::new();
        let mut glyph_cache = unbound_text::GlyphCache::new();
        let mut icon_atlas = unbound_icons::IconAtlas::new();

        // Acrylic 与 Translucent 在独立托盘浮岛窗下均安全收敛为 Solid（ACRYLIC_FALLBACK + FLYOUT_STROKE，无越界阴影）
        for style in [
            SurfaceStyle::Acrylic,
            SurfaceStyle::Translucent,
            SurfaceStyle::Solid,
        ] {
            let ctx = SurfaceContext {
                theme: ThemeKind::Dark,
                style,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            };
            let frame = custom_host
                .build_render_frame(ctx, &mut text_engine, &mut glyph_cache, &mut icon_atlas, 1)
                .expect("tray render frame");
            let base = frame
                .primitives
                .first()
                .expect("surface panel primitive must be prepended");
            assert_eq!(
                base.prim_type_and_flags & 0xFF,
                PrimType::RoundedRect as u32
            );
            assert_eq!(
                base.fill_token_or_uv,
                u32::from(Token::ACRYLIC_FALLBACK.raw())
            );
            assert_eq!(
                base.border_token_or_tex,
                u32::from(Token::FLYOUT_STROKE.raw())
            );
            assert_eq!(
                base.shadow_blur, 0,
                "tray floating surface must not clip shadow"
            );
            assert!(
                (base.opacity() - 1.0).abs() < 1e-3,
                "tray surface must be 100% opaque, got {}",
                base.opacity()
            );
        }

        // 主程序为 Flat 时保留 Flat（CARD_BORDER + 100% 不透明 + 无阴影）
        let flat_ctx = SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        };
        let flat_frame = custom_host
            .build_render_frame(
                flat_ctx,
                &mut text_engine,
                &mut glyph_cache,
                &mut icon_atlas,
                2,
            )
            .expect("flat tray render frame");
        let flat_base = flat_frame.primitives.first().expect("flat base primitive");
        assert_eq!(
            flat_base.prim_type_and_flags & 0xFF,
            PrimType::RoundedRect as u32
        );
        assert_eq!(
            flat_base.fill_token_or_uv,
            u32::from(Token::ACRYLIC_FALLBACK.raw())
        );
        assert_eq!(
            flat_base.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(flat_base.shadow_blur, 0);
        assert!((flat_base.opacity() - 1.0).abs() < 1e-3);

        // HighContrast 或关闭系统透明时自动收敛为 Solid（FLYOUT_STROKE）
        for (ctx, mode) in [
            (
                SurfaceContext {
                    theme: ThemeKind::HighContrast,
                    style: SurfaceStyle::Flat,
                    system_transparency_enabled: true,
                    ..SurfaceContext::default()
                },
                TrayThemeMode::HighContrast,
            ),
            (
                SurfaceContext {
                    theme: ThemeKind::Dark,
                    style: SurfaceStyle::Flat,
                    system_transparency_enabled: false,
                    ..SurfaceContext::default()
                },
                TrayThemeMode::Dark,
            ),
        ] {
            let resolved = super::resolve_tray_surface_context(ctx, mode);
            assert_eq!(resolved.style, SurfaceStyle::Solid);
        }
    }

    #[test]
    fn tray_menu_render_frame_resolves_icons_and_emits_icon_atlas_uploads() {
        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Settings").with_icon(FluentIcon::Settings),
            TrayMenuNode::submenu(
                2,
                "Appearance",
                vec![TrayMenuNode::radio_item(3, "Dark", "theme", true)],
            )
            .with_icon(FluentIcon::Palette),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Icon Pipeline Test").with_menu(menu))
            .expect("mount tray");
        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((300, 300)))
                .is_some()
        );
        let requests = tray_host.drain_custom_menu_requests();
        let mut custom_host = TrayCustomMenuHost::new();
        assert!(matches!(
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(())),
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));

        let mut text_engine = unbound_text::TextEngine::new();
        let mut glyph_cache = unbound_text::GlyphCache::new();
        let mut icon_atlas = unbound_icons::IconAtlas::new();
        let frame = custom_host
            .build_render_frame(
                unbound_widgets::SurfaceContext::default(),
                &mut text_engine,
                &mut glyph_cache,
                &mut icon_atlas,
                1,
            )
            .expect("icon tray frame");

        // IconAtlas 使用 40+ 层（RGBA8 基址 40、R8 基址 56），验证图集上传与图标图元均已产出
        assert!(
            frame.atlas_uploads.iter().any(|u| u.layer >= 40),
            "icon atlas uploads (layer >= 40) must be merged into TrayMenuRenderFrame.atlas_uploads"
        );
        assert!(
            frame.primitives.len() > 3,
            "resolved tray menu frame should include base surface, icons, and glyphs"
        );
    }

    #[test]
    fn tray_sync_theme_preserves_high_contrast_mode() {
        use unbound_platform::TrayThemeMode;
        use unbound_theme::ThemeKind;

        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let tray_id = tray_host
            .mount(TrayConfig::new("HC Theme Test"))
            .expect("mount tray");

        tray_host.sync_theme(ThemeKind::HighContrast);
        let snap = backend.snapshot(tray_id).expect("tray snapshot");
        assert_eq!(snap.theme, TrayThemeMode::HighContrast);

        tray_host.sync_theme(ThemeKind::Light);
        let snap_light = backend.snapshot(tray_id).expect("tray snapshot light");
        assert_eq!(snap_light.theme, TrayThemeMode::Light);

        tray_host.sync_theme(ThemeKind::Dark);
        let snap_dark = backend.snapshot(tray_id).expect("tray snapshot dark");
        assert_eq!(snap_dark.theme, TrayThemeMode::Dark);
    }

    #[test]
    fn tray_menu_icon_atlas_advances_clock_without_reuploading_across_frames() {
        let backend = MockTrayBackend::new();
        let mut tray_host = ManagedTrayHost::with_backend(Arc::new(backend.clone()));
        let menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Settings").with_icon(FluentIcon::Settings),
            TrayMenuNode::check_item(2, "Auto Start", true).with_icon(FluentIcon::Palette),
        ]);
        let tray_id = tray_host
            .mount(TrayConfig::new("Icon Clock Test").with_menu(menu))
            .expect("mount tray");
        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((320, 320)))
                .is_some()
        );
        let requests = tray_host.drain_custom_menu_requests();
        let mut custom_host = TrayCustomMenuHost::new();
        assert!(matches!(
            custom_host.present_request(&tray_host, requests[0].clone(), |_, _, _| Ok(())),
            TrayCustomMenuPresentResult::PresentedCustom { .. }
        ));

        let mut text_engine = unbound_text::TextEngine::new();
        let mut glyph_cache = unbound_text::GlyphCache::new();
        let mut icon_atlas = unbound_icons::IconAtlas::new();

        let frame1 = custom_host
            .build_render_frame(
                unbound_widgets::SurfaceContext::default(),
                &mut text_engine,
                &mut glyph_cache,
                &mut icon_atlas,
                1,
            )
            .expect("frame 1");
        assert!(
            frame1.atlas_uploads.iter().any(|u| u.layer >= 40),
            "first frame must upload icon atlas tiles"
        );

        let frame2 = custom_host
            .build_render_frame(
                unbound_widgets::SurfaceContext::default(),
                &mut text_engine,
                &mut glyph_cache,
                &mut icon_atlas,
                2,
            )
            .expect("frame 2");
        assert!(
            frame2.atlas_uploads.iter().all(|u| u.layer < 40),
            "subsequent frame with advancing clock must hit IconAtlas cache without re-uploading"
        );
        assert_eq!(frame2.primitives.len(), frame1.primitives.len());

        let frame3 = custom_host
            .build_render_frame(
                unbound_widgets::SurfaceContext::default(),
                &mut text_engine,
                &mut glyph_cache,
                &mut icon_atlas,
                3,
            )
            .expect("frame 3");
        assert!(
            frame3.atlas_uploads.iter().all(|u| u.layer < 40),
            "third frame with advancing clock must remain zero icon uploads"
        );
    }

    #[test]
    fn compute_popup_rect_guards_non_finite_and_extreme_dimensions() {
        let anchor = TrayMenuAnchor {
            cursor_pos: (100, 100),
            icon_rect: None,
            work_area: None,
            scale_factor: f32::INFINITY,
        };
        let rect_nan =
            compute_tray_menu_popup_rect(&anchor, Vec2::new(f32::NAN, f32::NEG_INFINITY));
        assert_eq!(rect_nan.width, 1);
        assert_eq!(rect_nan.height, 1);

        let rect_huge = compute_tray_menu_popup_rect(&anchor, Vec2::new(f32::MAX, f32::INFINITY));
        assert_eq!(rect_huge.width, super::MAX_TRAY_MENU_POPUP_EXTENT_PX);
        assert_eq!(rect_huge.height, 1);
    }

    #[test]
    fn rescue_tray_menu_covers_all_seven_locales_without_raw_keys() {
        for locale in unbound_i18n::Locale::ALL {
            let items = super::build_standard_rescue_tray_menu_for_locale(locale);
            assert_eq!(items.len(), 6);
            for (_, label) in &items {
                assert!(
                    !label.trim().is_empty(),
                    "rescue tray label must not be empty for {locale:?}"
                );
                assert!(
                    !unbound_i18n::looks_like_raw_i18n_key(label),
                    "rescue tray label leaked raw key for {locale:?}: {label}"
                );
            }
        }
        let en = super::build_standard_rescue_tray_menu(false);
        let zh = super::build_standard_rescue_tray_menu(true);
        assert_eq!(en[0].1, "Restart app");
        assert_eq!(
            zh[0].1,
            crate::i18n::AppDialogStrings::for_locale(unbound_i18n::Locale::ZhCn)
                .tray_rescue_restart_normal
        );
    }
}
