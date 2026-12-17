//! 声明式 Schema 表单自动渲染器、`store.revision()` 双向同步与 `SoftRestart` 三态提交栏。
//!
//! 基于 [`unbound_settings_core::SettingDefinition`] 与 [`ControlSpec`] 自动渲染标准 Win11 Fluent 2
//! 控件（`ToggleSwitch`、`Select`、`Slider`、`NumberInput`、`TextInput`/`SecretInput`、`ColorPicker`、
//! `PathPicker`、`KeybindingRecorder` 与 `Custom` 钩子），严格遵守 `win11-settings-design` 几何与双主题
//! 令牌规范、非默认指示与单项重置交互、以及 ADR-0062 零磁盘 I/O 红线。

use std::collections::BTreeMap;

use serde_json::Value;
use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_app::{AppContext, ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{
    ControlSpec, PendingSoftRestartChange, SettingDefinition, SettingSurface, SettingValueType,
    SettingsStore, default_builtin_schema, json_values_equivalent,
};
use unbound_text::TextStyle;
use unbound_theme::{CornerRole, Token, typography};
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, PathPickerDesc, PathPickerMode,
    SelectDesc, SliderDesc, SwitchDesc, TextInputDesc,
};

use crate::event::{SettingsEvent, SettingsViewState, SoftRestartBannerState};
use crate::i18n::SettingsStrings;
use crate::search::locale_to_bcp47;

use super::keys::*;
use super::overlays::HexColorSwatchWidget;
use super::{SettingsRenderHooks, SettingsViewConfig};

/// 仅当 `store.revision()` 相对上次已同步版本号发生变化时，将 `SettingsStore` 中的声明式设置值
/// 增量同步到 `AppContext` 的对应控件状态（版本号未变时零操作，彻底消除每帧投影与防反弹胶水）。
///
/// 返回 `true` 表示本次确实执行了同步；返回 `false` 表示版本号一致已跳过。
pub fn sync_declarative_controls_from_store(
    ctx: &AppContext,
    store: &SettingsStore,
    view_state: &mut SettingsViewState,
) -> bool {
    let current_rev = store.revision();
    if view_state.last_synced_store_revision == Some(current_rev) {
        return false;
    }

    for def in store.schema().iter() {
        let val = store
            .get_value(&def.id)
            .unwrap_or_else(|| def.default_value.clone());
        sync_single_control_to_ctx(ctx, def, &val);
    }

    view_state.last_synced_store_revision = Some(current_rev);
    true
}

/// 将单条声明式设置项的值写入 `AppContext` 对应控件状态。
fn sync_single_control_to_ctx(ctx: &AppContext, def: &SettingDefinition, value: &Value) {
    match &def.control_spec {
        ControlSpec::Toggle => {
            let on = value.as_bool().unwrap_or(false);
            ctx.set_switch_value(declarative_toggle_key(&def.id), on);
        }
        ControlSpec::Select { options } => {
            let current_str = value.as_str().unwrap_or("");
            let selected = options.iter().position(|opt| opt.value == current_str);
            ctx.set_select_index(declarative_control_key(&def.id), selected);
        }
        ControlSpec::Slider { min, max, .. } => {
            let (lo, hi) = safe_bounds_f64(*min, *max);
            let raw = safe_clamp_f64(value_as_f64(value).unwrap_or(lo), lo, hi);
            ctx.set_slider_value(declarative_control_key(&def.id), raw as f32);
        }
        ControlSpec::NumberInput { min, max, .. } => {
            let (lo, hi) = safe_bounds_f64(*min, *max);
            let raw = safe_clamp_f64(value_as_f64(value).unwrap_or(lo), lo, hi);
            let text = format_number_for_type(raw, def.value_type);
            ctx.set_text_input_value(declarative_control_key(&def.id), text);
        }
        ControlSpec::TextInput { .. } | ControlSpec::SecretInput { .. } => {
            let text = value.as_str().unwrap_or("").to_owned();
            ctx.set_text_input_value(declarative_control_key(&def.id), text);
        }
        ControlSpec::ColorPicker => {
            let text = value_to_hex_string(value);
            ctx.set_text_input_value(declarative_control_key(&def.id), text);
        }
        ControlSpec::PathPicker { .. } => {
            let path = value.as_str().unwrap_or("").to_owned();
            ctx.set_path_picker_value(declarative_control_key(&def.id), path);
        }
        ControlSpec::KeybindingRecorder | ControlSpec::Custom { .. } => {}
    }
}

