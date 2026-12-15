//! Linux 纯 Rust 后台 D-Bus 工作线程（`zbus` + `async-io`，零 `tokio`、零 `libdbus-1-dev`）。
//!
//! 统一承载：
//! - `xdg-desktop-portal` `FileChooser`（打开/多选/保存/选目录对话框）；
//! - `xdg-desktop-portal` `Settings`（系统深色模式与强调色读取及 `SettingChanged` 实时订阅）；
//! - 桌面通知（`org.freedesktop.Notifications`）；
//! - 系统锁屏、会话切换与休眠/恢复原生事件监听（System Bus `org.freedesktop.login1` 与
//!   Session Bus `ScreenSaver` 多源订阅 + 共享状态去重）。
//!
//! 当运行环境缺少会话总线、系统总线或对应桌面服务时，所有请求与监听均安全快速降级为空值/`false`
//! 或静默无操作，不阻塞主线程。

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, mpsc};

use futures_lite::StreamExt;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, Message, MessageStream};

use crate::dialogs::FileDialogConfig;
use crate::linux_session_logic::{
    DBUS_PROPERTIES_IFACE, FREEDESKTOP_SCREENSAVER_IFACE, GNOME_SCREENSAVER_IFACE, LOGIN1_BUS_NAME,
    LOGIN1_MANAGER_IFACE, LOGIN1_MANAGER_PATH, LOGIN1_SESSION_IFACE, LinuxSessionEventTracker,
    LinuxSessionSignalPayload, classify_linux_session_signal,
};
use crate::portal_logic::{
    LinuxAppearanceSnapshot, convert_dialog_filters, decode_file_uri, parse_portal_accent_color,
    parse_portal_color_scheme,
};
use crate::window::SystemSessionEvent;

const PORTAL_BUS_NAME: &str = "org.freedesktop.portal.Desktop";
const PORTAL_OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SETTINGS_IFACE: &str = "org.freedesktop.portal.Settings";
const PORTAL_FILE_CHOOSER_IFACE: &str = "org.freedesktop.portal.FileChooser";
const PORTAL_REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
const APPEARANCE_NAMESPACE: &str = "org.freedesktop.appearance";
const LOGIN1_USER_IFACE: &str = "org.freedesktop.login1.User";
const SYSTEM_BUS_SOCKET_PATHS: [&str; 2] = [
    "/run/dbus/system_bus_socket",
    "/var/run/dbus/system_bus_socket",
];

type ThemeListener = Arc<dyn Fn(bool) + Send + Sync>;
type AccentListener = Arc<dyn Fn([u8; 4]) + Send + Sync>;

/// 系统会话与电源事件监听器回调：返回 `true` 保持注册，返回 `false` 表示接收端已关闭并自动清理。
pub(crate) type SystemSessionListener = Arc<dyn Fn(SystemSessionEvent) -> bool + Send + Sync>;

struct SystemSessionListenerEntry {
    id: u64,
    callback: SystemSessionListener,
}

/// System Bus 与 Session Bus 共享的事件去重与监听器分发中心。
pub(crate) struct SystemSessionHub {
    next_id: AtomicU64,
    tracker: Mutex<LinuxSessionEventTracker>,
    listeners: Mutex<Vec<SystemSessionListenerEntry>>,
}

impl SystemSessionHub {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            tracker: Mutex::new(LinuxSessionEventTracker::new()),
            listeners: Mutex::new(Vec::new()),
        }
    }

    fn register(self: &Arc<Self>, callback: SystemSessionListener) -> SystemSessionListenerGuard {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut list) = self.listeners.lock() {
            list.push(SystemSessionListenerEntry { id, callback });
        }
        SystemSessionListenerGuard {
            id,
            hub: Arc::clone(self),
        }
    }

    fn unregister(&self, id: u64) {
        if let Ok(mut list) = self.listeners.lock() {
            list.retain(|entry| entry.id != id);
        }
    }

    fn dispatch(&self, raw_event: SystemSessionEvent) {
        let accepted = self
            .tracker
            .lock()
            .ok()
            .and_then(|mut tracker| tracker.accept(raw_event));
        let Some(event) = accepted else {
            return;
        };
        let snapshot: Vec<(u64, SystemSessionListener)> = self
            .listeners
            .lock()
            .map(|list| {
                list.iter()
                    .map(|entry| (entry.id, Arc::clone(&entry.callback)))
                    .collect()
            })
            .unwrap_or_default();
        let mut dead_ids = Vec::new();
        for (id, callback) in snapshot {
            if !callback(event) {
                dead_ids.push(id);
            }
        }
        if !dead_ids.is_empty()
            && let Ok(mut list) = self.listeners.lock()
        {
            list.retain(|entry| !dead_ids.contains(&entry.id));
        }
    }

    #[cfg(test)]
    fn listener_count(&self) -> usize {
        self.listeners.lock().map(|list| list.len()).unwrap_or(0)
    }
}

/// Linux D-Bus 系统会话/电源事件监听器注销守卫。
///
/// 持有期间回调保持激活；`Drop` 时自动从监听器表移除，避免后端销毁或测试反复启停造成泄漏。
#[must_use]
pub(crate) struct SystemSessionListenerGuard {
    id: u64,
    hub: Arc<SystemSessionHub>,
}

impl Drop for SystemSessionListenerGuard {
    fn drop(&mut self) {
        self.hub.unregister(self.id);
    }
}

enum DbusCommand {
    OpenFile {
        config: FileDialogConfig,
        directory: bool,
        reply: mpsc::Sender<Vec<PathBuf>>,
    },
    SaveFile {
        config: FileDialogConfig,
        reply: mpsc::Sender<Option<PathBuf>>,
    },
    ShowNotification {
        title: String,
        message: String,
        urgency: u8,
        reply: mpsc::Sender<bool>,
    },
}

struct DbusRuntime {
    cmd_tx: Mutex<mpsc::Sender<DbusCommand>>,
    appearance: Arc<RwLock<LinuxAppearanceSnapshot>>,
    theme_listeners: Arc<Mutex<Vec<ThemeListener>>>,
    accent_listeners: Arc<Mutex<Vec<AccentListener>>>,
}

