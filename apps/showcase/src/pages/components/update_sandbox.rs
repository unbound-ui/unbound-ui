//! Showcase `Components` 展厅的独立更新组件交互沙箱（`UpdateBanner` + `UpdateStatusBadge`）。
//! lang-allow: bilingual showcase labels and update sandbox preview text
//!
//! 严格与真实设置页/应用更新状态隔离：本模块只消费 `DemoCtx` 提供的组件展厅沙箱旋钮，
//! 供体验者点击切换 `Available` / `Downloading` / `ReadyToRestart` / `Failed` 模拟态并
//! 实时预览横幅与徽标，绝不触发网络请求或污染真实更新状态。

use unbound_math::Rect;
use unbound_theme::Token;
use unbound_widgets::primitive::{glyphs as push_glyphs, outlined};
use unbound_widgets::{
    UPDATE_BANNER_DEFAULT_HEIGHT, UPDATE_STATUS_BADGE_DEFAULT_SIZE, UpdateBannerDesc,
    UpdateBannerPartStates, UpdateBannerState, UpdateStatusBadgeDesc, UpdateStatusBadgeState,
    WidgetOutput, emit_update_banner_with_shaper, emit_update_status_badge,
    update_banner_dismiss_node, update_banner_primary_node, update_banner_secondary_node,
};

use crate::canvas::{AlignX, AlignY};
use crate::pages::DemoCtx;

/// 沙箱模拟态预设（与真实应用更新状态彻底隔离）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateSandboxPreset {
    /// 发现新版本。
    Available,
    /// 下载中。
    Downloading,
    /// 已就绪待重启。
    ReadyToRestart,
    /// 更新失败。
    Failed,
}

impl UpdateSandboxPreset {
    /// 将分段旋钮索引映射为沙箱预设。
    #[must_use]
    pub const fn from_segment(idx: usize) -> Self {
        match idx % 4 {
            0 => Self::Available,
            1 => Self::Downloading,
            2 => Self::ReadyToRestart,
            _ => Self::Failed,
        }
    }

    /// 构造对应的无状态 [`UpdateBannerState`] 模拟值。
    #[must_use]
    pub fn banner_state(self, progress_norm: f32) -> UpdateBannerState {
        let clamped = progress_norm.clamp(0.0, 1.0);
        match self {
            Self::Available => UpdateBannerState::Available {
                version: "v0.9.0-preview".to_owned(),
                summary: Some("Delta patch 2.4 MB".to_owned()),
            },
            Self::Downloading => UpdateBannerState::Downloading {
                version: "v0.9.0-preview".to_owned(),
                progress: Some(clamped),
                detail: Some(format!("{:.1} / 24.0 MB", clamped * 24.0)),
            },
            Self::ReadyToRestart => UpdateBannerState::ReadyToRestart {
                version: "v0.9.0-preview".to_owned(),
            },
            Self::Failed => UpdateBannerState::Failed {
                reason: "Mirror timeout (simulated)".to_owned(),
            },
        }
    }

    /// 构造对应的无状态 [`UpdateStatusBadgeState`] 模拟值。
    #[must_use]
    pub fn badge_state(self, progress_norm: f32) -> UpdateStatusBadgeState {
        let clamped = progress_norm.clamp(0.0, 1.0);
        match self {
            Self::Available => UpdateStatusBadgeState::AvailableDot,
            Self::Downloading => UpdateStatusBadgeState::Downloading {
                progress: Some(clamped),
                phase: clamped,
            },
            Self::ReadyToRestart => UpdateStatusBadgeState::ReadyToRestart,
            Self::Failed => UpdateStatusBadgeState::Failed,
        }
    }

    /// 返回当前沙箱态的英文说明标签。
    #[must_use]
    pub const fn caption(self) -> &'static str {
        match self {
            Self::Available => "Sandbox · Available (isolated from live updater)",
            Self::Downloading => "Sandbox · Downloading (isolated from live updater)",
            Self::ReadyToRestart => "Sandbox · ReadyToRestart (isolated from live updater)",
            Self::Failed => "Sandbox · Failed (isolated from live updater)",
        }
    }
}

/// 在组件展厅舞台中渲染 `UpdateBanner` + `UpdateStatusBadge` 联动模拟沙箱。
#[must_use]
pub fn render_update_banner_sandbox(
    ctx: &mut DemoCtx<'_, '_>,
    node: u64,
    stage: Rect,
    preset: UpdateSandboxPreset,
    progress_norm: f32,
    disabled: bool,
) -> WidgetOutput {
    let banner_h = UPDATE_BANNER_DEFAULT_HEIGHT.min(stage.size.y);
    let banner_r = Rect::new(
        stage.origin.x,
        stage.origin.y + (stage.size.y - banner_h - 36.0).max(0.0) * 0.5,
        stage.size.x,
        banner_h,
    );
    let desc = UpdateBannerDesc::new(banner_r, preset.banner_state(progress_norm));
    let part_states = UpdateBannerPartStates {
        container: ctx.canvas.control_state(node, disabled, false),
        primary: ctx
            .canvas
            .control_state(update_banner_primary_node(node), disabled, false),
        secondary: ctx
            .canvas
            .control_state(update_banner_secondary_node(node), disabled, false),
        dismiss: ctx
            .canvas
            .control_state(update_banner_dismiss_node(node), disabled, false),
    };
    let mut out = emit_update_banner_with_shaper(node, &desc, part_states, |text, rect, size| {
        let align = if rect == desc.layout().text_rect {
            AlignX::Start
        } else {
            AlignX::Center
        };
        ctx.canvas
            .layout_text(text, rect, size, align, AlignY::Center)
            .0
    });

    // 在横幅下方并排展示对应的导航/状态栏 UpdateStatusBadge 与隔离说明，直观呈现联动效果。
    let row_y = banner_r.max().y + 12.0;
    let badge_size = UPDATE_STATUS_BADGE_DEFAULT_SIZE + 4.0;
    let badge_r = Rect::new(stage.origin.x + 8.0, row_y, badge_size, badge_size);
    let badge_node = ctx.part(2);
    let badge_state = ctx.canvas.control_state(badge_node, disabled, false);
    let badge_desc = UpdateStatusBadgeDesc::new(badge_r, preset.badge_state(progress_norm));
    let badge_out = emit_update_status_badge(badge_node, &badge_desc, badge_state, &[]);
    out.primitives.extend(badge_out.primitives);
    out.payloads.extend(badge_out.payloads);
    if let Some(hit) = badge_out.hit {
        out.sub_hits.push(hit);
    }

    let cap_r = Rect::new(
        badge_r.max().x + 10.0,
        row_y,
        (stage.max().x - badge_r.max().x - 10.0).max(40.0),
        badge_size,
    );
    let (cap_g, _) =
        ctx.canvas
            .layout_text(preset.caption(), cap_r, 11.5, AlignX::Start, AlignY::Center);
    push_glyphs(
        &cap_g,
        Token::TEXT_SECONDARY,
        desc.z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );
    out
}

