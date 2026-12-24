//! Linux 托管系统托盘原生后端（Wayland 与 X11 统一基于 `zbus 5` + `futures_lite`）。
//!
//! 完整实现：
//! - 多实例隔离对象路径：`/org/unbound_ui/Tray/<id>/Item` 与 `/org/unbound_ui/Tray/<id>/Menu`；
//! - `org.kde.StatusNotifierItem` 属性、交互方法与变更信号（遵循托盘激活降级契约，绝不伪造双击）；
//! - `com.canonical.dbusmenu` 树形布局、属性查询、点击事件派发与 `AboutToShow` 实时心跳检测；
//! - `org.freedesktop.DBus::NameOwnerChanged` 监听 `org.kde.StatusNotifierWatcher` 面板重启自愈；
//! - 独立 D-Bus 线程心跳停滞切换急救菜单，急救回调采用物理分锁零阻塞同步执行。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use futures_lite::StreamExt;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

use super::menu::{TrayMenuDiff, TrayMenuIcon, TrayMenuModel, TrayMenuNode, TrayMenuTracker};
use super::model::{
    RescueCallback, TrayActivationPolicy, TrayConfig, TrayEvent, TrayHeartbeatState,
    TrayIconSource, TrayId, TrayMenuId, TrayMenuPresentationPolicy, TrayRgbaFrame, TrayStatus,
    TrayThemeMode, TrayWaker, resolve_activation_event, resolve_effective_stalled,
    rgba_to_argb32_be,
};
use super::{TrayBackend, TrayNotificationSeverity, notification_urgency};

const SNI_WATCHER_BUS: &str = "org.kde.StatusNotifierWatcher";
const SNI_WATCHER_PATH: &str = "/StatusNotifierWatcher";
const SNI_WATCHER_IFACE: &str = "org.kde.StatusNotifierWatcher";
const DBUS_IFACE: &str = "org.freedesktop.DBus";
const DEFAULT_ICON_NAME: &str = "application-x-executable";
/// 后台 D-Bus 线程周期性检查心跳停滞的时间间隔（毫秒）。
const HEARTBEAT_POLL_INTERVAL_MS: u64 = 250;
/// 面板重启后首次重注册失败时的短延时重试等待（毫秒）。
const WATCHER_REATTACH_RETRY_DELAY_MS: u64 = 100;

/// SNI `IconPixmap` 单帧传输元组：`(width, height, argb32_be_bytes)`。
pub(crate) type SniPixmap = (i32, i32, Vec<u8>);
/// SNI `ToolTip` 复合属性元组：`(icon_name, icon_pixmap, title, description)`。
type SniToolTip = (String, Vec<SniPixmap>, String, String);
/// DBusMenu 单个布局节点：`(id, properties, children_variants)`。
pub(crate) type DbusMenuLayoutNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
/// DBusMenu 节点属性列表项：`(id, properties)`。
type DbusMenuPropertyEntry = (i32, HashMap<String, OwnedValue>);
/// DBusMenu 节点已移除属性列表项：`(id, removed_property_names)`。
type DbusMenuRemovedEntry = (i32, Vec<String>);

/// 返回指定托盘实例的 `StatusNotifierItem` D-Bus 对象路径。
#[must_use]
pub(crate) fn item_object_path(id: TrayId) -> String {
    format!("/org/unbound_ui/Tray/{}/Item", id.0)
}

/// 返回指定托盘实例的 `com.canonical.dbusmenu` D-Bus 对象路径。
#[must_use]
pub(crate) fn menu_object_path(id: TrayId) -> String {
    format!("/org/unbound_ui/Tray/{}/Menu", id.0)
}

/// 返回指定托盘实例的 `StatusNotifierItem.Id` 属性值。
#[must_use]
pub(crate) fn item_dbus_id(id: TrayId) -> String {
    format!("unbound-ui-tray-{}", id.0)
}

/// 将托盘状态与可见性映射为 SNI `Status` 字符串。
///
/// 不可见时统一映射为 `"Passive"`，以便桌面面板隐藏或折叠图标。
#[must_use]
pub(crate) const fn tray_status_to_sni(status: TrayStatus, visible: bool) -> &'static str {
    if !visible {
        return "Passive";
    }
    match status {
        TrayStatus::Active => "Active",
        TrayStatus::Passive => "Passive",
        TrayStatus::NeedsAttention => "NeedsAttention",
    }
}

/// 将图标来源映射为 SNI `IconName` 属性值。
///
/// 当提供有效 RGBA 像素帧时返回空字符串以让面板优先渲染 `IconPixmap`，否则回退默认主题图标名。
#[must_use]
pub(crate) fn icon_source_to_sni_name(icon: &TrayIconSource) -> String {
    match icon {
        TrayIconSource::ThemeName { name, .. } => name.clone(),
        TrayIconSource::AppDefault => DEFAULT_ICON_NAME.to_owned(),
        TrayIconSource::Rgba { frames, .. } => {
            if frames.iter().any(TrayRgbaFrame::is_valid) {
                String::new()
            } else {
                DEFAULT_ICON_NAME.to_owned()
            }
        }
    }
}

/// 将图标来源中的全部有效 RGBA8 帧编码为大端序 ARGB32 `IconPixmap` 列表。
#[must_use]
pub(crate) fn icon_source_to_sni_pixmap(icon: &TrayIconSource) -> Vec<SniPixmap> {
    let TrayIconSource::Rgba { frames, .. } = icon else {
        return Vec::new();
    };
    let mut pixmaps = Vec::new();
    for frame in frames.iter().filter(|f| f.is_valid()) {
        let (Ok(w), Ok(h)) = (i32::try_from(frame.width), i32::try_from(frame.height)) else {
            continue;
        };
        pixmaps.push((w, h, rgba_to_argb32_be(&frame.rgba)));
    }
    pixmaps
}

/// 根据左键激活策略计算 SNI `ItemIsMenu` 属性值。
#[must_use]
pub(crate) const fn item_is_menu_for_policy(policy: TrayActivationPolicy) -> bool {
    matches!(policy, TrayActivationPolicy::MenuOnly)
}

fn owned_str(s: &str) -> Option<OwnedValue> {
    OwnedValue::try_from(Value::from(s)).ok()
}

fn owned_bool(v: bool) -> OwnedValue {
    OwnedValue::from(v)
}

fn owned_i32(v: i32) -> OwnedValue {
    OwnedValue::from(v)
}

fn owned_bytes(bytes: Vec<u8>) -> Option<OwnedValue> {
    OwnedValue::try_from(Value::from(bytes)).ok()
}

/// 将带可选快捷键提示的菜单文案组合为 DBusMenu `label` 展示字符串（使用 `KeyDisplayDialect::Linux`）。
#[must_use]
fn format_menu_label(label: &str, shortcut_hint: Option<&str>) -> String {
    match shortcut_hint.map(str::trim).filter(|s| !s.is_empty()) {
        Some(hint) => {
            let formatted = super::menu::format_shortcut_hint_for_dialect(
                hint,
                unbound_input::KeyDisplayDialect::Linux,
            );
            format!("{label}\t{formatted}")
        }
        None => label.to_owned(),
    }
}

/// 将快捷键提示（如 `"Ctrl+Shift+U"`）解析为 DBusMenu `shortcut` 属性所需的 `aas` 结构。
fn parse_dbusmenu_shortcut(hint: &str) -> Option<Vec<Vec<String>>> {
    let parts: Vec<String> = hint
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Control".to_owned(),
            "shift" => "Shift".to_owned(),
            "alt" => "Alt".to_owned(),
            "super" | "meta" | "win" => "Super".to_owned(),
            _ => part.to_owned(),
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(vec![parts])
    }
}