static DBUS_RUNTIME: OnceLock<Option<DbusRuntime>> = OnceLock::new();
static SYSTEM_SESSION_HUB: OnceLock<Arc<SystemSessionHub>> = OnceLock::new();
static SYSTEM_BUS_STARTED: OnceLock<()> = OnceLock::new();
static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_handle_token() -> String {
    let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("unbound_ui_{}_{}", std::process::id(), seq)
}

fn system_session_hub() -> &'static Arc<SystemSessionHub> {
    SYSTEM_SESSION_HUB.get_or_init(|| Arc::new(SystemSessionHub::new()))
}

fn has_system_bus_at(env_addr: Option<&OsStr>, socket_paths: &[&Path]) -> bool {
    env_addr.is_some_and(|v| !v.is_empty()) || socket_paths.iter().any(|path| path.exists())
}

/// 检测当前进程环境是否具备可用的 D-Bus Session Bus 地址或运行时套接字。
pub(crate) fn has_session_bus_env() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .map(|dir| PathBuf::from(dir).join("bus").exists())
            .unwrap_or(false)
}

/// 独立检测当前进程环境是否具备可用的 D-Bus System Bus 地址或系统套接字。
///
/// 不复用 [`has_session_bus_env`]，确保在仅存在 System Bus 的环境中仍可独立监听 `login1`。
pub(crate) fn has_system_bus_env() -> bool {
    let env_addr = std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS");
    let sockets = [
        Path::new(SYSTEM_BUS_SOCKET_PATHS[0]),
        Path::new(SYSTEM_BUS_SOCKET_PATHS[1]),
    ];
    has_system_bus_at(env_addr.as_deref(), &sockets)
}

fn ensure_system_bus_listener_started() {
    if !has_system_bus_env() {
        return;
    }
    SYSTEM_BUS_STARTED.get_or_init(|| {
        let hub = Arc::clone(system_session_hub());
        let _ = std::thread::Builder::new()
            .name("unbound-dbus-system".to_string())
            .spawn(move || {
                futures_lite::future::block_on(run_system_bus_worker(hub));
            });
    });
}

fn runtime() -> Option<&'static DbusRuntime> {
    DBUS_RUNTIME
        .get_or_init(|| {
            if !has_session_bus_env() {
                return None;
            }
            let (cmd_tx, cmd_rx) = mpsc::channel::<DbusCommand>();
            let appearance = Arc::new(RwLock::new(LinuxAppearanceSnapshot::default()));
            let theme_listeners: Arc<Mutex<Vec<ThemeListener>>> = Arc::new(Mutex::new(Vec::new()));
            let accent_listeners: Arc<Mutex<Vec<AccentListener>>> =
                Arc::new(Mutex::new(Vec::new()));

            let bg_appearance = Arc::clone(&appearance);
            let bg_listeners = Arc::clone(&theme_listeners);
            let bg_accent_listeners = Arc::clone(&accent_listeners);
            let bg_session_hub = Arc::clone(system_session_hub());

            let _ = std::thread::Builder::new()
                .name("unbound-dbus".to_string())
                .spawn(move || {
                    futures_lite::future::block_on(run_dbus_worker(
                        cmd_rx,
                        bg_appearance,
                        bg_listeners,
                        bg_accent_listeners,
                        bg_session_hub,
                    ));
                });

            Some(DbusRuntime {
                cmd_tx: Mutex::new(cmd_tx),
                appearance,
                theme_listeners,
                accent_listeners,
            })
        })
        .as_ref()
}

/// 零阻塞读取已缓存的 Linux 桌面外观快照（深色模式与强调色）。
#[must_use]
pub(crate) fn cached_appearance() -> LinuxAppearanceSnapshot {
    let Some(rt) = runtime() else {
        return LinuxAppearanceSnapshot::default();
    };
    rt.appearance.read().map(|g| *g).unwrap_or_default()
}

/// 注册系统深色模式实时变更回调（当 `SettingChanged` 到达时触发并唤醒 UI 主循环）。
pub(crate) fn register_theme_change_listener(listener: ThemeListener) {
    let Some(rt) = runtime() else {
        return;
    };
    if let Ok(mut list) = rt.theme_listeners.lock() {
        list.push(listener);
    }
}

/// 注册系统强调色实时变更回调（当 `accent-color` 的 `SettingChanged` 到达且颜色变化时触发）。
pub(crate) fn register_accent_change_listener(listener: AccentListener) {
    let Some(rt) = runtime() else {
        return;
    };
    if let Ok(mut list) = rt.accent_listeners.lock() {
        list.push(listener);
    }
}

/// 注册 Linux 系统锁屏、会话切换与休眠/恢复事件监听器。
///
/// 返回的 [`SystemSessionListenerGuard`] 释放时自动反注册；后台分别按需拉起 System Bus
/// （`org.freedesktop.login1`）与 Session Bus（`ScreenSaver`）监听线程并共享去重状态机。
/// 当环境缺少对应 D-Bus 总线或服务时静默降级、绝不阻塞调用线程。
pub(crate) fn register_system_session_listener(
    listener: SystemSessionListener,
) -> SystemSessionListenerGuard {
    let guard = system_session_hub().register(listener);
    let _ = runtime();
    ensure_system_bus_listener_started();
    guard
}

/// 通过 `xdg-desktop-portal` `FileChooser` 打开单个或多个文件（无服务时返回空列表）。
pub(crate) fn portal_open_files(config: &FileDialogConfig) -> Vec<PathBuf> {
    let Some(rt) = runtime() else {
        return Vec::new();
    };
    let (reply_tx, reply_rx) = mpsc::channel();
    let sent = rt.cmd_tx.lock().ok().is_some_and(|tx| {
        tx.send(DbusCommand::OpenFile {
            config: config.clone(),
            directory: false,
            reply: reply_tx,
        })
        .is_ok()
    });
    if !sent {
        return Vec::new();
    }
    reply_rx.recv().unwrap_or_default()
}

/// 通过 `xdg-desktop-portal` `FileChooser` 选择单个目录（无服务时返回 `None`）。
pub(crate) fn portal_pick_folder(config: &FileDialogConfig) -> Option<PathBuf> {
    portal_pick_folders(config).into_iter().next()
}

