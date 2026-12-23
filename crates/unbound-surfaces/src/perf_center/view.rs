//! 性能诊断中心载体无关声明式视图渲染器与宿主扩展钩子（零磁盘 I/O）。

use unbound_app::prelude::TextStyle;
use unbound_app::{ScrollViewConfig, ViewBuilder, mix_key};
use unbound_i18n::Locale;
use unbound_widgets::performance_monitor::telemetry_types::{MetricAvailability, TelemetryMode};
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, DividerDesc, PerfSeverity,
    ProgressDesc, SegmentedDesc, SwitchDesc,
};

use crate::i18n::SurfaceStrings;

use super::event::{
    PERF_CENTER_CLEAR_INCIDENTS_KEY, PERF_CENTER_RESET_FLAGS_KEY, PERF_CENTER_SECTION_SWITCHER_KEY,
    PERF_CENTER_TRIGGER_CHECKUP_KEY, PerformanceCenterActionDecoder,
};
use super::model::{
    PerfCenterSnapshot, PerfExtensionCard, PerfExtensionKpi, PerformanceCenterSection,
    compute_overview_summary, format_bytes,
};
use super::state::PerformanceCenterViewState;

/// 性能诊断中心稳定节点键命名空间种子。
const PERF_CENTER_ROOT_KEY: u64 = 0x5043_524F_4F54_0001;
const PERF_CENTER_SCROLL_KEY: u64 = 0x5043_5343_524F_0002;

/// 性能诊断中心声明式视图渲染配置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerformanceCenterViewConfig {
    /// 当前界面显示语言（编译期 7 语种校验）。
    pub locale: Locale,
    /// 是否显示顶部操作栏（运行体检 / 清空记录）。
    pub show_header_actions: bool,
    /// 单卡片内最多展示的掉帧尖峰条数。
    pub max_visible_incidents: usize,
}

impl Default for PerformanceCenterViewConfig {
    fn default() -> Self {
        Self {
            locale: Locale::EnUs,
            show_header_actions: true,
            max_visible_incidents: 12,
        }
    }
}

impl PerformanceCenterViewConfig {
    /// 使用指定语言创建默认渲染配置。
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            ..Self::default()
        }
    }
}

/// 宿主自定义渲染扩展钩子。
///
/// 下游可借此在概览顶部、详情扩展卡片区或实验开关区底部挂载自定义诊断 UI，
/// 无需将业务专属火焰树或贴图池预算耦合进 `unbound-surfaces`。
pub trait PerformanceCenterHooks {
    /// 在概览区末尾追加自定义内容。
    fn render_overview_extra(
        &mut self,
        _ui: &mut ViewBuilder<'_>,
        _snapshot: &PerfCenterSnapshot<'_>,
    ) {
    }

    /// 在详情区末尾追加自定义诊断内容。
    fn render_details_extra(
        &mut self,
        _ui: &mut ViewBuilder<'_>,
        _snapshot: &PerfCenterSnapshot<'_>,
    ) {
    }

