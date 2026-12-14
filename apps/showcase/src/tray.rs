//! Showcase 托管系统托盘图标生成、声明式菜单树与命令常量定义。
//!
//! 本模块无外部资产依赖：通过纯代码生成 16x16 与 32x32 多 DPI RGBA8 徽章帧，
//! 并基于 [`GalleryState`] 构建常规右键菜单树与心跳急救菜单树。

use unbound_platform::{
    TrayIconSource, TrayMenuId, TrayMenuModel, TrayMenuNode, TrayMenuPresentationPolicy,
    TrayRgbaFrame, TrayStatus,
};

use crate::state::{GalleryState, TrayIconMode};

/// 托盘菜单命令：显示或隐藏主窗口。
pub const MENU_TOGGLE_WINDOW: TrayMenuId = TrayMenuId::new(100);
/// 托盘菜单子菜单：主题切换分组。
pub const MENU_THEME_SUBMENU: TrayMenuId = TrayMenuId::new(200);
/// 托盘菜单单选项：浅色主题。
pub const MENU_THEME_LIGHT: TrayMenuId = TrayMenuId::new(201);
/// 托盘菜单单选项：深色主题。
pub const MENU_THEME_DARK: TrayMenuId = TrayMenuId::new(202);
/// 托盘菜单子菜单：核心页面跳转分组。
pub const MENU_NAV_SUBMENU: TrayMenuId = TrayMenuId::new(300);
/// 托盘菜单动作：跳转到首页。
pub const MENU_NAV_HOME: TrayMenuId = TrayMenuId::new(301);
/// 托盘菜单动作：跳转到组件目录页。
pub const MENU_NAV_COMPONENTS: TrayMenuId = TrayMenuId::new(302);
/// 托盘菜单动作：跳转到系统集成页。
pub const MENU_NAV_SYSTEMS: TrayMenuId = TrayMenuId::new(303);
/// 托盘菜单动作：跳转到后景对照页。
pub const MENU_NAV_BACKDROP: TrayMenuId = TrayMenuId::new(304);
/// 托盘菜单可勾选项：启用通知检查。
pub const MENU_CHECK_NOTIFICATIONS: TrayMenuId = TrayMenuId::new(400);
/// 托盘菜单动态增删项：验证声明式 diff 与 revision 递增。
pub const MENU_DYNAMIC_EXTRA: TrayMenuId = TrayMenuId::new(401);
/// 托盘菜单可勾选项：切换仅原生托盘菜单策略（`NativeOnly` / `CustomWithNativeFallback`）。
pub const MENU_USE_NATIVE_TRAY_MENU: TrayMenuId = TrayMenuId::new(402);
/// 托盘菜单动作：发送系统测试通知。
pub const MENU_SEND_NOTIFICATION: TrayMenuId = TrayMenuId::new(500);
/// 托盘菜单可勾选项：模拟主线程心跳停滞以演示急救菜单。
pub const MENU_TOGGLE_HEARTBEAT_STALL: TrayMenuId = TrayMenuId::new(501);
/// 托盘菜单动作：彻底退出 Showcase。
pub const MENU_QUIT: TrayMenuId = TrayMenuId::new(900);

/// 急救菜单命令：恢复心跳并解除停滞覆盖（注册零锁同步回调）。
pub const RESCUE_RESUME_HEARTBEAT: TrayMenuId = TrayMenuId::new(9901);
/// 急救菜单命令：强制退出进程（注册零锁同步回调）。
pub const RESCUE_FORCE_EXIT: TrayMenuId = TrayMenuId::new(9902);

/// 悬停提示文案预设列表。
pub const TOOLTIP_PRESETS: [&str; 3] = [
    "Unbound UI Showcase — Managed Tray",
    "Unbound UI Showcase — Background Ready",
    "Unbound UI Showcase — Attention Check",
];

/// 根据当前图标模式与托盘状态生成 [`TrayIconSource`]。
#[must_use]
pub fn build_showcase_icon_source(mode: TrayIconMode, status: TrayStatus) -> TrayIconSource {
    match mode {
        TrayIconMode::CustomRgba => TrayIconSource::rgba(build_showcase_tray_icon_frames(status)),
        TrayIconMode::ThemeName => TrayIconSource::theme_name("unbound-ui"),
        TrayIconMode::AppDefault => TrayIconSource::app_default(),
    }
}

/// 纯代码生成 16x16 与 32x32 多 DPI Fluent 蓝圆角徽章 RGBA8 帧（零外部资产依赖）。
#[must_use]
pub fn build_showcase_tray_icon_frames(status: TrayStatus) -> Vec<TrayRgbaFrame> {
    vec![
        render_badge_frame(16, status),
        render_badge_frame(32, status),
    ]
}