/// 通过 `xdg-desktop-portal` `FileChooser` 选择单个或多个目录（无服务时返回空列表）。
pub(crate) fn portal_pick_folders(config: &FileDialogConfig) -> Vec<PathBuf> {
    let Some(rt) = runtime() else {
        return Vec::new();
    };
    let (reply_tx, reply_rx) = mpsc::channel();
    let sent = rt.cmd_tx.lock().ok().is_some_and(|tx| {
        tx.send(DbusCommand::OpenFile {
            config: config.clone(),
            directory: true,
            reply: reply_tx,
        })
        .is_ok()
    });
    if !sent {
        return Vec::new();
    }
    reply_rx.recv().unwrap_or_default()
}

/// 通过 `org.freedesktop.Notifications` 发送桌面气泡通知（无通知守护进程时返回 `false`）。
pub(crate) fn linux_show_notification(title: &str, message: &str, urgency: u8) -> bool {
    let Some(rt) = runtime() else {
        return false;
    };
    let (reply_tx, reply_rx) = mpsc::channel();
    let sent = rt.cmd_tx.lock().ok().is_some_and(|tx| {
        tx.send(DbusCommand::ShowNotification {
            title: title.to_owned(),
            message: message.to_owned(),
            urgency,
            reply: reply_tx,
        })
        .is_ok()
    });
    if !sent {
        return false;
    }
    reply_rx.recv().unwrap_or(false)
}

/// 通过 `xdg-desktop-portal` `FileChooser` 打开保存文件对话框（无服务时返回 `None`）。
pub(crate) fn portal_save_file(config: &FileDialogConfig) -> Option<PathBuf> {
    let rt = runtime()?;
    let (reply_tx, reply_rx) = mpsc::channel();
    let sent = rt.cmd_tx.lock().ok().is_some_and(|tx| {
        tx.send(DbusCommand::SaveFile {
            config: config.clone(),
            reply: reply_tx,
        })
        .is_ok()
    });
    if !sent {
        return None;
    }
    reply_rx.recv().ok().flatten()
}

async fn run_dbus_worker(
    cmd_rx: mpsc::Receiver<DbusCommand>,
    appearance: Arc<RwLock<LinuxAppearanceSnapshot>>,
    theme_listeners: Arc<Mutex<Vec<ThemeListener>>>,
    accent_listeners: Arc<Mutex<Vec<AccentListener>>>,
    session_hub: Arc<SystemSessionHub>,
) {
    let Ok(conn) = Connection::session().await else {
        drain_commands_offline(cmd_rx);
        return;
    };

    // 1. 启动时异步读取初始深色模式与系统强调色
    refresh_initial_appearance(&conn, &appearance).await;

    // 2. 在独立子线程监听 `SettingChanged` 与 `ScreenSaver::ActiveChanged` 信号，
    // 保证文件对话框等待期间不阻塞主题与锁屏推送
    let sig_conn = conn.clone();
    let sig_appearance = Arc::clone(&appearance);
    let sig_listeners = Arc::clone(&theme_listeners);
    let sig_accent_listeners = Arc::clone(&accent_listeners);
    let sig_session_hub = Arc::clone(&session_hub);
    let _ = std::thread::Builder::new()
        .name("unbound-dbus-signals".to_string())
        .spawn(move || {
            futures_lite::future::block_on(watch_session_bus_signals(
                sig_conn,
                sig_appearance,
                sig_listeners,
                sig_accent_listeners,
                sig_session_hub,
            ));
        });

    // 3. 处理来自 UI / 后台线程的同步/异步请求
    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            DbusCommand::OpenFile {
                config,
                directory,
                reply,
            } => {
                let paths = handle_open_file(&conn, &config, directory).await;
                let _ = reply.send(paths);
            }
            DbusCommand::SaveFile { config, reply } => {
                let path = handle_save_file(&conn, &config).await;
                let _ = reply.send(path);
            }
            DbusCommand::ShowNotification {
                title,
                message,
                urgency,
                reply,
            } => {
                let ok = handle_show_notification(&conn, &title, &message, urgency).await;
                let _ = reply.send(ok);
            }
        }
    }
}

fn drain_commands_offline(cmd_rx: mpsc::Receiver<DbusCommand>) {
    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            DbusCommand::OpenFile { reply, .. } => {
                let _ = reply.send(Vec::new());
            }
            DbusCommand::SaveFile { reply, .. } => {
                let _ = reply.send(None);
            }
            DbusCommand::ShowNotification { reply, .. } => {
                let _ = reply.send(false);
            }
        }
    }
}

fn unwrap_variant_u32(val: &OwnedValue) -> Option<u32> {
    if let Ok(v) = u32::try_from(val.clone()) {
        return Some(v);
    }
    if let Value::Value(inner) = val as &Value<'_> {
        if let Value::U32(v) = inner.as_ref() {
            return Some(*v);
        }
    }
    None
}