    /// 在实验开关区末尾追加自定义说明或操作。
    fn render_experiments_extra(&mut self, _ui: &mut ViewBuilder<'_>) {}
}

/// 默认无操作扩展钩子。
#[derive(Copy, Clone, Debug, Default)]
pub struct NoopPerformanceCenterHooks;

impl PerformanceCenterHooks for NoopPerformanceCenterHooks {}

/// 渲染载体无关的性能诊断中心视图。
///
/// 主内容滚动容器显式消费 `state.content_scroll_persistence`（默认 [`unbound_widgets::ScrollPersistence::Ephemeral`]），
/// 不主动注册窗口外壳或默认标签页。
pub fn render_performance_center_view<H: PerformanceCenterHooks>(
    ui: &mut ViewBuilder<'_>,
    snapshot: &PerfCenterSnapshot<'_>,
    state: &PerformanceCenterViewState,
    config: &PerformanceCenterViewConfig,
    hooks: &mut H,
) {
    let strings = SurfaceStrings::for_locale(config.locale);
    let summary = compute_overview_summary(snapshot);

    ui.col_stretch(PERF_CENTER_ROOT_KEY, 12.0, |ui| {
        render_header_bar(ui, snapshot, state, config, &strings, summary.severity);

        let scroll_cfg =
            ScrollViewConfig::vertical().persistence(state.content_scroll_persistence.clone());
        ui.scroll_view(PERF_CENTER_SCROLL_KEY, scroll_cfg, |ui| {
            ui.col_stretch(mix_key(PERF_CENTER_SCROLL_KEY, 1), 12.0, |ui| {
                match state.selected_section {
                    PerformanceCenterSection::Overview => {
                        render_overview_section(ui, snapshot, &summary, &strings);
                        hooks.render_overview_extra(ui, snapshot);
                    }
                    PerformanceCenterSection::Details => {
                        render_details_section(ui, snapshot, config, &strings);
                        hooks.render_details_extra(ui, snapshot);
                    }
                    PerformanceCenterSection::Experiments => {
                        render_experiments_section(ui, state, &strings);
                        hooks.render_experiments_extra(ui);
                    }
                }
            });
        });
    });
}

fn render_header_bar(
    ui: &mut ViewBuilder<'_>,
    snapshot: &PerfCenterSnapshot<'_>,
    state: &PerformanceCenterViewState,
    config: &PerformanceCenterViewConfig,
    strings: &SurfaceStrings,
    severity: PerfSeverity,
) {
    let header_key = mix_key(PERF_CENTER_ROOT_KEY, 10);
    ui.row_between(header_key, |ui| {
        ui.row_center(mix_key(header_key, 1), 8.0, |ui| {
            let mode_label = match snapshot.mode {
                TelemetryMode::Off => strings.perf_center_mode_off,
                TelemetryMode::Live => strings.perf_center_mode_live,
                TelemetryMode::Recording => strings.perf_center_mode_recording,
            };
            ui.badge(
                mix_key(header_key, 2),
                BadgeDesc::new(Default::default(), mode_label)
                    .variant(mode_badge_variant(snapshot.mode))
                    .with_dot(),
            );
            ui.badge(
                mix_key(header_key, 3),
                BadgeDesc::new(Default::default(), severity_label(strings, severity))
                    .variant(severity_badge_variant(severity)),
            );
        });

        let labels = [
            strings.perf_center_section_overview,
            strings.perf_center_section_details,
            strings.perf_center_section_experiments,
        ];
        ui.segmented(
            PERF_CENTER_SECTION_SWITCHER_KEY,
            SegmentedDesc::new(Default::default(), &labels)
                .with_selected(state.selected_section.index()),
        );

        if config.show_header_actions {
            ui.row_center(mix_key(header_key, 4), 8.0, |ui| {
                ui.button(
                    PERF_CENTER_TRIGGER_CHECKUP_KEY,
                    ButtonDesc::new(Default::default(), strings.perf_center_checkup_action)
                        .with_variant(ButtonVariant::Secondary)
                        .with_size(ButtonSize::Sm),
                );
                ui.button(
                    PERF_CENTER_CLEAR_INCIDENTS_KEY,
                    ButtonDesc::new(Default::default(), strings.perf_center_incidents_clear)
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm),
                );
            });
        }
    });
}

