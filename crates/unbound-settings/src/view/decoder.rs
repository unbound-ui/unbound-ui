//! 设置视图强类型动作与键盘事件解码器（[`SettingsActionDecoder`]）。

use serde_json::Value;
use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
};
use unbound_app::settings::ReorderableItemMeta;
use unbound_app::settings::{reduce_reorderable_list_event, select_option_key};
use unbound_app::{AppContext, AppKey, DevToolsPolicy, Modifiers, win11_breadcrumb_segment_key};
use unbound_input::FocusVisualPolicy;
use unbound_math::Color;
use unbound_math::Vec2;
use unbound_settings_core::{ControlSpec, SettingSurface, SettingsStore};
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, CornerPreset, CornerRadiusScale,
    DEFAULT_TAB_FIXED_WIDTH, DateFormatPreference, DateTimeRegionPolicy, MAX_APP_ZOOM,
    MAX_TAB_FIXED_WIDTH, MIN_APP_ZOOM, MIN_TAB_FIXED_WIDTH, ReducedMotionMode, SurfaceStyle,
    TabWidthModePreference, ThemePreference, TimeClockPreference, TimeSecondsPreference,
    WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, step_ui_scale,
};
use unbound_widgets::ColorPickerState;
use unbound_widgets::{PathPickerDesc, input_dropdown_row_node};

use crate::event::{SettingsEvent, SettingsNavigationIntent, SettingsViewState};
use crate::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
use crate::reorder::{SettingsSidebarReorderOps, SidebarReorderOutcome};
use crate::search::SettingsSearchIndex;
use crate::state::{
    AccentMode, BackdropPreference, DownloadConcurrencyMode, MirrorRewriteMode, MirrorRoutingMode,
    MirrorRuleView, NetworkProfileMode, PageBackgroundMode, ProxyMode, ProxyProtocol,
    UpdateChannel, UpdateInstallCapability, UpdatePhaseState, sanitize_backdrop_strength,
    store_accent_mode, store_background_settings, store_clamped_ui_scale,
    store_date_time_format_settings, store_devtools_policy, store_font_settings,
    store_frame_pacing_config, store_loading_feedback, store_motion_settings,
    store_prompt_decision_store,
};

use super::builtin_pages::updates::{resolve_download_link_slot, resolve_local_package_inputs};
use super::declarative::{
    number_to_json_value, safe_bounds_f64, safe_clamp_f64, sync_declarative_controls_from_store,
    sync_declarative_inputs_to_store,
};
use super::keys::*;
use super::{SettingsKeyOutcome, SettingsViewConfig};

/// 设置视图强类型动作解码器。
///
/// 宿主在事件归约阶段将命中的 `action_key` 传入 [`Self::decode`]，
/// 即可直接获取强类型 [`SettingsEvent`] 并调用 [`super::event::apply_event`] 更新状态。
#[derive(Copy, Clone, Debug, Default)]
pub struct SettingsActionDecoder;

/// 将按键与修饰键格式化为稳定的快捷键组合文本（如 `"Ctrl+Shift+P"`，G1 BG-01）。
fn format_recorded_shortcut_chord(key: AppKey, modifiers: Modifiers) -> Option<String> {
    let key_label = match key {
        AppKey::F(n) => format!("F{n}"),
        AppKey::Character(ch) => {
            if ch.is_control() {
                return None;
            }
            ch.to_ascii_uppercase().to_string()
        }
        other => other.chord_name()?.to_owned(),
    };
    let mut parts: Vec<String> = Vec::with_capacity(5);
    if modifiers.ctrl {
        parts.push("Ctrl".to_owned());
    }
    if modifiers.alt {
        parts.push("Alt".to_owned());
    }
    if modifiers.shift {
        parts.push("Shift".to_owned());
    }
    if modifiers.meta {
        parts.push("Meta".to_owned());
    }
    parts.push(key_label);
    Some(parts.join("+"))
}

impl SettingsActionDecoder {
    /// 判断指定 `action_key` 是否属于支持连续拖拽实时预览的设置页交互控件（如滑块、色盘）。
    #[must_use]
    pub const fn is_draggable_control_key(action_key: u64) -> bool {
        matches!(
            action_key,
            SETTINGS_SLIDER_CORNER_N_KEY
                | SETTINGS_SLIDER_OUTLINE_WIDTH_KEY
                | SETTINGS_SLIDER_OUTLINE_GAP_KEY
                | SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY
                | SETTINGS_SLIDER_LOADING_DELAY_KEY
                | SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY
                | SETTINGS_ACCENT_COLOR_PICKER_KEY
                | SETTINGS_BG_SOLID_COLOR_PICKER_KEY
                | SETTINGS_BG_LM_COLOR_PICKER_KEY
                | SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY
                | SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY
                | SETTINGS_SLIDER_BG_OPACITY_KEY
                | SETTINGS_SLIDER_BG_BLUR_KEY
                | SETTINGS_SLIDER_BG_SCRIM_KEY
        )
    }

    /// 从 [`AppContext`] 同步设置视图内文本输入框（搜索框、Hex 颜色输入框、路径与代理输入框）
    /// 的最新编辑值到 `view_state`（统一通过 [`SettingsRegistry::module_contains_builtin`] 识别单模块与复合模块）。
    pub fn sync_text_inputs(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) {
        if view_state.search_clear_pending {
            ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, String::new());
            view_state.search_clear_pending = false;
        } else if let Some(query) = ctx.text_input_value(SETTINGS_SEARCH_INPUT_KEY) {
            if view_state.search_query != query {
                view_state.search_query = query;
                let has_query = !view_state.search_query.trim().is_empty();
                view_state.search_dropdown_open = has_query;
                view_state.search_highlighted_index = has_query.then_some(0);
            }
        }