/// 读取用户在声明式交互控件（`Slider`、`NumberInput`、`TextInput`、`SecretInput`、`ColorPicker`、
/// `PathPicker`）上的最新编辑值并直接写回 [`SettingsStore`]（经 Schema 校验钳制、自动递增 `revision`
/// 与置 `dirty`），同时返回对应 [`SettingsEvent::DeclarativeValueChanged`] 列表。
pub fn sync_declarative_inputs_to_store(
    ctx: &AppContext,
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
) -> Vec<SettingsEvent> {
    let definitions: Vec<SettingDefinition> = store.schema().iter().cloned().collect();
    let mut emitted = Vec::new();

    for def in &definitions {
        let ctrl_key = declarative_control_key(&def.id);
        let current = store
            .get_value(&def.id)
            .unwrap_or_else(|| def.default_value.clone());

        let candidate: Option<Value> = match &def.control_spec {
            ControlSpec::Slider { min, max, step, .. } => {
                ctx.slider_value(ctrl_key).map(|raw_f32| {
                    let snapped = snap_value_f64(f64::from(raw_f32), *min, *max, *step);
                    number_to_json_value(snapped, def.value_type)
                })
            }
            ControlSpec::NumberInput { min, max, .. } => {
                ctx.text_input_value(ctrl_key).and_then(|raw| {
                    let parsed = raw.trim().parse::<f64>().ok()?;
                    if !parsed.is_finite() {
                        return None;
                    }
                    let clamped = safe_clamp_f64(parsed, *min, *max);
                    Some(number_to_json_value(clamped, def.value_type))
                })
            }
            ControlSpec::TextInput { .. } | ControlSpec::SecretInput { .. } => {
                ctx.text_input_value(ctrl_key).map(Value::String)
            }
            ControlSpec::ColorPicker => ctx.text_input_value(ctrl_key).and_then(|raw| {
                let rgb = parse_hex_rgb(&raw)?;
                Some(match def.value_type {
                    SettingValueType::Int => Value::from(i64::from(rgb)),
                    _ => Value::String(format_hex_rgb(rgb)),
                })
            }),
            ControlSpec::PathPicker { .. } => ctx.path_picker_value(ctrl_key).map(Value::String),
            ControlSpec::Toggle
            | ControlSpec::Select { .. }
            | ControlSpec::KeybindingRecorder
            | ControlSpec::Custom { .. } => None,
        };

        if let Some(next_val) = candidate
            && !json_values_equivalent(&current, &next_val)
            && let Ok(patch) = store.set_value(&def.id, next_val)
            && !patch.is_empty()
        {
            if patch.requires_soft_restart {
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_applied = false;
            }
            if let Some(committed) = store.get_value(&def.id) {
                emitted.push(SettingsEvent::DeclarativeValueChanged {
                    key: def.id.clone(),
                    value: committed,
                });
            }
        }
    }

    if !emitted.is_empty() {
        view_state.last_synced_store_revision = Some(store.revision());
    }
    emitted
}

/// 自动收集并渲染指定模块（与可选子页）下的声明式 [`SettingDefinition`] 表单。
///
/// - 当 `only_host_extensions == true` 时，跳过 `default_builtin_schema()` 已包含的内置项，
///   仅渲染宿主额外注册到该内置模块的声明式设置项，避免与手写内置页重复；
/// - 当 `only_host_extensions == false`（自定义模块）时，渲染该模块下全部 `SettingsPage` 声明式设置项。
#[expect(clippy::too_many_arguments)]
pub fn render_declarative_module_definitions(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    module_id: &str,
    subpage_id: Option<&str>,
    only_host_extensions: bool,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    hooks: &mut dyn SettingsRenderHooks,
) -> usize {
    let builtin_defaults = only_host_extensions.then(default_builtin_schema);
    let defs: Vec<&SettingDefinition> = store
        .schema()
        .iter()
        .filter(|def| {
            if let Some(ref builtin_reg) = builtin_defaults
                && builtin_reg.contains(&def.id)
            {
                return false;
            }
            matches!(
                &def.surface,
                SettingSurface::SettingsPage {
                    module_id: target_mod,
                    subpage_id: target_sub,
                    ..
                } if target_mod == module_id && target_sub.as_deref() == subpage_id
            )
        })
        .collect();

    if defs.is_empty() {
        return 0;
    }

    render_declarative_definitions(page, root_key, &defs, config, store, view_state, hooks);
    defs.len()
}