fn unwrap_variant_bool(val: &OwnedValue) -> Option<bool> {
    let mut inner: &Value<'_> = val;
    while let Value::Value(wrapped) = inner {
        inner = wrapped.as_ref();
    }
    match inner {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn unwrap_variant_rgb(val: &OwnedValue) -> Option<(f64, f64, f64)> {
    if let Ok(rgb) = <(f64, f64, f64)>::try_from(val.clone()) {
        return Some(rgb);
    }
    if let Value::Value(inner) = val as &Value<'_> {
        if let Value::Structure(s) = inner.as_ref() {
            let fields = s.fields();
            if fields.len() == 3 {
                if let (Value::F64(r), Value::F64(g), Value::F64(b)) =
                    (&fields[0], &fields[1], &fields[2])
                {
                    return Some((*r, *g, *b));
                }
            }
        }
    }
    None
}

fn merge_message_streams(
    streams: Vec<MessageStream>,
) -> Option<futures_lite::stream::Boxed<zbus::Result<Message>>> {
    let mut iter = streams.into_iter().map(StreamExt::boxed);
    let first = iter.next()?;
    Some(iter.fold(first, |acc, next| {
        futures_lite::stream::or(acc, next).boxed()
    }))
}

fn dispatch_system_session_message(msg: &Message, hub: &SystemSessionHub) {
    let header = msg.header();
    let iface = header
        .interface()
        .map_or("", zbus::names::InterfaceName::as_str);
    let member = header.member().map_or("", zbus::names::MemberName::as_str);
    let events = match (iface, member) {
        (LOGIN1_MANAGER_IFACE, "PrepareForSleep")
        | (FREEDESKTOP_SCREENSAVER_IFACE | GNOME_SCREENSAVER_IFACE, "ActiveChanged") => {
            match msg.body().deserialize::<bool>() {
                Ok(flag) => classify_linux_session_signal(
                    iface,
                    member,
                    LinuxSessionSignalPayload::Bool(flag),
                ),
                Err(_) => Vec::new(),
            }
        }
        (LOGIN1_SESSION_IFACE, "Lock" | "Unlock") => {
            classify_linux_session_signal(iface, member, LinuxSessionSignalPayload::Empty)
        }
        (DBUS_PROPERTIES_IFACE, "PropertiesChanged") => {
            match msg
                .body()
                .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
            {
                Ok((changed_iface, changed_props, _invalidated)) => {
                    let locked_hint = changed_props
                        .get("LockedHint")
                        .and_then(unwrap_variant_bool);
                    let active = changed_props.get("Active").and_then(unwrap_variant_bool);
                    classify_linux_session_signal(
                        iface,
                        member,
                        LinuxSessionSignalPayload::PropertiesChanged {
                            changed_interface: &changed_iface,
                            locked_hint,
                            active,
                        },
                    )
                }
                Err(_) => Vec::new(),
            }
        }
        _ => Vec::new(),
    };
    for event in events {
        hub.dispatch(event);
    }
}

fn non_empty_env_str(raw: Option<&OsStr>) -> Option<String> {
    let text = raw?.to_str()?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}

/// 校验 `login1` 返回的会话对象路径：过滤空字符串与占位根路径 `"/"`。
fn normalize_login1_session_path(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// 解析 `org.freedesktop.login1.User` 的 `Display` 属性（签名 `(so)`）并提取主图形会话路径。
///
/// 兼容 `Properties.Get` 的外层 `Variant` 包装，忽略空路径或 `"/"` 占位路径。
fn extract_login1_user_display_path(val: &OwnedValue) -> Option<String> {
    let mut inner: &Value<'_> = val;
    while let Value::Value(wrapped) = inner {
        inner = wrapped.as_ref();
    }
    let Value::Structure(structure) = inner else {
        return None;
    };
    let fields = structure.fields();
    if fields.len() != 2 {
        return None;
    }
    match &fields[1] {
        Value::ObjectPath(path) => normalize_login1_session_path(path.as_str()),
        _ => None,
    }
}

/// 按兼容现代 `systemd --user`（`app-*.scope`）桌面的优先级解析当前用户的 `login1` 会话路径：
/// 1. `GetSessionByPID(pid)`；
/// 2. 非空 `XDG_SESSION_ID` 对应的 `GetSession(id)`；
/// 3. `GetSession("auto")`；
/// 4. `GetUser(geteuid())` 并读取 `org.freedesktop.login1.User::Display` 属性。
async fn resolve_current_login1_session_path(conn: &Connection) -> Option<String> {
    if let Ok(reply) = conn
        .call_method(
            Some(LOGIN1_BUS_NAME),
            LOGIN1_MANAGER_PATH,
            Some(LOGIN1_MANAGER_IFACE),
            "GetSessionByPID",
            &(std::process::id(),),
        )
        .await
        && let Ok(path) = reply.body().deserialize::<OwnedObjectPath>()
        && let Some(valid) = normalize_login1_session_path(path.as_str())
    {
        return Some(valid);
    }

    if let Some(session_id) = non_empty_env_str(std::env::var_os("XDG_SESSION_ID").as_deref())
        && let Ok(reply) = conn
            .call_method(
                Some(LOGIN1_BUS_NAME),
                LOGIN1_MANAGER_PATH,
                Some(LOGIN1_MANAGER_IFACE),
                "GetSession",
                &(session_id,),
            )
            .await
        && let Ok(path) = reply.body().deserialize::<OwnedObjectPath>()
        && let Some(valid) = normalize_login1_session_path(path.as_str())
    {
        return Some(valid);
    }

    if let Ok(reply) = conn
        .call_method(
            Some(LOGIN1_BUS_NAME),
            LOGIN1_MANAGER_PATH,
            Some(LOGIN1_MANAGER_IFACE),
            "GetSession",
            &("auto",),
        )
        .await
        && let Ok(path) = reply.body().deserialize::<OwnedObjectPath>()
        && let Some(valid) = normalize_login1_session_path(path.as_str())
    {
        return Some(valid);
    }

    // SAFETY: `libc::geteuid` 为无前置条件的纯 POSIX 查询调用，始终返回当前有效用户 UID。
    let uid: u32 = unsafe { libc::geteuid() };
    if let Ok(reply) = conn
        .call_method(
            Some(LOGIN1_BUS_NAME),
            LOGIN1_MANAGER_PATH,
            Some(LOGIN1_MANAGER_IFACE),
            "GetUser",
            &(uid,),
        )
        .await
        && let Ok(user_path) = reply.body().deserialize::<OwnedObjectPath>()
        && let Ok(prop_reply) = conn
            .call_method(
                Some(LOGIN1_BUS_NAME),
                user_path.as_str(),
                Some(DBUS_PROPERTIES_IFACE),
                "Get",
                &(LOGIN1_USER_IFACE, "Display"),
            )
            .await
        && let Ok(val) = prop_reply.body().deserialize::<OwnedValue>()
        && let Some(valid) = extract_login1_user_display_path(&val)
    {
        return Some(valid);
    }

    None
}

fn build_signal_match_rule<'a>(
    sender: Option<&'a str>,
    iface: &'a str,
    member: &'a str,
    path: &'a str,
) -> Option<MatchRule<'a>> {
    let builder = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(iface)
        .ok()?
        .member(member)
        .ok()?
        .path(path)
        .ok()?;
    let builder = match sender {
        Some(bus_name) => builder.sender(bus_name).ok()?,
        None => builder,
    };
    Some(builder.build())
}

