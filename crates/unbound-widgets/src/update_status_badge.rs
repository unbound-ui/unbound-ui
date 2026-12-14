//! 无状态导航栏/状态栏更新状态徽标（[`UpdateStatusBadgeDesc`] / [`emit_update_status_badge`]）。
//!
//! 严格遵循纯视图零 I/O 边界与解析矢量描边红线：
//! - `Hidden` 态不发射任何可见图元；
//! - `AvailableDot` 态呈现克制式提醒：强调色小圆点 + 半透明强调色光环，
//!   静止态尺寸恒定不跳动，仅在悬停/按下时让光环外扩 3dp 作为轻微邀请；
//!   该态严禁使用 `ERROR` 系列令牌，避免把「有新版本」误读为错误（ADR-0121）；
//! - `Failed` 态呈现紧凑错误点提醒；
//! - `Downloading` 态严格采用单图元解析圆弧 [`crate::primitive::arc_stroke`] 绘制进度环；
//! - `ReadyToRestart` 态呈现成功色状态点与勾选标记。

use std::f32::consts::{FRAC_PI_2, TAU};

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{arc_stroke, curve_stroke, glyphs, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 更新状态徽标默认推荐尺寸（单位：dp）。
pub const UPDATE_STATUS_BADGE_DEFAULT_SIZE: f32 = 16.0;

/// 更新状态徽标的纯视图状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum UpdateStatusBadgeState {
    /// 无更新提示，隐藏不绘制。
    #[default]
    Hidden,
    /// 发现可用更新：导航/状态栏克制式强调色圆点（禁止错误色，ADR-0121）。
    AvailableDot,
    /// 正在下载更新：解析圆弧进度徽标。
    Downloading {
        /// 归一化进度（`0.0..=1.0`；`None` 表示不确定旋转弧）。
        progress: Option<f32>,
        /// 不确定进度时的动画相位（`0.0..=1.0`）。
        phase: f32,
    },
    /// 更新包已就绪等待重启：成功态提醒徽标。
    ReadyToRestart,
    /// 更新失败：错误态提醒红点。
    Failed,
}

/// 无状态更新状态徽标描述符。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UpdateStatusBadgeDesc {
    /// 徽标绘制矩形。
    pub rect: Rect,
    /// 当前徽标状态。
    pub state: UpdateStatusBadgeState,
    /// 是否以紧凑圆点形态绘制（适用于导航图标旁的小声量提示，ADR-0121）。
    pub compact_dot: bool,
    /// 绘制层级 z-index。
    pub z: u16,
}

impl UpdateStatusBadgeDesc {
    /// 构造默认更新状态徽标描述符。
    #[must_use]
    pub const fn new(rect: Rect, state: UpdateStatusBadgeState) -> Self {
        Self {
            rect,
            state,
            compact_dot: false,
            z: 580,
        }
    }

    /// 切换紧凑圆点模式。
    #[must_use]
    pub const fn with_compact_dot(mut self, compact_dot: bool) -> Self {
        self.compact_dot = compact_dot;
        self
    }

    /// 设置绘制层级 z-index。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 当前状态是否需要绘制可见徽标。
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        !matches!(self.state, UpdateStatusBadgeState::Hidden)
    }

    /// 生成无障碍状态描述文案。
    #[must_use]
    pub fn a11y_label(&self) -> String {
        match self.state {
            UpdateStatusBadgeState::Hidden => String::new(),
            UpdateStatusBadgeState::AvailableDot => "Update available".to_owned(),
            UpdateStatusBadgeState::Downloading { progress, .. } => match progress {
                Some(p) => format!("Downloading update {:.0}%", p.clamp(0.0, 1.0) * 100.0),
                None => "Downloading update".to_owned(),
            },
            UpdateStatusBadgeState::ReadyToRestart => "Update ready to restart".to_owned(),
            UpdateStatusBadgeState::Failed => "Update failed".to_owned(),
        }
    }
}

