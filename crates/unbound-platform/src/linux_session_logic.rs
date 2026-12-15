//! Linux D-Bus 系统会话与电源事件分类与去重纯逻辑（跨平台编译，无 D-Bus 即可单测）。
//!
//! 将来自 System Bus（`org.freedesktop.login1`）与 Session Bus（`ScreenSaver`）的原始 D-Bus 信号
//! 统一映射为平台无关的 [`SystemSessionEvent`]，并通过状态感知去重器抑制多源同帧重复派发。

use crate::window::SystemSessionEvent;

/// `systemd-logind` 系统总线服务名。
pub const LOGIN1_BUS_NAME: &str = "org.freedesktop.login1";
/// `systemd-logind` 管理器对象路径。
pub const LOGIN1_MANAGER_PATH: &str = "/org/freedesktop/login1";
/// `systemd-logind` 管理器接口名。
pub const LOGIN1_MANAGER_IFACE: &str = "org.freedesktop.login1.Manager";
/// `systemd-logind` 会话对象接口名。
pub const LOGIN1_SESSION_IFACE: &str = "org.freedesktop.login1.Session";
/// 标准 D-Bus 属性变更接口名。
pub const DBUS_PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";
/// FreeDesktop 标准屏保接口名。
pub const FREEDESKTOP_SCREENSAVER_IFACE: &str = "org.freedesktop.ScreenSaver";
/// GNOME 屏保接口名。
pub const GNOME_SCREENSAVER_IFACE: &str = "org.gnome.ScreenSaver";

/// 经 D-Bus 消息体解包后的结构化信号载荷。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxSessionSignalPayload<'a> {
    /// 无参数信号（如 `org.freedesktop.login1.Session::Lock` / `Unlock`）。
    Empty,
    /// 单布尔参数信号（如 `PrepareForSleep(bool)`、`ActiveChanged(bool)`）。
    Bool(bool),
    /// `org.freedesktop.DBus.Properties::PropertiesChanged` 信号中与会话状态相关的关键属性。
    PropertiesChanged {
        /// 发生属性变更的目标接口名（仅关注 `org.freedesktop.login1.Session`）。
        changed_interface: &'a str,
        /// `LockedHint` 布尔属性新值（若本次变更字典包含该键）。
        locked_hint: Option<bool>,
        /// `Active` 布尔属性新值（若本次变更字典包含该键）。
        active: Option<bool>,
    },
}

/// 分类 `org.freedesktop.login1.Manager::PrepareForSleep(bool)` 信号。
///
/// `suspending == true` 表示系统即将进入休眠/挂起；`false` 表示系统已从休眠/挂起恢复。
#[must_use]
pub const fn classify_login1_prepare_for_sleep(suspending: bool) -> SystemSessionEvent {
    if suspending {
        SystemSessionEvent::PowerSuspending
    } else {
        SystemSessionEvent::PowerResumed
    }
}

/// 分类 `org.freedesktop.login1.Session` 的无参 `Lock` / `Unlock` 信号。
#[must_use]
pub fn classify_login1_session_signal(member: &str) -> Option<SystemSessionEvent> {
    match member {
        "Lock" => Some(SystemSessionEvent::SessionLocked),
        "Unlock" => Some(SystemSessionEvent::SessionUnlocked),
        _ => None,
    }
}

/// 分类 `org.freedesktop.login1.Session` 的单个布尔属性变更。
///
/// - `LockedHint`：`true` 映射为 [`SystemSessionEvent::SessionLocked`]，`false` 映射为
///   [`SystemSessionEvent::SessionUnlocked`]；
/// - `Active`：仅在会话失活（`false`，如快速用户切换或 VT 切出）时映射为
///   [`SystemSessionEvent::SessionSwitched`]；会话重新激活（`true`）不单独触发切换或解锁，
///   避免与锁屏状态语义混淆。
#[must_use]
pub fn classify_login1_session_property(property: &str, value: bool) -> Option<SystemSessionEvent> {
    match property {
        "LockedHint" => Some(if value {
            SystemSessionEvent::SessionLocked
        } else {
            SystemSessionEvent::SessionUnlocked
        }),
        "Active" => {
            if value {
                None
            } else {
                Some(SystemSessionEvent::SessionSwitched)
            }
        }
        _ => None,
    }
}