/// 将一组声明式 [`SettingDefinition`] 按 `section_id` 自动分组并渲染为标准 Win11 设置卡片与折叠展开卡。
///
/// - 无 `section_id` 的顶层项直接渲染在 `settings_card_group`（`3px` 卡距）；
/// - 含 `section_id` 的同组项自动收敛进单一外框 `settings_expander`（`68px` 头卡 + `1px` 硬边线 + `50px` 子行），
///   展开态由 [`SettingsViewState::is_section_expanded`] 驱动，支持搜索命中自动展开父折叠卡。
pub fn render_declarative_definitions(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    definitions: &[&SettingDefinition],
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mut ungrouped: Vec<&SettingDefinition> = Vec::new();
    let mut grouped: BTreeMap<String, Vec<&SettingDefinition>> = BTreeMap::new();

    for &def in definitions {
        match &def.surface {
            SettingSurface::SettingsPage {
                section_id: Some(sec),
                ..
            } if !sec.trim().is_empty() => {
                grouped.entry(sec.clone()).or_default().push(def);
            }
            _ => ungrouped.push(def),
        }
    }

    if !ungrouped.is_empty() {
        let group_key = mix_key(root_key, 0xDEC1_0001);
        page.card_group(group_key, |group| {
            for def in &ungrouped {
                render_declarative_card_in_group(group, def, config, store, view_state, hooks);
            }
        });
    }

    let strings = config.resolved_strings();
    for (section_id, items) in &grouped {
        let exp_key = declarative_expander_key(section_id);
        let expanded = view_state.is_section_expanded(section_id);
        let section_title = format_section_title(section_id);
        let subtitle = strings.format_declarative_settings_count(items.len());
        page.custom_block(mix_key(exp_key, 0x0500), |col| {
            col.unscoped(|ui| {
                ui.settings_expander(
                    exp_key,
                    Some(FluentIcon::Settings),
                    section_title,
                    subtitle,
                    expanded,
                    |card| {
                        for def in items {
                            let bcp47 = locale_to_bcp47(config.locale);
                            let title = def.title.resolve_tag(bcp47).to_owned();
                            let desc = def.description.resolve_tag(bcp47).to_owned();
                            let highlighted =
                                view_state.highlighted_item_id.as_deref() == Some(def.id.as_str());
                            let row_key = declarative_item_card_key(&def.id);
                            card.row_highlighted(row_key, title, desc, highlighted, |right, _| {
                                render_declarative_control_with_indicators(
                                    right, def, config, store, hooks,
                                );
                            });
                        }
                    },
                );
            });
        });
    }
}

/// 在 [`SettingsCardGroup`] 中渲染单条声明式设置卡片（带高亮定位、非默认指示与单项重置按钮）。
fn render_declarative_card_in_group(
    group: &mut unbound_app::settings::SettingsCardGroup<'_, '_>,
    def: &SettingDefinition,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let bcp47 = locale_to_bcp47(config.locale);
    let title = def.title.resolve_tag(bcp47).to_owned();
    let desc = def.description.resolve_tag(bcp47).to_owned();
    let highlighted = view_state.highlighted_item_id.as_deref() == Some(def.id.as_str());
    let card_key = declarative_item_card_key(&def.id);
    let icon = icon_for_control_spec(&def.control_spec);

    group.card_highlighted(
        card_key,
        SettingsIconSlot::fluent(icon),
        title,
        desc,
        highlighted,
        |right, _| {
            render_declarative_control_with_indicators(right, def, config, store, hooks);
        },
    );
}

/// 渲染声明式设置行右侧区域：非默认圆点指示 + 单项重置按钮 + 标准 Fluent 2 主控件。
fn render_declarative_control_with_indicators(
    right: &mut ViewBuilder<'_>,
    def: &SettingDefinition,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let is_modified = store.is_modified_from_default(&def.id);
    let show_item_reset = is_modified && def.reset_scope.allows_item_reset();
    let wrap_key = mix_key(declarative_item_card_key(&def.id), 0xC017_0001);

    row_end(right, wrap_key, 8.0, |row| {
        if is_modified {
            // 克制的非默认状态指示圆点（6×6px，消费 Token::ACCENT，语义 Pill 全圆）。
            let mut dot = RawNodeDesc::container()
                .width(Dim::px(6.0))
                .height(Dim::px(6.0))
                .radius(CornerRole::Pill.base_radius())
                .fill_token(u32::from(Token::ACCENT.raw()));
            dot.flex_shrink = 0.0;
            row.unscoped(|ui| {
                ui.container(declarative_modified_dot_key(&def.id), dot, |_| {});
            });
        }

        if show_item_reset {
            let strings = config.resolved_strings();
            let reset_key = declarative_item_reset_key(&def.id);
            row.unscoped(|ui| {
                ui.button_action(
                    reset_key,
                    ButtonDesc::icon_btn("")
                        .with_shell_icon(FluentIcon::Refresh)
                        .with_accessible_name(strings.declarative_reset_to_default)
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm),
                    SettingsEvent::DeclarativeItemResetRequested(def.id.clone()),
                );
            });
        }

        render_declarative_primary_control(row, def, config, store, hooks);
    });
}