        let has_appearance = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Appearance);
        let has_background = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Background);
        let has_network = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Network);
        let has_updates = registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Updates);
        let has_prompts_and_behavior = registry.module_contains_builtin(
            &view_state.active_module,
            BuiltinSettingsModule::PromptsAndBehavior,
        );

        if has_appearance {
            let mut accent_hex_changed = false;
            if let Some(hex) = ctx.text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY) {
                if view_state.hex_input != hex {
                    view_state.hex_input = hex;
                    accent_hex_changed = true;
                }
            }
            if accent_hex_changed {
                if let Some(rgb) = parse_hex_rgb(&view_state.hex_input) {
                    let mut store = ctx.state_store_mut();
                    let picker = store.entry::<ColorPickerState>(SETTINGS_ACCENT_COLOR_PICKER_KEY);
                    if picker.active().is_none() {
                        picker.set_color(Color::from_hex(rgb));
                    }
                }
            } else {
                let picker_rgb = ctx
                    .state_store()
                    .get::<ColorPickerState>(SETTINGS_ACCENT_COLOR_PICKER_KEY)
                    .map(|picker| color_to_hex_rgb(picker.color()));
                if let Some(rgb) = picker_rgb {
                    let formatted = format_hex_rgb(rgb);
                    if view_state.hex_input != formatted {
                        view_state.hex_input = formatted.clone();
                        ctx.set_text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY, formatted);
                    }
                }
            }
            if let Some(n) = ctx.slider_value(SETTINGS_SLIDER_CORNER_N_KEY) {
                view_state.corner_custom_n_input = n;
            }
            if let Some(width) = ctx.slider_value(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY) {
                view_state.outline_primary_width_input = width;
            }
            if let Some(gap) = ctx.slider_value(SETTINGS_SLIDER_OUTLINE_GAP_KEY) {
                view_state.outline_outset_gap_input = gap;
            }
            if let Some(tab_width) = ctx.slider_value(SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY) {
                view_state.tab_fixed_width_input = if tab_width.is_finite() {
                    tab_width.clamp(MIN_TAB_FIXED_WIDTH, MAX_TAB_FIXED_WIDTH)
                } else {
                    DEFAULT_TAB_FIXED_WIDTH
                };
            }
        }
        if has_background {
            // 纯色背景 Hex 与拾色器双向同步（同外观强调色范式）。
            let mut bg_hex_changed = false;
            if let Some(hex) = ctx.text_input_value(SETTINGS_BG_HEX_INPUT_KEY) {
                if view_state.bg_hex_input != hex {
                    view_state.bg_hex_input = hex;
                    bg_hex_changed = true;
                }
            }
            if bg_hex_changed {
                if let Some(rgb) = parse_hex_rgb(&view_state.bg_hex_input) {
                    let mut store = ctx.state_store_mut();
                    let picker =
                        store.entry::<ColorPickerState>(SETTINGS_BG_SOLID_COLOR_PICKER_KEY);
                    if picker.active().is_none() {
                        picker.set_color(Color::from_hex(rgb));
                    }
                }
            } else {
                let picker_rgb = ctx
                    .state_store()
                    .get::<ColorPickerState>(SETTINGS_BG_SOLID_COLOR_PICKER_KEY)
                    .map(|picker| color_to_hex_rgb(picker.color()));
                if let Some(rgb) = picker_rgb {
                    let formatted = format_hex_rgb(rgb);
                    if view_state.bg_hex_input != formatted {
                        view_state.bg_hex_input = formatted.clone();
                        ctx.set_text_input_value(SETTINGS_BG_HEX_INPUT_KEY, formatted);
                    }
                }
            }

            // 实时动效自定义主色 Hex 与拾色器双向同步。
            let mut lm_hex_changed = false;
            if let Some(hex) = ctx.text_input_value(SETTINGS_BG_LM_HEX_INPUT_KEY) {
                if view_state.bg_lm_hex_input != hex {
                    view_state.bg_lm_hex_input = hex;
                    lm_hex_changed = true;
                }
            }
            if lm_hex_changed {
                if let Some(rgb) = parse_hex_rgb(&view_state.bg_lm_hex_input) {
                    let mut store = ctx.state_store_mut();
                    let picker = store.entry::<ColorPickerState>(SETTINGS_BG_LM_COLOR_PICKER_KEY);
                    if picker.active().is_none() {
                        picker.set_color(Color::from_hex(rgb));
                    }
                }
            } else {
                let picker_rgb = ctx
                    .state_store()
                    .get::<ColorPickerState>(SETTINGS_BG_LM_COLOR_PICKER_KEY)
                    .map(|picker| color_to_hex_rgb(picker.color()));
                if let Some(rgb) = picker_rgb {
                    let formatted = format_hex_rgb(rgb);
                    if view_state.bg_lm_hex_input != formatted {
                        view_state.bg_lm_hex_input = formatted.clone();
                        ctx.set_text_input_value(SETTINGS_BG_LM_HEX_INPUT_KEY, formatted);
                    }
                }
            }

            if let Some(path) = ctx.path_picker_value(SETTINGS_BG_PICTURE_PICKER_KEY) {
                if view_state.background_picture_path_input != path {
                    view_state.background_picture_path_input = path;
                }
            }
            if let Some(folder) = ctx.path_picker_value(SETTINGS_BG_SLIDESHOW_PICKER_KEY) {
                if view_state.background_slideshow_folder_input != folder {
                    view_state.background_slideshow_folder_input = folder;
                }
            }
            if let Some(video) = ctx.path_picker_value(SETTINGS_BG_VIDEO_PICKER_KEY) {
                if view_state.background_video_path_input != video {
                    view_state.background_video_path_input = video;
                }
            }
            if let Some(strength) = ctx.slider_value(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY) {
                view_state.backdrop_strength_input = sanitize_backdrop_strength(strength);
            }
            if let Some(density) = ctx.slider_value(SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY) {
                view_state.bg_lm_density_input = if density.is_finite() {
                    density.clamp(
                        unbound_theme::MIN_LIVE_MOTION_DENSITY,
                        unbound_theme::MAX_LIVE_MOTION_DENSITY,
                    )
                } else {
                    unbound_theme::DEFAULT_LIVE_MOTION_DENSITY
                };
            }
            if let Some(speed) = ctx.slider_value(SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY) {
                view_state.bg_lm_speed_input = if speed.is_finite() {
                    speed.clamp(0.25, 2.5)
                } else {
                    1.0
                };
            }
            if let Some(opacity) = ctx.slider_value(SETTINGS_SLIDER_BG_OPACITY_KEY) {
                view_state.bg_opacity_input = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    1.0
                };
            }
            if let Some(blur) = ctx.slider_value(SETTINGS_SLIDER_BG_BLUR_KEY) {
                view_state.bg_blur_input = if blur.is_finite() {
                    blur.clamp(0.0, 1.0)
                } else {
                    0.0
                };
            }
            if let Some(scrim) = ctx.slider_value(SETTINGS_SLIDER_BG_SCRIM_KEY) {
                view_state.bg_scrim_input = if scrim.is_finite() {
                    scrim.clamp(0.0, 1.0)
                } else {
                    0.55
                };
            }
            // 进入背景页后在后台线程异步执行一次只读系统壁纸路径查询，避免 UI 线程同步拉起子进程。
            if view_state.resolved_desktop_wallpaper_path.is_none() {
                if let Some(resolved) = poll_desktop_wallpaper_probe() {
                    view_state.resolved_desktop_wallpaper_path = Some(resolved);
                }
            }
        }
        if has_network {
            if let Some(host) = ctx.text_input_value(SETTINGS_PROXY_HOST_INPUT_KEY) {
                if view_state.proxy_host_input != host {
                    view_state.proxy_host_input = host;
                }
            }
            if let Some(port) = ctx.text_input_value(SETTINGS_PROXY_PORT_INPUT_KEY) {
                if view_state.proxy_port_input != port {
                    view_state.proxy_port_input = port;
                }
            }
            if let Some(bypass) = ctx.text_input_value(SETTINGS_PROXY_BYPASS_INPUT_KEY) {
                if view_state.proxy_bypass_input != bypass {
                    view_state.proxy_bypass_input = bypass;
                }
            }
        }
        if has_updates {
            if let Some(path) = ctx.path_picker_value(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY) {
                if view_state.local_package_path_input != path {
                    view_state.local_package_path_input = path;
                }
            }
            if let Some(sha256) = ctx.text_input_value(SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY) {
                if view_state.local_package_sha256_input != sha256 {
                    view_state.local_package_sha256_input = sha256;
                }
            }
        }
        if has_prompts_and_behavior {
            if let Some(delay_f32) = ctx.slider_value(SETTINGS_SLIDER_LOADING_DELAY_KEY) {
                let snapped = if delay_f32.is_finite() {
                    let step = LOADING_DELAY_UI_STEP_MS as f32;
                    let steps = (delay_f32.clamp(0.0, MAX_LOADING_DELAY_UI_MS as f32) / step)
                        .round() as u32;
                    (steps * LOADING_DELAY_UI_STEP_MS).min(MAX_LOADING_DELAY_UI_MS)
                } else {
                    unbound_theme::DEFAULT_LOADING_FEEDBACK_DELAY_MS
                };
                view_state.loading_delay_ms_input = snapped;
            }
        }
        if registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Storage)
        {
            if let Some(cache_dir) = ctx.text_input_value(SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY)
                && view_state.storage_cache_dir_input != cache_dir
            {
                view_state.storage_cache_dir_input = cache_dir;
            }
            if let Some(custom_root) = ctx.text_input_value(SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY)
                && view_state.storage_custom_root_input != custom_root
            {
                view_state.storage_custom_root_input = custom_root;
            }
        }
        if registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Display)
            && let Some(query) = ctx.text_input_value(SETTINGS_FONT_SEARCH_INPUT_KEY)
            && view_state.font_search_input != query
        {
            view_state.font_search_input = query;
        }
        if registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Shortcuts)
            && let Some(query) = ctx.text_input_value(SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY)
            && view_state.shortcuts_search_input != query
        {
            view_state.shortcuts_search_input = query.clone();
            view_state.shortcuts_runtime.search_query = query;
        }
        if registry.module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Mcp) {
            if let Some(host) = ctx.text_input_value(SETTINGS_MCP_BIND_HOST_INPUT_KEY)
                && view_state.mcp_bind_host_input != host
            {
                view_state.mcp_bind_host_input = host;
            }
            if let Some(port) = ctx.text_input_value(SETTINGS_MCP_PORT_INPUT_KEY)
                && view_state.mcp_port_input != port
            {
                view_state.mcp_port_input = port;
            }
            if let Some(hosts) = ctx.text_input_value(SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY)
                && view_state.mcp_allowed_hosts_input != hosts
            {
                view_state.mcp_allowed_hosts_input = hosts;
            }
            if let Some(origins) = ctx.text_input_value(SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY)
                && view_state.mcp_allowed_origins_input != origins
            {
                view_state.mcp_allowed_origins_input = origins;
            }
        }
        let _ = SettingsSidebarReorderOps::sync_inline_rename(ctx, view_state, registry, config);
    }

    /// 双向同步每条镜像规则的名称、匹配域名与目标地址输入框到 `SettingsStore`（支持实时预览与编辑保真）。
    pub fn sync_mirror_rule_inputs(
        ctx: &AppContext,
        _state: &mut SettingsStore,
        view_state: &mut SettingsViewState,
    ) {
        let mut active_ids = std::collections::BTreeSet::new();
        for rule in &mut view_state.network_draft.mirror_rules {
            active_ids.insert(rule.id.clone());
            let name_key = settings_mirror_rule_name_input_key(&rule.id);
            let hosts_key = settings_mirror_rule_hosts_input_key(&rule.id);
            let target_key = settings_mirror_rule_target_input_key(&rule.id);
            let seeded = view_state.mirror_hosts_inputs.contains_key(&rule.id);

            if !seeded || ctx.text_input_value(name_key).is_none() {
                ctx.set_text_input_value(name_key, rule.name.clone());
            } else if let Some(val) = ctx.text_input_value(name_key) {
                if val != rule.name {
                    rule.name = val;
                    view_state.network_draft.is_dirty = true;
                    view_state.network_save_error = None;
                }
            }

            if !seeded || ctx.text_input_value(hosts_key).is_none() {
                let joined = rule.source_hosts.join(", ");
                ctx.set_text_input_value(hosts_key, joined.clone());
                view_state
                    .mirror_hosts_inputs
                    .insert(rule.id.clone(), joined);
            } else if let Some(val) = ctx.text_input_value(hosts_key) {
                let prev = view_state
                    .mirror_hosts_inputs
                    .get(&rule.id)
                    .cloned()
                    .unwrap_or_else(|| rule.source_hosts.join(", "));
                if val != prev {
                    view_state
                        .mirror_hosts_inputs
                        .insert(rule.id.clone(), val.clone());
                    rule.source_hosts = parse_mirror_hosts_csv(&val);
                    view_state.network_draft.is_dirty = true;
                    view_state.network_save_error = None;
                }
            }

            if !seeded || ctx.text_input_value(target_key).is_none() {
                ctx.set_text_input_value(target_key, rule.target.clone());
            } else if let Some(val) = ctx.text_input_value(target_key) {
                if val != rule.target {
                    rule.target = val;
                    view_state.network_draft.is_dirty = true;
                    view_state.network_save_error = None;
                }
            }
        }
        view_state
            .mirror_hosts_inputs
            .retain(|id, _| active_ids.contains(id));
    }

    /// 消费新建镜像规则产生的待聚焦目标键，并向 [`AppContext`] 发起聚焦与滚动可见请求。
    pub fn apply_pending_mirror_focus(
        ctx: &mut AppContext,
        view_state: &mut SettingsViewState,
    ) -> Option<u64> {
        let key = view_state.pending_mirror_focus_key.take()?;
        ctx.request_focus = Some((key, unbound_input::FocusCause::Programmatic));
        ctx.request_bring_into_view(key);
        Some(key)
    }

    /// 消费二级钻入子页返回父页后挂起的来源钻入卡焦点键，并向 [`AppContext`] 发起聚焦与滚动可见请求。
    pub fn apply_pending_subpage_return_focus(
        ctx: &mut AppContext,
        view_state: &mut SettingsViewState,
    ) -> Option<u64> {
        let key = view_state.pending_subpage_return_focus_key.take()?;
        ctx.request_focus = Some((key, unbound_input::FocusCause::Programmatic));
        ctx.request_bring_into_view(key);
        Some(key)
    }

    /// 执行声明式表单控件与 [`SettingsStore`] 的双向同步：
    /// 1. 仅当 `store.revision()` 变化时，将最新设置值投影至 `AppContext` 声明式控件；
    /// 2. 读取用户在声明式控件上的编辑值并写回 `SettingsStore`（自动递增 `revision`），返回变更事件列表。
    pub fn sync_declarative_store(
        ctx: &AppContext,
        store: &mut SettingsStore,
        view_state: &mut SettingsViewState,
    ) -> Vec<SettingsEvent> {
        let _ = sync_declarative_controls_from_store(ctx, store, view_state);
        sync_declarative_inputs_to_store(ctx, store, view_state)
    }

    /// 消费搜索命中产生的待展开父折叠卡与待滚动定位目标，向 [`AppContext`] 发起 `request_bring_into_view`。
    pub fn apply_pending_scroll_target(
        ctx: &mut AppContext,
        view_state: &mut SettingsViewState,
    ) -> Option<u64> {
        if let Some(section_id) = view_state.take_pending_expand_section() {
            view_state.expanded_sections.insert(section_id);
        }
        let item_id = view_state.take_pending_scroll_target()?;
        let key = declarative_item_card_key(&item_id);
        ctx.request_bring_into_view(key);
        Some(key)
    }

    /// 将应用事件归约至镜像规则正交可重排容器，并在重排提交时返回 [`SettingsEvent::MirrorRuleReordered`]。
    pub fn handle_mirror_reorder_event(
        _store: &SettingsStore,
        view_state: &mut SettingsViewState,
        event: &unbound_app::AppEvent,
        ctx: &mut AppContext,
    ) -> Option<SettingsEvent> {
        let entries: Vec<(u64, &str, bool)> = view_state
            .network_draft
            .mirror_rules
            .iter()
            .enumerate()
            .map(|(idx, rule)| {
                let id = mirror_rule_key_hash(&rule.id);
                let expanded =
                    view_state.is_section_expanded(&mirror_rule_section_key(&rule.id, idx));
                (id, rule.name.as_str(), expanded)
            })
            .collect();
        let metas: Vec<ReorderableItemMeta<'_>> = entries
            .iter()
            .map(|(id, label, expanded)| ReorderableItemMeta::new(*id, label, *expanded))
            .collect();
        let outcome = reduce_reorderable_list_event(
            SETTINGS_MIRROR_RULES_LIST_KEY,
            &mut view_state.mirror_reorder,
            &metas,
            event,
            ctx,
        )?;
        outcome.moved.map(|mv| SettingsEvent::MirrorRuleReordered {
            from: mv.from_index,
            to: mv.to_index,
        })
    }

    /// 处理设置搜索框聚焦时的键盘导航事件（`ArrowDown` / `ArrowUp` 切换高亮、`Enter` 跳转、`Esc` 清空）。
    #[must_use]
    pub fn handle_key_event(
        key: AppKey,
        modifiers: Modifiers,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_with_max_results(
            key,
            modifiers,
            view_state,
            registry,
            ctx,
            locale,
            DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
        )
    }

    /// 结合运行期 [`SettingsStore`] 处理设置搜索框聚焦时的键盘导航事件。
    #[must_use]
    pub fn handle_key_event_for_state(
        key: AppKey,
        modifiers: Modifiers,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_for_state_with_max_results(
            key,
            modifiers,
            store,
            view_state,
            registry,
            ctx,
            locale,
            DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
        )
    }

    /// 结合运行期 [`SettingsStore`] 并指定最大搜索联想条数处理设置搜索框键盘事件。
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn handle_key_event_for_state_with_max_results(
        key: AppKey,
        modifiers: Modifiers,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
        max_results: usize,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_internal(
            key,
            modifiers,
            Some(store),
            view_state,
            registry,
            ctx,
            locale,
            max_results,
        )
    }

    /// 指定最大搜索联想条数处理设置搜索框键盘事件（`ArrowDown` / `ArrowUp` / `Enter` / `Esc`）。
    #[must_use]
    pub fn handle_key_event_with_max_results(
        key: AppKey,
        modifiers: Modifiers,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
        max_results: usize,
    ) -> SettingsKeyOutcome {
        Self::handle_key_event_internal(
            key,
            modifiers,
            None,
            view_state,
            registry,
            ctx,
            locale,
            max_results,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn handle_key_event_internal(
        key: AppKey,
        modifiers: Modifiers,
        store: Option<&SettingsStore>,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        ctx: &AppContext,
        locale: Locale,
        max_results: usize,
    ) -> SettingsKeyOutcome {
        if key == AppKey::Escape
            && view_state.sidebar_reorder.is_any_drag_active()
            && SettingsSidebarReorderOps::cancel_active_drags(ctx, view_state)
        {
            return SettingsKeyOutcome::Consumed;
        }
        if key == AppKey::Escape && view_state.sidebar_reorder.context_menu.is_open() {
            view_state.sidebar_reorder.close_context_menu();
            return SettingsKeyOutcome::Consumed;
        }
        if key == AppKey::Escape && view_state.accent_recent_context_menu.is_open() {
            crate::event::dismiss_recent_accent_context_menu(view_state);
            return SettingsKeyOutcome::Consumed;
        }
        if key == AppKey::Escape && view_state.bg_recent_picture_context_menu.is_open() {
            crate::event::dismiss_recent_picture_context_menu(view_state);
            return SettingsKeyOutcome::Consumed;
        }
        if matches!(key, AppKey::Delete | AppKey::Backspace)
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.meta
            && !modifiers.shift
            && view_state.active_modal.is_none()
            && view_state.shortcuts_runtime.recording_command_id.is_none()
            && !view_state.sidebar_reorder.context_menu.is_open()
            && !view_state.accent_recent_context_menu.is_open()
            && !view_state.bg_recent_picture_context_menu.is_open()
            && let Some(focused) = ctx.focused_raw()
        {
            if let Some((KIND_ACCENT_RECENT, payload)) = decode_action_key(focused) {
                let index = payload as usize;
                let in_bounds =
                    store.is_none_or(|s| index < s.builtin().appearance.recent_accent_colors.len());
                if in_bounds {
                    return SettingsKeyOutcome::Event(SettingsEvent::RecentAccentColorRemoved {
                        index,
                    });
                }
            } else if let Some((KIND_BG_RECENT_PICTURE, payload)) = decode_action_key(focused) {
                let index = payload as usize;
                let in_bounds = store.is_none_or(|s| {
                    index
                        < crate::state::store_background_settings(s)
                            .recent_pictures
                            .len()
                });
                if in_bounds {
                    return SettingsKeyOutcome::Event(SettingsEvent::RecentPictureRemoved {
                        index,
                    });
                }
            }
        }
        // 快捷键录制态优先接管键盘输入：Escape 取消录制，其余有效按键提交绑定组合（G1 BG-01）。
        if let Some(command_id) = view_state.shortcuts_runtime.recording_command_id.clone() {
            if key == AppKey::Escape
                && !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.meta
                && !modifiers.shift
            {
                view_state.shortcuts_runtime.recording_command_id = None;
                view_state.shortcuts_runtime.recording_buffer.clear();
                return SettingsKeyOutcome::Event(SettingsEvent::ShortcutsRecordCancelled);
            }
            if let Some(chord) = format_recorded_shortcut_chord(key, modifiers) {
                view_state.shortcuts_runtime.recording_buffer = chord.clone();
                return SettingsKeyOutcome::Event(SettingsEvent::ShortcutsBindingSubmitted {
                    command_id,
                    chord,
                });
            }
            return SettingsKeyOutcome::Consumed;
        }
        // 二级钻入子页支持 Alt+Left 直接出栈返回上一级。
        if key == AppKey::Left
            && modifiers.alt
            && !modifiers.ctrl
            && !modifiers.meta
            && !modifiers.shift
            && view_state.active_modal.is_none()
            && view_state.pop_subpage().is_some()
        {
            return SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
                module_id: view_state.active_module.clone(),
                subpage_id: view_state.current_subpage().map(str::to_owned),
            });
        }

        let search_focused =
            registry.search_enabled() && ctx.focused_raw() == Some(SETTINGS_SEARCH_INPUT_KEY);
        if !search_focused || modifiers.ctrl || modifiers.alt || modifiers.meta {
            // 无活跃浮层/拖拽/搜索态时，处于二级子页按 Escape 出栈返回上一级。
            if key == AppKey::Escape
                && !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.meta
                && !modifiers.shift
                && view_state.active_modal.is_none()
                && !view_state.search_dropdown_open
                && view_state.pop_subpage().is_some()
            {
                return SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: view_state.current_subpage().map(str::to_owned),
                });
            }
            return SettingsKeyOutcome::Ignored;
        }

        if !view_state.search_clear_pending {
            if let Some(query) = ctx.text_input_value(SETTINGS_SEARCH_INPUT_KEY) {
                if view_state.search_query != query {
                    view_state.search_query = query;
                    let has_query = !view_state.search_query.trim().is_empty();
                    view_state.search_dropdown_open = has_query;
                    view_state.search_highlighted_index = has_query.then_some(0);
                }
            }
        }

        let search_hits = |view_state: &SettingsViewState| {
            let limit = max_results.max(1);
            match store {
                Some(s) => SettingsSearchIndex::search_with_store(
                    registry,
                    s,
                    Some(view_state),
                    &view_state.search_query,
                    locale,
                    limit,
                ),
                None => SettingsSearchIndex::search_for_state(
                    registry,
                    view_state,
                    &view_state.search_query,
                    locale,
                    limit,
                ),
            }
        };

        match key {
            AppKey::Escape => {
                if view_state.search_query.is_empty() && !view_state.search_dropdown_open {
                    if view_state.active_modal.is_none() && view_state.pop_subpage().is_some() {
                        return SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
                            module_id: view_state.active_module.clone(),
                            subpage_id: view_state.current_subpage().map(str::to_owned),
                        });
                    }
                    return SettingsKeyOutcome::Ignored;
                }
                view_state.clear_search();
                ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, String::new());
                view_state.search_clear_pending = false;
                SettingsKeyOutcome::Consumed
            }
            AppKey::Down => {
                if view_state.search_query.trim().is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let hits = search_hits(view_state);
                if hits.is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                view_state.search_dropdown_open = true;
                view_state.search_highlighted_index = match view_state.search_highlighted_index {
                    Some(idx) => Some((idx + 1) % hits.len()),
                    None => Some(0),
                };
                SettingsKeyOutcome::Consumed
            }
            AppKey::Up => {
                if view_state.search_query.trim().is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let hits = search_hits(view_state);
                if hits.is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                view_state.search_dropdown_open = true;
                view_state.search_highlighted_index = match view_state.search_highlighted_index {
                    Some(0) | None => Some(hits.len() - 1),
                    Some(idx) => Some(idx.min(hits.len() - 1) - 1),
                };
                SettingsKeyOutcome::Consumed
            }
            AppKey::Enter => {
                if view_state.search_query.trim().is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let hits = search_hits(view_state);
                if hits.is_empty() {
                    return SettingsKeyOutcome::Ignored;
                }
                let idx = view_state
                    .search_highlighted_index
                    .unwrap_or(0)
                    .min(hits.len() - 1);
                let hit = &hits[idx];
                let intent = view_state.navigate_to_hit(hit);
                ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, String::new());
                view_state.search_clear_pending = false;
                let ev = match intent {
                    SettingsNavigationIntent::OpenExternalPopup { .. } => {
                        SettingsEvent::NavigationIntent(intent)
                    }
                    SettingsNavigationIntent::NavigateSettingsPage {
                        module_id,
                        subpage_id,
                        ..
                    } => SettingsEvent::ModuleNavigated {
                        module_id,
                        subpage_id,
                    },
                };
                SettingsKeyOutcome::Event(ev)
            }
            _ => SettingsKeyOutcome::Ignored,
        }
    }

    /// 处理侧边栏与镜像规则列表指针按下事件（开启 `4dp` 延迟拖拽会话，未超阈值抬起保持原点击切页/展开语义）。
    #[must_use]
    pub fn handle_reorder_pointer_down(
        hit_key: u64,
        pos: Vec2,
        ctx: &AppContext,
        _store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> SidebarReorderOutcome {
        SettingsSidebarReorderOps::handle_pointer_down(
            ctx,
            view_state,
            registry,
            config,
            Some(hit_key),
            pos,
        )
    }

    /// 将设置视图内控件点击产生的 `action_key` 解码为强类型 [`SettingsEvent`]。
    ///
    /// 若 `action_key` 属于导航/搜索命中或返回面包屑操作，将同步更新 `view_state`
    /// 并返回对应的 [`SettingsEvent::ModuleNavigated`]。
    #[must_use]
    pub fn decode(
        action_key: u64,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
    ) -> Option<SettingsEvent> {
        Self::decode_with_locale(action_key, store, view_state, registry, Locale::EnUs)
    }

    /// 解码设置系统内置 `Select` 下拉菜单选项键（`select_option_key(select_key, idx)`）。
    fn decode_select_option(
        action_key: u64,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
    ) -> Option<SettingsEvent> {
        if let Some((select, idx)) = BuiltinSelect::decode_option_key(action_key) {
            return match select {
                BuiltinSelect::Theme => {
                    let pref = match idx {
                        0 => ThemePreference::System,
                        1 => ThemePreference::Light,
                        2 => ThemePreference::Dark,
                        3 => ThemePreference::HighContrast,
                        _ => return None,
                    };
                    Some(SettingsEvent::ThemeChanged(pref))
                }
                BuiltinSelect::SurfaceStyle => {
                    let style = match idx {
                        0 => SurfaceStyle::Acrylic,
                        1 => SurfaceStyle::Solid,
                        2 => SurfaceStyle::Translucent,
                        3 => SurfaceStyle::Flat,
                        _ => return None,
                    };
                    Some(SettingsEvent::SurfaceStyleChanged(style))
                }
                BuiltinSelect::CornerPreset => {
                    let preset = match idx {
                        0 => CornerPreset::Sharp,
                        1 => CornerPreset::CssRound,
                        2 => CornerPreset::XiaomiAlive,
                        3 => CornerPreset::IosSquircle,
                        4 => CornerPreset::Custom,
                        _ => return None,
                    };
                    Some(SettingsEvent::CornerPresetChanged(preset))
                }
                BuiltinSelect::CornerScale => {
                    let scale = match idx {
                        0 => CornerRadiusScale::None,
                        1 => CornerRadiusScale::Compact,
                        2 => CornerRadiusScale::Standard,
                        3 => CornerRadiusScale::Generous,
                        _ => return None,
                    };
                    Some(SettingsEvent::CornerRadiusScaleChanged(scale))
                }
                BuiltinSelect::FocusPolicy => {
                    let policy = match idx {
                        0 => FocusVisualPolicy::Auto,
                        1 => FocusVisualPolicy::Always,
                        _ => return None,
                    };
                    Some(SettingsEvent::FocusVisualPolicyChanged(policy))
                }
                BuiltinSelect::OutlineWidth => {
                    if let Some(&width) = OUTLINE_PRIMARY_WIDTH_PRESETS.get(idx) {
                        view_state.outline_primary_width_custom_active = false;
                        view_state.outline_primary_width_input = width;
                        Some(SettingsEvent::OutlinePrimaryWidthChanged(width))
                    } else {
                        view_state.outline_primary_width_custom_active = true;
                        None
                    }
                }
                BuiltinSelect::OutlineGap => {
                    if let Some(&gap) = OUTLINE_OUTSET_GAP_PRESETS.get(idx) {
                        view_state.outline_outset_gap_custom_active = false;
                        view_state.outline_outset_gap_input = gap;
                        Some(SettingsEvent::OutlineOutsetGapChanged(gap))
                    } else {
                        view_state.outline_outset_gap_custom_active = true;
                        None
                    }
                }
                BuiltinSelect::TabWidthMode => {
                    let mode = match idx {
                        0 => TabWidthModePreference::Adaptive,
                        1 => TabWidthModePreference::Fixed,
                        _ => return None,
                    };
                    Some(SettingsEvent::TabWidthModeChanged(mode))
                }
                BuiltinSelect::Backdrop => {
                    let kind = match idx {
                        0 => BackdropPreference::Mica,
                        1 => BackdropPreference::Tabbed,
                        2 => BackdropPreference::Acrylic,
                        3 => BackdropPreference::None,
                        _ => return None,
                    };
                    Some(SettingsEvent::BackdropChanged(kind))
                }
                BuiltinSelect::PageBgMode => {
                    let mode = match idx {
                        0 => PageBackgroundMode::FollowWindow,
                        1 => PageBackgroundMode::Solid,
                        _ => return None,
                    };
                    Some(SettingsEvent::PageBackgroundModeChanged(mode))
                }
                BuiltinSelect::AccentMode => {
                    if idx == 0 {
                        Some(SettingsEvent::AccentModeChanged(AccentMode::System))
                    } else {
                        let fallback_rgb = match store_accent_mode(store) {
                            AccentMode::Custom(rgb) => rgb,
                            _ => store
                                .builtin()
                                .appearance
                                .recent_accent_colors
                                .first()
                                .copied()
                                .unwrap_or(crate::state::DEFAULT_FALLBACK_ACCENT_RGB),
                        };
                        Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
                            fallback_rgb,
                        )))
                    }
                }
                BuiltinSelect::BgMode => {
                    let mode = match idx {
                        0 => BackgroundMode::None,
                        1 => BackgroundMode::Picture,
                        2 => BackgroundMode::SolidColor,
                        3 => BackgroundMode::Slideshow,
                        4 => BackgroundMode::LiveMotion,
                        5 => BackgroundMode::Video,
                        _ => return None,
                    };
                    let mut bg = store_background_settings(store);
                    bg.mode = mode;
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::BgFit => {
                    let fit = match idx {
                        0 => BackgroundFit::Fill,
                        1 => BackgroundFit::Fit,
                        2 => BackgroundFit::Stretch,
                        3 => BackgroundFit::Tile,
                        4 => BackgroundFit::Center,
                        5 => BackgroundFit::Span,
                        _ => return None,
                    };
                    let mut bg = store_background_settings(store);
                    bg.fit = fit;
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::BgOpacity => {
                    let mut bg = store_background_settings(store);
                    bg.opacity = *BG_OPACITY_PRESETS.get(idx)?;
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::BgBlur => {
                    let mut bg = store_background_settings(store);
                    bg.blur_strength = *BG_BLUR_PRESETS.get(idx)?;
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::BgScrim => {
                    let mut bg = store_background_settings(store);
                    bg.scrim_strength = *BG_SCRIM_PRESETS.get(idx)?;
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::SlideshowInterval => {
                    let mut bg = store_background_settings(store);
                    bg.slideshow_interval_secs = SLIDESHOW_INTERVAL_PRESETS.get(idx)?.0;
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::UiScale => Some(SettingsEvent::UiScaleChanged(
                    *UI_SCALE_DROPDOWN_PRESETS.get(idx)?,
                )),
                BuiltinSelect::UiFont => {
                    let mut font = store_font_settings(store);
                    font.ui_font_family = UI_FONT_PRESETS.get(idx)?.map(str::to_owned);
                    Some(SettingsEvent::FontChanged(font))
                }
                BuiltinSelect::MonoFont => {
                    let mut font = store_font_settings(store);
                    font.mono_font_family = MONO_FONT_PRESETS.get(idx)?.map(str::to_owned);
                    Some(SettingsEvent::FontChanged(font))
                }
                BuiltinSelect::FontScale => {
                    let mut font = store_font_settings(store);
                    font.font_scale = *FONT_SCALE_PRESETS.get(idx)?;
                    Some(SettingsEvent::FontChanged(font))
                }
                BuiltinSelect::BaseFrameCap => {
                    let mut pacing = store_frame_pacing_config(store);
                    pacing.base_cap = *BASE_FRAME_RATE_CAP_PRESETS.get(idx)?;
                    Some(SettingsEvent::FramePacingChanged(pacing))
                }
                BuiltinSelect::InteractiveFrameCap => {
                    let mut pacing = store_frame_pacing_config(store);
                    pacing.interactive_cap = *INTERACTIVE_FRAME_RATE_CAP_PRESETS.get(idx)?;
                    Some(SettingsEvent::FramePacingChanged(pacing))
                }
                BuiltinSelect::PresentSyncMode => {
                    let mut pacing = store_frame_pacing_config(store);
                    pacing.present_sync_mode = *PRESENT_SYNC_MODE_PRESETS.get(idx)?;
                    Some(SettingsEvent::FramePacingChanged(pacing))
                }
                BuiltinSelect::UnfocusedIdleFps => {
                    let mut pacing = store_frame_pacing_config(store);
                    pacing.unfocused_idle_fps = *UNFOCUSED_IDLE_FPS_PRESETS.get(idx)?;
                    Some(SettingsEvent::FramePacingChanged(pacing))
                }
                BuiltinSelect::DateTimeRegion => {
                    let mut dt = store_date_time_format_settings(store);
                    dt.region_policy = DateTimeRegionPolicy::from_index(idx);
                    Some(SettingsEvent::DateTimeFormatChanged(dt))
                }
                BuiltinSelect::DateFormat => {
                    let mut dt = store_date_time_format_settings(store);
                    dt.date_format = DateFormatPreference::from_index(idx);
                    Some(SettingsEvent::DateTimeFormatChanged(dt))
                }
                BuiltinSelect::ClockFormat => {
                    let mut dt = store_date_time_format_settings(store);
                    dt.clock_format = TimeClockPreference::from_index(idx);
                    Some(SettingsEvent::DateTimeFormatChanged(dt))
                }
                BuiltinSelect::SecondsDisplay => {
                    let mut dt = store_date_time_format_settings(store);
                    dt.seconds_display = TimeSecondsPreference::from_index(idx);
                    Some(SettingsEvent::DateTimeFormatChanged(dt))
                }
                BuiltinSelect::AnimSpeed => {
                    let mut motion = store_motion_settings(store);
                    motion.animation_speed = *ANIMATION_SPEED_PRESETS.get(idx)?;
                    Some(SettingsEvent::MotionChanged(motion))
                }
                BuiltinSelect::ReducedMotion => {
                    let mode = match idx {
                        0 => ReducedMotionMode::FollowSystem,
                        1 => ReducedMotionMode::AlwaysOn,
                        2 => ReducedMotionMode::AlwaysOff,
                        _ => return None,
                    };
                    let mut motion = store_motion_settings(store);
                    motion.reduced_motion = mode;
                    Some(SettingsEvent::MotionChanged(motion))
                }
                BuiltinSelect::NetworkProfile => {
                    let mode = match idx {
                        0 => NetworkProfileMode::Shared,
                        1 => NetworkProfileMode::Independent,
                        _ => return None,
                    };
                    Some(SettingsEvent::NetworkProfileModeChanged(mode))
                }
                BuiltinSelect::ProxyMode => {
                    let mode = match idx {
                        0 => ProxyMode::System,
                        1 => ProxyMode::Manual,
                        2 => ProxyMode::Direct,
                        _ => return None,
                    };
                    let mut draft = view_state.network_draft.clone();
                    draft.proxy.mode = mode;
                    draft.is_dirty = true;
                    Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
                }
                BuiltinSelect::MirrorRouting => {
                    let mode = match idx {
                        0 => MirrorRoutingMode::Auto,
                        1 => MirrorRoutingMode::DirectOnly,
                        2 => MirrorRoutingMode::MirrorFirst,
                        _ => return None,
                    };
                    let mut draft = view_state.network_draft.clone();
                    draft.mirror_routing_mode = mode;
                    draft.is_dirty = true;
                    Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
                }
                BuiltinSelect::DownloadMode => {
                    let mode = match idx {
                        0 => DownloadConcurrencyMode::Manual,
                        1 => DownloadConcurrencyMode::Adaptive,
                        _ => return None,
                    };
                    let mut draft = view_state.network_draft.clone();
                    draft.download_concurrency_mode = mode;
                    draft.is_dirty = true;
                    Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
                }
                BuiltinSelect::ProxyProtocol => {
                    let protocol = match idx {
                        0 => ProxyProtocol::Http,
                        1 => ProxyProtocol::Https,
                        2 => ProxyProtocol::Socks5,
                        _ => return None,
                    };
                    let mut draft = view_state.network_draft.clone();
                    draft.proxy.protocol = protocol;
                    draft.is_dirty = true;
                    Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
                }
                BuiltinSelect::NetworkTimeout => {
                    let secs = *NETWORK_TIMEOUT_PRESETS.get(idx)?;
                    let mut draft = view_state.network_draft.clone();
                    draft.proxy.timeout_secs = secs;
                    draft.is_dirty = true;
                    Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
                }
                BuiltinSelect::UpdateChannel => {
                    let channel = match idx {
                        0 => UpdateChannel::Stable,
                        1 => UpdateChannel::Preview,
                        _ => return None,
                    };
                    Some(SettingsEvent::UpdateSettingsChanged {
                        channel,
                        auto_check: view_state.updates_runtime.auto_check,
                        auto_download: view_state.updates_runtime.auto_download,
                        apply_on_exit: view_state.updates_runtime.apply_on_exit,
                    })
                }
                BuiltinSelect::WindowClose => {
                    let action = match idx {
                        0 => None,
                        1 => Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned()),
                        2 => Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned()),
                        _ => return None,
                    };
                    Some(SettingsEvent::WindowCloseBehaviorChanged(action))
                }
                BuiltinSelect::DevToolsPolicy => {
                    let policy = match idx {
                        0 => DevToolsPolicy::Enabled,
                        1 => DevToolsPolicy::HotkeyOnly,
                        2 => DevToolsPolicy::Disabled,
                        _ => return None,
                    };
                    Some(SettingsEvent::DevToolsPolicyChanged(policy))
                }
                BuiltinSelect::BgSource => {
                    let source = match idx {
                        0 => unbound_theme::BackgroundSource::FollowDesktop,
                        1 => unbound_theme::BackgroundSource::Custom,
                        _ => return None,
                    };
                    let mut bg = store_background_settings(store);
                    match bg.mode {
                        BackgroundMode::Picture => bg.picture_source = source,
                        BackgroundMode::SolidColor => bg.solid_color_source = source,
                        BackgroundMode::Slideshow => bg.slideshow_source = source,
                        BackgroundMode::None
                        | BackgroundMode::LiveMotion
                        | BackgroundMode::Video => return None,
                    }
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::BgLiveMotionPreset => {
                    let preset_id = *unbound_theme::LIVE_MOTION_PRESET_IDS.get(idx)?;
                    let mut bg = store_background_settings(store);
                    bg.live_motion.preset_id = preset_id.to_owned();
                    if !bg.live_motion.supports_3d() {
                        bg.live_motion.dimension = unbound_theme::LiveMotionDimension::Dim2D;
                        bg.live_motion.rotate_3d = false;
                    }
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
                BuiltinSelect::BgLiveMotionDimension => {
                    let mut bg = store_background_settings(store);
                    if !bg.live_motion.supports_3d() {
                        return None;
                    }
                    bg.live_motion.dimension = match idx {
                        0 => {
                            bg.live_motion.rotate_3d = false;
                            unbound_theme::LiveMotionDimension::Dim2D
                        }
                        1 => unbound_theme::LiveMotionDimension::Dim3D,
                        _ => return None,
                    };
                    Some(SettingsEvent::BackgroundChanged(bg))
                }
            };
        }
        // 以下仅保留动态长度内置下拉（locale、download_threads、mirror_preset）与参数化列表控件。
        let match_idx = |select_key: u64, len: usize| -> Option<usize> {
            (0..len).find(|&idx| select_option_key(select_key, idx) == action_key)
        };
        if let Some(idx) = match_idx(SETTINGS_SELECT_LOCALE_KEY, registry.locales().len()) {
            let option = registry.locales().get(idx)?;
            return Some(SettingsEvent::LocaleChanged(option.tag.clone()));
        }
        for category in unbound_anim::MotionCategory::ALL {
            if let Some(idx) = match_idx(
                settings_motion_category_speed_key(category),
                ANIMATION_SPEED_PRESETS.len() + 1,
            ) {
                let mut motion = store_motion_settings(store);
                motion.categories.get_mut(category).speed_scale = if idx == 0 {
                    None
                } else {
                    Some(*ANIMATION_SPEED_PRESETS.get(idx - 1)?)
                };
                return Some(SettingsEvent::MotionChanged(motion));
            }
        }
        let thread_option_count = match view_state.network_draft.download_concurrency_mode {
            DownloadConcurrencyMode::Manual => crate::state::DOWNLOAD_MANUAL_THREAD_PRESETS.len(),
            DownloadConcurrencyMode::Adaptive => {
                crate::state::DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS.len()
            }
        };
        if let Some(idx) = match_idx(SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, thread_option_count) {
            let mut draft = view_state.network_draft.clone();
            match draft.download_concurrency_mode {
                DownloadConcurrencyMode::Manual => {
                    if let Some(&threads) = crate::state::DOWNLOAD_MANUAL_THREAD_PRESETS.get(idx) {
                        draft.download_manual_threads = threads;
                        draft.is_dirty = true;
                    }
                }
                DownloadConcurrencyMode::Adaptive => {
                    if let Some(&max_threads) =
                        crate::state::DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS.get(idx)
                    {
                        draft.download_adaptive_max_threads = max_threads;
                        draft.is_dirty = true;
                    }
                }
            }
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        let presets = MirrorRuleView::multi_source_presets();
        if let Some(idx) = match_idx(SETTINGS_SELECT_MIRROR_PRESET_KEY, presets.len()) {
            let preset = presets.get(idx)?;
            let mut draft = view_state.network_draft.clone();
            let inserted_idx = draft.add_mirror_rule_from_preset(preset);
            draft.is_dirty = true;
            if let Some(added) = draft.mirror_rules.get(inserted_idx) {
                view_state
                    .expanded_sections
                    .insert("network.mirrors".to_owned());
                let sec_key = mirror_rule_section_key(&added.id, inserted_idx);
                view_state.expanded_sections.insert(sec_key);
                view_state.pending_mirror_focus_key =
                    Some(settings_mirror_rule_target_input_key(&added.id));
            }
            view_state.network_save_error = None;
            return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
        }
        for (idx, existing_rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
            let mode_idx = match_idx(
                settings_mirror_rule_mode_select_key_for_id(&existing_rule.id),
                3,
            )
            .or_else(|| match_idx(settings_mirror_rule_mode_select_key(idx), 3));
            if let Some(mode_idx) = mode_idx {
                let mut draft = view_state.network_draft.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.mode = match mode_idx {
                    1 => MirrorRewriteMode::HostReplace,
                    2 => MirrorRewriteMode::PathTemplate,
                    _ => MirrorRewriteMode::PrefixWrap,
                };
                draft.is_dirty = true;
                view_state.network_save_error = None;
                return Some(SettingsEvent::NetworkSettingsDraftChanged(draft));
            }
        }
        let prompt_reg = registry.prompt_decisions();
        let merged_decisions =
            store_prompt_decision_store(store, &view_state.session_prompt_decisions);
        let generic_entries = merged_decisions.generic_list_entries(prompt_reg);
        for (row_idx, rec) in generic_entries.iter().enumerate() {
            if let Some(desc) = prompt_reg.get(&rec.prompt_id) {
                if desc.actions.is_empty() {
                    continue;
                }
                let select_key = settings_prompt_decision_select_key(row_idx);
                if let Some(opt_idx) = match_idx(select_key, desc.actions.len() + 1) {
                    if let Some(action) = desc.actions.get(opt_idx) {
                        return Some(SettingsEvent::PromptDecisionChanged {
                            prompt_id: rec.prompt_id.clone(),
                            action_id: action.action_id.clone(),
                            scope: desc.scope,
                        });
                    }
                    return Some(SettingsEvent::PromptDecisionForgotten(
                        rec.prompt_id.clone(),
                    ));
                }
            }
        }
        for def in store.schema().iter() {
            if let ControlSpec::Select { options } = &def.control_spec {
                let ctrl_key = declarative_control_key(&def.id);
                if let Some(opt_idx) = match_idx(ctrl_key, options.len())
                    && let Some(opt) = options.get(opt_idx)
                    && !opt.disabled
                {
                    return Some(SettingsEvent::DeclarativeValueChanged {
                        key: def.id.clone(),
                        value: Value::String(opt.value.clone()),
                    });
                }
            }
        }
        None
    }

    /// 指定当前界面语言执行解码（确保搜索命中排序与界面展示严格一致）。
    #[must_use]
    pub fn decode_with_locale(
        action_key: u64,
        store: &SettingsStore,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        locale: Locale,
    ) -> Option<SettingsEvent> {
        if let Some(exp) = BuiltinExpander::from_action_key(action_key) {
            return match exp {
                BuiltinExpander::ReleaseNotes => {
                    let next = !view_state.updates_runtime.release_notes_expanded;
                    Some(SettingsEvent::UpdateReleaseNotesToggled(next))
                }
                BuiltinExpander::ManualDownload => {
                    let next = !view_state
                        .updates_runtime
                        .effective_manual_download_expanded();
                    Some(SettingsEvent::UpdateManualDownloadToggled(next))
                }
                BuiltinExpander::LocalPackage => {
                    let next = !view_state.updates_runtime.local_package_expanded;
                    Some(SettingsEvent::UpdateLocalPackageToggled(next))
                }
                BuiltinExpander::Accent
                | BuiltinExpander::CornerSystem
                | BuiltinExpander::OutlineFocus
                | BuiltinExpander::Animations
                | BuiltinExpander::Typography
                | BuiltinExpander::FramePacing
                | BuiltinExpander::NetworkAdvanced
                | BuiltinExpander::NetworkMirrors
                | BuiltinExpander::DragGuard => {
                    view_state.toggle_section(exp.section_id());
                    None
                }
            };
        }
        if action_key == SETTINGS_SLIDER_CORNER_N_KEY {
            return Some(SettingsEvent::CornerCustomNChanged(
                view_state.corner_custom_n_input,
            ));
        }
        if action_key == SETTINGS_SLIDER_OUTLINE_WIDTH_KEY {
            return Some(SettingsEvent::OutlinePrimaryWidthChanged(
                view_state.outline_primary_width_input,
            ));
        }
        if action_key == SETTINGS_SLIDER_OUTLINE_GAP_KEY {
            return Some(SettingsEvent::OutlineOutsetGapChanged(
                view_state.outline_outset_gap_input,
            ));
        }
        if action_key == SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY {
            return Some(SettingsEvent::BackdropStrengthChanged(
                sanitize_backdrop_strength(view_state.backdrop_strength_input),
            ));
        }
        if action_key == SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY {
            let mut bg = store_background_settings(store);
            bg.live_motion.density = view_state.bg_lm_density_input.clamp(
                unbound_theme::MIN_LIVE_MOTION_DENSITY,
                unbound_theme::MAX_LIVE_MOTION_DENSITY,
            );
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY {
            let mut bg = store_background_settings(store);
            bg.live_motion.speed = view_state.bg_lm_speed_input.clamp(0.25, 2.5);
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_SLIDER_BG_OPACITY_KEY {
            let mut bg = store_background_settings(store);
            bg.opacity = view_state.bg_opacity_input.clamp(0.0, 1.0);
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_SLIDER_BG_BLUR_KEY {
            let mut bg = store_background_settings(store);
            bg.blur_strength = view_state.bg_blur_input.clamp(0.0, 1.0);
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_SLIDER_BG_SCRIM_KEY {
            let mut bg = store_background_settings(store);
            bg.scrim_strength = view_state.bg_scrim_input.clamp(0.0, 1.0);
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_SLIDER_LOADING_DELAY_KEY {
            let mut next = store_loading_feedback(store);
            next.delay_ms = view_state
                .loading_delay_ms_input
                .min(MAX_LOADING_DELAY_UI_MS);
            return Some(SettingsEvent::LoadingFeedbackChanged(next.normalized()));
        }
        if action_key == SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY {
            return Some(SettingsEvent::TabFixedWidthChanged(
                view_state.tab_fixed_width_input,
            ));
        }
        if action_key == SETTINGS_ACCENT_COLOR_PICKER_KEY {
            let rgb = parse_hex_rgb(&view_state.hex_input)?;
            view_state.hex_input = format_hex_rgb(rgb);
            return Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)));
        }
        if action_key == SETTINGS_BG_SOLID_COLOR_PICKER_KEY {
            let rgb = parse_hex_rgb(&view_state.bg_hex_input)?;
            view_state.bg_hex_input = format_hex_rgb(rgb);
            let mut bg = store_background_settings(store);
            bg.mode = BackgroundMode::SolidColor;
            bg.solid_color_source = unbound_theme::BackgroundSource::Custom;
            bg.solid_color = rgb;
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_BG_LM_COLOR_PICKER_KEY {
            let rgb = parse_hex_rgb(&view_state.bg_lm_hex_input)?;
            view_state.bg_lm_hex_input = format_hex_rgb(rgb);
            let mut bg = store_background_settings(store);
            bg.live_motion.sync_accent_color = false;
            bg.live_motion.custom_color_rgb = Some(rgb);
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == SETTINGS_NAV_DRAWER_TOGGLE_KEY {
            view_state.nav_drawer_open = !view_state.nav_drawer_open;
            return None;
        }
        if action_key == SETTINGS_NAV_DRAWER_SCRIM_KEY {
            view_state.nav_drawer_open = false;
            return None;
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_BG_PICTURE_PICKER_KEY) {
            return Some(SettingsEvent::BrowsePictureRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_BG_PICTURE_PICKER_KEY) {
            let trimmed = view_state.background_picture_path_input.trim();
            let mut bg = store_background_settings(store);
            bg.mode = BackgroundMode::Picture;
            if trimmed.is_empty() {
                bg.picture_path = None;
            } else {
                bg.picture_path = Some(trimmed.to_owned());
                bg.push_recent_picture(trimmed.to_owned());
            }
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_BG_SLIDESHOW_PICKER_KEY) {
            return Some(SettingsEvent::BrowseSlideshowFolderRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_BG_SLIDESHOW_PICKER_KEY) {
            let trimmed = view_state.background_slideshow_folder_input.trim();
            let mut bg = store_background_settings(store);
            bg.mode = BackgroundMode::Slideshow;
            bg.slideshow_folder = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_BG_VIDEO_PICKER_KEY) {
            return Some(SettingsEvent::BrowseVideoRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_BG_VIDEO_PICKER_KEY) {
            let trimmed = view_state.background_video_path_input.trim();
            let mut bg = store_background_settings(store);
            bg.mode = BackgroundMode::Video;
            bg.video_path = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            return Some(SettingsEvent::BackgroundChanged(bg));
        }
        if action_key == PathPickerDesc::browse_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY) {
            return Some(SettingsEvent::UpdateBrowseLocalPackageRequested);
        }
        if action_key == PathPickerDesc::input_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY) {
            return Some(SettingsEvent::UpdateLocalPackagePathChanged(
                view_state.local_package_path_input.clone(),
            ));
        }
        if action_key == SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY {
            return Some(SettingsEvent::UpdateLocalPackageSha256Changed(
                view_state.local_package_sha256_input.clone(),
            ));
        }
        if let Some(ev) = Self::decode_select_option(action_key, store, view_state, registry) {
            return Some(ev);
        }
        if action_key == SETTINGS_UNKNOWN_FIELDS_ACK_KEY
            || action_key == unbound_app::mix_key(SETTINGS_UNKNOWN_FIELDS_ACK_KEY, 0x1)
        {
            return Some(SettingsEvent::UnknownFieldsAcknowledged);
        }
        if action_key == SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY {
            return Some(SettingsEvent::UnknownFieldsDismissed);
        }
        if action_key == SETTINGS_RESET_ALL_CANCEL_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_RESET_ALL_OK_KEY {
            return Some(SettingsEvent::ResetAllConfirmed);
        }
        if action_key == SETTINGS_MCP_ADMIN_CANCEL_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_MCP_ADMIN_OK_KEY {
            return Some(SettingsEvent::McpEnableAdminConfirmed);
        }
        if action_key == SETTINGS_PROMPT_CLEAR_CONFIRM_CANCEL_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_PROMPT_CLEAR_CONFIRM_OK_KEY {
            return Some(SettingsEvent::PromptClearAllConfirmed);
        }
        if action_key == SETTINGS_LEAVE_GUARD_STAY_KEY {
            return Some(SettingsEvent::NavigationGuardStay);
        }
        if action_key == SETTINGS_LEAVE_GUARD_DISCARD_KEY {
            return Some(SettingsEvent::NavigationGuardDiscardAndLeave);
        }
        if action_key == SETTINGS_LEAVE_GUARD_SAVE_KEY {
            return Some(SettingsEvent::NavigationGuardSaveAndLeave);
        }
        if action_key == SETTINGS_UPDATE_CANCEL_KEEP_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_UPDATE_CANCEL_CONFIRM_KEY {
            return Some(SettingsEvent::UpdateCancelConfirmed);
        }
        if action_key == SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_SHORTCUTS_IMPORT_CONFIRM_KEY {
            return Some(SettingsEvent::ShortcutsImportJsonRequested(
                view_state.shortcuts_import_json_input.clone(),
            ));
        }
        if action_key == SETTINGS_RESET_CONFIRM_CANCEL_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_RESET_CONFIRM_OK_KEY {
            if let Some(domain) = view_state.reset_confirm_domain() {
                return Some(SettingsEvent::ResetDomainConfirmed(domain.to_owned()));
            }
            if view_state.is_reset_all_confirm_open() {
                return Some(SettingsEvent::ResetAllConfirmed);
            }
            return None;
        }
        if action_key == SETTINGS_RESET_TARGETS_CANCEL_KEY {
            return Some(SettingsEvent::ModalClosed);
        }
        if action_key == SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY {
            let next_acked = view_state
                .reset_runtime
                .pending_confirmation
                .as_ref()
                .is_some_and(|pending| !pending.irreversible_acked);
            return Some(SettingsEvent::ResetIrreversibleAckToggled(next_acked));
        }
        if action_key == SETTINGS_RESET_TARGETS_OK_KEY {
            let pending = view_state.reset_runtime.pending_confirmation.as_ref()?;
            if pending.requires_irreversible_ack && !pending.irreversible_acked {
                return None;
            }
            return Some(SettingsEvent::ResetTargetsConfirmed(
                pending.target_ids.clone(),
            ));
        }
        if !view_state.search_query.trim().is_empty() {
            let hits = SettingsSearchIndex::search_with_store(
                registry,
                store,
                Some(view_state),
                &view_state.search_query,
                locale,
                usize::MAX,
            );
            if let Some(hit_idx) = (0..hits.len()).find(|&idx| {
                input_dropdown_row_node(SETTINGS_SEARCH_DROPDOWN_KEY, idx) == action_key
            }) {
                let hit = &hits[hit_idx];
                let intent = view_state.navigate_to_hit(hit);
                return Some(match intent {
                    SettingsNavigationIntent::OpenExternalPopup { .. } => {
                        SettingsEvent::NavigationIntent(intent)
                    }
                    SettingsNavigationIntent::NavigateSettingsPage {
                        module_id,
                        subpage_id,
                        ..
                    } => SettingsEvent::ModuleNavigated {
                        module_id,
                        subpage_id,
                    },
                });
            }
        }
        if !view_state.subpage_stack.is_empty() {
            if let Some(seg_idx) = (0..view_state.subpage_stack.len()).find(|&idx| {
                win11_breadcrumb_segment_key(SETTINGS_BREADCRUMB_HEADER_KEY, idx) == action_key
            }) {
                view_state.navigate_to_breadcrumb(seg_idx);
                return Some(SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: view_state.current_subpage().map(str::to_owned),
                });
            }
        }
        let (kind, payload) = decode_action_key(action_key)?;
        match kind {
            KIND_NAV_MODULE => {
                let module = registry.modules().get(payload as usize)?;
                if !SettingsRegistry::is_module_visible(module, Some(view_state)) {
                    return None;
                }
                view_state.navigate_to(module.id.clone(), None);
                view_state.highlighted_item_id = None;
                Some(SettingsEvent::ModuleNavigated {
                    module_id: module.id.clone(),
                    subpage_id: None,
                })
            }
            KIND_SEARCH_HIT => {
                let hits = SettingsSearchIndex::search_with_store(
                    registry,
                    store,
                    Some(view_state),
                    &view_state.search_query,
                    locale,
                    DEFAULT_SETTINGS_MAX_SEARCH_RESULTS.max((payload as usize).saturating_add(1)),
                );
                let hit = hits.get(payload as usize)?;
                let intent = view_state.navigate_to_hit(hit);
                Some(match intent {
                    SettingsNavigationIntent::OpenExternalPopup { .. } => {
                        SettingsEvent::NavigationIntent(intent)
                    }
                    SettingsNavigationIntent::NavigateSettingsPage {
                        module_id,
                        subpage_id,
                        ..
                    } => SettingsEvent::ModuleNavigated {
                        module_id,
                        subpage_id,
                    },
                })
            }
            KIND_NAV_BACK => {
                view_state.pop_subpage();
                Some(SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: view_state.current_subpage().map(str::to_owned),
                })
            }
            KIND_COMPOSITE_BUILTIN_DRILL_IN => {
                let builtin = BuiltinSettingsModule::ALL.get(payload as usize).copied()?;
                let subpage_id = crate::module::composite_builtin_subpage_id(builtin);
                view_state.push_subpage_with_focus(subpage_id.clone(), Some(action_key));
                view_state.highlighted_item_id = None;
                Some(SettingsEvent::ModuleNavigated {
                    module_id: view_state.active_module.clone(),
                    subpage_id: Some(subpage_id),
                })
            }
            KIND_THEME_PREF => {
                let pref = match payload {
                    0 => ThemePreference::System,
                    1 => ThemePreference::Light,
                    2 => ThemePreference::Dark,
                    3 => ThemePreference::HighContrast,
                    _ => return None,
                };
                Some(SettingsEvent::ThemeChanged(pref))
            }
            KIND_SURFACE_STYLE => {
                let style = match payload {
                    0 => SurfaceStyle::Acrylic,
                    1 => SurfaceStyle::Solid,
                    2 => SurfaceStyle::Translucent,
                    3 => SurfaceStyle::Flat,
                    _ => return None,
                };
                Some(SettingsEvent::SurfaceStyleChanged(style))
            }
            KIND_BACKDROP => {
                let backdrop = match payload {
                    0 => BackdropPreference::Mica,
                    1 => BackdropPreference::Tabbed,
                    2 => BackdropPreference::Acrylic,
                    3 => BackdropPreference::None,
                    _ => return None,
                };
                Some(SettingsEvent::BackdropChanged(backdrop))
            }
            KIND_ACCENT_SYSTEM => Some(SettingsEvent::AccentModeChanged(AccentMode::System)),
            KIND_ACCENT_BRAND => {
                let brand = *AccentBrand::ALL.get(payload as usize)?;
                Some(SettingsEvent::AccentModeChanged(AccentMode::Brand(brand)))
            }
            KIND_ACCENT_PALETTE => {
                let rgb = *WIN11_ACCENT_PALETTE.get(payload as usize)?;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)))
            }
            KIND_ACCENT_RECENT => {
                let rgb = *store
                    .builtin()
                    .appearance
                    .recent_accent_colors
                    .get(payload as usize)?;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)))
            }
            KIND_ACCENT_RECENT_CLEAR => Some(SettingsEvent::RecentAccentColorsCleared),
            KIND_BG_RECENT_PICTURE_REMOVE => Some(SettingsEvent::RecentPictureRemoved {
                index: payload as usize,
            }),
            KIND_BG_RECENT_PICTURE_CLEAR => Some(SettingsEvent::RecentPicturesCleared),
            KIND_SEARCH_CLEAR => {
                view_state.clear_search();
                None
            }
            KIND_SHORTCUT_IMPORT_OPEN => Some(SettingsEvent::ShortcutsImportModalOpened),
            KIND_ACCENT_HEX_APPLY => {
                let rgb = parse_hex_rgb(&view_state.hex_input)?;
                view_state.hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)))
            }
            KIND_TITLE_BAR_ACCENT => Some(SettingsEvent::ShowAccentOnTitleBarChanged(
                !store.builtin().appearance.title_bar_accent,
            )),
            KIND_BG_MODE => {
                let mode = match payload {
                    0 => BackgroundMode::None,
                    1 => BackgroundMode::Picture,
                    2 => BackgroundMode::SolidColor,
                    3 => BackgroundMode::Slideshow,
                    4 => BackgroundMode::LiveMotion,
                    5 => BackgroundMode::Video,
                    _ => return None,
                };
                let mut bg = store_background_settings(store);
                bg.mode = mode;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_LIVE_MOTION_SYNC_ACCENT => {
                let mut bg = store_background_settings(store);
                bg.live_motion.sync_accent_color = !bg.live_motion.sync_accent_color;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_LIVE_MOTION_ROTATE_3D => {
                let mut bg = store_background_settings(store);
                if bg.live_motion.effective_dimension() != unbound_theme::LiveMotionDimension::Dim3D
                {
                    return None;
                }
                bg.live_motion.rotate_3d = !bg.live_motion.rotate_3d;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_LIVE_MOTION_SLOW_UNFOCUSED => {
                let mut bg = store_background_settings(store);
                bg.live_motion.slow_when_unfocused = !bg.live_motion.slow_when_unfocused;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_BROWSE_PICTURE => Some(SettingsEvent::BrowsePictureRequested),
            KIND_BG_RECENT_PICTURE => {
                let mut bg = store_background_settings(store);
                let path = bg.recent_pictures.get(payload as usize)?.clone();
                bg.mode = BackgroundMode::Picture;
                bg.picture_path = Some(path.clone());
                bg.push_recent_picture(path);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_FIT => {
                let fit = match payload {
                    0 => BackgroundFit::Fill,
                    1 => BackgroundFit::Fit,
                    2 => BackgroundFit::Stretch,
                    3 => BackgroundFit::Tile,
                    4 => BackgroundFit::Center,
                    5 => BackgroundFit::Span,
                    _ => return None,
                };
                let mut bg = store_background_settings(store);
                bg.fit = fit;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_OPACITY_PRESET => {
                let opacity = *BG_OPACITY_PRESETS.get(payload as usize)?;
                let mut bg = store_background_settings(store);
                bg.opacity = opacity;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_BLUR_PRESET => {
                let blur = *BG_BLUR_PRESETS.get(payload as usize)?;
                let mut bg = store_background_settings(store);
                bg.blur_strength = blur;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SCRIM_PRESET => {
                let scrim = *BG_SCRIM_PRESETS.get(payload as usize)?;
                let mut bg = store_background_settings(store);
                bg.scrim_strength = scrim;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SOLID_PALETTE => {
                let rgb = *WIN11_SOLID_BACKGROUND_PALETTE.get(payload as usize)?;
                let mut bg = store_background_settings(store);
                bg.mode = BackgroundMode::SolidColor;
                bg.solid_color = rgb;
                view_state.bg_hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SOLID_HEX_APPLY => {
                let rgb = parse_hex_rgb(&view_state.bg_hex_input)?;
                let mut bg = store_background_settings(store);
                bg.mode = BackgroundMode::SolidColor;
                bg.solid_color = rgb;
                view_state.bg_hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SOLID_PICKER_TOGGLE => Some(SettingsEvent::BackgroundSolidPickerToggled),
            KIND_BG_LM_PICKER_TOGGLE => Some(SettingsEvent::BackgroundLiveMotionPickerToggled),
            KIND_BG_LM_PALETTE => {
                let rgb = *WIN11_SOLID_BACKGROUND_PALETTE.get(payload as usize)?;
                let mut bg = store_background_settings(store);
                bg.live_motion.sync_accent_color = false;
                bg.live_motion.custom_color_rgb = Some(rgb);
                view_state.bg_lm_hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_LM_HEX_APPLY => {
                let rgb = parse_hex_rgb(&view_state.bg_lm_hex_input)?;
                let mut bg = store_background_settings(store);
                bg.live_motion.sync_accent_color = false;
                bg.live_motion.custom_color_rgb = Some(rgb);
                view_state.bg_lm_hex_input = format_hex_rgb(rgb);
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_BROWSE_FOLDER => Some(SettingsEvent::BrowseSlideshowFolderRequested),
            KIND_BG_BROWSE_VIDEO => Some(SettingsEvent::BrowseVideoRequested),
            KIND_BG_SLIDESHOW_INTERVAL => {
                let (secs, _) = *SLIDESHOW_INTERVAL_PRESETS.get(payload as usize)?;
                let mut bg = store_background_settings(store);
                bg.slideshow_interval_secs = secs;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SLIDESHOW_SHUFFLE => {
                let mut bg = store_background_settings(store);
                bg.slideshow_shuffle = !bg.slideshow_shuffle;
                Some(SettingsEvent::BackgroundChanged(bg))
            }
            KIND_BG_SLIDESHOW_NEXT => Some(SettingsEvent::SlideshowNextRequested),
            KIND_UI_SCALE_STEP => {
                let current = store_clamped_ui_scale(store);
                let next = match payload {
                    0 => {
                        let stepped = step_ui_scale(current, -1);
                        if (stepped - current).abs() < 1e-4 {
                            (current - 0.25).clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
                        } else {
                            stepped
                        }
                    }
                    1 => {
                        let stepped = step_ui_scale(current, 1);
                        if (stepped - current).abs() < 1e-4 {
                            (current + 0.25).clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
                        } else {
                            stepped
                        }
                    }
                    _ => return None,
                };
                Some(SettingsEvent::UiScaleChanged(next))
            }
            KIND_UI_SCALE_PRESET => {
                let scale = *UI_SCALE_PRESETS.get(payload as usize)?;
                Some(SettingsEvent::UiScaleChanged(scale))
            }
            KIND_UI_FONT_PRESET => {
                let family = *UI_FONT_PRESETS.get(payload as usize)?;
                let mut font = store_font_settings(store);
                font.ui_font_family = family.map(str::to_owned);
                Some(SettingsEvent::FontChanged(font))
            }
            KIND_MONO_FONT_PRESET => {
                let family = *MONO_FONT_PRESETS.get(payload as usize)?;
                let mut font = store_font_settings(store);
                font.mono_font_family = family.map(str::to_owned);
                Some(SettingsEvent::FontChanged(font))
            }
            KIND_FONT_SCALE_PRESET => {
                let scale = *FONT_SCALE_PRESETS.get(payload as usize)?;
                let mut font = store_font_settings(store);
                font.font_scale = scale;
                Some(SettingsEvent::FontChanged(font))
            }
            KIND_LOW_LATENCY_INTERACTION => {
                let mut pacing = store_frame_pacing_config(store);
                pacing.low_latency_interaction = !pacing.low_latency_interaction;
                Some(SettingsEvent::FramePacingChanged(pacing))
            }
            KIND_LOCALE_SELECT => {
                let option = registry.locales().get(payload as usize)?;
                Some(SettingsEvent::LocaleChanged(option.tag.clone()))
            }
            KIND_ANIM_SPEED_PRESET => {
                let speed = *ANIMATION_SPEED_PRESETS.get(payload as usize)?;
                let mut motion = store_motion_settings(store);
                motion.animation_speed = speed;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_REDUCED_MOTION => {
                let mode = match payload {
                    0 => ReducedMotionMode::FollowSystem,
                    1 => ReducedMotionMode::AlwaysOn,
                    2 => ReducedMotionMode::AlwaysOff,
                    _ => return None,
                };
                let mut motion = store_motion_settings(store);
                motion.reduced_motion = mode;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_ANIMATIONS_MASTER => {
                let mut motion = store_motion_settings(store);
                motion.enabled = !motion.enabled;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_MOTION_CATEGORY_TOGGLE => {
                let category = unbound_anim::MotionCategory::ALL
                    .get(payload as usize)
                    .copied()?;
                let mut motion = store_motion_settings(store);
                let cat = motion.categories.get_mut(category);
                cat.enabled = !cat.enabled;
                Some(SettingsEvent::MotionChanged(motion))
            }
            KIND_UPDATE_CHECK => Some(SettingsEvent::UpdateCheckRequested),
            KIND_UPDATE_DOWNLOAD => Some(SettingsEvent::UpdateDownloadRequested),
            KIND_UPDATE_PAUSE => Some(SettingsEvent::UpdatePauseRequested),
            KIND_UPDATE_RESUME => Some(SettingsEvent::UpdateResumeRequested),
            KIND_UPDATE_CANCEL => Some(SettingsEvent::UpdateCancelRequested),
            KIND_UPDATE_RESTART => Some(SettingsEvent::UpdateRestartNowRequested),
            KIND_UPDATE_COPY_LINK => {
                resolve_download_link_slot(&view_state.updates_runtime.download_links, payload)
                    .map(SettingsEvent::UpdateCopyDownloadLinkRequested)
            }
            KIND_UPDATE_OPEN_LINK => {
                resolve_download_link_slot(&view_state.updates_runtime.download_links, payload)
                    .map(SettingsEvent::UpdateOpenDownloadLinkRequested)
            }
            KIND_UPDATE_INSTALL_LOCAL_PACKAGE => {
                let (path, expected_sha256) = resolve_local_package_inputs(store, view_state);
                if path.is_empty() {
                    None
                } else {
                    Some(SettingsEvent::UpdateInstallLocalPackageRequested {
                        path,
                        expected_sha256,
                    })
                }
            }
            KIND_UPDATE_AUTO_CHECK => Some(SettingsEvent::UpdateSettingsChanged {
                channel: view_state.updates_runtime.channel.clone(),
                auto_check: !view_state.updates_runtime.auto_check,
                auto_download: view_state.updates_runtime.auto_download,
                apply_on_exit: view_state.updates_runtime.apply_on_exit,
            }),
            KIND_UPDATE_AUTO_DOWNLOAD => {
                let is_read_only = view_state.updates_runtime.install_capability
                    == UpdateInstallCapability::ManagedReadOnly
                    || matches!(
                        view_state.updates_runtime.phase,
                        UpdatePhaseState::ExternallyManaged { .. }
                    );
                if is_read_only {
                    None
                } else {
                    Some(SettingsEvent::UpdateSettingsChanged {
                        channel: view_state.updates_runtime.channel.clone(),
                        auto_check: view_state.updates_runtime.auto_check,
                        auto_download: !view_state.updates_runtime.auto_download,
                        apply_on_exit: view_state.updates_runtime.apply_on_exit,
                    })
                }
            }
            KIND_UPDATE_APPLY_ON_EXIT => {
                let is_read_only = view_state.updates_runtime.install_capability
                    == UpdateInstallCapability::ManagedReadOnly
                    || matches!(
                        view_state.updates_runtime.phase,
                        UpdatePhaseState::ExternallyManaged { .. }
                    );
                if is_read_only {
                    None
                } else {
                    Some(SettingsEvent::UpdateSettingsChanged {
                        channel: view_state.updates_runtime.channel.clone(),
                        auto_check: view_state.updates_runtime.auto_check,
                        auto_download: view_state.updates_runtime.auto_download,
                        apply_on_exit: !view_state.updates_runtime.apply_on_exit,
                    })
                }
            }
            KIND_UPDATE_OPEN_NETWORK => {
                let target = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
                view_state.navigate_to(target.clone(), None);
                Some(SettingsEvent::ModuleNavigated {
                    module_id: target,
                    subpage_id: None,
                })
            }
            KIND_NETWORK_SAVE => {
                let errs = view_state.network_draft.validate_mirror_rules_for_save();
                if let Some((idx, err)) = errs.first() {
                    let rule_name = view_state
                        .network_draft
                        .mirror_rules
                        .get(*idx)
                        .map_or("Rule", |r| r.name.as_str());
                    let strings = crate::i18n::SettingsStrings::for_locale(locale);
                    view_state.network_save_error =
                        Some(format!("{rule_name}: {}", err.localized_message(&strings)));
                    if let Some(rule) = view_state.network_draft.mirror_rules.get(*idx) {
                        view_state
                            .expanded_sections
                            .insert(mirror_rule_section_key(&rule.id, *idx));
                        view_state.pending_mirror_focus_key =
                            Some(settings_mirror_rule_target_input_key(&rule.id));
                    }
                    None
                } else {
                    view_state.network_save_error = None;
                    Some(SettingsEvent::NetworkSaveRequested)
                }
            }
            KIND_NETWORK_DISCARD => {
                view_state.network_save_error = None;
                view_state.clear_deleted_mirror_rules();
                view_state.mirror_hosts_inputs.clear();
                Some(SettingsEvent::NetworkDiscardDraftRequested)
            }
            KIND_NETWORK_IMPORT => Some(SettingsEvent::NetworkImportProfileRequested),
            KIND_NETWORK_EXPORT => Some(SettingsEvent::NetworkExportProfileRequested),
            KIND_NETWORK_DETECT_PROXY => Some(SettingsEvent::NetworkDetectSystemProxyRequested),
            KIND_NETWORK_TEST_CONN => Some(SettingsEvent::NetworkTestConnectivityRequested),
            KIND_NETWORK_PROBE_ALL => Some(SettingsEvent::NetworkProbeMirrorsRequested),
            KIND_NETWORK_SORT_LATENCY => Some(SettingsEvent::MirrorRulesSortedByLatency),
            KIND_NETWORK_RESTORE_BUILTIN_MIRRORS => {
                view_state.network_save_error = None;
                view_state.mirror_hosts_inputs.clear();
                Some(SettingsEvent::NetworkRestoreBuiltinMirrorsRequested)
            }
            KIND_NETWORK_ADD_SKELETON => {
                let mut draft = view_state.network_draft.clone();
                let inserted_idx = draft.mirror_rules.len();
                let strings = crate::i18n::SettingsStrings::for_locale(locale);
                draft.add_common_source_skeleton(
                    format!(
                        "{} #{}",
                        strings.network_mirror_rule_default_prefix,
                        draft.mirror_rules.len() + 1
                    ),
                    vec![
                        "github.com".to_owned(),
                        "objects.githubusercontent.com".to_owned(),
                    ],
                );
                draft.is_dirty = true;
                if let Some(added) = draft.mirror_rules.get(inserted_idx) {
                    view_state
                        .expanded_sections
                        .insert("network.mirrors".to_owned());
                    view_state
                        .expanded_sections
                        .insert(mirror_rule_section_key(&added.id, inserted_idx));
                    view_state.pending_mirror_focus_key =
                        Some(settings_mirror_rule_target_input_key(&added.id));
                }
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_NETWORK_APPLY_PROXY_TEXT => {
                let mut draft = view_state.network_draft.clone();
                let raw_host = view_state.proxy_host_input.trim();
                if let Some((h, p_str)) = raw_host.rsplit_once(':') {
                    if let Ok(parsed_port) = p_str.parse::<u16>() {
                        draft.proxy.host = h.trim().to_owned();
                        draft.proxy.port = parsed_port;
                        view_state.proxy_host_input = draft.proxy.host.clone();
                        view_state.proxy_port_input = parsed_port.to_string();
                    } else {
                        draft.proxy.host = raw_host.to_owned();
                    }
                } else {
                    draft.proxy.host = raw_host.to_owned();
                }
                if let Ok(parsed_port) = view_state.proxy_port_input.trim().parse::<u16>() {
                    draft.proxy.port = parsed_port;
                }
                let bypass_entries: Vec<String> = view_state
                    .proxy_bypass_input
                    .split([',', ';'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if !bypass_entries.is_empty() {
                    draft.proxy.bypass_list = bypass_entries;
                }
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_ENABLED => {
                let idx = payload as usize;
                let mut draft = view_state.network_draft.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.enabled = !rule.enabled;
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_MODE => {
                let idx = payload as usize;
                let mut draft = view_state.network_draft.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.mode = match rule.mode {
                    MirrorRewriteMode::PrefixWrap => MirrorRewriteMode::HostReplace,
                    MirrorRewriteMode::HostReplace => MirrorRewriteMode::PathTemplate,
                    MirrorRewriteMode::PathTemplate => MirrorRewriteMode::PrefixWrap,
                };
                draft.is_dirty = true;
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_BYPASS => {
                let idx = payload as usize;
                let mut draft = view_state.network_draft.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.bypass_proxy = !rule.bypass_proxy;
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_FALLBACK => {
                let idx = payload as usize;
                let mut draft = view_state.network_draft.clone();
                let rule = draft.mirror_rules.get_mut(idx)?;
                rule.fallback_to_origin = !rule.fallback_to_origin;
                draft.is_dirty = true;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_PROBE_ONE => {
                let rule = view_state
                    .network_draft
                    .mirror_rules
                    .get(payload as usize)?;
                Some(SettingsEvent::NetworkProbeSingleMirrorRequested(
                    rule.id.clone(),
                ))
            }
            KIND_MIRROR_REMOVE => {
                let idx = payload as usize;
                if idx >= view_state.network_draft.mirror_rules.len() {
                    return None;
                }
                let mut draft = view_state.network_draft.clone();
                let removed = draft.mirror_rules.remove(idx);
                draft.renumber_mirror_priorities();
                draft.is_dirty = true;
                view_state.push_deleted_mirror_rule(idx, removed);
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_UNDO_REMOVE => {
                let (idx, restored) = view_state.pop_deleted_mirror_rule()?;
                let mut draft = view_state.network_draft.clone();
                let insert_at = idx.min(draft.mirror_rules.len());
                let restored_id = restored.id.clone();
                draft.mirror_rules.insert(insert_at, restored);
                draft.renumber_mirror_priorities();
                draft.is_dirty = true;
                view_state.mirror_hosts_inputs.remove(&restored_id);
                view_state
                    .expanded_sections
                    .insert("network.mirrors".to_owned());
                view_state
                    .expanded_sections
                    .insert(mirror_rule_section_key(&restored_id, insert_at));
                view_state.network_save_error = None;
                Some(SettingsEvent::NetworkSettingsDraftChanged(draft))
            }
            KIND_MIRROR_TOGGLE_EXPANDED => {
                let idx = payload as usize;
                let rule = view_state.network_draft.mirror_rules.get(idx)?;
                let section_key = mirror_rule_section_key(&rule.id, idx);
                view_state.toggle_section(section_key);
                None
            }
            KIND_MIRROR_TOGGLE_EXPANDED_ID => {
                let (idx, rule) = view_state
                    .network_draft
                    .mirror_rules
                    .iter()
                    .enumerate()
                    .find(|(_, r)| (mirror_rule_key_hash(&r.id) & 0xFFFF_FFFF) as u32 == payload)?;
                let section_key = mirror_rule_section_key(&rule.id, idx);
                view_state.toggle_section(section_key);
                None
            }
            KIND_PROMPT_DECISION_CLEAR_ONE => {
                let prompt_reg = registry.prompt_decisions();
                let entries =
                    store_prompt_decision_store(store, &view_state.session_prompt_decisions)
                        .generic_list_entries(prompt_reg);
                let rec = entries.get(payload as usize)?;
                Some(SettingsEvent::PromptDecisionForgotten(
                    rec.prompt_id.clone(),
                ))
            }
            KIND_PROMPT_DECISION_CLEAR_ALL => {
                let prompt_reg = registry.prompt_decisions();
                let prompt_ids: Vec<String> =
                    store_prompt_decision_store(store, &view_state.session_prompt_decisions)
                        .generic_list_entries(prompt_reg)
                        .into_iter()
                        .map(|rec| rec.prompt_id)
                        .collect();
                if prompt_ids.is_empty() {
                    None
                } else {
                    Some(SettingsEvent::PromptDecisionsCleared { prompt_ids })
                }
            }
            KIND_DEVTOOLS_OPEN => {
                if store_devtools_policy(store) == DevToolsPolicy::Disabled {
                    None
                } else {
                    Some(SettingsEvent::DevToolsOpenRequested)
                }
            }
            KIND_INSTALL_ARTIFACT_REFRESH => {
                if !view_state.install_artifacts.is_available()
                    || view_state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                Some(SettingsEvent::InstallArtifactRefresh)
            }
            KIND_INSTALL_ARTIFACT_TOGGLE => {
                if !view_state.install_artifacts.is_available()
                    || view_state.install_artifacts.is_read_only()
                    || view_state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                let artifact = view_state
                    .install_artifacts
                    .artifacts
                    .get(payload as usize)?;
                if !artifact.is_toggleable()
                    || view_state.install_artifacts.is_artifact_busy(&artifact.id)
                {
                    return None;
                }
                let next_enabled = !view_state
                    .install_artifacts
                    .effective_toggle_checked(artifact);
                Some(SettingsEvent::InstallArtifactSetEnabled {
                    id: artifact.id.clone(),
                    enabled: next_enabled,
                })
            }
            KIND_INSTALL_ARTIFACT_REPAIR => {
                if !view_state.install_artifacts.is_available()
                    || view_state.install_artifacts.is_read_only()
                    || view_state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                let artifact = view_state
                    .install_artifacts
                    .artifacts
                    .get(payload as usize)?;
                if !artifact.can_repair()
                    || view_state.install_artifacts.is_artifact_busy(&artifact.id)
                {
                    return None;
                }
                Some(SettingsEvent::InstallArtifactRepair {
                    id: artifact.id.clone(),
                })
            }
            KIND_INSTALL_ARTIFACT_APPLY_BATCH => {
                if !view_state.install_artifacts.is_available()
                    || view_state.install_artifacts.is_read_only()
                    || view_state.install_artifacts.phase.is_busy()
                {
                    return None;
                }
                let operations = view_state.install_artifacts.pending_operations_vec();
                if operations.is_empty() {
                    return None;
                }
                Some(SettingsEvent::InstallArtifactApplyBatch { operations })
            }
            KIND_INSTALL_ARTIFACT_DISCARD_PENDING => view_state
                .install_artifacts
                .has_pending_changes()
                .then_some(SettingsEvent::InstallArtifactDiscardPending),
            KIND_RESET_MODULE => {
                let module = *BuiltinSettingsModule::ALL.get(payload as usize)?;
                Some(SettingsEvent::ResetRequested(Some(module)))
            }
            KIND_RESET_ALL => Some(SettingsEvent::ResetRequested(None)),
            KIND_PAGE_FOOTER_ACTION => match payload {
                2 | 7 => Some(SettingsEvent::ExportSettingsRequested),
                3 | 6 => Some(SettingsEvent::ImportSettingsRequested),
                4 => Some(SettingsEvent::ResetDomainRequested(
                    view_state.active_module.id_str().to_owned(),
                )),
                5 | 8 => Some(SettingsEvent::ResetAllRequested),
                _ => None,
            },
            KIND_SOFT_RESTART => match payload {
                1 => Some(SettingsEvent::SoftRestartRequested),
                2 => Some(SettingsEvent::SoftRestartDeferred),
                3 => Some(SettingsEvent::SoftRestartRevertRequested),
                4 => Some(SettingsEvent::SoftRestartApplied),
                5 => Some(SettingsEvent::SoftRestartDetailsToggled),
                _ => None,
            },
            KIND_DECLARATIVE_TOGGLE => {
                let def = store
                    .schema()
                    .iter()
                    .find(|d| declarative_setting_hash(&d.id) == payload)?;
                let current = store
                    .get_value(&def.id)
                    .unwrap_or_else(|| def.default_value.clone())
                    .as_bool()
                    .unwrap_or(false);
                Some(SettingsEvent::DeclarativeValueChanged {
                    key: def.id.clone(),
                    value: Value::Bool(!current),
                })
            }
            KIND_DECLARATIVE_RESET_ITEM => {
                let def = store
                    .schema()
                    .iter()
                    .find(|d| declarative_setting_hash(&d.id) == payload)?;
                Some(SettingsEvent::DeclarativeItemResetRequested(def.id.clone()))
            }
            KIND_DECLARATIVE_NUMBER_DEC | KIND_DECLARATIVE_NUMBER_INC => {
                let def = store
                    .schema()
                    .iter()
                    .find(|d| declarative_setting_hash(&d.id) == payload)?;
                let ControlSpec::NumberInput { min, max, step, .. } = &def.control_spec else {
                    return None;
                };
                let (lo, hi) = safe_bounds_f64(*min, *max);
                let step_val = if step.is_finite() && *step > 0.0 {
                    *step
                } else {
                    1.0
                };
                let current = store
                    .get_value(&def.id)
                    .unwrap_or_else(|| def.default_value.clone());
                let raw = current
                    .as_f64()
                    .or_else(|| current.as_i64().map(|v| v as f64))
                    .or_else(|| current.as_u64().map(|v| v as f64))
                    .unwrap_or(lo);
                let next = if kind == KIND_DECLARATIVE_NUMBER_DEC {
                    safe_clamp_f64(raw - step_val, lo, hi)
                } else {
                    safe_clamp_f64(raw + step_val, lo, hi)
                };
                Some(SettingsEvent::DeclarativeValueChanged {
                    key: def.id.clone(),
                    value: number_to_json_value(next, def.value_type),
                })
            }
            KIND_DECLARATIVE_EXPANDER => {
                let section = store.schema().iter().find_map(|def| match &def.surface {
                    SettingSurface::SettingsPage {
                        section_id: Some(sec),
                        ..
                    } if declarative_setting_hash(sec) == payload => Some(sec.clone()),
                    _ => None,
                })?;
                view_state.toggle_section(section);
                None
            }
            KIND_DECLARATIVE_ACTION => {
                let def = store
                    .schema()
                    .iter()
                    .find(|d| declarative_setting_hash(&d.id) == payload)?;
                Some(SettingsEvent::DeclarativeActionTriggered {
                    key: def.id.clone(),
                })
            }
            _ => None,
        }
    }
}

/// 后台一次性非阻塞探测系统桌面壁纸路径（避免在 UI 线程同步拉起 `osascript`/`gsettings`）。
///
/// 返回 `None` 表示后台探测仍在进行中；返回 `Some(None)` 表示未检测到可用壁纸；
/// 返回 `Some(Some(path))` 表示已成功解析到只读路径字符串。
fn poll_desktop_wallpaper_probe() -> Option<Option<String>> {
    use std::sync::{Mutex, OnceLock, mpsc};

    enum ProbeState {
        Pending(mpsc::Receiver<Option<String>>),
        Done(Option<String>),
    }

    static PROBE: OnceLock<Mutex<ProbeState>> = OnceLock::new();
    let mutex = PROBE.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("unbound-wallpaper-probe".to_owned())
            .spawn(move || {
                let resolved = unbound_platform::resolve_desktop_wallpaper_path()
                    .map(|p| p.to_string_lossy().into_owned());
                let _ = tx.send(resolved);
            });
        Mutex::new(ProbeState::Pending(rx))
    });

    let mut guard = mutex.lock().ok()?;
    match &*guard {
        ProbeState::Done(path) => Some(path.clone()),
        ProbeState::Pending(rx) => match rx.try_recv() {
            Ok(path) => {
                *guard = ProbeState::Done(path.clone());
                Some(path)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                *guard = ProbeState::Done(None);
                Some(None)
            }
        },
    }
}