/// 在 `InfoBadge` 展厅舞台中渲染 `UpdateStatusBadge` 独立模拟沙箱。
#[must_use]
pub fn render_update_status_badge_sandbox(
    ctx: &mut DemoCtx<'_, '_>,
    node: u64,
    stage: Rect,
    state_idx: usize,
    progress_norm: f32,
    compact_dot: bool,
) -> WidgetOutput {
    let badge_state = match state_idx % 5 {
        0 => UpdateStatusBadgeState::Hidden,
        1 => UpdateStatusBadgeState::AvailableDot,
        2 => UpdateStatusBadgeState::Downloading {
            progress: Some(progress_norm.clamp(0.0, 1.0)),
            phase: progress_norm.clamp(0.0, 1.0),
        },
        3 => UpdateStatusBadgeState::ReadyToRestart,
        _ => UpdateStatusBadgeState::Failed,
    };

    let pill_w = 180.0_f32.min(stage.size.x);
    let pill_h = 36.0;
    let pill_r = Rect::new(
        stage.origin.x + (stage.size.x - pill_w) * 0.5,
        stage.origin.y + (stage.size.y - pill_h - 24.0).max(0.0) * 0.5,
        pill_w,
        pill_h,
    );

    let badge_size = 20.0;
    let badge_r = Rect::new(
        pill_r.origin.x + 12.0,
        pill_r.origin.y + (pill_h - badge_size) * 0.5,
        badge_size,
        badge_size,
    );
    let desc = UpdateStatusBadgeDesc::new(badge_r, badge_state).with_compact_dot(compact_dot);
    let ctrl = ctx.canvas.control_state(node, false, false);
    let mut out = emit_update_status_badge(node, &desc, ctrl, &[]);

    // 底层模拟导航项/状态栏药丸背景
    out.primitives.insert(
        0,
        outlined(
            pill_r,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            desc.z.saturating_sub(2),
        ),
    );
    let label = if desc.is_visible() {
        desc.a11y_label()
    } else {
        "Up to date (hidden)".to_owned()
    };
    let text_r = Rect::new(
        badge_r.max().x + 8.0,
        pill_r.origin.y,
        (pill_r.max().x - badge_r.max().x - 16.0).max(40.0),
        pill_h,
    );
    let (label_g, _) = ctx
        .canvas
        .layout_text(&label, text_r, 12.0, AlignX::Start, AlignY::Center);
    push_glyphs(
        &label_g,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let cap_r = Rect::new(stage.origin.x, pill_r.max().y + 10.0, stage.size.x, 18.0);
    let (cap_g, _) = ctx.canvas.layout_text(
        "UpdateStatusBadge Sandbox (isolated preview)",
        cap_r,
        11.0,
        AlignX::Center,
        AlignY::Center,
    );
    push_glyphs(
        &cap_g,
        Token::TEXT_SECONDARY,
        desc.z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_preset_maps_all_four_states_without_touching_live_state() {
        for idx in 0..4 {
            let preset = UpdateSandboxPreset::from_segment(idx);
            let banner = preset.banner_state(0.5);
            let badge = preset.badge_state(0.5);
            match preset {
                UpdateSandboxPreset::Available => {
                    assert!(matches!(banner, UpdateBannerState::Available { .. }));
                    assert_eq!(badge, UpdateStatusBadgeState::AvailableDot);
                }
                UpdateSandboxPreset::Downloading => {
                    assert!(matches!(
                        banner,
                        UpdateBannerState::Downloading {
                            progress: Some(_),
                            ..
                        }
                    ));
                    assert!(matches!(
                        badge,
                        UpdateStatusBadgeState::Downloading {
                            progress: Some(_),
                            ..
                        }
                    ));
                }
                UpdateSandboxPreset::ReadyToRestart => {
                    assert!(matches!(banner, UpdateBannerState::ReadyToRestart { .. }));
                    assert_eq!(badge, UpdateStatusBadgeState::ReadyToRestart);
                }
                UpdateSandboxPreset::Failed => {
                    assert!(matches!(banner, UpdateBannerState::Failed { .. }));
                    assert_eq!(badge, UpdateStatusBadgeState::Failed);
                }
            }
        }
    }
}