/// 按 [`ControlSpec`] 自动渲染标准 Fluent 2 交互控件。
fn render_declarative_primary_control(
    row: &mut ViewBuilder<'_>,
    def: &SettingDefinition,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let bcp47 = locale_to_bcp47(config.locale);
    let title = def.title.resolve_tag(bcp47);
    let current = store
        .get_value(&def.id)
        .unwrap_or_else(|| def.default_value.clone());
    let ctrl_key = declarative_control_key(&def.id);

    match &def.control_spec {
        ControlSpec::Toggle => {
            let on = current.as_bool().unwrap_or(false);
            let toggle_key = declarative_toggle_key(&def.id);
            let next_val = Value::Bool(!on);
            row.unscoped(|ui| {
                ui.bind_action(
                    toggle_key,
                    SettingsEvent::DeclarativeValueChanged {
                        key: def.id.clone(),
                        value: next_val,
                    },
                );
                ui.switch(
                    toggle_key,
                    SwitchDesc::new(Rect::ZERO, "")
                        .with_accessible_name(title)
                        .with_on(on),
                );
            });
        }
        ControlSpec::Select { options } => {
            let labels: Vec<String> = options
                .iter()
                .map(|opt| opt.label.resolve_tag(bcp47).to_owned())
                .collect();
            let current_str = current.as_str().unwrap_or("");
            let selected = options
                .iter()
                .position(|opt| opt.value == current_str)
                .unwrap_or(0);
            let mut desc = SelectDesc::new(Rect::ZERO, labels);
            desc.initial_selection = Some(selected);
            let id_owned = def.id.clone();
            let opt_values: Vec<String> = options.iter().map(|opt| opt.value.clone()).collect();
            row.unscoped(|ui| {
                ui.select_action(ctrl_key, desc, move |idx| {
                    let chosen = opt_values.get(idx).cloned().unwrap_or_default();
                    SettingsEvent::DeclarativeValueChanged {
                        key: id_owned.clone(),
                        value: Value::String(chosen),
                    }
                });
            });
        }
        ControlSpec::Slider {
            min,
            max,
            step,
            unit,
        } => {
            let (lo, hi) = safe_bounds_f64(*min, *max);
            let raw = safe_clamp_f64(value_as_f64(&current).unwrap_or(lo), lo, hi);
            let safe_step = if step.is_finite() && *step > 0.0 {
                *step
            } else {
                1.0
            };
            let formatted = format_value_with_unit(raw, def.value_type, unit.as_deref());
            let slider_desc = SliderDesc::new(Rect::ZERO, title, raw as f32, lo as f32, hi as f32)
                .with_step(safe_step.max(f64::EPSILON) as f32);
            let mut slider_box = RawNodeDesc::container().row().width(Dim::px(160.0));
            slider_box.flex_shrink = 0.0;
            row.text_muted(
                mix_key(ctrl_key, 0x511d_0001),
                formatted,
                typography::font_size::CAPTION,
            );
            row.container(mix_key(ctrl_key, 0x511d_0002), slider_box, |box_ui| {
                box_ui.unscoped(|ui| {
                    ui.slider(ctrl_key, slider_desc);
                });
            });
        }
        ControlSpec::NumberInput {
            min,
            max,
            step,
            unit,
        } => {
            let (lo, hi) = safe_bounds_f64(*min, *max);
            let raw = safe_clamp_f64(value_as_f64(&current).unwrap_or(lo), lo, hi);
            let step_val = if step.is_finite() && *step > 0.0 {
                *step
            } else {
                1.0
            };
            let dec_next = safe_clamp_f64(raw - step_val, lo, hi);
            let inc_next = safe_clamp_f64(raw + step_val, lo, hi);
            let dec_key = declarative_number_dec_key(&def.id);
            let inc_key = declarative_number_inc_key(&def.id);

            row.unscoped(|ui| {
                ui.button_action(
                    dec_key,
                    ButtonDesc::label("-")
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::DeclarativeValueChanged {
                        key: def.id.clone(),
                        value: number_to_json_value(dec_next, def.value_type),
                    },
                );
            });
            let mut input_box = RawNodeDesc::container().row().width(Dim::px(84.0));
            input_box.flex_shrink = 0.0;
            row.container(mix_key(ctrl_key, 0x4e75_0001), input_box, |box_ui| {
                box_ui.unscoped(|ui| {
                    ui.text_input(
                        ctrl_key,
                        TextInputDesc::new(Rect::ZERO)
                            .with_label(title)
                            .with_placeholder(format_number_for_type(raw, def.value_type)),
                    );
                });
            });
            row.unscoped(|ui| {
                ui.button_action(
                    inc_key,
                    ButtonDesc::label("+")
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::DeclarativeValueChanged {
                        key: def.id.clone(),
                        value: number_to_json_value(inc_next, def.value_type),
                    },
                );
            });
            if let Some(u) = unit
                && !u.is_empty()
            {
                row.text_muted(
                    mix_key(ctrl_key, 0x4e75_0002),
                    u.as_str(),
                    typography::font_size::CAPTION,
                );
            }
        }
        ControlSpec::TextInput { placeholder } => {
            let ph = placeholder
                .as_ref()
                .map(|p| p.resolve_tag(bcp47))
                .unwrap_or("");
            let mut input_box = RawNodeDesc::container().row().width(Dim::px(220.0));
            input_box.flex_shrink = 0.0;
            row.container(mix_key(ctrl_key, 0x7e47_0001), input_box, |box_ui| {
                box_ui.unscoped(|ui| {
                    ui.text_input(
                        ctrl_key,
                        TextInputDesc::new(Rect::ZERO)
                            .with_label(title)
                            .with_placeholder(ph)
                            .clearable(true),
                    );
                });
            });
        }
        ControlSpec::SecretInput { placeholder } => {
            let ph = placeholder
                .as_ref()
                .map(|p| p.resolve_tag(bcp47))
                .unwrap_or("");
            let mut input_box = RawNodeDesc::container().row().width(Dim::px(220.0));
            input_box.flex_shrink = 0.0;
            row.container(mix_key(ctrl_key, 0x5ec2_0001), input_box, |box_ui| {
                box_ui.unscoped(|ui| {
                    ui.text_input(
                        ctrl_key,
                        TextInputDesc::new(Rect::ZERO)
                            .with_label(title)
                            .with_placeholder(ph)
                            .password(true),
                    );
                });
            });
        }
        ControlSpec::ColorPicker => {
            let hex = value_to_hex_string(&current);
            let rgb = parse_hex_rgb(&hex).unwrap_or(0x00_78D4);
            row.unscoped(|ui| {
                ui.add(
                    mix_key(ctrl_key, 0xC010_0001),
                    HexColorSwatchWidget::new(rgb, 24.0, false, title),
                );
            });
            let mut input_box = RawNodeDesc::container().row().width(Dim::px(110.0));
            input_box.flex_shrink = 0.0;
            row.container(mix_key(ctrl_key, 0xC010_0002), input_box, |box_ui| {
                box_ui.unscoped(|ui| {
                    ui.text_input(
                        ctrl_key,
                        TextInputDesc::new(Rect::ZERO)
                            .with_label(title)
                            .with_placeholder("#0078D4"),
                    );
                });
            });
        }
        ControlSpec::PathPicker { directory } => {
            let path = current.as_str().unwrap_or("");
            let mut picker = PathPickerDesc::new(path);
            picker.mode = if *directory {
                PathPickerMode::Directory
            } else {
                PathPickerMode::File
            };
            picker.allow_empty = true;
            let mut picker_box = RawNodeDesc::container().row().width(Dim::px(240.0));
            picker_box.flex_shrink = 0.0;
            row.container(mix_key(ctrl_key, 0x9a74_0001), picker_box, |box_ui| {
                box_ui.unscoped(|ui| {
                    ui.path_picker(ctrl_key, picker);
                });
            });
        }
        ControlSpec::KeybindingRecorder => {
            let strings = config.resolved_strings();
            let label = current
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(strings.declarative_record_shortcut);
            let action_key = declarative_action_key(&def.id);
            row.unscoped(|ui| {
                ui.button_action(
                    action_key,
                    ButtonDesc::label(label)
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::DeclarativeActionTriggered {
                        key: def.id.clone(),
                    },
                );
            });
        }
        ControlSpec::Custom { widget_id } => {
            if !hooks.render_declarative_control(row, def, widget_id, store) {
                let summary = current.to_string();
                row.text_muted(
                    mix_key(ctrl_key, 0xC057_0001),
                    summary,
                    typography::font_size::CAPTION,
                );
            }
        }
    }
}

