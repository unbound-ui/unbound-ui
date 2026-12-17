//! Showcase `Components` 展厅的独立安装产物设置模拟沙箱（ADR-0089 §3 / ADR-0135）。
//! lang-allow: bilingual install artifacts sandbox preview text
//!
//! 严格与真实设置中心及本机安装状态隔离：
//! - 组件展厅舞台仅消费 `DemoCtx` 旋钮，按预设构造纯内存 [`InstallArtifactsState`] 预览，
//!   绝不触碰 `GalleryState::settings_controller` 或拉起任何外部子进程；
//! - 同时提供确定性内存 [`InstallArtifactsSandboxBackend`]，供 CLI `--install-artifacts-preview`
//!   与单元测试离线演练 `Unavailable` / `PerUser` / Windows `PerMachine`（含 UAC 取消保留草稿）
//!   / Linux `PerMachine` 只读态 / 含未知扩展产物五类场景。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use unbound_icons::FluentIcon;
use unbound_installer_bridge::{
    ARTIFACTS_PROTOCOL_VERSION, ArtifactOperationOutcome, ArtifactOperationResult,
    ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsApplyStatus, ArtifactsQueryResponse,
    InstallArtifactsBackend, InstallArtifactsError, InstallArtifactsRuntime,
    InstallArtifactsSettingsBridge, ProtocolArtifactDescriptor,
};
use unbound_math::Rect;
use unbound_settings::{
    BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT, BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS,
    BUILTIN_ARTIFACT_KEY_PATH_ENTRY, BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT,
    DEFAULT_LINUX_READONLY_COMMAND_HINT, InstallArtifactAction, InstallArtifactCategory,
    InstallArtifactKind, InstallArtifactStatus, InstallArtifactsPhase, InstallArtifactsState,
    InstallScope,
};
use unbound_theme::Token;
use unbound_widgets::primitive::{glyphs as push_glyphs, outlined};
use unbound_widgets::{
    SETTINGS_CARD_MIN_HEIGHT, SettingsCardDesc, WidgetCatalogId, WidgetOutput,
    shape_and_emit_settings_card,
};

use crate::canvas::{AlignX, AlignY};
use crate::pages::DemoCtx;

/// 安装产物模拟沙箱预设（与真实运行时状态彻底隔离）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallArtifactsSandboxPreset {
    /// 不可用隐藏态（模拟便携版、本地开发态或旧版不支持 `artifacts` 的卸载程序）。
    Unavailable,
    /// `PerUser` 每用户作用域（零 UAC，即点即用；含正常、漂移、缺失与强制产物）。
    PerUser,
    /// Windows `PerMachine` 每机器作用域（暂存草稿 + 单次 UAC 批量提交，可模拟 UAC 取消）。
    WindowsPerMachine,
    /// Linux `PerMachine` 每机器作用域（无图形提权，只读状态 + 终端管理员命令提示）。
    LinuxPerMachine,
    /// 含未来未知扩展产物（无已知 `builtin_i18n_key`，消费协议 `LocalizedText` 兜底）。
    UnknownExtensions,
}

impl InstallArtifactsSandboxPreset {
    /// 将分段旋钮索引映射为安装产物沙箱预设。
    #[must_use]
    pub const fn from_segment(idx: usize) -> Self {
        match idx % 5 {
            0 => Self::Unavailable,
            1 => Self::PerUser,
            2 => Self::WindowsPerMachine,
            3 => Self::LinuxPerMachine,
            _ => Self::UnknownExtensions,
        }
    }

    /// 从 CLI 参数短名解析预设与可选“模拟 UAC 取消”标志。
    #[must_use]
    pub fn from_cli_slug(slug: &str) -> Option<(Self, bool)> {
        let normalized = slug.trim().to_ascii_lowercase().replace('_', "-");
        match normalized.as_str() {
            "unavailable" | "hidden" | "portable" => Some((Self::Unavailable, false)),
            "per-user" | "peruser" | "user" => Some((Self::PerUser, false)),
            "win-per-machine" | "per-machine" | "permachine" | "windows-per-machine" => {
                Some((Self::WindowsPerMachine, false))
            }
            "win-per-machine-uac-cancel" | "per-machine-uac-cancel" | "uac-cancel" => {
                Some((Self::WindowsPerMachine, true))
            }
            "linux-per-machine" | "linux-readonly" | "readonly" => {
                Some((Self::LinuxPerMachine, false))
            }
            "unknown-ext" | "unknown-extensions" | "extensions" => {
                Some((Self::UnknownExtensions, false))
            }
            _ => None,
        }
    }