/// 发射导航栏/状态栏更新状态徽标。
#[must_use]
pub fn emit_update_status_badge(
    node: u64,
    desc: &UpdateStatusBadgeDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    if !desc.is_visible() {
        return WidgetOutput::default();
    }

    let mut primitives = Vec::with_capacity(6 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(4 + label_glyphs.len());

    let min_side = desc.rect.width().min(desc.rect.height()).max(6.0);
    let center = desc.rect.center();

    match desc.state {
        UpdateStatusBadgeState::Hidden => {}
        UpdateStatusBadgeState::AvailableDot => {
            // 可用更新属于被动提示（ADR-0121）：强调色小圆点 + 半透明强调色光环，
            // 不使用 ERROR 红、不做周期动画；悬停/按下只让光环每侧外扩 3dp 作为轻微邀请，
            // 从而把「细小的不一致」控制在既能被注意到、又不会打断注意力的范围。
            let hovered = matches!(state.phase, PointerPhase::Hovered | PointerPhase::Pressed);
            let dot_size = if desc.compact_dot {
                (min_side * 0.35).clamp(6.0, 8.0)
            } else {
                (min_side * 0.60).clamp(7.0, 10.0)
            }
            .min(min_side);
            // 静止态光环每侧 2dp，悬停态每侧 5dp，差值恒为 3dp；超出槽位时按槽位夹紧。
            let halo_size = (dot_size + if hovered { 10.0 } else { 4.0 })
                .min(min_side)
                .max(dot_size);
            let halo_r = Rect::new(
                center.x - halo_size * 0.5,
                center.y - halo_size * 0.5,
                halo_size,
                halo_size,
            );
            let dot_r = Rect::new(
                center.x - dot_size * 0.5,
                center.y - dot_size * 0.5,
                dot_size,
                dot_size,
            );
            primitives.push(surface(halo_r, halo_size * 0.5, Token::ACCENT_SOFT, desc.z));
            primitives.push(surface(dot_r, dot_size * 0.5, Token::ACCENT, desc.z + 1));
        }
        UpdateStatusBadgeState::Downloading { progress, phase } => {
            // 严格使用单图元解析圆弧 `arc_stroke` 绘制底轨与进度弧，描边线宽随尺寸按比例缩放。
            let thickness = (min_side * 0.14).clamp(1.5, 4.0);
            let radius = (min_side * 0.5 - thickness * 0.5 - 1.0).max(2.0);
            let c = [center.x, center.y];

            arc_stroke(
                c,
                radius,
                0.0,
                TAU,
                thickness,
                Token::SURFACE_SUNKEN,
                1.0,
                desc.z,
                &mut primitives,
                &mut payloads,
            );

            let (start_angle, sweep_angle) = match progress {
                Some(p) => {
                    let clamped = p.clamp(0.0, 1.0);
                    // 从 12 点钟方向顺时针推进，保证极小非零进度也可见微弧。
                    let sweep = if clamped > 0.0 {
                        (clamped * TAU).max(0.18)
                    } else {
                        0.0
                    };
                    (-FRAC_PI_2, sweep)
                }
                None => {
                    let start = -FRAC_PI_2 + phase.rem_euclid(1.0) * TAU;
                    (start, TAU * 0.30)
                }
            };
            if sweep_angle > 0.0 {
                arc_stroke(
                    c,
                    radius,
                    start_angle,
                    sweep_angle,
                    thickness,
                    Token::ACCENT,
                    1.0,
                    desc.z + 1,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
        UpdateStatusBadgeState::ReadyToRestart => {
            let size = if desc.compact_dot {
                (min_side * 0.65).clamp(8.0, 12.0)
            } else {
                min_side
            };
            let badge_r = Rect::new(center.x - size * 0.5, center.y - size * 0.5, size, size);
            primitives.push(surface(badge_r, size * 0.5, Token::SUCCESS, desc.z));
            if !desc.compact_dot && size >= 12.0 {
                let s = size * 0.22;
                let stroke = (size * 0.10).clamp(1.2, 2.4);
                curve_stroke(
                    [center.x - s, center.y + s * 0.1],
                    [center.x - s * 0.2, center.y + s * 0.85],
                    stroke,
                    Token::ON_PRIMARY,
                    desc.z + 1,
                    &mut primitives,
                    &mut payloads,
                );
                curve_stroke(
                    [center.x - s * 0.2, center.y + s * 0.85],
                    [center.x + s * 1.15, center.y - s * 0.75],
                    stroke,
                    Token::ON_PRIMARY,
                    desc.z + 1,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
        UpdateStatusBadgeState::Failed => {
            let size = if desc.compact_dot {
                (min_side * 0.65).clamp(8.0, 12.0)
            } else {
                min_side
            };
            let badge_r = Rect::new(center.x - size * 0.5, center.y - size * 0.5, size, size);
            primitives.push(surface(badge_r, size * 0.5, Token::ERROR, desc.z));
            if !desc.compact_dot && size >= 12.0 {
                let s = size * 0.20;
                let stroke = (size * 0.10).clamp(1.2, 2.4);
                curve_stroke(
                    [center.x - s, center.y - s],
                    [center.x + s, center.y + s],
                    stroke,
                    Token::ON_PRIMARY,
                    desc.z + 1,
                    &mut primitives,
                    &mut payloads,
                );
                curve_stroke(
                    [center.x + s, center.y - s],
                    [center.x - s, center.y + s],
                    stroke,
                    Token::ON_PRIMARY,
                    desc.z + 1,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
    }

    if !label_glyphs.is_empty() {
        let ink = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        glyphs(
            label_glyphs,
            ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    let focus_visual =
        (state.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, min_side * 0.5));

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(Role::Status, desc.a11y_label(), desc.rect)
        .with_live(Live::Polite)
        .clickable()
        .disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    }
}