/// 渲染 `SoftRestart` 防溢出分级提交栏（`PendingChanges` / `RestartDeferred` / `Applied`）。
///
/// 位于内容区顶部固定横幅槽（滚动区之外）；处于 [`SoftRestartBannerState::Hidden`] 时零高度。
/// 外层采用纵向弹性卡片与自动换行操作区，确保窄视口（`640px`）下按钮严格落在卡片矩形内部。
pub fn render_soft_restart_banner(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    locale: Locale,
    strings: &SettingsStrings,
) {
    let banner_state = view_state.soft_restart_banner_state(store);
    if banner_state == SoftRestartBannerState::Hidden {
        return;
    }

    let changes = store.pending_soft_restart_changes();
    let mut card_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
        .gap(8.0)
        .radius(4.0)
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    card_desc.min_width = Dim::px(0.0);
    card_desc.flex_shrink = 0.0;

    let banner_key = mix_key(root_key, 0x50f7_2e57);
    col.container(banner_key, card_desc, |bar| match banner_state {
        SoftRestartBannerState::Hidden => {}
        SoftRestartBannerState::PendingChanges { count } => {
            let summary = if changes.len() == 1 {
                let (title, diff) =
                    format_soft_restart_change_pair(store, &changes[0], locale, strings);
                strings.format_soft_restart_single_required(&title, &diff)
            } else {
                strings.format_soft_restart_multi_required(count.max(changes.len()))
            };
            render_soft_restart_top_row(
                bar,
                mix_key(banner_key, 0x10),
                strings.soft_restart_badge_required,
                BadgeVariant::Warning,
                summary,
                false,
                changes.len() >= 2,
                view_state.soft_restart_details_expanded,
                strings,
            );
            if changes.len() >= 2 && view_state.soft_restart_details_expanded {
                render_soft_restart_details_list(
                    bar,
                    mix_key(banner_key, 0x18),
                    store,
                    &changes,
                    locale,
                    strings,
                );
            }
            render_soft_restart_actions_row(bar, mix_key(banner_key, 0x20), |ui| {
                ui.button_action(
                    SETTINGS_SOFT_RESTART_REVERT_KEY,
                    ButtonDesc::label(strings.soft_restart_btn_revert)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm),
                    SettingsEvent::SoftRestartRevertRequested,
                );
                ui.button_action(
                    SETTINGS_SOFT_RESTART_LATER_KEY,
                    ButtonDesc::label(strings.soft_restart_btn_later)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm),
                    SettingsEvent::SoftRestartDeferred,
                );
                ui.button_action(
                    SETTINGS_SOFT_RESTART_NOW_KEY,
                    ButtonDesc::label(strings.soft_restart_btn_restart_now)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::SoftRestartRequested,
                );
            });
        }
        SoftRestartBannerState::RestartDeferred { count } => {
            let summary = if changes.len() == 1 {
                let (title, diff) =
                    format_soft_restart_change_pair(store, &changes[0], locale, strings);
                strings.format_soft_restart_single_deferred(&title, &diff)
            } else {
                strings.format_soft_restart_multi_deferred(count.max(changes.len()))
            };
            render_soft_restart_top_row(
                bar,
                mix_key(banner_key, 0x30),
                strings.soft_restart_badge_deferred,
                BadgeVariant::Neutral,
                summary,
                true,
                changes.len() >= 2,
                view_state.soft_restart_details_expanded,
                strings,
            );
            if changes.len() >= 2 && view_state.soft_restart_details_expanded {
                render_soft_restart_details_list(
                    bar,
                    mix_key(banner_key, 0x38),
                    store,
                    &changes,
                    locale,
                    strings,
                );
            }
            render_soft_restart_actions_row(bar, mix_key(banner_key, 0x40), |ui| {
                ui.button_action(
                    SETTINGS_SOFT_RESTART_REVERT_KEY,
                    ButtonDesc::label(strings.soft_restart_btn_revert)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm),
                    SettingsEvent::SoftRestartRevertRequested,
                );
                ui.button_action(
                    SETTINGS_SOFT_RESTART_NOW_KEY,
                    ButtonDesc::label(strings.soft_restart_btn_restart_now)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm),
                    SettingsEvent::SoftRestartRequested,
                );
            });
        }
        SoftRestartBannerState::Applied => {
            render_soft_restart_top_row(
                bar,
                mix_key(banner_key, 0x50),
                strings.soft_restart_badge_applied,
                BadgeVariant::Success,
                strings.soft_restart_summary_applied.to_owned(),
                false,
                false,
                false,
                strings,
            );
            render_soft_restart_actions_row(bar, mix_key(banner_key, 0x60), |ui| {
                ui.button_action(
                    SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY,
                    ButtonDesc::label(strings.soft_restart_btn_dismiss)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm),
                    SettingsEvent::SoftRestartApplied,
                );
            });
        }
    });
}