    /// 返回该预设对应的协议查询响应（`Unavailable` 返回 `None`）。
    #[must_use]
    pub fn protocol_response(self) -> Option<ArtifactsQueryResponse> {
        match self {
            Self::Unavailable => None,
            Self::PerUser => Some(ArtifactsQueryResponse {
                protocol_version: ARTIFACTS_PROTOCOL_VERSION,
                app_id: "org.unbound-ui.showcase.sandbox".to_owned(),
                scope: InstallScope::PerUser,
                elevation_required: false,
                elevation_supported: true,
                artifacts: vec![
                    SandboxArtifactSpec {
                        id: "shortcut.desktop",
                        category: InstallArtifactCategory::Shortcuts,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Present,
                        mandatory: false,
                        requires_elevation: false,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT),
                        en_label: "Desktop shortcut",
                        zh_label: "桌面快捷方式",
                        en_desc: "Create a launch shortcut on your desktop",
                        zh_desc: "在桌面创建应用启动快捷方式",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "shortcut.start_menu",
                        category: InstallArtifactCategory::Shortcuts,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Drifted,
                        mandatory: false,
                        requires_elevation: false,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT),
                        en_label: "Start Menu shortcut",
                        zh_label: "开始菜单快捷方式",
                        en_desc: "Target path drifted from receipt — click Repair",
                        zh_desc: "目标路径与安装收据不一致，可一键修复",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "integration.path",
                        category: InstallArtifactCategory::SystemIntegration,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Missing,
                        mandatory: false,
                        requires_elevation: false,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_PATH_ENTRY),
                        en_label: "Add to PATH",
                        zh_label: "添加到环境变量 PATH",
                        en_desc: "Allow invoking showcase from terminal sessions",
                        zh_desc: "允许在终端中直接调用 showcase 命令",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "integration.file_associations",
                        category: InstallArtifactCategory::SystemIntegration,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Present,
                        mandatory: true,
                        requires_elevation: false,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS),
                        en_label: "File associations",
                        zh_label: "文件关联",
                        en_desc: "Mandatory integration managed by installer receipt",
                        zh_desc: "由安装收据托管的必选系统集成项",
                    }
                    .into_descriptor(),
                ],
                readonly_command_hint: None,
            }),
            Self::WindowsPerMachine => Some(ArtifactsQueryResponse {
                protocol_version: ARTIFACTS_PROTOCOL_VERSION,
                app_id: "org.unbound-ui.showcase.sandbox".to_owned(),
                scope: InstallScope::PerMachine,
                elevation_required: true,
                elevation_supported: true,
                artifacts: vec![
                    SandboxArtifactSpec {
                        id: "shortcut.desktop",
                        category: InstallArtifactCategory::Shortcuts,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Present,
                        mandatory: false,
                        requires_elevation: true,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT),
                        en_label: "Desktop shortcut",
                        zh_label: "桌面快捷方式",
                        en_desc: "Create a public desktop shortcut for all users",
                        zh_desc: "为所有用户创建公共桌面快捷方式",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "shortcut.start_menu",
                        category: InstallArtifactCategory::Shortcuts,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Missing,
                        mandatory: false,
                        requires_elevation: true,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT),
                        en_label: "Start Menu shortcut",
                        zh_label: "开始菜单快捷方式",
                        en_desc: "Install Start Menu entry under ProgramData",
                        zh_desc: "在系统开始菜单目录注册应用快捷方式",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "integration.path",
                        category: InstallArtifactCategory::SystemIntegration,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Present,
                        mandatory: false,
                        requires_elevation: true,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_PATH_ENTRY),
                        en_label: "System PATH entry",
                        zh_label: "系统环境变量 PATH",
                        en_desc: "Register installation bin directory in machine PATH",
                        zh_desc: "将安装目录注册到系统级 PATH 环境变量",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "integration.file_associations",
                        category: InstallArtifactCategory::SystemIntegration,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Drifted,
                        mandatory: true,
                        requires_elevation: true,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS),
                        en_label: "File associations",
                        zh_label: "文件关联",
                        en_desc: "Mandatory file handler drifted — stage Repair for UAC apply",
                        zh_desc: "必选文件关联已漂移，需暂存修复并通过 UAC 批量提交",
                    }
                    .into_descriptor(),
                ],
                readonly_command_hint: None,
            }),
            Self::LinuxPerMachine => Some(ArtifactsQueryResponse {
                protocol_version: ARTIFACTS_PROTOCOL_VERSION,
                app_id: "org.unbound-ui.showcase.sandbox".to_owned(),
                scope: InstallScope::PerMachine,
                elevation_required: true,
                elevation_supported: false,
                artifacts: vec![
                    SandboxArtifactSpec {
                        id: "shortcut.start_menu",
                        category: InstallArtifactCategory::Shortcuts,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Present,
                        mandatory: false,
                        requires_elevation: true,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT),
                        en_label: "Desktop application entry",
                        zh_label: "系统应用菜单入口",
                        en_desc: "Installed under /usr/share/applications",
                        zh_desc: "安装于 /usr/share/applications 系统目录",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "integration.path",
                        category: InstallArtifactCategory::SystemIntegration,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Drifted,
                        mandatory: false,
                        requires_elevation: true,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_PATH_ENTRY),
                        en_label: "System CLI symlink",
                        zh_label: "系统命令行软链接",
                        en_desc: "Symlink in /usr/local/bin requires sudo to repair",
                        zh_desc: "/usr/local/bin 软链接漂移，需通过 sudo 终端修复",
                    }
                    .into_descriptor(),
                ],
                readonly_command_hint: Some(DEFAULT_LINUX_READONLY_COMMAND_HINT.to_owned()),
            }),
            Self::UnknownExtensions => Some(ArtifactsQueryResponse {
                protocol_version: ARTIFACTS_PROTOCOL_VERSION,
                app_id: "org.unbound-ui.showcase.sandbox".to_owned(),
                scope: InstallScope::PerUser,
                elevation_required: false,
                elevation_supported: true,
                artifacts: vec![
                    SandboxArtifactSpec {
                        id: "shortcut.desktop",
                        category: InstallArtifactCategory::Shortcuts,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Present,
                        mandatory: false,
                        requires_elevation: false,
                        builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT),
                        en_label: "Desktop shortcut",
                        zh_label: "桌面快捷方式",
                        en_desc: "Create a launch shortcut on your desktop",
                        zh_desc: "在桌面创建应用启动快捷方式",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "ext.shell_context_menu",
                        category: InstallArtifactCategory::SystemIntegration,
                        kind: InstallArtifactKind::Toggle,
                        state: InstallArtifactStatus::Missing,
                        mandatory: false,
                        requires_elevation: false,
                        builtin_i18n_key: None,
                        en_label: "Explorer quick-open action",
                        zh_label: "资源管理器右键快捷入口",
                        en_desc: "Future installer extension rendered via protocol LocalizedText fallback",
                        zh_desc: "由协议 LocalizedText 兜底渲染的未来扩展产物",
                    }
                    .into_descriptor(),
                    SandboxArtifactSpec {
                        id: "ext.thumbnail_provider",
                        category: InstallArtifactCategory::Maintenance,
                        kind: InstallArtifactKind::Action,
                        state: InstallArtifactStatus::Drifted,
                        mandatory: false,
                        requires_elevation: false,
                        builtin_i18n_key: None,
                        en_label: "Rebuild preview cache",
                        zh_label: "重建缩略图缓存",
                        en_desc: "One-shot maintenance action declared by future installer provider",
                        zh_desc: "由未来安装器扩展声明的一次性维护修复动作",
                    }
                    .into_descriptor(),
                ],
                readonly_command_hint: None,
            }),
        }
    }

    /// 构造完全隔离的纯内存 [`InstallArtifactsState`] 预览快照（不触碰真实运行时）。
    #[must_use]
    pub fn build_state(self, simulate_uac_cancel: bool) -> InstallArtifactsState {
        let mut state = InstallArtifactsState::default();
        let Some(resp) = self.protocol_response() else {
            return state;
        };
        state.apply_snapshot(
            resp.app_id.clone(),
            resp.scope,
            resp.elevation_required,
            resp.elevation_supported,
            resp.to_settings_descriptors(),
        );
        state.readonly_command_hint = resp.readonly_command_hint;
        if matches!(self, Self::WindowsPerMachine) {
            // 预置两条代表性暂存草稿，直观看见盾牌批量提交栏与草稿状态。
            state.stage_toggle("shortcut.start_menu", true);
            state.stage_repair("integration.file_associations");
            if simulate_uac_cancel {
                state.mark_elevation_cancelled(Some(
                    "Administrator elevation was cancelled (simulated)".to_owned(),
                ));
            }
        }
        state
    }

    /// 返回当前沙箱预设的简短英文说明标签。
    #[must_use]
    pub const fn caption(self, simulate_uac_cancel: bool) -> &'static str {
        match self {
            Self::Unavailable => {
                "Install Artifacts Sandbox · Unavailable / Hidden (isolated from live runtime)"
            }
            Self::PerUser => {
                "Install Artifacts Sandbox · PerUser immediate mode (isolated from live runtime)"
            }
            Self::WindowsPerMachine if simulate_uac_cancel => {
                "Install Artifacts Sandbox · Win PerMachine UAC cancelled (isolated from live runtime)"
            }
            Self::WindowsPerMachine => {
                "Install Artifacts Sandbox · Win PerMachine staged UAC batch (isolated from live runtime)"
            }
            Self::LinuxPerMachine => {
                "Install Artifacts Sandbox · Linux PerMachine read-only (isolated from live runtime)"
            }
            Self::UnknownExtensions => {
                "Install Artifacts Sandbox · Unknown extension LocalizedText (isolated from live runtime)"
            }
        }
    }
}