async fn build_system_bus_stream(
    conn: &Connection,
    sender: Option<&str>,
    session_path: Option<&str>,
) -> Option<futures_lite::stream::Boxed<zbus::Result<Message>>> {
    let mut streams = Vec::new();
    if let Some(rule) = build_signal_match_rule(
        sender,
        LOGIN1_MANAGER_IFACE,
        "PrepareForSleep",
        LOGIN1_MANAGER_PATH,
    ) && let Ok(stream) = MessageStream::for_match_rule(rule, conn, Some(16)).await
    {
        streams.push(stream);
    }

    // 仅订阅当前进程所属会话路径的 Lock/Unlock/PropertiesChanged，避免多用户机器上串扰其他会话
    if let Some(path) = session_path {
        for (iface, member) in [
            (LOGIN1_SESSION_IFACE, "Lock"),
            (LOGIN1_SESSION_IFACE, "Unlock"),
            (DBUS_PROPERTIES_IFACE, "PropertiesChanged"),
        ] {
            if let Some(rule) = build_signal_match_rule(sender, iface, member, path)
                && let Ok(stream) = MessageStream::for_match_rule(rule, conn, Some(16)).await
            {
                streams.push(stream);
            }
        }
    }

    merge_message_streams(streams)
}

async fn run_system_bus_worker(hub: Arc<SystemSessionHub>) {
    let Ok(conn) = Connection::system().await else {
        return;
    };
    let session_path = resolve_current_login1_session_path(&conn).await;
    let Some(mut stream) =
        build_system_bus_stream(&conn, Some(LOGIN1_BUS_NAME), session_path.as_deref()).await
    else {
        return;
    };
    while let Some(Ok(msg)) = stream.next().await {
        dispatch_system_session_message(&msg, &hub);
    }
}

async fn build_screensaver_streams(conn: &Connection) -> Vec<MessageStream> {
    let mut streams = Vec::new();
    for iface in [FREEDESKTOP_SCREENSAVER_IFACE, GNOME_SCREENSAVER_IFACE] {
        if let Ok(rule) = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(iface)
            .and_then(|b| b.member("ActiveChanged"))
            .map(zbus::match_rule::Builder::build)
            && let Ok(stream) = MessageStream::for_match_rule(rule, conn, Some(16)).await
        {
            streams.push(stream);
        }
    }
    streams
}

async fn refresh_initial_appearance(
    conn: &Connection,
    appearance: &Arc<RwLock<LinuxAppearanceSnapshot>>,
) {
    let mut snap = LinuxAppearanceSnapshot::default();
    if let Ok(reply) = conn
        .call_method(
            Some(PORTAL_BUS_NAME),
            PORTAL_OBJECT_PATH,
            Some(PORTAL_SETTINGS_IFACE),
            "ReadOne",
            &(APPEARANCE_NAMESPACE, "color-scheme"),
        )
        .await
    {
        if let Ok(val) = reply.body().deserialize::<OwnedValue>() {
            if let Some(raw) = unwrap_variant_u32(&val) {
                snap.dark_mode = parse_portal_color_scheme(raw).is_dark();
            }
        }
    }
    if let Ok(reply) = conn
        .call_method(
            Some(PORTAL_BUS_NAME),
            PORTAL_OBJECT_PATH,
            Some(PORTAL_SETTINGS_IFACE),
            "ReadOne",
            &(APPEARANCE_NAMESPACE, "accent-color"),
        )
        .await
    {
        if let Ok(val) = reply.body().deserialize::<OwnedValue>() {
            if let Some((r, g, b)) = unwrap_variant_rgb(&val) {
                snap.accent_srgb8 = parse_portal_accent_color(r, g, b);
            }
        }
    }
    if let Ok(mut guard) = appearance.write() {
        *guard = snap;
    }
}