fn render_overview_section(
    ui: &mut ViewBuilder<'_>,
    snapshot: &PerfCenterSnapshot<'_>,
    summary: &super::model::PerfOverviewSummary,
    strings: &SurfaceStrings,
) {
    let base = mix_key(PERF_CENTER_ROOT_KEY, 100);

    if summary.is_empty {
        ui.panel_card(mix_key(base, 1), 16.0, 6.0, |ui| {
            ui.text_primary(mix_key(base, 2), strings.perf_center_empty_title, 15.0, 600);
            ui.text_muted_wrap(
                mix_key(base, 3),
                strings.perf_center_empty_body,
                TextStyle::sized(13.0),
            );
        });
    } else if summary.is_over_budget {
        ui.panel_card(mix_key(base, 4), 14.0, 6.0, |ui| {
            ui.row_center(mix_key(base, 5), 8.0, |ui| {
                ui.badge(
                    mix_key(base, 6),
                    BadgeDesc::new(
                        Default::default(),
                        severity_label(strings, summary.severity),
                    )
                    .variant(severity_badge_variant(summary.severity)),
                );
                ui.text_primary(
                    mix_key(base, 7),
                    strings.perf_center_high_load_title,
                    14.0,
                    600,
                );
            });
            ui.text_muted_wrap(
                mix_key(base, 8),
                strings.perf_center_high_load_body,
                TextStyle::sized(12.0),
            );
        });
    }

    // 4 KPI 概览卡片行。
    let kpi_row_key = mix_key(base, 20);
    let fps_value = if summary.is_empty {
        strings.perf_center_kpi_na.to_owned()
    } else {
        format!("{:.1} FPS / {:.2} ms", summary.fps, summary.frame_ms)
    };
    let compliance_value = summary.compliance_percent.map_or_else(
        || strings.perf_center_kpi_na.to_owned(),
        |pct| format!("{pct:.1}%"),
    );
    let stutter_value = format!(
        "{} / {}",
        summary.dropped_in_history, summary.incident_count
    );
    let memory_value = format_memory_kpi_value(summary, strings);

    ui.row_wrap(kpi_row_key, 10.0, |ui| {
        render_kpi_card(
            ui,
            mix_key(kpi_row_key, 1),
            strings.perf_center_kpi_fps_label,
            &fps_value,
            Some(format!("{:.2} ms", summary.budget_ms)),
            Some(summary.severity),
        );
        render_kpi_card(
            ui,
            mix_key(kpi_row_key, 2),
            strings.perf_center_kpi_budget_label,
            &compliance_value,
            None,
            None,
        );
        render_kpi_card(
            ui,
            mix_key(kpi_row_key, 3),
            strings.perf_center_kpi_stutter_label,
            &stutter_value,
            None,
            if summary.incident_count > 0 || summary.dropped_in_history > 0 {
                Some(PerfSeverity::Caution)
            } else {
                Some(PerfSeverity::Good)
            },
        );
        render_kpi_card(
            ui,
            mix_key(kpi_row_key, 4),
            strings.perf_center_kpi_memory_label,
            &memory_value,
            None,
            None,
        );
    });

    // 活跃遥测消费者摘要。
    render_consumers_card(ui, mix_key(base, 40), snapshot, strings);

    // 宿主扩展 KPI 槽位。
    if !snapshot.extension_kpis.is_empty() {
        render_extension_kpis_section(ui, mix_key(base, 60), snapshot.extension_kpis, strings);
    }
}