/// 分类 `org.freedesktop.ScreenSaver` 与 `org.gnome.ScreenSaver` 的 `ActiveChanged(bool)` 信号。
#[must_use]
pub fn classify_screensaver_active_changed(
    interface: &str,
    active: bool,
) -> Option<SystemSessionEvent> {
    match interface {
        FREEDESKTOP_SCREENSAVER_IFACE | GNOME_SCREENSAVER_IFACE => Some(if active {
            SystemSessionEvent::SessionLocked
        } else {
            SystemSessionEvent::SessionUnlocked
        }),
        _ => None,
    }
}

/// 统一分类 Linux D-Bus 会话与电源信号。
///
/// 未知接口、未知信号成员或类型不匹配的载荷一律忽略并返回空列表。
/// 单次 `PropertiesChanged` 信号同时携带多个受支持属性时，按 `LockedHint`、`Active` 顺序返回。
#[must_use]
pub fn classify_linux_session_signal(
    interface: &str,
    member: &str,
    payload: LinuxSessionSignalPayload<'_>,
) -> Vec<SystemSessionEvent> {
    match (interface, member, payload) {
        (LOGIN1_MANAGER_IFACE, "PrepareForSleep", LinuxSessionSignalPayload::Bool(suspending)) => {
            vec![classify_login1_prepare_for_sleep(suspending)]
        }
        (LOGIN1_SESSION_IFACE, member_name, LinuxSessionSignalPayload::Empty) => {
            classify_login1_session_signal(member_name)
                .into_iter()
                .collect()
        }
        (
            DBUS_PROPERTIES_IFACE,
            "PropertiesChanged",
            LinuxSessionSignalPayload::PropertiesChanged {
                changed_interface,
                locked_hint,
                active,
            },
        ) if changed_interface == LOGIN1_SESSION_IFACE => {
            let mut events = Vec::new();
            if let Some(locked) = locked_hint
                && let Some(ev) = classify_login1_session_property("LockedHint", locked)
            {
                events.push(ev);
            }
            if let Some(is_active) = active
                && let Some(ev) = classify_login1_session_property("Active", is_active)
            {
                events.push(ev);
            }
            events
        }
        (
            FREEDESKTOP_SCREENSAVER_IFACE | GNOME_SCREENSAVER_IFACE,
            "ActiveChanged",
            LinuxSessionSignalPayload::Bool(active),
        ) => classify_screensaver_active_changed(interface, active)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// 状态感知的 Linux 系统会话与电源事件去重器。
///
/// 桌面环境锁屏/解锁时往往会同时通过 `login1.Session::Lock`、`PropertiesChanged(LockedHint)`
/// 以及 `ScreenSaver::ActiveChanged` 连发多条等价信号。本状态机分别追踪最近一次锁屏状态与
/// 电源挂起状态：
/// - 抑制连续重复的 `SessionLocked` / `SessionUnlocked` 与 `PowerSuspending` / `PowerResumed`；
/// - 完整保留合法状态跃迁（如 锁→解→锁、休眠→恢复→休眠）；
/// - 始终透传 `SessionSwitched`（用户可多次切出再切回）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinuxSessionEventTracker {
    locked: Option<bool>,
    suspending: Option<bool>,
}

impl LinuxSessionEventTracker {
    /// 创建一个尚未观测到任何状态的去重器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            locked: None,
            suspending: None,
        }
    }

    /// 评估候选事件：若属于有效状态跃迁则返回 `Some(event)`，若为重复事件则返回 `None`。
    #[must_use]
    pub fn accept(&mut self, event: SystemSessionEvent) -> Option<SystemSessionEvent> {
        match event {
            SystemSessionEvent::SessionLocked => {
                if self.locked == Some(true) {
                    None
                } else {
                    self.locked = Some(true);
                    Some(event)
                }
            }
            SystemSessionEvent::SessionUnlocked => {
                if self.locked == Some(false) {
                    None
                } else {
                    self.locked = Some(false);
                    Some(event)
                }
            }
            SystemSessionEvent::PowerSuspending => {
                if self.suspending == Some(true) {
                    None
                } else {
                    self.suspending = Some(true);
                    Some(event)
                }
            }
            SystemSessionEvent::PowerResumed => {
                if self.suspending == Some(false) {
                    None
                } else {
                    self.suspending = Some(false);
                    Some(event)
                }
            }
            SystemSessionEvent::SessionSwitched => Some(event),
        }
    }

    /// 返回当前已记录的锁屏状态（`None` 表示尚未观测到锁屏或解锁事件）。
    #[must_use]
    pub const fn is_locked(&self) -> Option<bool> {
        self.locked
    }

    /// 返回当前已记录的电源挂起状态（`None` 表示尚未观测到休眠或恢复事件）。
    #[must_use]
    pub const fn is_suspending(&self) -> Option<bool> {
        self.suspending
    }

    /// 清空已追踪状态。
    pub fn reset(&mut self) {
        self.locked = None;
        self.suspending = None;
    }
}