fn handle_portal_setting_changed(
    msg: &Message,
    appearance: &Arc<RwLock<LinuxAppearanceSnapshot>>,
    theme_listeners: &Arc<Mutex<Vec<ThemeListener>>>,
    accent_listeners: &Arc<Mutex<Vec<AccentListener>>>,
) {
    let Ok((ns, key, val)) = msg.body().deserialize::<(String, String, OwnedValue)>() else {
        return;
    };
    if ns != APPEARANCE_NAMESPACE {
        return;
    }
    match key.as_str() {
        "color-scheme" => {
            if let Some(raw) = unwrap_variant_u32(&val) {
                let dark = parse_portal_color_scheme(raw).is_dark();
                if let Ok(mut guard) = appearance.write() {
                    guard.dark_mode = dark;
                }
                if let Some(is_dark) = dark {
                    if let Ok(listeners) = theme_listeners.lock() {
                        for cb in listeners.iter() {
                            cb(is_dark);
                        }
                    }
                }
            }
        }
        "accent-color" => {
            if let Some((r, g, b)) = unwrap_variant_rgb(&val) {
                let accent = parse_portal_accent_color(r, g, b);
                let (changed, dark_hint) = if let Ok(mut guard) = appearance.write() {
                    let changed = guard.accent_srgb8 != accent;
                    guard.accent_srgb8 = accent;
                    (changed, guard.dark_mode)
                } else {
                    (false, None)
                };
                if changed
                    && let Some(color) = accent
                    && let Ok(listeners) = accent_listeners.lock()
                {
                    for cb in listeners.iter() {
                        cb(color);
                    }
                }
                if let Some(is_dark) = dark_hint {
                    if let Ok(listeners) = theme_listeners.lock() {
                        for cb in listeners.iter() {
                            cb(is_dark);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

async fn watch_session_bus_signals(
    conn: Connection,
    appearance: Arc<RwLock<LinuxAppearanceSnapshot>>,
    theme_listeners: Arc<Mutex<Vec<ThemeListener>>>,
    accent_listeners: Arc<Mutex<Vec<AccentListener>>>,
    session_hub: Arc<SystemSessionHub>,
) {
    let mut streams = Vec::new();
    if let Ok(rule) = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(PORTAL_SETTINGS_IFACE)
        .and_then(|b| b.member("SettingChanged"))
        .map(zbus::match_rule::Builder::build)
        && let Ok(stream) = MessageStream::for_match_rule(rule, &conn, Some(32)).await
    {
        streams.push(stream);
    }
    streams.extend(build_screensaver_streams(&conn).await);

    let Some(mut stream) = merge_message_streams(streams) else {
        return;
    };
    while let Some(Ok(msg)) = stream.next().await {
        match msg
            .header()
            .interface()
            .map(zbus::names::InterfaceName::as_str)
        {
            Some(PORTAL_SETTINGS_IFACE) => {
                handle_portal_setting_changed(
                    &msg,
                    &appearance,
                    &theme_listeners,
                    &accent_listeners,
                );
            }
            Some(FREEDESKTOP_SCREENSAVER_IFACE | GNOME_SCREENSAVER_IFACE) => {
                dispatch_system_session_message(&msg, &session_hub);
            }
            _ => {}
        }
    }
}

fn build_portal_filters(filters: &[(String, String)]) -> Option<Value<'static>> {
    let converted = convert_dialog_filters(filters);
    if converted.is_empty() {
        return None;
    }
    let raw: Vec<(String, Vec<(u32, String)>)> = converted
        .into_iter()
        .map(|f| (f.name, f.patterns))
        .collect();
    Some(Value::from(raw))
}

/// 依据 `xdg-desktop-portal` 规范在发起调用前预计算请求对象路径并订阅 `Response` 信号，
/// 彻底避免快速取消/失败时信号先于订阅到达导致的永久阻塞竞态。
fn predict_portal_request_path(conn: &Connection, token: &str) -> Option<String> {
    let unique = conn.unique_name()?;
    let sender = unique.as_str().trim_start_matches(':').replace('.', "_");
    Some(format!(
        "/org/freedesktop/portal/desktop/request/{sender}/{token}"
    ))
}

async fn subscribe_portal_response(conn: &Connection, request_path: &str) -> Option<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(PORTAL_REQUEST_IFACE)
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(request_path))
        .ok()?
        .build();
    MessageStream::for_match_rule(rule, conn, Some(4))
        .await
        .ok()
}

async fn read_portal_response_uris(mut stream: MessageStream) -> Vec<PathBuf> {
    if let Some(Ok(msg)) = stream.next().await {
        let Ok((response_code, results)) = msg
            .body()
            .deserialize::<(u32, HashMap<String, OwnedValue>)>()
        else {
            return Vec::new();
        };
        if response_code != 0 {
            return Vec::new();
        }
        let Some(uris_val) = results.get("uris") else {
            return Vec::new();
        };
        let Ok(uris) = Vec::<String>::try_from(uris_val.clone()) else {
            return Vec::new();
        };
        return uris.iter().filter_map(|u| decode_file_uri(u)).collect();
    }
    Vec::new()
}

async fn handle_open_file(
    conn: &Connection,
    config: &FileDialogConfig,
    directory: bool,
) -> Vec<PathBuf> {
    let title = config.title.as_deref().unwrap_or(if directory {
        "Select Folder"
    } else {
        "Open File"
    });
    let token = next_handle_token();
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("multiple", Value::from(config.multi_select));
    options.insert("directory", Value::from(directory));
    let folder_bytes: Option<Vec<u8>> = config.initial_dir.as_ref().map(|dir| {
        let mut b = dir.to_string_lossy().as_bytes().to_vec();
        b.push(0);
        b
    });
    if let Some(bytes) = &folder_bytes {
        options.insert("current_folder", Value::from(bytes.as_slice()));
    }
    let filters_owned = if directory {
        None
    } else {
        build_portal_filters(&config.filters)
    };
    if let Some(fval) = filters_owned {
        options.insert("filters", fval);
    }

    let pre_stream = match predict_portal_request_path(conn, &token) {
        Some(path) => subscribe_portal_response(conn, &path).await,
        None => None,
    };
    let Ok(reply) = conn
        .call_method(
            Some(PORTAL_BUS_NAME),
            PORTAL_OBJECT_PATH,
            Some(PORTAL_FILE_CHOOSER_IFACE),
            "OpenFile",
            &("", title, options),
        )
        .await
    else {
        return Vec::new();
    };
    let Ok(req_path) = reply.body().deserialize::<OwnedObjectPath>() else {
        return Vec::new();
    };
    let stream = match pre_stream {
        Some(st) => st,
        None => match subscribe_portal_response(conn, req_path.as_str()).await {
            Some(st) => st,
            None => return Vec::new(),
        },
    };
    read_portal_response_uris(stream).await
}

async fn handle_save_file(conn: &Connection, config: &FileDialogConfig) -> Option<PathBuf> {
    let title = config.title.as_deref().unwrap_or("Save File");
    let token = next_handle_token();
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    if let Some(name) = &config.default_name {
        options.insert("current_name", Value::from(name.as_str()));
    }
    let folder_bytes: Option<Vec<u8>> = config.initial_dir.as_ref().map(|dir| {
        let mut b = dir.to_string_lossy().as_bytes().to_vec();
        b.push(0);
        b
    });
    if let Some(bytes) = &folder_bytes {
        options.insert("current_folder", Value::from(bytes.as_slice()));
    }
    let filters_owned = build_portal_filters(&config.filters);
    if let Some(fval) = filters_owned {
        options.insert("filters", fval);
    }

    let pre_stream = match predict_portal_request_path(conn, &token) {
        Some(path) => subscribe_portal_response(conn, &path).await,
        None => None,
    };
    let Ok(reply) = conn
        .call_method(
            Some(PORTAL_BUS_NAME),
            PORTAL_OBJECT_PATH,
            Some(PORTAL_FILE_CHOOSER_IFACE),
            "SaveFile",
            &("", title, options),
        )
        .await
    else {
        return None;
    };
    let Ok(req_path) = reply.body().deserialize::<OwnedObjectPath>() else {
        return None;
    };
    let stream = match pre_stream {
        Some(st) => st,
        None => subscribe_portal_response(conn, req_path.as_str()).await?,
    };
    read_portal_response_uris(stream).await.into_iter().next()
}

async fn handle_show_notification(
    conn: &Connection,
    title: &str,
    message: &str,
    urgency: u8,
) -> bool {
    let actions: Vec<&str> = Vec::new();
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("urgency", Value::from(urgency));
    conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "unbound-ui",
            0u32,
            "",
            title,
            message,
            actions,
            hints,
            -1i32,
        ),
    )
    .await
    .is_ok()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsStr;
    use std::io::{BufRead, BufReader};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    use futures_lite::StreamExt;
    use zbus::zvariant::{ObjectPath, OwnedValue, Value};

    use crate::linux_dbus::{
        SystemSessionHub, build_screensaver_streams, build_signal_match_rule,
        build_system_bus_stream, dispatch_system_session_message, extract_login1_user_display_path,
        has_system_bus_at, merge_message_streams, non_empty_env_str, normalize_login1_session_path,
        register_system_session_listener, unwrap_variant_bool,
    };
    use crate::linux_session_logic::{
        DBUS_PROPERTIES_IFACE, FREEDESKTOP_SCREENSAVER_IFACE, GNOME_SCREENSAVER_IFACE,
        LOGIN1_BUS_NAME, LOGIN1_MANAGER_IFACE, LOGIN1_MANAGER_PATH, LOGIN1_SESSION_IFACE,
    };
    use crate::window::SystemSessionEvent;

    struct PrivateDbusDaemon {
        child: Child,
        address: String,
    }

    impl PrivateDbusDaemon {
        fn try_spawn() -> Option<Self> {
            let mut child = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            let stdout = child.stdout.take()?;
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let bytes = reader.read_line(&mut line).ok()?;
            if bytes == 0 {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            let address = line.trim().to_owned();
            if address.is_empty() {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Some(Self { child, address })
        }
    }

    impl Drop for PrivateDbusDaemon {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn system_bus_probe_checks_env_and_socket_independently() {
        let missing = [Path::new("/nonexistent/unbound-ui-system-bus.sock")];
        assert!(!has_system_bus_at(None, &missing));
        assert!(!has_system_bus_at(Some(OsStr::new("")), &missing));
        assert!(has_system_bus_at(
            Some(OsStr::new("unix:path=/tmp/custom-system-bus")),
            &missing,
        ));
        let existing = [Path::new("/tmp")];
        assert!(has_system_bus_at(None, &existing));
    }

    #[test]
    fn session_hub_broadcasts_deduplicates_unregisters_and_prunes_dead_listeners() {
        let hub = Arc::new(SystemSessionHub::new());
        let events_a = Arc::new(Mutex::new(Vec::new()));
        let events_b = Arc::new(Mutex::new(Vec::new()));

        let a_sink = Arc::clone(&events_a);
        let guard_a = hub.register(Arc::new(move |ev| {
            if let Ok(mut list) = a_sink.lock() {
                list.push(ev);
            }
            true
        }));

        let b_sink = Arc::clone(&events_b);
        let guard_b = hub.register(Arc::new(move |ev| {
            if let Ok(mut list) = b_sink.lock() {
                list.push(ev);
            }
            true
        }));

        // 模拟失效监听器：收到首个事件后返回 false，应被派发流程自动清理
        let (dead_tx, dead_rx) = mpsc::channel();
        let _dead_guard = hub.register(Arc::new(move |ev| dead_tx.send(ev).is_ok()));
        drop(dead_rx);

        assert_eq!(hub.listener_count(), 3);

        // 同帧重复锁屏应被共享去重器抑制，仅派发一次，且自动清理失效监听器
        hub.dispatch(SystemSessionEvent::SessionLocked);
        hub.dispatch(SystemSessionEvent::SessionLocked);
        assert_eq!(hub.listener_count(), 2);

        // 释放 guard_b 后，仅 guard_a 接收后续解锁事件
        drop(guard_b);
        assert_eq!(hub.listener_count(), 1);
        hub.dispatch(SystemSessionEvent::SessionUnlocked);

        // 释放 guard_a 后监听器表归零，无泄漏
        drop(guard_a);
        assert_eq!(hub.listener_count(), 0);

        assert_eq!(
            *events_a.lock().unwrap_or_else(|e| e.into_inner()),
            vec![
                SystemSessionEvent::SessionLocked,
                SystemSessionEvent::SessionUnlocked,
            ]
        );
        assert_eq!(
            *events_b.lock().unwrap_or_else(|e| e.into_inner()),
            vec![SystemSessionEvent::SessionLocked]
        );
    }

    #[test]
    fn register_system_session_listener_does_not_block_and_cleans_up() {
        let start = Instant::now();
        let guard = register_system_session_listener(Arc::new(|_| true));
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "registering listener must never block the caller"
        );
        drop(guard);
    }

    #[test]
    fn e2e_private_dbus_screensaver_and_login1_signal_dispatch() {
        let Some(daemon) = PrivateDbusDaemon::try_spawn() else {
            // 运行环境未安装 dbus-daemon 时跳过真实总线端到端用例
            return;
        };

        let addr = daemon.address.clone();
        let hub = Arc::new(SystemSessionHub::new());
        let (event_tx, event_rx) = mpsc::channel();
        let _guard = hub.register(Arc::new(move |ev| event_tx.send(ev).is_ok()));

        let (ready_tx, ready_rx) = mpsc::channel();
        let worker_addr = addr.clone();
        let worker_hub = Arc::clone(&hub);
        let session_path = "/org/freedesktop/login1/session/self_test";
        let other_session_path = "/org/freedesktop/login1/session/other_user";

        let worker = std::thread::spawn(move || {
            futures_lite::future::block_on(async move {
                let Ok(builder) = zbus::connection::Builder::address(worker_addr.as_str()) else {
                    return;
                };
                let Ok(conn) = builder.build().await else {
                    return;
                };
                let streams = build_screensaver_streams(&conn).await;
                if let Some(sys_stream) =
                    build_system_bus_stream(&conn, None, Some(session_path)).await
                {
                    let _ = ready_tx.send(true);
                    let mut combined = match merge_message_streams(streams) {
                        Some(ss) => futures_lite::stream::or(ss, sys_stream).boxed(),
                        None => sys_stream,
                    };
                    while let Some(Ok(msg)) = combined.next().await {
                        dispatch_system_session_message(&msg, &worker_hub);
                    }
                }
            });
        });

        assert_eq!(
            ready_rx.recv_timeout(Duration::from_secs(5)),
            Ok(true),
            "subscriber failed to attach to private dbus-daemon"
        );

        futures_lite::future::block_on(async move {
            let Ok(builder) = zbus::connection::Builder::address(addr.as_str()) else {
                panic!("failed to create publisher builder");
            };
            let Ok(pub_conn) = builder.build().await else {
                panic!("failed to connect publisher to private dbus-daemon");
            };

            // 1. 发送 org.freedesktop.ScreenSaver::ActiveChanged(true) -> SessionLocked
            let _ = pub_conn
                .emit_signal(
                    None::<&str>,
                    "/org/freedesktop/ScreenSaver",
                    FREEDESKTOP_SCREENSAVER_IFACE,
                    "ActiveChanged",
                    &(true,),
                )
                .await;
            assert_eq!(
                event_rx.recv_timeout(Duration::from_secs(5)),
                Ok(SystemSessionEvent::SessionLocked)
            );

            // 2. 同态重复 GNOME ScreenSaver::ActiveChanged(true) 与其他用户会话 Unlock 均应被过滤/去重
            let _ = pub_conn
                .emit_signal(
                    None::<&str>,
                    "/org/gnome/ScreenSaver",
                    GNOME_SCREENSAVER_IFACE,
                    "ActiveChanged",
                    &(true,),
                )
                .await;
            let _ = pub_conn
                .emit_signal(
                    None::<&str>,
                    other_session_path,
                    LOGIN1_SESSION_IFACE,
                    "Unlock",
                    &(),
                )
                .await;

            // 3. 当前会话 Unlock -> SessionUnlocked（若前两条误派发，这里会先收到错误事件）
            let _ = pub_conn
                .emit_signal(
                    None::<&str>,
                    session_path,
                    LOGIN1_SESSION_IFACE,
                    "Unlock",
                    &(),
                )
                .await;
            assert_eq!(
                event_rx.recv_timeout(Duration::from_secs(5)),
                Ok(SystemSessionEvent::SessionUnlocked)
            );

            // 4. 当前会话 PropertiesChanged(Active=false) -> SessionSwitched
            let mut changed: HashMap<&str, Value<'_>> = HashMap::new();
            changed.insert("Active", Value::from(false));
            let invalidated: Vec<&str> = Vec::new();
            let _ = pub_conn
                .emit_signal(
                    None::<&str>,
                    session_path,
                    DBUS_PROPERTIES_IFACE,
                    "PropertiesChanged",
                    &(LOGIN1_SESSION_IFACE, changed, invalidated),
                )
                .await;
            assert_eq!(
                event_rx.recv_timeout(Duration::from_secs(5)),
                Ok(SystemSessionEvent::SessionSwitched)
            );

            // 5. Manager::PrepareForSleep(true) -> PowerSuspending
            let _ = pub_conn
                .emit_signal(
                    None::<&str>,
                    LOGIN1_MANAGER_PATH,
                    LOGIN1_MANAGER_IFACE,
                    "PrepareForSleep",
                    &(true,),
                )
                .await;
            assert_eq!(
                event_rx.recv_timeout(Duration::from_secs(5)),
                Ok(SystemSessionEvent::PowerSuspending)
            );
        });

        // 停止私有总线后订阅流自然断开，工作线程干净退出
        drop(daemon);
        let _ = worker.join();
    }

    #[test]
    fn login1_session_path_and_user_display_property_parsing() {
        assert_eq!(non_empty_env_str(None), None);
        assert_eq!(non_empty_env_str(Some(OsStr::new("   "))), None);
        assert_eq!(
            non_empty_env_str(Some(OsStr::new(" 2 "))),
            Some("2".to_owned())
        );

        assert_eq!(normalize_login1_session_path(""), None);
        assert_eq!(normalize_login1_session_path("/"), None);
        assert_eq!(normalize_login1_session_path(" / "), None);
        assert_eq!(
            normalize_login1_session_path("/org/freedesktop/login1/session/_32"),
            Some("/org/freedesktop/login1/session/_32".to_owned())
        );

        let valid_obj = ObjectPath::try_from("/org/freedesktop/login1/session/_32")
            .unwrap_or_else(|e| panic!("invalid test object path: {e}"));
        let valid_display = OwnedValue::try_from(Value::from(("2", valid_obj)))
            .unwrap_or_else(|e| panic!("failed to build display variant: {e}"));
        assert_eq!(
            extract_login1_user_display_path(&valid_display),
            Some("/org/freedesktop/login1/session/_32".to_owned())
        );

        let root_obj =
            ObjectPath::try_from("/").unwrap_or_else(|e| panic!("invalid root object path: {e}"));
        let root_display = OwnedValue::try_from(Value::from(("", root_obj)))
            .unwrap_or_else(|e| panic!("failed to build root display variant: {e}"));
        assert_eq!(extract_login1_user_display_path(&root_display), None);

        let wrong_display = OwnedValue::try_from(Value::from(("2", "not_an_object_path")))
            .unwrap_or_else(|e| panic!("failed to build wrong display variant: {e}"));
        assert_eq!(extract_login1_user_display_path(&wrong_display), None);

        let bool_val = OwnedValue::from(true);
        assert_eq!(unwrap_variant_bool(&bool_val), Some(true));
        let non_bool = OwnedValue::from(42u32);
        assert_eq!(unwrap_variant_bool(&non_bool), None);
    }

    #[test]
    fn system_bus_match_rule_binds_optional_sender() {
        let pinned = build_signal_match_rule(
            Some(LOGIN1_BUS_NAME),
            LOGIN1_MANAGER_IFACE,
            "PrepareForSleep",
            LOGIN1_MANAGER_PATH,
        );
        assert!(pinned.is_some());
        if let Some(rule) = pinned {
            assert_eq!(
                rule.sender().map(zbus::names::BusName::as_str),
                Some(LOGIN1_BUS_NAME)
            );
        }

        let unpinned = build_signal_match_rule(
            None,
            LOGIN1_MANAGER_IFACE,
            "PrepareForSleep",
            LOGIN1_MANAGER_PATH,
        );
        assert!(unpinned.is_some());
        if let Some(rule) = unpinned {
            assert!(rule.sender().is_none());
        }
    }
}