fn render_details_section(
    ui: &mut ViewBuilder<'_>,
    snapshot: &PerfCenterSnapshot<'_>,
    config: &PerformanceCenterViewConfig,
    strings: &SurfaceStrings,
) {
    let base = mix_key(PERF_CENTER_ROOT_KEY, 200);
    let perf = snapshot.performance;

    // CPU 5 阶段拆解。
    ui.panel_card(mix_key(base, 1), 14.0, 8.0, |ui| {
        ui.text_primary(
            mix_key(base, 2),
            strings.perf_center_stages_cpu_title,
            14.0,
            600,
        );
        let budget = perf.budget_ms.max(0.1);
        render_stage_row(
            ui,
            mix_key(base, 10),
            strings.perf_center_stage_tick,
            perf.cpu.tick_ms,
            budget,
        );
        render_stage_row(
            ui,
            mix_key(base, 11),
            strings.perf_center_stage_view,
            perf.cpu.view_ms,
            budget,
        );
        render_stage_row(
            ui,
            mix_key(base, 12),
            strings.perf_center_stage_layout,
            perf.cpu.layout_ms,
            budget,
        );
        render_stage_row(
            ui,
            mix_key(base, 13),
            strings.perf_center_stage_upload,
            perf.cpu.upload_ms,
            budget,
        );
        render_stage_row(
            ui,
            mix_key(base, 14),
            strings.perf_center_stage_render,
            perf.cpu.render_ms,
            budget,
        );
    });

    // GPU 5 阶段拆解。
    ui.panel_card(mix_key(base, 20), 14.0, 8.0, |ui| {
        ui.text_primary(
            mix_key(base, 21),
            strings.perf_center_stages_gpu_title,
            14.0,
            600,
        );
        match perf.gpu {
            Some(gpu) => {
                let budget = perf.budget_ms.max(0.1);
                render_stage_row(
                    ui,
                    mix_key(base, 30),
                    strings.perf_center_stage_scatter,
                    gpu.scatter_ms,
                    budget,
                );
                render_stage_row(
                    ui,
                    mix_key(base, 31),
                    strings.perf_center_stage_cull,
                    gpu.cull_ms,
                    budget,
                );
                render_stage_row(
                    ui,
                    mix_key(base, 32),
                    strings.perf_center_stage_sort,
                    gpu.sort_ms,
                    budget,
                );
                render_stage_row(
                    ui,
                    mix_key(base, 33),
                    strings.perf_center_stage_indirect,
                    gpu.indirect_ms,
                    budget,
                );
                render_stage_row(
                    ui,
                    mix_key(base, 34),
                    strings.perf_center_stage_graphics,
                    gpu.graphics_ms,
                    budget,
                );
            }
            None => {
                ui.text_muted_wrap(
                    mix_key(base, 35),
                    strings.perf_center_gpu_unavailable,
                    TextStyle::sized(12.0),
                );
            }
        }
    });

    // RAM / VRAM 账本。
    render_memory_ledgers(ui, mix_key(base, 40), snapshot, strings);

    // 卡顿尖峰摘要。
    render_incidents_card(
        ui,
        mix_key(base, 60),
        snapshot.incidents,
        config.max_visible_incidents,
        strings,
    );

    // 宿主扩展诊断卡片槽位。
    if !snapshot.extension_cards.is_empty() {
        render_extension_cards_section(ui, mix_key(base, 80), snapshot.extension_cards, strings);
    }
}

fn render_experiments_section(
    ui: &mut ViewBuilder<'_>,
    state: &PerformanceCenterViewState,
    strings: &SurfaceStrings,
) {
    let base = mix_key(PERF_CENTER_ROOT_KEY, 300);

    ui.panel_card(mix_key(base, 1), 14.0, 8.0, |ui| {
        ui.row_between(mix_key(base, 2), |ui| {
            ui.text_primary(
                mix_key(base, 3),
                strings.perf_center_experiments_title,
                14.0,
                600,
            );
            ui.button(
                PERF_CENTER_RESET_FLAGS_KEY,
                ButtonDesc::new(Default::default(), strings.perf_center_experiments_reset)
                    .with_variant(ButtonVariant::Secondary)
                    .with_size(ButtonSize::Sm),
            );
        });
        ui.text_muted_wrap(
            mix_key(base, 4),
            strings.perf_center_experiments_note,
            TextStyle::sized(12.0),
        );
        ui.divider(mix_key(base, 5), DividerDesc::settings_card_rule());

        if state.experiment_flags.is_empty() {
            ui.text_muted_wrap(
                mix_key(base, 6),
                strings.perf_center_experiments_empty,
                TextStyle::sized(12.0),
            );
        } else {
            for (index, flag) in state.experiment_flags.iter().enumerate() {
                let row_key = mix_key(base, 100 + index as u64);
                ui.col_stretch(row_key, 4.0, |ui| {
                    ui.switch(
                        PerformanceCenterActionDecoder::experiment_flag_key(index),
                        SwitchDesc::new(Default::default(), &flag.label).with_on(flag.enabled),
                    );
                    if let Some(ref desc) = flag.description {
                        ui.text_muted_wrap(mix_key(row_key, 1), desc, TextStyle::sized(12.0));
                    }
                });
            }
        }
    });
}