/// 将单帧 RGBA8 位图编码为无压缩标准 PNG 字节流（零外部依赖，供 DBusMenu `icon-data` 使用）。
#[must_use]
pub(crate) fn encode_rgba_to_png(frame: &TrayRgbaFrame) -> Option<Vec<u8>> {
    if !frame.is_valid() {
        return None;
    }
    let width = frame.width;
    let height = frame.height;
    let row_bytes = (width as usize).checked_mul(4)?;
    let raw_len = (height as usize).checked_mul(row_bytes.checked_add(1)?)?;
    let mut raw = Vec::with_capacity(raw_len);
    for row in frame.rgba.chunks_exact(row_bytes) {
        raw.push(0u8);
        raw.extend_from_slice(row);
    }

    // 构造 RFC 1950 + RFC 1951 无压缩（stored block）zlib 负载
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let remaining = raw.len() - offset;
        let block_len = remaining.min(65_535);
        let is_final = u8::from(offset + block_len == raw.len());
        zlib.push(is_final);
        let len_u16 = u16::try_from(block_len).ok()?;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + block_len]);
        offset += block_len;
    }
    let adler = adler32(&raw);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    write_png_chunk(&mut out, *b"IHDR", &ihdr)?;
    write_png_chunk(&mut out, *b"IDAT", &zlib)?;
    write_png_chunk(&mut out, *b"IEND", &[])?;
    Some(out)
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) -> Option<()> {
    let len = u32::try_from(data.len()).ok()?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_png(&chunk_type, data);
    out.extend_from_slice(&crc.to_be_bytes());
    Some(())
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

fn crc32_png(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn insert_icon_props(props: &mut HashMap<String, OwnedValue>, icon: Option<&TrayMenuIcon>) {
    match icon {
        Some(TrayMenuIcon::ThemeName(name)) => {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                if let Some(val) = owned_str(trimmed) {
                    props.insert("icon-name".to_owned(), val);
                }
            }
        }
        Some(TrayMenuIcon::Rgba(frame)) => {
            if let Some(png) = encode_rgba_to_png(frame) {
                if let Some(val) = owned_bytes(png) {
                    props.insert("icon-data".to_owned(), val);
                }
            }
        }
        // `Fluent` 变体专供自绘 Fluent 托盘菜单渲染；原生 DBusMenu 无对应主题名时静默省略。
        Some(TrayMenuIcon::Fluent(_)) | None => {}
    }
}

fn insert_shortcut_prop(props: &mut HashMap<String, OwnedValue>, shortcut_hint: Option<&str>) {
    if let Some(hint) = shortcut_hint.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(parsed) = parse_dbusmenu_shortcut(hint) {
            if let Ok(val) = OwnedValue::try_from(Value::from(parsed)) {
                props.insert("shortcut".to_owned(), val);
            }
        }
    }
}

fn filter_properties(
    mut props: HashMap<String, OwnedValue>,
    property_names: &[String],
) -> HashMap<String, OwnedValue> {
    if !property_names.is_empty() {
        props.retain(|k, _| property_names.iter().any(|req| req == k));
    }
    props
}

/// 将单个 [`TrayMenuNode`] 映射为 `com.canonical.dbusmenu` 属性字典。
#[must_use]
pub(crate) fn node_to_dbus_properties(
    node: &TrayMenuNode,
    property_names: &[String],
) -> HashMap<String, OwnedValue> {
    let mut props = HashMap::new();
    match node {
        TrayMenuNode::Separator => {
            if let Some(v) = owned_str("separator") {
                props.insert("type".to_owned(), v);
            }
            props.insert("visible".to_owned(), owned_bool(true));
        }
        TrayMenuNode::Action {
            label,
            enabled,
            shortcut_hint,
            icon,
            ..
        } => {
            if let Some(v) = owned_str("standard") {
                props.insert("type".to_owned(), v);
            }
            let display_label = format_menu_label(label, shortcut_hint.as_deref());
            if let Some(v) = owned_str(&display_label) {
                props.insert("label".to_owned(), v);
            }
            props.insert("enabled".to_owned(), owned_bool(*enabled));
            props.insert("visible".to_owned(), owned_bool(true));
            insert_shortcut_prop(&mut props, shortcut_hint.as_deref());
            insert_icon_props(&mut props, icon.as_ref());
        }
        TrayMenuNode::CheckItem {
            label,
            enabled,
            checked,
            shortcut_hint,
            icon,
            ..
        } => {
            if let Some(v) = owned_str("standard") {
                props.insert("type".to_owned(), v);
            }
            let display_label = format_menu_label(label, shortcut_hint.as_deref());
            if let Some(v) = owned_str(&display_label) {
                props.insert("label".to_owned(), v);
            }
            props.insert("enabled".to_owned(), owned_bool(*enabled));
            props.insert("visible".to_owned(), owned_bool(true));
            if let Some(v) = owned_str("checkmark") {
                props.insert("toggle-type".to_owned(), v);
            }
            props.insert("toggle-state".to_owned(), owned_i32(i32::from(*checked)));
            insert_shortcut_prop(&mut props, shortcut_hint.as_deref());
            insert_icon_props(&mut props, icon.as_ref());
        }
        TrayMenuNode::RadioItem {
            label,
            enabled,
            checked,
            shortcut_hint,
            icon,
            ..
        } => {
            if let Some(v) = owned_str("standard") {
                props.insert("type".to_owned(), v);
            }
            let display_label = format_menu_label(label, shortcut_hint.as_deref());
            if let Some(v) = owned_str(&display_label) {
                props.insert("label".to_owned(), v);
            }
            props.insert("enabled".to_owned(), owned_bool(*enabled));
            props.insert("visible".to_owned(), owned_bool(true));
            if let Some(v) = owned_str("radio") {
                props.insert("toggle-type".to_owned(), v);
            }
            props.insert("toggle-state".to_owned(), owned_i32(i32::from(*checked)));
            insert_shortcut_prop(&mut props, shortcut_hint.as_deref());
            insert_icon_props(&mut props, icon.as_ref());
        }
        TrayMenuNode::Submenu {
            label,
            enabled,
            icon,
            ..
        } => {
            if let Some(v) = owned_str("standard") {
                props.insert("type".to_owned(), v);
            }
            if let Some(v) = owned_str(label) {
                props.insert("label".to_owned(), v);
            }
            props.insert("enabled".to_owned(), owned_bool(*enabled));
            props.insert("visible".to_owned(), owned_bool(true));
            if let Some(v) = owned_str("submenu") {
                props.insert("children-display".to_owned(), v);
            }
            insert_icon_props(&mut props, icon.as_ref());
        }
    }
    filter_properties(props, property_names)
}

fn root_dbus_properties(property_names: &[String]) -> HashMap<String, OwnedValue> {
    let mut props = HashMap::new();
    if let Some(v) = owned_str("submenu") {
        props.insert("children-display".to_owned(), v);
    }
    filter_properties(props, property_names)
}

/// 单个菜单模型的 DBusMenu 正整数节点 ID 双向映射表。
///
/// 根节点固定占用 DBusMenu ID `0`；菜单树中所有可见节点（含 `TrayMenuId(0)`、大整数 ID 与分隔线）
/// 统一按先序遍历分配 `1..` 的连续正整数 ID，避免与根节点 `0` 或分隔线产生冲突。
pub(crate) struct DbusMenuIdMap {
    dbus_to_menu: HashMap<i32, TrayMenuId>,
    menu_to_dbus: HashMap<TrayMenuId, i32>,
}

impl DbusMenuIdMap {
    #[must_use]
    pub(crate) fn from_model(model: &TrayMenuModel) -> Self {
        let mut map = Self {
            dbus_to_menu: HashMap::new(),
            menu_to_dbus: HashMap::new(),
        };
        let mut next_id: i32 = 1;
        map.collect_nodes(&model.items, &mut next_id);
        map
    }

    fn collect_nodes(&mut self, nodes: &[TrayMenuNode], next_id: &mut i32) {
        for node in nodes {
            let dbus_id = *next_id;
            *next_id = next_id.saturating_add(1);
            if let Some(menu_id) = node.id() {
                self.dbus_to_menu.insert(dbus_id, menu_id);
                self.menu_to_dbus.entry(menu_id).or_insert(dbus_id);
            }
            if let TrayMenuNode::Submenu { children, .. } = node {
                self.collect_nodes(children, next_id);
            }
        }
    }

    #[must_use]
    pub(crate) fn dbus_id_for(&self, menu_id: TrayMenuId) -> Option<i32> {
        self.menu_to_dbus.get(&menu_id).copied()
    }

    #[must_use]
    pub(crate) fn menu_id_for(&self, dbus_id: i32) -> Option<TrayMenuId> {
        self.dbus_to_menu.get(&dbus_id).copied()
    }
}

fn count_subtree_nodes(nodes: &[TrayMenuNode]) -> i32 {
    let mut count: i32 = 0;
    for node in nodes {
        count = count.saturating_add(1);
        if let TrayMenuNode::Submenu { children, .. } = node {
            count = count.saturating_add(count_subtree_nodes(children));
        }
    }
    count
}

/// 递归构建 DBusMenu 节点列表（受 `recursion_depth` 限制：`-1` 表示无限递归，`0` 表示不展开子节点）。
fn build_layout_children(
    nodes: &[TrayMenuNode],
    recursion_depth: i32,
    property_names: &[String],
    next_id: &mut i32,
) -> Vec<OwnedValue> {
    if recursion_depth == 0 {
        *next_id = next_id.saturating_add(count_subtree_nodes(nodes));
        return Vec::new();
    }
    let next_depth = if recursion_depth < 0 {
        -1
    } else {
        recursion_depth - 1
    };
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let node_id = *next_id;
        *next_id = next_id.saturating_add(1);
        let props = node_to_dbus_properties(node, property_names);
        let children = match node {
            TrayMenuNode::Submenu { children, .. } => {
                build_layout_children(children, next_depth, property_names, next_id)
            }
            _ => Vec::new(),
        };
        if let Ok(variant) = OwnedValue::try_from(Value::from((node_id, props, children))) {
            out.push(variant);
        }
    }
    out
}