/// 100% 离线、纯内存的模拟 [`InstallArtifactsBackend`]（供 CLI 视觉预览与隔离测试使用）。
#[derive(Debug)]
pub struct InstallArtifactsSandboxBackend {
    snapshot: Mutex<Option<ArtifactsQueryResponse>>,
    simulate_uac_cancel: bool,
}

impl InstallArtifactsSandboxBackend {
    /// 按指定预设构造隔离的模拟后端。
    #[must_use]
    pub fn new(preset: InstallArtifactsSandboxPreset, simulate_uac_cancel: bool) -> Self {
        Self {
            snapshot: Mutex::new(preset.protocol_response()),
            simulate_uac_cancel,
        }
    }

    /// 构造绑定此模拟后端的独立 [`InstallArtifactsSettingsBridge`]。
    #[must_use]
    pub fn into_bridge(self) -> InstallArtifactsSettingsBridge {
        let runtime = Arc::new(InstallArtifactsRuntime::with_backend(Arc::new(self), None));
        InstallArtifactsSettingsBridge::new(runtime)
    }
}

impl InstallArtifactsBackend for InstallArtifactsSandboxBackend {
    fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError> {
        let guard = self
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(guard.clone())
    }

    fn apply(
        &self,
        plan: &ArtifactsApplyPlan,
    ) -> Result<ArtifactsApplyResult, InstallArtifactsError> {
        let mut guard = self
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(snapshot) = guard.as_mut() else {
            return Ok(ArtifactsApplyResult {
                protocol_version: ARTIFACTS_PROTOCOL_VERSION,
                status: ArtifactsApplyStatus::Failed,
                results: Vec::new(),
                snapshot: None,
                message: Some("Installation artifacts are unavailable in this sandbox".to_owned()),
            });
        };

        if self.simulate_uac_cancel
            && snapshot.scope == InstallScope::PerMachine
            && snapshot.elevation_supported
        {
            return Ok(ArtifactsApplyResult {
                protocol_version: ARTIFACTS_PROTOCOL_VERSION,
                status: ArtifactsApplyStatus::ElevationCancelled,
                results: Vec::new(),
                snapshot: Some(snapshot.clone()),
                message: Some("Administrator elevation was cancelled (simulated)".to_owned()),
            });
        }

        let mut results = Vec::with_capacity(plan.operations.len());
        for op in &plan.operations {
            if let Some(item) = snapshot.artifacts.iter_mut().find(|a| a.id == op.id) {
                let target_state = match op.action {
                    InstallArtifactAction::Enable | InstallArtifactAction::Repair => {
                        InstallArtifactStatus::Present
                    }
                    InstallArtifactAction::Disable => InstallArtifactStatus::Missing,
                };
                let outcome = if item.state == target_state {
                    ArtifactOperationOutcome::Unchanged
                } else {
                    item.state = target_state;
                    ArtifactOperationOutcome::Applied
                };
                results.push(ArtifactOperationResult {
                    id: op.id.clone(),
                    outcome,
                    new_state: target_state,
                    error: None,
                });
            } else {
                results.push(ArtifactOperationResult {
                    id: op.id.clone(),
                    outcome: ArtifactOperationOutcome::Failed,
                    new_state: InstallArtifactStatus::Unavailable,
                    error: Some(format!("Unknown artifact `{}`", op.id)),
                });
            }
        }

        let all_ok = results
            .iter()
            .all(|r| r.outcome != ArtifactOperationOutcome::Failed);
        Ok(ArtifactsApplyResult {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            status: if all_ok {
                ArtifactsApplyStatus::Ok
            } else {
                ArtifactsApplyStatus::Partial
            },
            results,
            snapshot: Some(snapshot.clone()),
            message: None,
        })
    }
}