/// 按给定边长与状态光栅化单帧圆角徽章与白色 `U` 字形图标。
fn render_badge_frame(size: u32, status: TrayStatus) -> TrayRgbaFrame {
    let pixel_count = (size as usize).saturating_mul(size as usize);
    let mut rgba = vec![0u8; pixel_count.saturating_mul(4)];
    let (bg_r, bg_g, bg_b) = match status {
        TrayStatus::Active => (0x00u8, 0x78u8, 0xD4u8),
        TrayStatus::Passive => (0x5Cu8, 0x66u8, 0x70u8),
        TrayStatus::NeedsAttention => (0xD9u8, 0x77u8, 0x06u8),
    };

    let fsize = size as f32;
    let half = fsize * 0.5;
    let margin = (fsize * 0.06).max(1.0);
    let half_extent = half - margin;
    let radius = (fsize * 0.22).max(2.0);
    let inner_extent = (half_extent - radius).max(0.0);

    // 白色 `U` 字形的归一化边界参数。
    let u_left = fsize * 0.28;
    let u_right = fsize * 0.72;
    let u_top = fsize * 0.24;
    let u_bottom = fsize * 0.76;
    let stroke = (fsize * 0.13).max(2.0);

    // 需要关注状态在右上角叠加红色提醒圆点。
    let dot_cx = fsize * 0.78;
    let dot_cy = fsize * 0.22;
    let dot_r = (fsize * 0.16).max(2.0);

    for y in 0..size {
        let py = y as f32 + 0.5;
        for x in 0..size {
            let px = x as f32 + 0.5;
            let dx = (px - half).abs() - inner_extent;
            let dy = (py - half).abs() - inner_extent;
            let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            let coverage = (0.5 - outside).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }

            let mut r = bg_r;
            let mut g = bg_g;
            let mut b = bg_b;
            let a = (coverage * 255.0).round() as u8;

            // 绘制白色 `U` 字形左右竖笔与底部横笔。
            let in_left_stem =
                px >= u_left && px <= u_left + stroke && py >= u_top && py <= u_bottom;
            let in_right_stem =
                px >= u_right - stroke && px <= u_right && py >= u_top && py <= u_bottom;
            let in_bottom_bar =
                px >= u_left && px <= u_right && py >= u_bottom - stroke && py <= u_bottom;
            if in_left_stem || in_right_stem || in_bottom_bar {
                r = 0xFF;
                g = 0xFF;
                b = 0xFF;
            }

            if status == TrayStatus::NeedsAttention {
                let dist = (px - dot_cx).hypot(py - dot_cy);
                if dist <= dot_r {
                    r = 0xE8;
                    g = 0x11;
                    b = 0x23;
                }
            }

            let offset = ((y as usize) * (size as usize) + (x as usize)) * 4;
            if offset + 3 < rgba.len() {
                rgba[offset] = r;
                rgba[offset + 1] = g;
                rgba[offset + 2] = b;
                rgba[offset + 3] = a;
            }
        }
    }

    TrayRgbaFrame::new(size, size, rgba)
}

/// 基于当前 [`GalleryState`] 构建声明式常规托盘右键菜单树。
#[must_use]
pub fn build_showcase_tray_menu(state: &GalleryState) -> TrayMenuModel {
    let dark = crate::theme::is_dark(state.theme);
    let window_label = if state.tray.window_hidden_to_tray {
        "Show Showcase Window"
    } else {
        "Show / Hide Window"
    };

    let mut items = vec![
        TrayMenuNode::action(MENU_TOGGLE_WINDOW, window_label).with_shortcut_hint("Ctrl+Shift+U"),
        TrayMenuNode::submenu(
            MENU_THEME_SUBMENU,
            "Theme",
            vec![
                TrayMenuNode::radio_item(MENU_THEME_LIGHT, "Light", "theme", !dark),
                TrayMenuNode::radio_item(MENU_THEME_DARK, "Dark", "theme", dark),
            ],
        ),
        TrayMenuNode::submenu(
            MENU_NAV_SUBMENU,
            "Navigate",
            vec![
                TrayMenuNode::action(MENU_NAV_HOME, "Home"),
                TrayMenuNode::action(MENU_NAV_COMPONENTS, "Components"),
                TrayMenuNode::action(MENU_NAV_SYSTEMS, "Systems"),
                TrayMenuNode::action(MENU_NAV_BACKDROP, "Backdrop"),
            ],
        ),
        TrayMenuNode::check_item(
            MENU_CHECK_NOTIFICATIONS,
            "Enable Notifications Check",
            state.tray.menu_checked_option,
        ),
        TrayMenuNode::check_item(
            MENU_USE_NATIVE_TRAY_MENU,
            "Prefer Native Tray Menu",
            state.tray.menu_presentation_policy == TrayMenuPresentationPolicy::NativeOnly,
        ),
    ];

    if state.tray.extra_menu_item {
        items.push(TrayMenuNode::action(
            MENU_DYNAMIC_EXTRA,
            "Dynamic Diagnostics Item",
        ));
    }

    items.push(TrayMenuNode::action(
        MENU_SEND_NOTIFICATION,
        "Send Test Notification",
    ));
    items.push(TrayMenuNode::check_item(
        MENU_TOGGLE_HEARTBEAT_STALL,
        "Simulate Main Thread Stall (Rescue)",
        state.tray.heartbeat_stalled,
    ));
    items.push(TrayMenuNode::separator());
    items.push(TrayMenuNode::action(MENU_QUIT, "Quit Showcase").with_shortcut_hint("Ctrl+Q"));

    TrayMenuModel::new(items)
}

/// 构建主线程心跳停滞时展示的急救菜单树。
#[must_use]
pub fn build_showcase_rescue_menu() -> TrayMenuModel {
    TrayMenuModel::new(vec![
        TrayMenuNode::action(RESCUE_RESUME_HEARTBEAT, "Rescue: Resume Heartbeat"),
        TrayMenuNode::action(RESCUE_FORCE_EXIT, "Rescue: Force Exit"),
    ])
}