/// 渲染提示条顶行：左侧弹性徽章与可折行摘要 + 右侧可选「展开/收起详情」按钮。
#[expect(clippy::too_many_arguments)]
fn render_soft_restart_top_row(
    bar: &mut ViewBuilder<'_>,
    row_key: u64,
    badge_label: &str,
    badge_variant: BadgeVariant,
    summary: String,
    muted_summary: bool,
    show_details_toggle: bool,
    details_expanded: bool,
    strings: &SettingsStrings,
) {
    let mut top_row = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .align(Align::Center)
        .justify(Justify::SpaceBetween)
        .gap(8.0);
    top_row.min_width = Dim::px(0.0);
    top_row.flex_shrink = 0.0;

    bar.container(row_key, top_row, |top| {
        let mut left_row = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
        left_row.flex_grow = 1.0;
        left_row.flex_shrink = 1.0;
        left_row.min_width = Dim::px(0.0);

        top.container(mix_key(row_key, 0x01), left_row, |left| {
            left.badge(
                mix_key(row_key, 0x02),
                BadgeDesc::new(Rect::ZERO, badge_label).variant(badge_variant),
            );
            let mut text_box = RawNodeDesc::container().column();
            text_box.flex_grow = 1.0;
            text_box.flex_shrink = 1.0;
            text_box.min_width = Dim::px(0.0);
            left.container(mix_key(row_key, 0x03), text_box, |tb| {
                if muted_summary {
                    tb.text_muted_wrap(
                        mix_key(row_key, 0x04),
                        summary,
                        TextStyle::sized(typography::font_size::CAPTION),
                    );
                } else {
                    tb.text_primary_wrap(
                        mix_key(row_key, 0x04),
                        summary,
                        TextStyle::sized(typography::font_size::BODY),
                    );
                }
            });
        });

        if show_details_toggle {
            let toggle_label = if details_expanded {
                strings.soft_restart_btn_hide_details
            } else {
                strings.soft_restart_btn_show_details
            };
            let toggle_icon = if details_expanded {
                FluentIcon::ChevronUp
            } else {
                FluentIcon::ChevronDown
            };
            let mut toggle_wrap = RawNodeDesc::container().row().align(Align::Center);
            toggle_wrap.flex_shrink = 0.0;
            top.container(mix_key(row_key, 0x05), toggle_wrap, |wrap| {
                wrap.unscoped(|ui| {
                    ui.button_action(
                        SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY,
                        ButtonDesc::label(toggle_label)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(toggle_icon),
                        SettingsEvent::SoftRestartDetailsToggled,
                    );
                });
            });
        }
    });
}