/// 在 `Components -> SettingsCard` 展厅舞台中渲染完全隔离的安装产物模拟预览面板。
///
/// 每张卡片与状态条分别经 `ctx.canvas.widget_output` 独立提交，确保字形载荷索引重定位零错位。
pub fn render_install_artifacts_sandbox(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    preset: InstallArtifactsSandboxPreset,
    simulate_uac_cancel: bool,
    disabled: bool,
) {
    let simulated = preset.build_state(simulate_uac_cancel);
    let card_w = stage.size.x.min(540.0);
    let start_x = stage.origin.x + ((stage.size.x - card_w) * 0.5).max(0.0);
    let mut cursor_y = stage.origin.y + 4.0;

    // 1. 顶部作用域/隔离状态提示条。
    let header_h = 30.0;
    let header_r = Rect::new(start_x, cursor_y, card_w, header_h);
    let mut header_out = WidgetOutput::default();
    header_out.primitives.push(outlined(
        header_r,
        6.0,
        Token::CARD_BG,
        Token::CARD_BORDER,
        1.0,
        0.0,
        2,
    ));
    let header_text = sandbox_header_summary(&simulated);
    let (hdr_g, _) = ctx.canvas.layout_text(
        &header_text,
        Rect::new(
            start_x + 12.0,
            cursor_y,
            (card_w - 24.0).max(40.0),
            header_h,
        ),
        11.5,
        AlignX::Start,
        AlignY::Center,
    );
    push_glyphs(
        &hdr_g,
        Token::TEXT_PRIMARY,
        4,
        &mut header_out.primitives,
        &mut header_out.payloads,
    );
    ctx.canvas.widget_output(id, ctx.part(2), &header_out);
    cursor_y += header_h + 8.0;

    // 2. 不可用态展示隐身说明卡；可用态展示最多 3 张单色图标 SettingsCard 模拟行。
    if !simulated.is_available() {
        let card_h = SETTINGS_CARD_MIN_HEIGHT.min((stage.max().y - cursor_y - 26.0).max(48.0));
        let card_r = Rect::new(start_x, cursor_y, card_w, card_h);
        let desc = SettingsCardDesc::new(card_r, "Installation module hidden")
            .with_description(
                "No .unbound-installer-receipt.json detected (dev/portable) — zero subprocesses",
            )
            .with_icon(FluentIcon::Package)
            .with_action_label("Hidden")
            .click_enabled(false)
            .action_icon_visible(false)
            .disabled(true);
        let ctrl = ctx.canvas.control_state(node, true, false);
        let mut text_ctx = ctx.canvas.text_ctx(1);
        let card_out = shape_and_emit_settings_card(node, &desc, ctrl, &mut text_ctx);
        ctx.canvas.widget_output(id, node, &card_out);
        cursor_y += card_h + 8.0;
    } else {
        let read_only = simulated.is_read_only();
        let footer_reserve = if simulated.uses_staged_batch_mode() || read_only {
            46.0
        } else {
            24.0
        };
        let row_h = 54.0;
        let row_gap = 6.0;
        let max_rows = (((stage.max().y - cursor_y - footer_reserve) / (row_h + row_gap))
            .floor()
            .max(1.0) as usize)
            .min(3);

        for (idx, artifact) in simulated.artifacts.iter().take(max_rows).enumerate() {
            let row_r = Rect::new(start_x, cursor_y, card_w, row_h);
            let row_node = if idx == 0 {
                node
            } else {
                ctx.part((idx as u16) + 10)
            };
            let title = artifact.resolved_label(ctx.state.locale);
            let description = artifact.resolved_description(ctx.state.locale);
            let action_label = artifact_action_badge(&simulated, artifact);
            let icon = match artifact.category {
                InstallArtifactCategory::Shortcuts => FluentIcon::Link,
                InstallArtifactCategory::SystemIntegration => FluentIcon::Terminal,
                InstallArtifactCategory::Maintenance => FluentIcon::Settings,
            };
            let checked = simulated.effective_toggle_checked(artifact);
            let row_disabled = disabled || read_only;
            let ctrl = ctx.canvas.control_state(row_node, row_disabled, checked);
            let desc = SettingsCardDesc::new(row_r, title)
                .with_description(description)
                .with_icon(icon)
                .with_action_label(action_label)
                .click_enabled(!row_disabled)
                .action_icon_visible(false)
                .disabled(row_disabled);
            let mut text_ctx = ctx.canvas.text_ctx(1);
            let card_out = shape_and_emit_settings_card(row_node, &desc, ctrl, &mut text_ctx);
            ctx.canvas.widget_output(id, row_node, &card_out);
            cursor_y += row_h + row_gap;
        }

        // 3. 分作用域底部提示条（Windows PerMachine UAC 批量条 / Linux PerMachine 只读命令）。
        if simulated.uses_staged_batch_mode() {
            let bar_h = 22.0;
            let bar_r = Rect::new(start_x, cursor_y, card_w, bar_h);
            let bar_text = if simulated.phase == InstallArtifactsPhase::ElevationCancelled {
                format!(
                    "UAC cancelled · {} staged change(s) preserved · Retry Apply (Shield) / Discard",
                    simulated.pending_count()
                )
            } else {
                format!(
                    "{} staged change(s) · Apply Changes (UAC Shield) · Discard",
                    simulated.pending_count()
                )
            };
            let mut bar_out = WidgetOutput::default();
            let (bar_g, _) =
                ctx.canvas
                    .layout_text(&bar_text, bar_r, 11.0, AlignX::Start, AlignY::Center);
            push_glyphs(
                &bar_g,
                Token::TEXT_SECONDARY,
                4,
                &mut bar_out.primitives,
                &mut bar_out.payloads,
            );
            ctx.canvas.widget_output(id, ctx.part(20), &bar_out);
            cursor_y += bar_h + 4.0;
        } else if read_only {
            let bar_h = 22.0;
            let bar_r = Rect::new(start_x, cursor_y, card_w, bar_h);
            let hint = format!(
                "Read-only · {}",
                simulated.effective_readonly_command_hint()
            );
            let mut bar_out = WidgetOutput::default();
            let (bar_g, _) =
                ctx.canvas
                    .layout_text(&hint, bar_r, 10.5, AlignX::Start, AlignY::Center);
            push_glyphs(
                &bar_g,
                Token::TEXT_SECONDARY,
                4,
                &mut bar_out.primitives,
                &mut bar_out.payloads,
            );
            ctx.canvas.widget_output(id, ctx.part(20), &bar_out);
            cursor_y += bar_h + 4.0;
        }
    }

    // 4. 底部隔离声明，明确与真实设置中心解耦。
    let cap_y = cursor_y.min((stage.max().y - 18.0).max(stage.origin.y));
    let cap_r = Rect::new(start_x, cap_y, card_w, 18.0);
    let mut cap_out = WidgetOutput::default();
    let (cap_g, _) = ctx.canvas.layout_text(
        preset.caption(simulate_uac_cancel),
        cap_r,
        10.5,
        AlignX::Start,
        AlignY::Center,
    );
    push_glyphs(
        &cap_g,
        Token::TEXT_SECONDARY,
        4,
        &mut cap_out.primitives,
        &mut cap_out.payloads,
    );
    ctx.canvas.widget_output(id, ctx.part(21), &cap_out);
}