/// 在菜单树中按先序分配的 DBusMenu 正整数 ID 定位对应节点。
fn find_node_by_dbus_id<'a>(
    nodes: &'a [TrayMenuNode],
    target_id: i32,
    next_id: &mut i32,
) -> Option<&'a TrayMenuNode> {
    for node in nodes {
        let node_id = *next_id;
        *next_id = next_id.saturating_add(1);
        if node_id == target_id {
            return Some(node);
        }
        if let TrayMenuNode::Submenu { children, .. } = node {
            if let Some(found) = find_node_by_dbus_id(children, target_id, next_id) {
                return Some(found);
            }
        }
    }
    None
}

/// 为指定 `parent_id` 构建完整的 DBusMenu 布局树 `(node_id, props, children)`。
#[must_use]
pub(crate) fn build_dbusmenu_layout(
    model: &TrayMenuModel,
    parent_id: i32,
    recursion_depth: i32,
    property_names: &[String],
) -> Option<DbusMenuLayoutNode> {
    let mut next_id: i32 = 1;
    if parent_id == 0 {
        let props = root_dbus_properties(property_names);
        let children =
            build_layout_children(&model.items, recursion_depth, property_names, &mut next_id);
        return Some((0, props, children));
    }

    let node = find_node_by_dbus_id(&model.items, parent_id, &mut next_id)?;
    let props = node_to_dbus_properties(node, property_names);
    let children = match node {
        TrayMenuNode::Submenu { children, .. } => {
            build_layout_children(children, recursion_depth, property_names, &mut next_id)
        }
        _ => Vec::new(),
    };
    Some((parent_id, props, children))
}

/// 批量收集 `GetGroupProperties` 所需的节点属性。
fn collect_group_properties(
    model: &TrayMenuModel,
    ids: &[i32],
    property_names: &[String],
) -> Vec<DbusMenuPropertyEntry> {
    let mut all_nodes = Vec::new();
    let mut next_id: i32 = 1;
    collect_flat_nodes(&model.items, &mut next_id, &mut all_nodes);

    let mut result = Vec::new();
    if ids.is_empty() {
        result.push((0, root_dbus_properties(property_names)));
        for (node_id, node) in all_nodes {
            result.push((node_id, node_to_dbus_properties(node, property_names)));
        }
        return result;
    }

    for &target_id in ids {
        if target_id == 0 {
            result.push((0, root_dbus_properties(property_names)));
            continue;
        }
        if let Some((_, node)) = all_nodes.iter().find(|(nid, _)| *nid == target_id) {
            result.push((target_id, node_to_dbus_properties(node, property_names)));
        }
    }
    result
}

fn collect_flat_nodes<'a>(
    nodes: &'a [TrayMenuNode],
    next_id: &mut i32,
    out: &mut Vec<(i32, &'a TrayMenuNode)>,
) {
    for node in nodes {
        let node_id = *next_id;
        *next_id = next_id.saturating_add(1);
        out.push((node_id, node));
        if let TrayMenuNode::Submenu { children, .. } = node {
            collect_flat_nodes(children, next_id, out);
        }
    }
}

struct LinuxTrayInstance {
    tooltip: String,
    icon: TrayIconSource,
    status: TrayStatus,
    visible: bool,
    menu_tracker: TrayMenuTracker,
    rescue_menu_tracker: TrayMenuTracker,
    activation_policy: TrayActivationPolicy,
    theme: TrayThemeMode,
    menu_presentation_policy: TrayMenuPresentationPolicy,
    custom_menu_timeout_ms: u64,
    heartbeat: TrayHeartbeatState,
    showing_rescue_menu: bool,
    dbus_menu_revision: u32,
    active_id_map: DbusMenuIdMap,
}

impl LinuxTrayInstance {
    fn from_config(config: TrayConfig) -> Self {
        let menu_tracker = TrayMenuTracker::with_initial(config.menu);
        let rescue_menu_tracker = TrayMenuTracker::with_initial(config.rescue_menu);
        let dbus_menu_revision = menu_tracker.revision().max(1);
        let active_id_map = DbusMenuIdMap::from_model(menu_tracker.current());
        Self {
            tooltip: config.tooltip,
            icon: config.icon,
            status: config.status,
            visible: config.visible,
            menu_tracker,
            rescue_menu_tracker,
            activation_policy: config.activation_policy,
            theme: config.theme,
            menu_presentation_policy: config.menu_presentation_policy,
            custom_menu_timeout_ms: config.custom_menu_timeout_ms,
            heartbeat: TrayHeartbeatState::new(config.heartbeat_timeout_ms),
            showing_rescue_menu: false,
            dbus_menu_revision,
            active_id_map,
        }
    }

    fn refresh_active_id_map(&mut self) {
        self.active_id_map = DbusMenuIdMap::from_model(self.active_menu());
    }

    /// 按当前时间戳同步常规菜单与心跳急救菜单的切换状态。
    ///
    /// 若发生切换，递增 `dbus_menu_revision`、重建节点 ID 映射表并返回新修订号以触发 `LayoutUpdated`。
    fn sync_active_menu_state(&mut self, now_ms: u64) -> Option<u32> {
        self.sync_active_menu_state_with_snapshot(
            now_ms,
            crate::heartbeat::MainLoopHeartbeat::global().snapshot(),
            crate::heartbeat::monotonic_now_ms(),
        )
    }

    fn sync_active_menu_state_with_snapshot(
        &mut self,
        now_ms: u64,
        main_loop_snapshot: crate::heartbeat::MainLoopHeartbeatSnapshot,
        main_loop_now_ms: u64,
    ) -> Option<u32> {
        let stalled = resolve_effective_stalled(
            &self.heartbeat,
            now_ms,
            main_loop_snapshot,
            main_loop_now_ms,
        );
        let want_rescue = stalled && !self.rescue_menu_tracker.current().is_empty();
        if want_rescue != self.showing_rescue_menu {
            self.showing_rescue_menu = want_rescue;
            self.refresh_active_id_map();
            self.dbus_menu_revision = self.dbus_menu_revision.saturating_add(1).max(1);
            Some(self.dbus_menu_revision)
        } else {
            None
        }
    }

    fn active_menu(&self) -> &TrayMenuModel {
        if self.showing_rescue_menu && !self.rescue_menu_tracker.current().is_empty() {
            self.rescue_menu_tracker.current()
        } else {
            self.menu_tracker.current()
        }
    }

    fn bump_dbus_revision(&mut self, floor: u32) -> u32 {
        self.dbus_menu_revision = self.dbus_menu_revision.saturating_add(1).max(floor).max(1);
        self.dbus_menu_revision
    }
}

struct LinuxTrayState {
    epoch: Instant,
    instances: BTreeMap<TrayId, LinuxTrayInstance>,
    events: VecDeque<TrayEvent>,
}

impl Default for LinuxTrayState {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            instances: BTreeMap::new(),
            events: VecDeque::new(),
        }
    }
}