fn render_kpi_card(
    ui: &mut ViewBuilder<'_>,
    key: u64,
    label: &str,
    value: &str,
    detail: Option<String>,
    severity: Option<PerfSeverity>,
) {
    ui.panel_card(key, 12.0, 4.0, |ui| {
        ui.row_between(mix_key(key, 1), |ui| {
            ui.text_muted(mix_key(key, 2), label, 12.0);
            if let Some(sev) = severity {
                ui.badge(
                    mix_key(key, 3),
                    BadgeDesc::status_dot(Default::default(), severity_badge_variant(sev)),
                );
            }
        });
        ui.text_primary(mix_key(key, 4), value, 16.0, 600);
        if let Some(detail_text) = detail {
            ui.text_muted(mix_key(key, 5), detail_text, 11.0);
        }
    });
}

fn render_stage_row(ui: &mut ViewBuilder<'_>, key: u64, label: &str, ms: f32, budget_ms: f32) {
    let ratio = (ms.max(0.0) / budget_ms.max(0.1)).clamp(0.0, 1.0);
    ui.col_stretch(key, 4.0, |ui| {
        ui.row_between(mix_key(key, 1), |ui| {
            ui.text_muted(mix_key(key, 2), label, 12.0);
            ui.text_primary(mix_key(key, 3), format!("{ms:.2} ms"), 12.0, 500);
        });
        ui.progress(
            mix_key(key, 4),
            ProgressDesc::new(Default::default())
                .value(ratio)
                .with_label(label),
        );
    });
}

fn render_consumers_card(
    ui: &mut ViewBuilder<'_>,
    key: u64,
    snapshot: &PerfCenterSnapshot<'_>,
    strings: &SurfaceStrings,
) {
    use unbound_app::performance::TelemetryConsumer;

    ui.panel_card(key, 12.0, 8.0, |ui| {
        ui.text_primary(
            mix_key(key, 1),
            strings.perf_center_consumers_title,
            13.0,
            600,
        );
        ui.row_wrap(mix_key(key, 2), 8.0, |ui| {
            let items = [
                (
                    TelemetryConsumer::F9Hud,
                    strings.perf_center_consumer_f9_hud,
                ),
                (
                    TelemetryConsumer::DevToolsPerf,
                    strings.perf_center_consumer_devtools,
                ),
                (
                    TelemetryConsumer::ControlPlane,
                    strings.perf_center_consumer_control_plane,
                ),
            ];
            for (index, (consumer, label)) in items.into_iter().enumerate() {
                let active = snapshot.consumers.contains_consumer(consumer);
                let variant = if active {
                    BadgeVariant::Success
                } else {
                    BadgeVariant::Neutral
                };
                ui.badge(
                    mix_key(key, 10 + index as u64),
                    BadgeDesc::new(Default::default(), label)
                        .variant(variant)
                        .with_dot(),
                );
            }
        });
    });
}