fn sandbox_header_summary(state: &InstallArtifactsState) -> String {
    if !state.is_available() {
        return "Scope: None · Conditional Installation module hidden".to_owned();
    }
    match (state.scope, state.elevation_supported) {
        (InstallScope::PerUser, _) => format!(
            "Scope: PerUser · Immediate apply · {} artifact(s)",
            state.artifacts.len()
        ),
        (InstallScope::PerMachine, true) => format!(
            "Scope: PerMachine (Windows) · UAC batch · {} pending",
            state.pending_count()
        ),
        (InstallScope::PerMachine, false) => format!(
            "Scope: PerMachine (Linux) · Read-only · {} artifact(s)",
            state.artifacts.len()
        ),
    }
}

fn artifact_action_badge(
    state: &InstallArtifactsState,
    artifact: &unbound_settings::InstallArtifactDescriptor,
) -> &'static str {
    if let Some(pending) = state.pending_operations.get(&artifact.id) {
        return match pending {
            InstallArtifactAction::Enable => "Staged: Enable",
            InstallArtifactAction::Disable => "Staged: Disable",
            InstallArtifactAction::Repair => "Staged: Repair",
        };
    }
    if artifact.mandatory {
        return if artifact.state.needs_repair() {
            "Mandatory · Repair"
        } else {
            "Mandatory · Present"
        };
    }
    match artifact.state {
        InstallArtifactStatus::Present => "Present · On",
        InstallArtifactStatus::Missing => "Missing · Off",
        InstallArtifactStatus::Drifted => "Drifted · Repair",
        InstallArtifactStatus::Unavailable => "Unavailable",
    }
}