impl LinuxTrayState {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

struct LinuxTrayInner {
    next_id: AtomicU64,
    state: Mutex<LinuxTrayState>,
    waker: Mutex<Option<TrayWaker>>,
    /// 与 `state` 物理分锁隔离，确保主线程卡死时 D-Bus 线程可零阻塞同步执行急救回调。
    rescue_callbacks: Mutex<HashMap<(TrayId, TrayMenuId), RescueCallback>>,
}

impl LinuxTrayInner {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            state: Mutex::new(LinuxTrayState::default()),
            waker: Mutex::new(None),
            rescue_callbacks: Mutex::new(HashMap::new()),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, LinuxTrayState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_rescue_callbacks(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<(TrayId, TrayMenuId), RescueCallback>> {
        self.rescue_callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn wake(&self) {
        let cb = self
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(waker) = cb {
            waker();
        }
    }

    fn push_event(&self, event: TrayEvent) {
        {
            let mut state = self.lock_state();
            state.events.push_back(event);
        }
        self.wake();
    }

    fn handle_activate(&self, tray_id: TrayId) {
        let policy = {
            let state = self.lock_state();
            let Some(inst) = state.instances.get(&tray_id) else {
                return;
            };
            inst.activation_policy
        };
        let event = resolve_activation_event(tray_id, policy, true);
        self.push_event(event);
    }

    /// 派发菜单点击事件：优先在当前线程零锁查询并同步执行急救回调，否则推入常规事件队列并唤醒主循环。
    fn dispatch_menu_command(&self, tray_id: TrayId, menu_id: TrayMenuId) -> bool {
        let rescue_cb = {
            let callbacks = self.lock_rescue_callbacks();
            callbacks.get(&(tray_id, menu_id)).cloned()
        };
        if let Some(cb) = rescue_cb {
            cb();
            return true;
        }
        self.push_event(TrayEvent::MenuCommand {
            id: tray_id,
            menu_id,
        });
        false
    }

    fn resolve_dbus_menu_id(&self, tray_id: TrayId, dbus_id: i32) -> Option<TrayMenuId> {
        let state = self.lock_state();
        state
            .instances
            .get(&tray_id)
            .and_then(|inst| inst.active_id_map.menu_id_for(dbus_id))
    }

    fn live_ids(&self) -> Vec<TrayId> {
        self.lock_state().instances.keys().copied().collect()
    }
}

/// 可立即唤醒异步等待者的轻量级关闭通知原语，用于退出后台 D-Bus 信号监听。
struct ShutdownSignal {
    signaled: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl ShutdownSignal {
    fn new() -> Self {
        Self {
            signaled: AtomicBool::new(false),
            waker: Mutex::new(None),
        }
    }

    fn is_signaled(&self) -> bool {
        self.signaled.load(Ordering::Acquire)
    }

    fn notify(&self) {
        self.signaled.store(true, Ordering::Release);
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn wait(self: &Arc<Self>) -> ShutdownFuture {
        ShutdownFuture {
            signal: Arc::clone(self),
        }
    }
}

struct ShutdownFuture {
    signal: Arc<ShutdownSignal>,
}

impl Future for ShutdownFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.signal.is_signaled() {
            return Poll::Ready(());
        }
        let mut slot = self
            .signal
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // 持锁后二次检查，避免与 `notify()` 交错导致唤醒丢失。
        if self.signal.is_signaled() {
            return Poll::Ready(());
        }
        *slot = Some(cx.waker().clone());
        Poll::Pending
    }
}

enum TrayDbusCommand {
    Register(TrayId),
    Unregister(TrayId),
    NotifyTitle(TrayId),
    NotifyIcon(TrayId),
    NotifyStatus(TrayId, String),
    NotifyMenuUpdated {
        id: TrayId,
        revision: u32,
        updated_props: Vec<DbusMenuPropertyEntry>,
        removed_props: Vec<DbusMenuRemovedEntry>,
    },
    WatcherRestarted,
    Shutdown,
}

struct LinuxTrayWorker {
    cmd_tx: mpsc::Sender<TrayDbusCommand>,
    shutdown: Arc<ShutdownSignal>,
}

/// `org.kde.StatusNotifierItem` 每实例隔离 D-Bus 对象实现。
struct StatusNotifierItemObject {
    tray_id: TrayId,
    menu_path: OwnedObjectPath,
    inner: Arc<LinuxTrayInner>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItemObject {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> String {
        item_dbus_id(self.tray_id)
    }

    #[zbus(property)]
    fn title(&self) -> String {
        self.inner
            .lock_state()
            .instances
            .get(&self.tray_id)
            .map(|inst| inst.tooltip.clone())
            .unwrap_or_default()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        self.inner
            .lock_state()
            .instances
            .get(&self.tray_id)
            .map(|inst| tray_status_to_sni(inst.status, inst.visible).to_owned())
            .unwrap_or_else(|| "Passive".to_owned())
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        self.inner
            .lock_state()
            .instances
            .get(&self.tray_id)
            .map(|inst| icon_source_to_sni_name(&inst.icon))
            .unwrap_or_else(|| DEFAULT_ICON_NAME.to_owned())
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<SniPixmap> {
        self.inner
            .lock_state()
            .instances
            .get(&self.tray_id)
            .map(|inst| icon_source_to_sni_pixmap(&inst.icon))
            .unwrap_or_default()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> SniToolTip {
        let title = self.title();
        (String::new(), Vec::new(), title, String::new())
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        self.menu_path.clone()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        self.inner
            .lock_state()
            .instances
            .get(&self.tray_id)
            .is_some_and(|inst| item_is_menu_for_policy(inst.activation_policy))
    }

    fn activate(&self, _x: i32, _y: i32) {
        self.inner.handle_activate(self.tray_id);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.inner
            .push_event(TrayEvent::SecondaryActivated { id: self.tray_id });
    }

    fn context_menu(&self, _x: i32, _y: i32) {
        self.inner
            .push_event(TrayEvent::ContextMenuRequested { id: self.tray_id });
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

/// `com.canonical.dbusmenu` 每实例隔离 D-Bus 对象实现。
struct DbusMenuObject {
    tray_id: TrayId,
    inner: Arc<LinuxTrayInner>,
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl DbusMenuObject {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, DbusMenuLayoutNode)> {
        let mut state = self.inner.lock_state();
        let now_ms = state.now_ms();
        let Some(inst) = state.instances.get_mut(&self.tray_id) else {
            return Err(zbus::fdo::Error::Failed(
                "tray instance not found".to_owned(),
            ));
        };
        let _ = inst.sync_active_menu_state(now_ms);
        let revision = inst.dbus_menu_revision;
        let layout = build_dbusmenu_layout(
            inst.active_menu(),
            parent_id,
            recursion_depth,
            &property_names,
        )
        .ok_or_else(|| zbus::fdo::Error::Failed("menu node not found".to_owned()))?;
        Ok((revision, layout))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<Vec<DbusMenuPropertyEntry>> {
        let mut state = self.inner.lock_state();
        let now_ms = state.now_ms();
        let Some(inst) = state.instances.get_mut(&self.tray_id) else {
            return Err(zbus::fdo::Error::Failed(
                "tray instance not found".to_owned(),
            ));
        };
        let _ = inst.sync_active_menu_state(now_ms);
        Ok(collect_group_properties(
            inst.active_menu(),
            &ids,
            &property_names,
        ))
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        let mut state = self.inner.lock_state();
        let now_ms = state.now_ms();
        let Some(inst) = state.instances.get_mut(&self.tray_id) else {
            return Err(zbus::fdo::Error::Failed(
                "tray instance not found".to_owned(),
            ));
        };
        let _ = inst.sync_active_menu_state(now_ms);
        let props = if id == 0 {
            root_dbus_properties(std::slice::from_ref(&name))
        } else {
            let mut next_id: i32 = 1;
            let Some(node) = find_node_by_dbus_id(&inst.active_menu().items, id, &mut next_id)
            else {
                return Err(zbus::fdo::Error::Failed("menu node not found".to_owned()));
            };
            node_to_dbus_properties(node, std::slice::from_ref(&name))
        };
        props
            .into_iter()
            .next()
            .map(|(_, val)| val)
            .ok_or_else(|| zbus::fdo::Error::Failed("menu property not found".to_owned()))
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        if event_id != "clicked" || id <= 0 {
            return;
        }
        if let Some(menu_id) = self.inner.resolve_dbus_menu_id(self.tray_id, id) {
            let _ = self.inner.dispatch_menu_command(self.tray_id, menu_id);
        }
    }

    async fn about_to_show(
        &self,
        _id: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<bool> {
        let switched_rev = {
            let mut state = self.inner.lock_state();
            let now_ms = state.now_ms();
            let Some(inst) = state.instances.get_mut(&self.tray_id) else {
                return Ok(false);
            };
            inst.sync_active_menu_state(now_ms)
        };
        if let Some(rev) = switched_rev {
            let _ = Self::layout_updated(&emitter, rev, 0).await;
            return Ok(true);
        }
        Ok(false)
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn items_properties_updated(
        emitter: &SignalEmitter<'_>,
        updated_props: Vec<DbusMenuPropertyEntry>,
        removed_props: Vec<DbusMenuRemovedEntry>,
    ) -> zbus::Result<()>;
}

async fn register_tray_objects(conn: &Connection, inner: &Arc<LinuxTrayInner>, id: TrayId) -> bool {
    let item_path = item_object_path(id);
    let menu_path_str = menu_object_path(id);
    let Ok(menu_path) = OwnedObjectPath::try_from(menu_path_str.as_str()) else {
        return false;
    };

    let item_obj = StatusNotifierItemObject {
        tray_id: id,
        menu_path,
        inner: Arc::clone(inner),
    };
    let menu_obj = DbusMenuObject {
        tray_id: id,
        inner: Arc::clone(inner),
    };

    let _ = conn
        .object_server()
        .remove::<StatusNotifierItemObject, _>(item_path.as_str())
        .await;
    let _ = conn
        .object_server()
        .remove::<DbusMenuObject, _>(menu_path_str.as_str())
        .await;

    if conn
        .object_server()
        .at(menu_path_str.as_str(), menu_obj)
        .await
        .is_err()
    {
        return false;
    }
    if conn
        .object_server()
        .at(item_path.as_str(), item_obj)
        .await
        .is_err()
    {
        let _ = conn
            .object_server()
            .remove::<DbusMenuObject, _>(menu_path_str.as_str())
            .await;
        return false;
    }

    let _ = register_with_watcher(conn, &item_path).await;
    true
}

async fn unregister_tray_objects(conn: &Connection, id: TrayId) {
    let item_path = item_object_path(id);
    let menu_path = menu_object_path(id);
    let _ = conn
        .object_server()
        .remove::<StatusNotifierItemObject, _>(item_path.as_str())
        .await;
    let _ = conn
        .object_server()
        .remove::<DbusMenuObject, _>(menu_path.as_str())
        .await;
}

async fn register_with_watcher(conn: &Connection, item_path: &str) -> bool {
    conn.call_method(
        Some(SNI_WATCHER_BUS),
        SNI_WATCHER_PATH,
        Some(SNI_WATCHER_IFACE),
        "RegisterStatusNotifierItem",
        &(item_path,),
    )
    .await
    .is_ok()
}

async fn register_with_watcher_with_retry(
    conn: &Connection,
    item_path: &str,
    shutdown: &ShutdownSignal,
) -> bool {
    if register_with_watcher(conn, item_path).await {
        return true;
    }
    if shutdown.is_signaled() {
        return false;
    }
    // 面板刚获取 `StatusNotifierWatcher` 总线名时对象可能尚未导出，短延时重试一次。
    std::thread::sleep(Duration::from_millis(WATCHER_REATTACH_RETRY_DELAY_MS));
    if shutdown.is_signaled() {
        return false;
    }
    register_with_watcher(conn, item_path).await
}

async fn emit_sni_title_signals(conn: &Connection, id: TrayId) {
    let path = item_object_path(id);
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, StatusNotifierItemObject>(path.as_str())
        .await
    {
        let emitter = iface_ref.signal_emitter();
        let _ = StatusNotifierItemObject::new_title(emitter).await;
        let _ = StatusNotifierItemObject::new_tool_tip(emitter).await;
    }
}

async fn emit_sni_icon_signal(conn: &Connection, id: TrayId) {
    let path = item_object_path(id);
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, StatusNotifierItemObject>(path.as_str())
        .await
    {
        let _ = StatusNotifierItemObject::new_icon(iface_ref.signal_emitter()).await;
    }
}

async fn emit_sni_status_signal(conn: &Connection, id: TrayId, status: &str) {
    let path = item_object_path(id);
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, StatusNotifierItemObject>(path.as_str())
        .await
    {
        let _ = StatusNotifierItemObject::new_status(iface_ref.signal_emitter(), status).await;
    }
}

async fn emit_dbusmenu_update(
    conn: &Connection,
    id: TrayId,
    revision: u32,
    updated_props: Vec<DbusMenuPropertyEntry>,
    removed_props: Vec<DbusMenuRemovedEntry>,
) {
    let path = menu_object_path(id);
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, DbusMenuObject>(path.as_str())
        .await
    {
        let emitter = iface_ref.signal_emitter();
        if !updated_props.is_empty() || !removed_props.is_empty() {
            let _ = DbusMenuObject::items_properties_updated(emitter, updated_props, removed_props)
                .await;
        }
        let _ = DbusMenuObject::layout_updated(emitter, revision, 0).await;
    }
}

async fn poll_heartbeat_transitions(conn: &Connection, inner: &Arc<LinuxTrayInner>) {
    let transitions: Vec<(TrayId, u32)> = {
        let mut state = inner.lock_state();
        let now_ms = state.now_ms();
        let mut switched = Vec::new();
        for (&id, inst) in &mut state.instances {
            if let Some(rev) = inst.sync_active_menu_state(now_ms) {
                switched.push((id, rev));
            }
        }
        switched
    };

    for (id, rev) in transitions {
        emit_dbusmenu_update(conn, id, rev, Vec::new(), Vec::new()).await;
    }
}

async fn watch_watcher_name_owner(
    conn: Connection,
    cmd_tx: mpsc::Sender<TrayDbusCommand>,
    shutdown: Arc<ShutdownSignal>,
) {
    if shutdown.is_signaled() {
        return;
    }
    let Ok(rule) = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(DBUS_IFACE)
        .and_then(|b| b.member("NameOwnerChanged"))
        .map(zbus::match_rule::Builder::build)
    else {
        return;
    };
    let stream_opt = futures_lite::future::or(
        async {
            MessageStream::for_match_rule(rule, &conn, Some(32))
                .await
                .ok()
        },
        async {
            shutdown.wait().await;
            None
        },
    )
    .await;
    let Some(mut stream) = stream_opt else {
        return;
    };
    loop {
        let next_msg = futures_lite::future::or(async { stream.next().await }, async {
            shutdown.wait().await;
            None
        })
        .await;
        let Some(Ok(msg)) = next_msg else {
            break;
        };
        if shutdown.is_signaled() {
            break;
        }
        let Ok((name, _old_owner, new_owner)) =
            msg.body().deserialize::<(String, String, String)>()
        else {
            continue;
        };
        if name == SNI_WATCHER_BUS
            && !new_owner.is_empty()
            && cmd_tx.send(TrayDbusCommand::WatcherRestarted).is_err()
        {
            break;
        }
    }
}

async fn run_tray_dbus_worker(
    inner: Arc<LinuxTrayInner>,
    cmd_tx_for_watcher: mpsc::Sender<TrayDbusCommand>,
    cmd_rx: mpsc::Receiver<TrayDbusCommand>,
    shutdown: Arc<ShutdownSignal>,
) {
    let Ok(conn) = Connection::session().await else {
        return;
    };

    // 派生独立信号线程监听 `StatusNotifierWatcher` 名称归属变化，实现桌面面板重启自愈
    let watcher_conn = conn.clone();
    let watcher_shutdown = Arc::clone(&shutdown);
    let watcher_handle = std::thread::Builder::new()
        .name("unbound-tray-watcher".to_owned())
        .spawn(move || {
            futures_lite::future::block_on(watch_watcher_name_owner(
                watcher_conn,
                cmd_tx_for_watcher,
                watcher_shutdown,
            ));
        })
        .ok();

    let mut registered_ids: HashSet<TrayId> = HashSet::new();
    let poll_interval = Duration::from_millis(HEARTBEAT_POLL_INTERVAL_MS);
    loop {
        if shutdown.is_signaled() {
            break;
        }
        match cmd_rx.recv_timeout(poll_interval) {
            Ok(TrayDbusCommand::Register(id)) => {
                if register_tray_objects(&conn, &inner, id).await {
                    registered_ids.insert(id);
                }
            }
            Ok(TrayDbusCommand::Unregister(id)) => {
                unregister_tray_objects(&conn, id).await;
                registered_ids.remove(&id);
            }
            Ok(TrayDbusCommand::NotifyTitle(id)) => {
                emit_sni_title_signals(&conn, id).await;
            }
            Ok(TrayDbusCommand::NotifyIcon(id)) => {
                emit_sni_icon_signal(&conn, id).await;
            }
            Ok(TrayDbusCommand::NotifyStatus(id, status)) => {
                emit_sni_status_signal(&conn, id, &status).await;
            }
            Ok(TrayDbusCommand::NotifyMenuUpdated {
                id,
                revision,
                updated_props,
                removed_props,
            }) => {
                emit_dbusmenu_update(&conn, id, revision, updated_props, removed_props).await;
            }
            Ok(TrayDbusCommand::WatcherRestarted) => {
                for id in inner.live_ids() {
                    if shutdown.is_signaled() {
                        break;
                    }
                    let path = item_object_path(id);
                    if register_with_watcher_with_retry(&conn, &path, &shutdown).await {
                        inner.push_event(TrayEvent::Reattached { id });
                    }
                }
            }
            Ok(TrayDbusCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                poll_heartbeat_transitions(&conn, &inner).await;
            }
        }
    }

    // 唤醒并终止 watcher 线程，确保其持有的 D-Bus `Connection` 克隆完整释放。
    shutdown.notify();

    // 退出前先排空挂起的注销命令，再对全部已注册或仍存活的托盘实例注销对象路径，消除竞态残留。
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let TrayDbusCommand::Unregister(id) = cmd {
            unregister_tray_objects(&conn, id).await;
            registered_ids.remove(&id);
        }
    }
    registered_ids.extend(inner.live_ids());
    for id in registered_ids {
        unregister_tray_objects(&conn, id).await;
    }

    if let Some(handle) = watcher_handle {
        let _ = handle.join();
    }
}

/// Linux 平台原生托管系统托盘后端（零全局静态单例，按实例维护独立 D-Bus 线程）。
pub struct LinuxTrayBackend {
    inner: Arc<LinuxTrayInner>,
    worker: Mutex<Option<LinuxTrayWorker>>,
}

impl Default for LinuxTrayBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LinuxTrayBackend {
    fn drop(&mut self) {
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            worker.shutdown.notify();
            let _ = worker.cmd_tx.send(TrayDbusCommand::Shutdown);
        }
    }
}

impl LinuxTrayBackend {
    /// 创建 Linux 托盘后端实例（惰性启动 D-Bus 线程，无 Session Bus 时安全降级）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(LinuxTrayInner::new()),
            worker: Mutex::new(None),
        }
    }

    fn ensure_worker(&self) -> Option<mpsc::Sender<TrayDbusCommand>> {
        if !crate::linux_dbus::has_session_bus_env() {
            return None;
        }
        let mut guard = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = guard.as_ref() {
            return Some(existing.cmd_tx.clone());
        }

        let (cmd_tx, cmd_rx) = mpsc::channel::<TrayDbusCommand>();
        let shutdown = Arc::new(ShutdownSignal::new());
        let worker_inner = Arc::clone(&self.inner);
        let worker_shutdown = Arc::clone(&shutdown);
        let watcher_tx = cmd_tx.clone();

        if std::thread::Builder::new()
            .name("unbound-tray-dbus".to_owned())
            .spawn(move || {
                futures_lite::future::block_on(run_tray_dbus_worker(
                    worker_inner,
                    watcher_tx,
                    cmd_rx,
                    worker_shutdown,
                ));
            })
            .is_err()
        {
            return None;
        }

        let tx_clone = cmd_tx.clone();
        *guard = Some(LinuxTrayWorker { cmd_tx, shutdown });
        Some(tx_clone)
    }

    fn send_cmd(&self, cmd: TrayDbusCommand) {
        if let Some(tx) = self.ensure_worker() {
            let _ = tx.send(cmd);
        }
    }

    fn send_cmd_if_started(&self, cmd: TrayDbusCommand) {
        let tx = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|w| w.cmd_tx.clone());
        if let Some(tx) = tx {
            let _ = tx.send(cmd);
        }
    }
}

fn collect_updated_props_for_diff(
    model: &TrayMenuModel,
    id_map: &DbusMenuIdMap,
    diff: &TrayMenuDiff,
) -> Vec<DbusMenuPropertyEntry> {
    if diff.updated_ids.is_empty() {
        return Vec::new();
    }
    let ids: Vec<i32> = diff
        .updated_ids
        .iter()
        .filter_map(|id| id_map.dbus_id_for(*id))
        .collect();
    if ids.is_empty() {
        return Vec::new();
    }
    collect_group_properties(model, &ids, &[])
}

impl TrayBackend for LinuxTrayBackend {
    fn name(&self) -> &'static str {
        "linux-sni"
    }

    fn set_waker(&self, waker: Option<TrayWaker>) {
        let mut guard = self
            .inner
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = waker;
    }

    fn create(&self, config: TrayConfig) -> Result<TrayId, String> {
        if !config.icon.is_valid() {
            return Err("invalid tray icon source".to_owned());
        }
        let id = TrayId(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        {
            let mut state = self.inner.lock_state();
            state
                .instances
                .insert(id, LinuxTrayInstance::from_config(config));
        }
        self.send_cmd(TrayDbusCommand::Register(id));
        Ok(id)
    }

    fn destroy(&self, id: TrayId) -> bool {
        let removed = self.inner.lock_state().instances.remove(&id).is_some();
        if removed {
            let mut callbacks = self.inner.lock_rescue_callbacks();
            callbacks.retain(|(tray_id, _), _| *tray_id != id);
            drop(callbacks);
            self.send_cmd_if_started(TrayDbusCommand::Unregister(id));
        }
        removed
    }

    fn set_tooltip(&self, id: TrayId, tooltip: String) -> bool {
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.tooltip = tooltip;
        }
        self.send_cmd_if_started(TrayDbusCommand::NotifyTitle(id));
        true
    }

    fn set_icon(&self, id: TrayId, icon: TrayIconSource) -> bool {
        if !icon.is_valid() {
            return false;
        }
        {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.icon = icon;
        }
        self.send_cmd_if_started(TrayDbusCommand::NotifyIcon(id));
        true
    }

    fn set_status(&self, id: TrayId, status: TrayStatus) -> bool {
        let sni_status = {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.status = status;
            tray_status_to_sni(inst.status, inst.visible).to_owned()
        };
        self.send_cmd_if_started(TrayDbusCommand::NotifyStatus(id, sni_status));
        true
    }

    fn set_visible(&self, id: TrayId, visible: bool) -> bool {
        let sni_status = {
            let mut state = self.inner.lock_state();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.visible = visible;
            tray_status_to_sni(inst.status, inst.visible).to_owned()
        };
        self.send_cmd_if_started(TrayDbusCommand::NotifyStatus(id, sni_status));
        true
    }

    fn set_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        let (diff, notify) = {
            let mut state = self.inner.lock_state();
            let inst = state.instances.get_mut(&id)?;
            let diff = inst.menu_tracker.submit(menu);
            if diff.changed && !inst.showing_rescue_menu {
                inst.refresh_active_id_map();
            }
            let notify = if diff.changed && !inst.showing_rescue_menu {
                let rev = inst.bump_dbus_revision(diff.revision);
                let updated_props = if diff.structural_change {
                    Vec::new()
                } else {
                    collect_updated_props_for_diff(
                        inst.menu_tracker.current(),
                        &inst.active_id_map,
                        &diff,
                    )
                };
                Some((rev, updated_props))
            } else {
                None
            };
            (diff, notify)
        };
        if let Some((revision, updated_props)) = notify {
            self.send_cmd_if_started(TrayDbusCommand::NotifyMenuUpdated {
                id,
                revision,
                updated_props,
                removed_props: Vec::new(),
            });
        }
        Some(diff)
    }

    fn set_rescue_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        let (diff, notify_rev) = {
            let mut state = self.inner.lock_state();
            let now_ms = state.now_ms();
            let inst = state.instances.get_mut(&id)?;
            let diff = inst.rescue_menu_tracker.submit(menu);
            let switched = inst.sync_active_menu_state(now_ms);
            let notify_rev = if let Some(rev) = switched {
                Some(rev)
            } else if diff.changed && inst.showing_rescue_menu {
                inst.refresh_active_id_map();
                Some(inst.bump_dbus_revision(diff.revision))
            } else {
                None
            };
            (diff, notify_rev)
        };
        if let Some(revision) = notify_rev {
            self.send_cmd_if_started(TrayDbusCommand::NotifyMenuUpdated {
                id,
                revision,
                updated_props: Vec::new(),
                removed_props: Vec::new(),
            });
        }
        Some(diff)
    }

    fn set_activation_policy(&self, id: TrayId, policy: TrayActivationPolicy) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.activation_policy = policy;
        true
    }

    fn set_theme(&self, id: TrayId, theme: TrayThemeMode) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.theme = theme;
        true
    }