/// 渲染提示条第二层展开明细列表（只读紧凑逐行展示 `项名：旧值 → 新值`）。
fn render_soft_restart_details_list(
    bar: &mut ViewBuilder<'_>,
    list_key: u64,
    store: &SettingsStore,
    changes: &[PendingSoftRestartChange],
    locale: Locale,
    strings: &SettingsStrings,
) {
    let mut list_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(4.0, 2.0, 4.0, 2.0))
        .gap(4.0);
    list_desc.min_width = Dim::px(0.0);
    list_desc.flex_shrink = 0.0;

    bar.container(list_key, list_desc, |list| {
        for (idx, change) in changes.iter().enumerate() {
            let (title, diff) = format_soft_restart_change_pair(store, change, locale, strings);
            let line = strings.format_soft_restart_detail_row(&title, &diff);
            list.text_muted_wrap(
                mix_key(list_key, 0x100 + idx as u64),
                line,
                TextStyle::sized(typography::font_size::CAPTION),
            );
        }
    });
}

/// 渲染提示条操作按钮行（右对齐、支持窄视口自动折行，绝不溢出卡片边界）。
fn render_soft_restart_actions_row(
    bar: &mut ViewBuilder<'_>,
    actions_key: u64,
    build: impl FnOnce(&mut ViewBuilder<'_>),
) {
    let mut actions_desc = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .align(Align::Center)
        .justify(Justify::FlexEnd)
        .gap(6.0)
        .flags(NodeFlags::WRAP);
    actions_desc.min_width = Dim::px(0.0);
    actions_desc.flex_shrink = 0.0;
    bar.container(actions_key, actions_desc, |actions| {
        actions.unscoped(build);
    });
}

/// 将单条 [`PendingSoftRestartChange`] 格式化为 `(本地化设置项标题, "旧值 → 新值")`。
fn format_soft_restart_change_pair(
    store: &SettingsStore,
    change: &PendingSoftRestartChange,
    locale: Locale,
    strings: &SettingsStrings,
) -> (String, String) {
    let bcp47 = locale_to_bcp47(locale);
    let def = store.schema().get(&change.key);
    let title = def
        .map(|d| d.title.resolve_tag(bcp47))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(change.key.as_str())
        .to_owned();
    let old_text = format_soft_restart_value(def, &change.baseline_value, bcp47, strings);
    let new_text = format_soft_restart_value(def, &change.current_value, bcp47, strings);
    (title, format!("{old_text} → {new_text}"))
}

/// 按 [`SettingDefinition`] 控件类型与敏感标记将单个 JSON 值格式化为可读本地化摘要。
fn format_soft_restart_value(
    def: Option<&SettingDefinition>,
    value: &Value,
    bcp47: &str,
    strings: &SettingsStrings,
) -> String {
    if def.is_some_and(|d| d.sensitive) {
        return "••••".to_owned();
    }
    if let Some(d) = def {
        match &d.control_spec {
            ControlSpec::Toggle => {
                if let Some(flag) = value.as_bool() {
                    return if flag {
                        strings.toggle_on.to_owned()
                    } else {
                        strings.toggle_off.to_owned()
                    };
                }
            }
            ControlSpec::Select { options } => {
                if let Some(raw) = value.as_str() {
                    if let Some(opt) = options.iter().find(|opt| opt.value == raw) {
                        return opt.label.resolve_tag(bcp47).to_owned();
                    }
                    if raw.trim().is_empty() {
                        return strings.soft_restart_value_empty.to_owned();
                    }
                    return raw.to_owned();
                }
            }
            ControlSpec::Slider { unit, .. } | ControlSpec::NumberInput { unit, .. } => {
                if let Some(num) = value_as_f64(value) {
                    return format_value_with_unit(num, d.value_type, unit.as_deref());
                }
            }
            ControlSpec::SecretInput { .. } => {
                let is_empty = value.as_str().is_some_and(|s| s.is_empty()) || value.is_null();
                return if is_empty {
                    strings.soft_restart_value_empty.to_owned()
                } else {
                    "••••".to_owned()
                };
            }
            ControlSpec::TextInput { .. }
            | ControlSpec::ColorPicker
            | ControlSpec::PathPicker { .. }
            | ControlSpec::KeybindingRecorder
            | ControlSpec::Custom { .. } => {}
        }
    }

    match value {
        Value::Bool(true) => strings.toggle_on.to_owned(),
        Value::Bool(false) => strings.toggle_off.to_owned(),
        Value::Null => strings.soft_restart_value_empty.to_owned(),
        Value::String(s) if s.trim().is_empty() => strings.soft_restart_value_empty.to_owned(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// 根据 [`ControlSpec`] 选择默认单色 Fluent 图标（遵守 ADR-0078 四层图标边界）。
const fn icon_for_control_spec(spec: &ControlSpec) -> FluentIcon {
    match spec {
        ControlSpec::ColorPicker => FluentIcon::Palette,
        ControlSpec::PathPicker { .. } => FluentIcon::FolderOpen,
        ControlSpec::TextInput { .. } | ControlSpec::SecretInput { .. } => FluentIcon::Edit,
        _ => FluentIcon::Settings,
    }
}

/// 将点分或下划线分节 ID 规范化为可读分节标题。
fn format_section_title(section_id: &str) -> String {
    let tail = section_id.rsplit('.').next().unwrap_or(section_id);
    let mut out = String::new();
    for (idx, word) in tail.split(['_', '-']).filter(|w| !w.is_empty()).enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            for up in first.to_uppercase() {
                out.push(up);
            }
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        section_id.to_owned()
    } else {
        out
    }
}

fn value_as_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_i64().map(|v| v as f64))
        .or_else(|| value.as_u64().map(|v| v as f64))
}

pub(crate) fn number_to_json_value(raw: f64, value_type: SettingValueType) -> Value {
    match value_type {
        SettingValueType::Int => Value::from(raw.round() as i64),
        _ => Value::from(raw),
    }
}

/// 规范化宿主声明式数值控件的 `[min, max]` 边界（过滤非有限值并在 `min > max` 时自动交换）。
pub(crate) fn safe_bounds_f64(min: f64, max: f64) -> (f64, f64) {
    match (min.is_finite(), max.is_finite()) {
        (true, true) => {
            if min <= max {
                (min, max)
            } else {
                (max, min)
            }
        }
        (true, false) => (min, min),
        (false, true) => (max, max),
        (false, false) => (0.0, 0.0),
    }
}

/// 将 `f64` 安全钳制到规范化后的 `[min, max]` 区间，避免非法配置或非有限值触发 `f64::clamp` panic。
pub(crate) fn safe_clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    let (lo, hi) = safe_bounds_f64(min, max);
    if !value.is_finite() {
        return lo;
    }
    value.clamp(lo, hi)
}