fn render_memory_ledgers(
    ui: &mut ViewBuilder<'_>,
    key: u64,
    snapshot: &PerfCenterSnapshot<'_>,
    strings: &SurfaceStrings,
) {
    // RAM 账本。
    ui.panel_card(mix_key(key, 1), 14.0, 6.0, |ui| {
        ui.text_primary(
            mix_key(key, 2),
            strings.perf_center_memory_ram_title,
            14.0,
            600,
        );
        match snapshot.ram_ledger {
            Some(ram) => {
                let ws_text = if ram.process_availability == MetricAvailability::Available {
                    ram.working_set_bytes.map_or_else(
                        || strings.perf_center_memory_unavailable.to_owned(),
                        format_bytes,
                    )
                } else {
                    strings.perf_center_memory_unavailable.to_owned()
                };
                ui.row_between(mix_key(key, 3), |ui| {
                    ui.text_muted(
                        mix_key(key, 4),
                        strings.perf_center_memory_working_set,
                        12.0,
                    );
                    ui.text_primary(mix_key(key, 5), ws_text, 12.0, 500);
                });
                ui.row_between(mix_key(key, 6), |ui| {
                    ui.text_muted(
                        mix_key(key, 7),
                        strings.perf_center_memory_framework_tracked,
                        12.0,
                    );
                    ui.text_primary(
                        mix_key(key, 8),
                        format_bytes(ram.framework_tracked_total_bytes()),
                        12.0,
                        500,
                    );
                });
            }
            None => {
                ui.text_muted(
                    mix_key(key, 9),
                    strings.perf_center_memory_unavailable,
                    12.0,
                );
            }
        }
    });

    // VRAM 账本。
    ui.panel_card(mix_key(key, 20), 14.0, 6.0, |ui| {
        ui.row_between(mix_key(key, 21), |ui| {
            ui.text_primary(
                mix_key(key, 22),
                strings.perf_center_memory_vram_title,
                14.0,
                600,
            );
            if let Some(vram) = snapshot.vram_ledger
                && vram.is_software_rasterizer
            {
                ui.badge(
                    mix_key(key, 23),
                    BadgeDesc::tag(strings.perf_center_memory_software_rasterizer),
                );
            }
        });
        match snapshot.vram_ledger {
            Some(vram) => {
                let usage_text = if vram.availability == MetricAvailability::Available {
                    format!(
                        "{} / {}",
                        format_bytes(vram.vram.usage_bytes),
                        format_bytes(vram.vram.budget_bytes)
                    )
                } else {
                    strings.perf_center_memory_unavailable.to_owned()
                };
                ui.row_between(mix_key(key, 24), |ui| {
                    ui.text_muted(
                        mix_key(key, 25),
                        strings.perf_center_memory_vram_usage,
                        12.0,
                    );
                    ui.text_primary(mix_key(key, 26), usage_text, 12.0, 500);
                });
                ui.row_between(mix_key(key, 27), |ui| {
                    ui.text_muted(
                        mix_key(key, 28),
                        strings.perf_center_memory_vram_tracked,
                        12.0,
                    );
                    ui.text_primary(
                        mix_key(key, 29),
                        format_bytes(vram.tracked_total_bytes()),
                        12.0,
                        500,
                    );
                });
            }
            None => {
                ui.text_muted(
                    mix_key(key, 30),
                    strings.perf_center_memory_unavailable,
                    12.0,
                );
            }
        }
    });
}

fn render_incidents_card(
    ui: &mut ViewBuilder<'_>,
    key: u64,
    incidents: &[unbound_widgets::performance_monitor::telemetry_types::DroppedFrameSpike],
    max_visible: usize,
    strings: &SurfaceStrings,
) {
    ui.panel_card(key, 14.0, 6.0, |ui| {
        ui.text_primary(
            mix_key(key, 1),
            strings.perf_center_incidents_title,
            14.0,
            600,
        );
        if incidents.is_empty() {
            ui.text_muted(mix_key(key, 2), strings.perf_center_incidents_empty, 12.0);
        } else {
            for (index, spike) in incidents.iter().take(max_visible).enumerate() {
                let row_key = mix_key(key, 10 + index as u64);
                let line = format!(
                    "#{}  {:.2} ms  (dc={}, prim={})",
                    spike.frame_index, spike.work_ms, spike.draw_calls, spike.primitives
                );
                ui.text_primary(row_key, line, 12.0, 400);
            }
        }
    });
}