struct SandboxArtifactSpec<'a> {
    id: &'a str,
    category: InstallArtifactCategory,
    kind: InstallArtifactKind,
    state: InstallArtifactStatus,
    mandatory: bool,
    requires_elevation: bool,
    builtin_i18n_key: Option<&'a str>,
    en_label: &'a str,
    zh_label: &'a str,
    en_desc: &'a str,
    zh_desc: &'a str,
}

impl SandboxArtifactSpec<'_> {
    fn into_descriptor(self) -> ProtocolArtifactDescriptor {
        ProtocolArtifactDescriptor {
            id: self.id.to_owned(),
            category: self.category,
            kind: self.kind,
            state: self.state,
            mandatory: self.mandatory,
            requires_elevation: self.requires_elevation,
            builtin_i18n_key: self.builtin_i18n_key.map(str::to_owned),
            label: bilingual_map(self.en_label, self.zh_label),
            description: bilingual_map(self.en_desc, self.zh_desc),
        }
    }
}

fn bilingual_map(en: &str, zh_cn: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("en".to_owned(), en.to_owned());
    map.insert("zh-CN".to_owned(), zh_cn.to_owned());
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_app::Locale;
    use unbound_settings::InstallArtifactOperation;

    #[test]
    fn sandbox_presets_cover_all_five_modes_and_stay_isolated() {
        let unavailable = InstallArtifactsSandboxPreset::Unavailable.build_state(false);
        assert!(!unavailable.is_available());

        let per_user = InstallArtifactsSandboxPreset::PerUser.build_state(false);
        assert!(per_user.is_available());
        assert_eq!(per_user.scope, InstallScope::PerUser);
        assert!(!per_user.uses_staged_batch_mode());
        assert!(!per_user.is_read_only());

        let win_pm = InstallArtifactsSandboxPreset::WindowsPerMachine.build_state(false);
        assert!(win_pm.is_available());
        assert!(win_pm.uses_staged_batch_mode());
        assert!(win_pm.has_pending_changes());
        assert_eq!(win_pm.phase, InstallArtifactsPhase::Ready);

        let win_pm_cancel = InstallArtifactsSandboxPreset::WindowsPerMachine.build_state(true);
        assert_eq!(
            win_pm_cancel.phase,
            InstallArtifactsPhase::ElevationCancelled
        );
        assert!(win_pm_cancel.has_pending_changes());

        let linux_pm = InstallArtifactsSandboxPreset::LinuxPerMachine.build_state(false);
        assert!(linux_pm.is_available());
        assert!(linux_pm.is_read_only());

        let unknown = InstallArtifactsSandboxPreset::UnknownExtensions.build_state(false);
        let ext = unknown
            .find_artifact("ext.shell_context_menu")
            .expect("unknown extension descriptor");
        assert!(ext.builtin_i18n_key.is_none());
        assert_eq!(
            ext.resolved_label(Locale::EnUs),
            "Explorer quick-open action"
        );
        assert_eq!(ext.resolved_label(Locale::ZhCn), "资源管理器右键快捷入口");
    }

    #[test]
    fn sandbox_backend_simulates_apply_and_uac_cancel_deterministically() {
        let backend =
            InstallArtifactsSandboxBackend::new(InstallArtifactsSandboxPreset::PerUser, false);
        let plan = ArtifactsApplyPlan::v1(vec![InstallArtifactOperation::new(
            "integration.path",
            InstallArtifactAction::Enable,
        )]);
        let res = backend.apply(&plan).expect("apply succeeds");
        assert_eq!(res.status, ArtifactsApplyStatus::Ok);
        assert_eq!(res.results[0].new_state, InstallArtifactStatus::Present);

        let cancel_backend = InstallArtifactsSandboxBackend::new(
            InstallArtifactsSandboxPreset::WindowsPerMachine,
            true,
        );
        let cancel_plan = ArtifactsApplyPlan::v1(vec![InstallArtifactOperation::new(
            "shortcut.start_menu",
            InstallArtifactAction::Enable,
        )]);
        let cancel_res = cancel_backend
            .apply(&cancel_plan)
            .expect("uac cancel result");
        assert_eq!(cancel_res.status, ArtifactsApplyStatus::ElevationCancelled);
    }

    #[test]
    fn cli_slug_parses_all_supported_preview_modes() {
        assert_eq!(
            InstallArtifactsSandboxPreset::from_cli_slug("unavailable"),
            Some((InstallArtifactsSandboxPreset::Unavailable, false))
        );
        assert_eq!(
            InstallArtifactsSandboxPreset::from_cli_slug("per-user"),
            Some((InstallArtifactsSandboxPreset::PerUser, false))
        );
        assert_eq!(
            InstallArtifactsSandboxPreset::from_cli_slug("win-per-machine"),
            Some((InstallArtifactsSandboxPreset::WindowsPerMachine, false))
        );
        assert_eq!(
            InstallArtifactsSandboxPreset::from_cli_slug("win-per-machine-uac-cancel"),
            Some((InstallArtifactsSandboxPreset::WindowsPerMachine, true))
        );
        assert_eq!(
            InstallArtifactsSandboxPreset::from_cli_slug("linux-per-machine"),
            Some((InstallArtifactsSandboxPreset::LinuxPerMachine, false))
        );
        assert_eq!(
            InstallArtifactsSandboxPreset::from_cli_slug("unknown-ext"),
            Some((InstallArtifactsSandboxPreset::UnknownExtensions, false))
        );
        assert_eq!(InstallArtifactsSandboxPreset::from_cli_slug("nope"), None);
    }
}