    fn register_rescue_callback(
        &self,
        id: TrayId,
        menu_id: TrayMenuId,
        callback: RescueCallback,
    ) -> bool {
        if !self.inner.lock_state().instances.contains_key(&id) {
            return false;
        }
        let mut callbacks = self.inner.lock_rescue_callbacks();
        callbacks.insert((id, menu_id), callback);
        true
    }

    fn unregister_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        let mut callbacks = self.inner.lock_rescue_callbacks();
        callbacks.remove(&(id, menu_id)).is_some()
    }

    fn report_heartbeat(&self, id: TrayId) -> bool {
        let switched_rev = {
            let mut state = self.inner.lock_state();
            let now_ms = state.now_ms();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.heartbeat.record_heartbeat(now_ms);
            inst.sync_active_menu_state(now_ms)
        };
        if let Some(revision) = switched_rev {
            self.send_cmd_if_started(TrayDbusCommand::NotifyMenuUpdated {
                id,
                revision,
                updated_props: Vec::new(),
                removed_props: Vec::new(),
            });
        }
        true
    }

    fn set_heartbeat_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        let switched_rev = {
            let mut state = self.inner.lock_state();
            let now_ms = state.now_ms();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.heartbeat.set_timeout_ms(timeout_ms);
            inst.sync_active_menu_state(now_ms)
        };
        if let Some(revision) = switched_rev {
            self.send_cmd_if_started(TrayDbusCommand::NotifyMenuUpdated {
                id,
                revision,
                updated_props: Vec::new(),
                removed_props: Vec::new(),
            });
        }
        true
    }

    fn set_heartbeat_stalled_override(&self, id: TrayId, stalled: Option<bool>) -> bool {
        let switched_rev = {
            let mut state = self.inner.lock_state();
            let now_ms = state.now_ms();
            let Some(inst) = state.instances.get_mut(&id) else {
                return false;
            };
            inst.heartbeat.set_forced_stalled(stalled);
            inst.sync_active_menu_state(now_ms)
        };
        if let Some(revision) = switched_rev {
            self.send_cmd_if_started(TrayDbusCommand::NotifyMenuUpdated {
                id,
                revision,
                updated_props: Vec::new(),
                removed_props: Vec::new(),
            });
        }
        true
    }

    fn is_heartbeat_stalled(&self, id: TrayId) -> bool {
        let state = self.inner.lock_state();
        let Some(inst) = state.instances.get(&id) else {
            return false;
        };
        resolve_effective_stalled(
            &inst.heartbeat,
            state.now_ms(),
            crate::heartbeat::MainLoopHeartbeat::global().snapshot(),
            crate::heartbeat::monotonic_now_ms(),
        )
    }

    fn show_notification(
        &self,
        id: TrayId,
        title: &str,
        body: &str,
        severity: TrayNotificationSeverity,
    ) -> bool {
        if !self.inner.lock_state().instances.contains_key(&id) {
            return false;
        }
        crate::linux_dbus::linux_show_notification(title, body, notification_urgency(severity))
    }

    fn drain_events(&self) -> Vec<TrayEvent> {
        let mut state = self.inner.lock_state();
        state.events.drain(..).collect()
    }

    fn supports_custom_menu(&self) -> bool {
        false
    }

    fn set_menu_presentation_policy(&self, id: TrayId, policy: TrayMenuPresentationPolicy) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.menu_presentation_policy = policy;
        true
    }

    fn set_custom_menu_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        let mut state = self.inner.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.custom_menu_timeout_ms = timeout_ms;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use zbus::zvariant::Value;

    use super::{
        DbusMenuIdMap, LinuxTrayBackend, LinuxTrayInstance, build_dbusmenu_layout,
        collect_updated_props_for_diff, encode_rgba_to_png, icon_source_to_sni_name,
        icon_source_to_sni_pixmap, item_dbus_id, item_is_menu_for_policy, item_object_path,
        menu_object_path, node_to_dbus_properties, tray_status_to_sni,
    };
    use crate::tray::TrayBackend;
    use crate::tray::menu::{TrayMenuIcon, TrayMenuModel, TrayMenuNode};
    use crate::tray::model::{
        TrayActivationPolicy, TrayConfig, TrayEvent, TrayIconSource, TrayId, TrayMenuId,
        TrayMenuPresentationPolicy, TrayRgbaFrame, TrayStatus, resolve_activation_event,
        resolve_menu_presentation_policy,
    };

    #[test]
    fn isolated_object_paths_and_ids_by_tray_id() {
        let id1 = TrayId(1);
        let id2 = TrayId(42);
        assert_eq!(item_object_path(id1), "/org/unbound_ui/Tray/1/Item");
        assert_eq!(menu_object_path(id1), "/org/unbound_ui/Tray/1/Menu");
        assert_eq!(item_dbus_id(id1), "unbound-ui-tray-1");

        assert_eq!(item_object_path(id2), "/org/unbound_ui/Tray/42/Item");
        assert_eq!(menu_object_path(id2), "/org/unbound_ui/Tray/42/Menu");
        assert_eq!(item_dbus_id(id2), "unbound-ui-tray-42");
        assert_ne!(item_object_path(id1), item_object_path(id2));
        assert_ne!(menu_object_path(id1), menu_object_path(id2));
    }

    #[test]
    fn tray_status_and_visibility_mapping_matches_sni_spec() {
        assert_eq!(tray_status_to_sni(TrayStatus::Active, true), "Active");
        assert_eq!(tray_status_to_sni(TrayStatus::Passive, true), "Passive");
        assert_eq!(
            tray_status_to_sni(TrayStatus::NeedsAttention, true),
            "NeedsAttention"
        );
        // 不可见时一律回落为 Passive。
        assert_eq!(tray_status_to_sni(TrayStatus::Active, false), "Passive");
        assert_eq!(
            tray_status_to_sni(TrayStatus::NeedsAttention, false),
            "Passive"
        );
    }

    #[test]
    fn rgba_icon_converts_to_big_endian_argb32_pixmap() {
        // 2x1 RGBA: pixel0=(R=0x10, G=0x20, B=0x30, A=0xFF), pixel1=(R=0xAA, G=0xBB, B=0xCC, A=0x80)
        let frame = TrayRgbaFrame::new(2, 1, vec![0x10, 0x20, 0x30, 0xFF, 0xAA, 0xBB, 0xCC, 0x80]);
        let rgba_src = TrayIconSource::rgba(vec![frame.clone()]);

        assert_eq!(icon_source_to_sni_name(&rgba_src), "");
        let pixmaps = icon_source_to_sni_pixmap(&rgba_src);
        assert_eq!(pixmaps.len(), 1);
        assert_eq!(pixmaps[0].0, 2);
        assert_eq!(pixmaps[0].1, 1);
        assert_eq!(
            pixmaps[0].2,
            vec![0xFF, 0x10, 0x20, 0x30, 0x80, 0xAA, 0xBB, 0xCC]
        );

        let theme_src = TrayIconSource::theme_name("unbound-tray-icon");
        assert_eq!(icon_source_to_sni_name(&theme_src), "unbound-tray-icon");
        assert!(icon_source_to_sni_pixmap(&theme_src).is_empty());

        let default_src = TrayIconSource::app_default();
        assert_eq!(
            icon_source_to_sni_name(&default_src),
            "application-x-executable"
        );

        // PNG 编码器应生成合法 PNG 魔数头与 IHDR/IDAT/IEND 块。
        let png = encode_rgba_to_png(&frame).expect("valid RGBA frame should encode to PNG");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(png.windows(4).any(|w| w == b"IHDR"));
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.windows(4).any(|w| w == b"IEND"));
    }

    #[test]
    fn dbusmenu_node_property_mapping_covers_all_variants() {
        let action = TrayMenuNode::action(1, "Show Window")
            .with_enabled(false)
            .with_shortcut_hint("Ctrl+Shift+U")
            .with_icon(TrayMenuIcon::ThemeName("window-restore".to_owned()));
        let action_props = node_to_dbus_properties(&action, &[]);
        assert_eq!(
            String::try_from(action_props.get("type").expect("type").clone()).expect("str"),
            "standard"
        );
        assert_eq!(
            String::try_from(action_props.get("label").expect("label").clone()).expect("str"),
            "Show Window\tCtrl+Shift+U"
        );
        assert!(
            !bool::try_from(action_props.get("enabled").expect("enabled").clone()).expect("bool")
        );
        assert!(
            bool::try_from(action_props.get("visible").expect("visible").clone()).expect("bool")
        );
        assert_eq!(
            String::try_from(action_props.get("icon-name").expect("icon-name").clone())
                .expect("str"),
            "window-restore"
        );
        assert!(action_props.contains_key("shortcut"));

        let check = TrayMenuNode::check_item(2, "Auto Sync", true);
        let check_props = node_to_dbus_properties(&check, &[]);
        assert_eq!(
            String::try_from(check_props.get("toggle-type").expect("toggle-type").clone())
                .expect("str"),
            "checkmark"
        );
        assert_eq!(
            i32::try_from(
                check_props
                    .get("toggle-state")
                    .expect("toggle-state")
                    .clone()
            )
            .expect("i32"),
            1
        );

        let radio = TrayMenuNode::radio_item(3, "Dark Theme", "theme", false);
        let radio_props = node_to_dbus_properties(&radio, &[]);
        assert_eq!(
            String::try_from(radio_props.get("toggle-type").expect("toggle-type").clone())
                .expect("str"),
            "radio"
        );
        assert_eq!(
            i32::try_from(
                radio_props
                    .get("toggle-state")
                    .expect("toggle-state")
                    .clone()
            )
            .expect("i32"),
            0
        );

        let sub = TrayMenuNode::submenu(10, "Theme", vec![radio]);
        let sub_props = node_to_dbus_properties(&sub, &[]);
        assert_eq!(
            String::try_from(
                sub_props
                    .get("children-display")
                    .expect("children-display")
                    .clone()
            )
            .expect("str"),
            "submenu"
        );

        let sep = TrayMenuNode::separator();
        let sep_props = node_to_dbus_properties(&sep, &[]);
        assert_eq!(
            String::try_from(sep_props.get("type").expect("type").clone()).expect("str"),
            "separator"
        );

        // 按 property_names 过滤时仅返回请求的属性键。
        let filtered = node_to_dbus_properties(&check, &["label".to_owned()]);
        assert_eq!(filtered.len(), 1);
        assert!(filtered.contains_key("label"));
    }

    #[test]
    fn dbusmenu_layout_respects_recursion_depth_and_subtrees() {
        let model = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Open"),
            TrayMenuNode::separator(),
            TrayMenuNode::submenu(
                10,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(11, "Light", "theme", true),
                    TrayMenuNode::radio_item(12, "Dark", "theme", false),
                ],
            ),
        ]);

        // depth = 0 仅返回根节点，不展开子节点。
        let (root_id0, _, children0) =
            build_dbusmenu_layout(&model, 0, 0, &[]).expect("root layout at depth 0");
        assert_eq!(root_id0, 0);
        assert!(children0.is_empty());

        // depth = 1 仅展开顶层 3 项，子菜单的子项保持空。
        let (_, _, children1) =
            build_dbusmenu_layout(&model, 0, 1, &[]).expect("root layout at depth 1");
        assert_eq!(children1.len(), 3);
        let Value::Structure(sub_struct1) = &children1[2] as &Value<'_> else {
            panic!("expected submenu structure");
        };
        let Value::Array(sub_children1) = &sub_struct1.fields()[2] else {
            panic!("expected submenu children array");
        };
        assert!(sub_children1.is_empty());

        // depth = -1 递归展开全部层级。
        let (_, _, children_all) =
            build_dbusmenu_layout(&model, 0, -1, &[]).expect("root layout at full depth");
        let Value::Structure(sub_struct_all) = &children_all[2] as &Value<'_> else {
            panic!("expected submenu structure");
        };
        let Value::Array(sub_children_all) = &sub_struct_all.fields()[2] else {
            panic!("expected submenu children array");
        };
        assert_eq!(sub_children_all.len(), 2);

        // 以子菜单映射后的 DBusMenu ID 为 parent_id 查询时返回对应子树。
        let id_map = DbusMenuIdMap::from_model(&model);
        let mapped_sub_id = id_map.dbus_id_for(TrayMenuId(10)).expect("submenu dbus id");
        let (sub_id, _, direct_sub_children) =
            build_dbusmenu_layout(&model, mapped_sub_id, 1, &[]).expect("submenu layout");
        assert_eq!(sub_id, mapped_sub_id);
        assert_eq!(direct_sub_children.len(), 2);
    }

    #[test]
    fn dbusmenu_supports_tray_menu_id_zero_without_root_collision() {
        let model = TrayMenuModel::new(vec![
            TrayMenuNode::action(0, "Zero Action"),
            TrayMenuNode::separator(),
            TrayMenuNode::action(1, "First Action"),
        ]);
        let id_map = DbusMenuIdMap::from_model(&model);
        let zero_dbus_id = id_map
            .dbus_id_for(TrayMenuId(0))
            .expect("TrayMenuId(0) should receive a positive DBusMenu ID");
        let first_dbus_id = id_map
            .dbus_id_for(TrayMenuId(1))
            .expect("TrayMenuId(1) should receive a positive DBusMenu ID");
        assert!(zero_dbus_id > 0);
        assert!(first_dbus_id > 0);
        assert_ne!(zero_dbus_id, first_dbus_id);
        assert_eq!(id_map.menu_id_for(zero_dbus_id), Some(TrayMenuId(0)));
        assert_eq!(id_map.menu_id_for(first_dbus_id), Some(TrayMenuId(1)));
        // 分隔线不映射到业务 `TrayMenuId`。
        assert_eq!(id_map.menu_id_for(2), None);

        // 布局树根节点保持 `0`，子节点均分配正整数 DBusMenu ID。
        let (root_id, _, children) =
            build_dbusmenu_layout(&model, 0, -1, &[]).expect("root layout with zero menu id");
        assert_eq!(root_id, 0);
        assert_eq!(children.len(), 3);
        let Value::Structure(zero_struct) = &children[0] as &Value<'_> else {
            panic!("expected action structure");
        };
        assert_eq!(
            i32::try_from(zero_struct.fields()[0].clone()).expect("dbus id"),
            zero_dbus_id
        );

        // 通过后端映射解析 DBusMenu ID 并派发 `TrayMenuId(0)`，与 Win32 行为对称。
        let backend = LinuxTrayBackend::new();
        let tray_id = backend
            .create(TrayConfig::new("ZeroMenu").with_menu(model.clone()))
            .expect("create tray with TrayMenuId(0)");
        assert_eq!(
            backend.inner.resolve_dbus_menu_id(tray_id, zero_dbus_id),
            Some(TrayMenuId(0))
        );
        assert!(!backend.inner.dispatch_menu_command(tray_id, TrayMenuId(0)));
        assert_eq!(
            backend.drain_events(),
            vec![TrayEvent::MenuCommand {
                id: tray_id,
                menu_id: TrayMenuId(0),
            }]
        );

        // 增量属性更新对 `TrayMenuId(0)` 同样生成对应正整数 DBusMenu ID 的更新项。
        let updated_model = TrayMenuModel::new(vec![
            TrayMenuNode::action(0, "Zero Action Updated"),
            TrayMenuNode::separator(),
            TrayMenuNode::action(1, "First Action"),
        ]);
        let diff = backend
            .set_menu(tray_id, updated_model.clone())
            .expect("menu diff");
        assert!(!diff.structural_change);
        let updated_props = collect_updated_props_for_diff(
            &updated_model,
            &DbusMenuIdMap::from_model(&updated_model),
            &diff,
        );
        assert_eq!(updated_props.len(), 1);
        assert_eq!(updated_props[0].0, zero_dbus_id);
        assert!(backend.destroy(tray_id));
    }

    #[test]
    fn heartbeat_stall_switches_rescue_menu_increments_revision_and_honors_item_is_menu() {
        let normal = TrayMenuModel::new(vec![TrayMenuNode::action(1, "Show")]);
        let rescue = TrayMenuModel::new(vec![TrayMenuNode::action(99, "Force Quit")]);
        let config = TrayConfig::new("App")
            .with_menu(normal.clone())
            .with_rescue_menu(rescue.clone())
            .with_heartbeat_timeout_ms(3_000);

        let mut inst = LinuxTrayInstance::from_config(config);
        let initial_rev = inst.dbus_menu_revision;
        assert_eq!(inst.active_menu(), &normal);

        let detached_snapshot = crate::heartbeat::MainLoopHeartbeat::new().snapshot();
        // 上报心跳并在阈值内：保持常规菜单与原修订号。
        inst.heartbeat.record_heartbeat(1_000);
        assert_eq!(
            inst.sync_active_menu_state_with_snapshot(3_500, detached_snapshot, 3_500),
            None
        );
        assert_eq!(inst.dbus_menu_revision, initial_rev);
        assert_eq!(inst.active_menu(), &normal);

        // 超过阈值后切换为急救菜单并递增修订号。
        let stalled_rev = inst
            .sync_active_menu_state_with_snapshot(4_000, detached_snapshot, 4_000)
            .expect("should switch to rescue menu");
        assert_eq!(stalled_rev, initial_rev + 1);
        assert_eq!(inst.active_menu(), &rescue);

        // 停滞期间重复检查不应重复递增修订号。
        assert_eq!(
            inst.sync_active_menu_state_with_snapshot(5_000, detached_snapshot, 5_000),
            None
        );
        assert_eq!(inst.dbus_menu_revision, stalled_rev);

        // 心跳恢复后切回常规菜单并再次递增修订号。
        inst.heartbeat.record_heartbeat(5_100);
        let recovered_rev = inst
            .sync_active_menu_state_with_snapshot(5_200, detached_snapshot, 5_200)
            .expect("should recover to normal menu");
        assert_eq!(recovered_rev, stalled_rev + 1);
        assert_eq!(inst.active_menu(), &normal);

        // ItemIsMenu 与激活降级语义校验（绝不伪造双击）。
        assert!(!item_is_menu_for_policy(
            TrayActivationPolicy::LeftActivateRightMenu
        ));
        assert!(item_is_menu_for_policy(TrayActivationPolicy::MenuOnly));
        assert_eq!(
            resolve_activation_event(TrayId(3), TrayActivationPolicy::MenuOnly, true),
            TrayEvent::ContextMenuRequested { id: TrayId(3) }
        );
        assert_eq!(
            resolve_activation_event(TrayId(3), TrayActivationPolicy::LeftActivateRightMenu, true),
            TrayEvent::Activated { id: TrayId(3) }
        );
    }

    #[test]
    fn rescue_callback_executes_synchronously_without_waking_main_loop() {
        let backend = LinuxTrayBackend::new();
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        backend.set_waker(Some(Arc::new(move || {
            wakes_clone.fetch_add(1, Ordering::SeqCst);
        })));

        let id = backend
            .create(TrayConfig::new("Worker"))
            .expect("create linux tray");
        let rescue_hits = Arc::new(AtomicUsize::new(0));
        let rescue_hits_clone = Arc::clone(&rescue_hits);
        assert!(backend.register_rescue_callback(
            id,
            TrayMenuId(99),
            Arc::new(move || {
                rescue_hits_clone.fetch_add(1, Ordering::SeqCst);
            })
        ));

        // 命中急救回调：零锁同步执行，不推送常规事件也不触发 waker。
        assert!(backend.inner.dispatch_menu_command(id, TrayMenuId(99)));
        assert_eq!(rescue_hits.load(Ordering::SeqCst), 1);
        assert!(backend.drain_events().is_empty());
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        // 未命中急救回调：推入 MenuCommand 并触发 waker。
        assert!(!backend.inner.dispatch_menu_command(id, TrayMenuId(1)));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(
            backend.drain_events(),
            vec![TrayEvent::MenuCommand {
                id,
                menu_id: TrayMenuId(1),
            }]
        );

        assert!(backend.destroy(id));
    }

    #[test]
    fn linux_backend_honestly_downgrades_custom_menu_policy_and_stores_settings() {
        let backend = LinuxTrayBackend::new();
        assert!(!backend.supports_custom_menu());
        assert_eq!(
            resolve_menu_presentation_policy(
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                backend.supports_custom_menu(),
            ),
            TrayMenuPresentationPolicy::NativeOnly
        );

        let id = backend
            .create(
                TrayConfig::new("Linux Custom Menu Policy")
                    .with_menu_presentation_policy(
                        TrayMenuPresentationPolicy::CustomWithNativeFallback,
                    )
                    .with_custom_menu_timeout_ms(250),
            )
            .expect("create linux tray");

        assert!(backend.set_menu_presentation_policy(id, TrayMenuPresentationPolicy::NativeOnly));
        assert!(backend.set_custom_menu_timeout_ms(id, 300));
        assert!(
            !backend.set_menu_presentation_policy(
                TrayId(999_999),
                TrayMenuPresentationPolicy::NativeOnly
            )
        );
        assert!(!backend.set_custom_menu_timeout_ms(TrayId(999_999), 300));
        assert!(backend.destroy(id));
    }
}