fn snap_value_f64(raw: f64, min: f64, max: f64, step: f64) -> f64 {
    let (lo, hi) = safe_bounds_f64(min, max);
    let clamped = safe_clamp_f64(raw, lo, hi);
    if step > 0.0 && step.is_finite() {
        let steps = ((clamped - lo) / step).round();
        safe_clamp_f64(lo + steps * step, lo, hi)
    } else {
        clamped
    }
}

fn format_number_for_type(raw: f64, value_type: SettingValueType) -> String {
    match value_type {
        SettingValueType::Int => format!("{}", raw.round() as i64),
        _ => {
            if (raw - raw.round()).abs() < 1e-4 {
                format!("{:.0}", raw)
            } else {
                format!("{raw:.2}")
            }
        }
    }
}

fn format_value_with_unit(raw: f64, value_type: SettingValueType, unit: Option<&str>) -> String {
    let base = format_number_for_type(raw, value_type);
    match unit {
        Some(u) if !u.is_empty() => format!("{base}{u}"),
        _ => base,
    }
}

fn value_to_hex_string(value: &Value) -> String {
    if let Some(s) = value.as_str()
        && let Some(rgb) = parse_hex_rgb(s)
    {
        return format_hex_rgb(rgb);
    }
    if let Some(n) = value.as_u64() {
        return format_hex_rgb((n & 0x00FF_FFFF) as u32);
    }
    "#0078D4".to_owned()
}

/// 右对齐水平容器辅助（单行垂直居中，子项不压缩）。
fn row_end(ui: &mut ViewBuilder<'_>, key: u64, gap: f32, build: impl FnOnce(&mut ViewBuilder<'_>)) {
    let mut desc = RawNodeDesc::container()
        .row()
        .align(Align::Center)
        .justify(Justify::FlexEnd)
        .gap(gap);
    desc.flex_shrink = 0.0;
    ui.container(key, desc, build);
}