#[cfg(test)]
mod tests {
    use crate::linux_session_logic::{
        DBUS_PROPERTIES_IFACE, FREEDESKTOP_SCREENSAVER_IFACE, GNOME_SCREENSAVER_IFACE,
        LOGIN1_MANAGER_IFACE, LOGIN1_SESSION_IFACE, LinuxSessionEventTracker,
        LinuxSessionSignalPayload, classify_linux_session_signal,
        classify_login1_prepare_for_sleep, classify_login1_session_property,
        classify_login1_session_signal, classify_screensaver_active_changed,
    };
    use crate::window::SystemSessionEvent;

    #[test]
    fn classifies_login1_prepare_for_sleep() {
        assert_eq!(
            classify_login1_prepare_for_sleep(true),
            SystemSessionEvent::PowerSuspending
        );
        assert_eq!(
            classify_login1_prepare_for_sleep(false),
            SystemSessionEvent::PowerResumed
        );
        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForSleep",
                LinuxSessionSignalPayload::Bool(true),
            ),
            vec![SystemSessionEvent::PowerSuspending]
        );
        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForSleep",
                LinuxSessionSignalPayload::Bool(false),
            ),
            vec![SystemSessionEvent::PowerResumed]
        );
    }

    #[test]
    fn classifies_login1_session_lock_and_unlock() {
        assert_eq!(
            classify_login1_session_signal("Lock"),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_login1_session_signal("Unlock"),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(classify_login1_session_signal("PauseDevice"), None);

        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_SESSION_IFACE,
                "Lock",
                LinuxSessionSignalPayload::Empty,
            ),
            vec![SystemSessionEvent::SessionLocked]
        );
        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_SESSION_IFACE,
                "Unlock",
                LinuxSessionSignalPayload::Empty,
            ),
            vec![SystemSessionEvent::SessionUnlocked]
        );
    }

    #[test]
    fn classifies_login1_properties_changed_locked_hint_and_active() {
        assert_eq!(
            classify_login1_session_property("LockedHint", true),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_login1_session_property("LockedHint", false),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_login1_session_property("Active", false),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(classify_login1_session_property("Active", true), None);
        assert_eq!(classify_login1_session_property("IdleHint", true), None);

        assert_eq!(
            classify_linux_session_signal(
                DBUS_PROPERTIES_IFACE,
                "PropertiesChanged",
                LinuxSessionSignalPayload::PropertiesChanged {
                    changed_interface: LOGIN1_SESSION_IFACE,
                    locked_hint: Some(true),
                    active: Some(false),
                },
            ),
            vec![
                SystemSessionEvent::SessionLocked,
                SystemSessionEvent::SessionSwitched,
            ]
        );
        assert!(
            classify_linux_session_signal(
                DBUS_PROPERTIES_IFACE,
                "PropertiesChanged",
                LinuxSessionSignalPayload::PropertiesChanged {
                    changed_interface: LOGIN1_SESSION_IFACE,
                    locked_hint: None,
                    active: Some(true),
                },
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                DBUS_PROPERTIES_IFACE,
                "PropertiesChanged",
                LinuxSessionSignalPayload::PropertiesChanged {
                    changed_interface: LOGIN1_MANAGER_IFACE,
                    locked_hint: Some(true),
                    active: Some(false),
                },
            )
            .is_empty()
        );
    }

    #[test]
    fn classifies_freedesktop_and_gnome_screensaver_signals() {
        assert_eq!(
            classify_screensaver_active_changed(FREEDESKTOP_SCREENSAVER_IFACE, true),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_screensaver_active_changed(FREEDESKTOP_SCREENSAVER_IFACE, false),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_screensaver_active_changed(GNOME_SCREENSAVER_IFACE, true),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_screensaver_active_changed(GNOME_SCREENSAVER_IFACE, false),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_screensaver_active_changed("org.example.ScreenSaver", true),
            None
        );

        assert_eq!(
            classify_linux_session_signal(
                FREEDESKTOP_SCREENSAVER_IFACE,
                "ActiveChanged",
                LinuxSessionSignalPayload::Bool(true),
            ),
            vec![SystemSessionEvent::SessionLocked]
        );
        assert_eq!(
            classify_linux_session_signal(
                GNOME_SCREENSAVER_IFACE,
                "ActiveChanged",
                LinuxSessionSignalPayload::Bool(false),
            ),
            vec![SystemSessionEvent::SessionUnlocked]
        );
    }

    #[test]
    fn ignores_unknown_interfaces_members_and_mismatched_payloads() {
        assert!(
            classify_linux_session_signal(
                "org.example.Unknown",
                "PrepareForSleep",
                LinuxSessionSignalPayload::Bool(true),
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForShutdown",
                LinuxSessionSignalPayload::Bool(true),
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForSleep",
                LinuxSessionSignalPayload::Empty,
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                LOGIN1_SESSION_IFACE,
                "Lock",
                LinuxSessionSignalPayload::Bool(true),
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                GNOME_SCREENSAVER_IFACE,
                "ActiveChanged",
                LinuxSessionSignalPayload::Empty,
            )
            .is_empty()
        );
    }

    #[test]
    fn tracker_deduplicates_multi_source_bursts_and_allows_valid_transitions() {
        let mut tracker = LinuxSessionEventTracker::new();
        assert_eq!(tracker.is_locked(), None);
        assert_eq!(tracker.is_suspending(), None);

        // 模拟同帧多源锁屏：login1 Lock + LockedHint=true + ScreenSaver ActiveChanged(true)
        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionLocked),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(tracker.is_locked(), Some(true));
        assert_eq!(tracker.accept(SystemSessionEvent::SessionLocked), None);
        assert_eq!(tracker.accept(SystemSessionEvent::SessionLocked), None);

        // 合法状态跃迁：解锁（多次重复解锁仅透传一次）
        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionUnlocked),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(tracker.is_locked(), Some(false));
        assert_eq!(tracker.accept(SystemSessionEvent::SessionUnlocked), None);

        // 再次锁屏应正常放行
        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionLocked),
            Some(SystemSessionEvent::SessionLocked)
        );

        // 电源休眠/恢复去重且与锁屏状态正交
        assert_eq!(
            tracker.accept(SystemSessionEvent::PowerSuspending),
            Some(SystemSessionEvent::PowerSuspending)
        );
        assert_eq!(tracker.is_suspending(), Some(true));
        assert_eq!(tracker.accept(SystemSessionEvent::PowerSuspending), None);
        assert_eq!(
            tracker.accept(SystemSessionEvent::PowerResumed),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(tracker.is_suspending(), Some(false));
        assert_eq!(tracker.accept(SystemSessionEvent::PowerResumed), None);
        assert_eq!(
            tracker.accept(SystemSessionEvent::PowerSuspending),
            Some(SystemSessionEvent::PowerSuspending)
        );

        // 会话切换事件始终透传，不干扰锁屏与电源状态
        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionSwitched),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionSwitched),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(tracker.is_locked(), Some(true));
        assert_eq!(tracker.is_suspending(), Some(true));

        tracker.reset();
        assert_eq!(tracker.is_locked(), None);
        assert_eq!(tracker.is_suspending(), None);
    }
}