fn render_extension_kpis_section(
    ui: &mut ViewBuilder<'_>,
    key: u64,
    kpis: &[PerfExtensionKpi],
    strings: &SurfaceStrings,
) {
    ui.col_stretch(key, 8.0, |ui| {
        ui.text_primary(
            mix_key(key, 1),
            strings.perf_center_extensions_kpi_title,
            14.0,
            600,
        );
        ui.row_wrap(mix_key(key, 2), 10.0, |ui| {
            for (index, kpi) in kpis.iter().enumerate() {
                render_kpi_card(
                    ui,
                    mix_key(key, 10 + index as u64),
                    &kpi.label,
                    &kpi.value,
                    kpi.detail.clone(),
                    kpi.severity.map(Into::into),
                );
            }
        });
    });
}

fn render_extension_cards_section(
    ui: &mut ViewBuilder<'_>,
    key: u64,
    cards: &[PerfExtensionCard],
    strings: &SurfaceStrings,
) {
    ui.col_stretch(key, 8.0, |ui| {
        ui.text_primary(
            mix_key(key, 1),
            strings.perf_center_extensions_card_title,
            14.0,
            600,
        );
        for (card_idx, card) in cards.iter().enumerate() {
            let card_key = mix_key(key, 10 + card_idx as u64 * 100);
            let card_severity: PerfSeverity = card.severity.into();
            ui.panel_card(card_key, 14.0, 6.0, |ui| {
                ui.row_between(mix_key(card_key, 1), |ui| {
                    ui.text_primary(mix_key(card_key, 2), &card.title, 13.0, 600);
                    ui.badge(
                        mix_key(card_key, 3),
                        BadgeDesc::status_dot(
                            Default::default(),
                            severity_badge_variant(card_severity),
                        ),
                    );
                });
                if let Some(ref summary) = card.summary {
                    ui.text_muted_wrap(mix_key(card_key, 4), summary, TextStyle::sized(12.0));
                }
                for (row_idx, row) in card.rows.iter().enumerate() {
                    let row_key = mix_key(card_key, 10 + row_idx as u64);
                    ui.row_between(row_key, |ui| {
                        ui.text_muted(mix_key(row_key, 1), &row.label, 12.0);
                        ui.text_primary(mix_key(row_key, 2), &row.value, 12.0, 500);
                    });
                }
            });
        }
    });
}

fn format_memory_kpi_value(
    summary: &super::model::PerfOverviewSummary,
    strings: &SurfaceStrings,
) -> String {
    let ram = summary
        .ram_working_set_bytes
        .or(summary.ram_framework_tracked_bytes)
        .map(format_bytes);
    let vram = summary
        .vram_usage_bytes
        .or(summary.vram_tracked_bytes)
        .map(format_bytes);
    match (ram, vram) {
        (Some(r), Some(v)) => format!("{r} / {v}"),
        (Some(r), None) => format!("{r} / {}", strings.perf_center_kpi_na),
        (None, Some(v)) => format!("{} / {v}", strings.perf_center_kpi_na),
        (None, None) => strings.perf_center_kpi_na.to_owned(),
    }
}

const fn mode_badge_variant(mode: TelemetryMode) -> BadgeVariant {
    match mode {
        TelemetryMode::Off => BadgeVariant::Neutral,
        TelemetryMode::Live => BadgeVariant::Success,
        TelemetryMode::Recording => BadgeVariant::Warning,
    }
}

const fn severity_badge_variant(severity: PerfSeverity) -> BadgeVariant {
    match severity {
        PerfSeverity::Idle => BadgeVariant::Neutral,
        PerfSeverity::Good => BadgeVariant::Success,
        PerfSeverity::Info => BadgeVariant::Primary,
        PerfSeverity::Caution => BadgeVariant::Warning,
        PerfSeverity::Critical => BadgeVariant::Error,
    }
}

const fn severity_label(strings: &SurfaceStrings, severity: PerfSeverity) -> &'static str {
    match severity {
        PerfSeverity::Idle => strings.perf_center_severity_idle,
        PerfSeverity::Good => strings.perf_center_severity_good,
        PerfSeverity::Info => strings.perf_center_severity_info,
        PerfSeverity::Caution => strings.perf_center_severity_caution,
        PerfSeverity::Critical => strings.perf_center_severity_critical,
    }
}
