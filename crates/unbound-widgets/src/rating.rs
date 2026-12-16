//! 星级评分控件，支持整星/半星精度与只读模式。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_anim::{
    CooldownToken, DurationToken, EasingToken, EnterDelayToken, IconMotionSlot, IconMotionSpec,
    IconMotionTier, InterruptPolicy, MotionCategory, OneShotPlayback, OneShotTrigger,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, IconDrawCommand, IconMotionBinding, PointerPhase, TextCtx, WidgetOutput};

const MAX_STARS: usize = 5;
/// 实心星形符号字体码点（WinUI 3 `SolidStar` `U+E735`）。
pub const RATING_STAR_FILLED_GLYPH: &str = "\u{E735}";
/// 空心星形符号字体码点（WinUI 3 `OutlineStar` `U+E734`）。
pub const RATING_STAR_OUTLINE_GLYPH: &str = "\u{E734}";

/// [`RatingDesc`] 的交互状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RatingState {
    /// 当前评分（`0.0..=5.0`，步进 `0.5` 或 `1.0`）。
    pub value: f32,
    /// 悬停时的预览分值。
    pub hover_value: Option<f32>,
}

/// [`Rating`] 的描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RatingDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 当前评分（`0.0..=5.0`）。
    pub value: f32,
    /// 是否允许半星步进。
    pub allow_half: bool,
    /// 只读展示模式。
    pub read_only: bool,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl RatingDesc {
    /// 创建星级评分描述符。
    #[must_use]
    pub fn new(rect: Rect, value: f32) -> Self {
        Self {
            rect,
            value: value.clamp(0.0, MAX_STARS as f32),
            allow_half: true,
            read_only: false,
            label: "Rating".to_owned(),
            z: 600,
        }
    }
}

/// 输出结构稳定的 5 星评分控件（使用 [`FluentIcon::StarFilled`] / [`FluentIcon::Star`] 矢量星形，
/// 跨全部交互态保持图元数恒定）。
#[must_use]
pub fn emit_rating(node: u64, desc: &RatingDesc, state: ControlState) -> WidgetOutput {
    emit_rating_inner(node, desc, state, None)
}

/// 输出结构稳定的 5 星评分控件，优先使用平台感知符号字体（`U+E735` / `U+E734`），
/// 当无可用符号字体时自动回退 [`FluentIcon::StarFilled`] / [`FluentIcon::Star`] 矢量星形。
#[must_use]
pub fn render_rating_with_text(
    node: u64,
    desc: &RatingDesc,
    state: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    emit_rating_inner(node, desc, state, Some(text_ctx))
}

fn emit_rating_inner(
    node: u64,
    desc: &RatingDesc,
    state: ControlState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(64);
    let mut payloads = Vec::with_capacity(64);
    let mut icons = Vec::with_capacity(MAX_STARS);

    let hovered = state.phase == PointerPhase::Hovered;
    // WinUI RatingControl 自身无实心面板，只在悬停时叠 SubtleFillColorSecondary。
    primitives.push(outlined(
        desc.rect,
        4.0, // ControlCornerRadius = 4
        if hovered {
            Token::HOVER
        } else {
            Token::CARD_BG // CardBackgroundFillColorDefault
        },
        if state.focused {
            Token::FOCUS_RING
        } else {
            Token::CARD_BORDER // CardStrokeColorDefault
        },
        1.0,
        0.0,
        desc.z,
    ));

    // RatingControlItemSpacing = 8；ActualRatingFontSize = 32 / 2 = 16。
    let gap = 8.0;
    let sz = ((desc.rect.width() - gap * (MAX_STARS + 1) as f32) / MAX_STARS as f32)
        .min(desc.rect.height() - 8.0)
        .clamp(12.0, 16.0);
    let y = desc.rect.origin.y + (desc.rect.height() - sz) * 0.5;
    for i in 0..MAX_STARS {
        let r = Rect::new(desc.rect.origin.x + gap + i as f32 * (sz + gap), y, sz, sz);
        // 是否实心星仅由分值与半星配置决定，确保跨 24 种交互态图元数恒定。
        let filled = desc.value >= i as f32 + 1.0
            || (desc.allow_half && desc.value >= i as f32 + 0.5);
        let star_tok = if state.disabled {
            if desc.value >= i as f32 + 0.5 {
                Token::TEXT_DISABLED // RatingControlDisabledSelectedForeground = TextFillColorDisabled
            } else {
                Token::DISABLED
            }
        } else if desc.value >= i as f32 + 1.0 {
            Token::PRIMARY // RatingControlSelectedForeground = AccentFillColorDefault
        } else if desc.allow_half && desc.value >= i as f32 + 0.5 {
            Token::PRIMARY_SOFT // 半星沿用强调色，WinUI 以同一画刷裁剪 50%
        } else {
            Token::TEXT_SECONDARY // RatingControlUnselectedForeground = TextFillColorSecondary
        };
        let glyph = if filled {
            RATING_STAR_FILLED_GLYPH
        } else {
            RATING_STAR_OUTLINE_GLYPH
        };
        let shaped = text_ctx
            .as_deref_mut()
            .and_then(|ctx| ctx.shape_symbol_glyph(glyph, r, sz));
        if let Some(quads) = shaped {
            emit_glyphs(&quads, star_tok, desc.z + 1, &mut primitives, &mut payloads);
        } else {
            let icon = if filled {
                FluentIcon::StarFilled
            } else {
                FluentIcon::Star
            };
            let suppressed = state.disabled || desc.read_only;
            let star_slot = if suppressed {
                IconMotionSlot::new(IconMotionTier::M0)
            } else {
                IconMotionSlot::new(IconMotionTier::M3)
            };
            let star_spec = IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PingPong,
                duration: DurationToken::Short,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            };
            let star_binding = IconMotionBinding::new(i as u16, star_slot, star_spec)
                .with_state_target(if filled { 1.0 } else { 0.0 });
            icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(icon),
                    r,
                    sz,
                    IconRenderOptions::new(star_tok)
                        .with_disabled(state.disabled)
                        .with_z(desc.z + 1),
                )
                .with_motion_slot(star_binding),
            );
        }
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    let interactive = !state.disabled && !desc.read_only;
    let hit = interactive.then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y_label = if desc.label.is_empty() {
        "Rating".to_owned()
    } else {
        desc.label.clone()
    };
    let step = if desc.allow_half { 0.5 } else { 1.0 };
    let mut a11y = A11yNode::new(Role::Slider, a11y_label, desc.rect)
        .disabled(state.disabled)
        .read_only(desc.read_only)
        .with_value(format!("{:.1}", desc.value))
        .with_numeric_value(f64::from(desc.value))
        .with_numeric_range(0.0, 5.0, Some(step));
    if interactive {
        a11y = a11y.clickable();
        a11y.actions.insert(A11yAction::Increment);
        a11y.actions.insert(A11yAction::Decrement);
        a11y.actions.insert(A11yAction::SetValue);
    }

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: interactive,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_renderer::IconEmitContext;
    use unbound_gpu::data::GpuTransform;
    use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconAtlas, IconMotionRig};

    #[test]
    fn rating_stars_bind_m3_star_pop_and_suppress_when_disabled_or_read_only() {
        let desc = RatingDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), 3.0);

        // 正常态：5 颗星绑定 M3 专属槽位（过冲硬钳制 <= 8%），且 FluentIcon::Star / StarFilled 命中 StarPop Rig。
        let normal = emit_rating(1, &desc, ControlState::default());
        assert_eq!(normal.icons.len(), MAX_STARS);
        assert!(IconMotionTier::M3.limits().max_overshoot <= 0.08 + 1e-6);
        assert_eq!(
            FluentIcon::Star.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
        );
        assert_eq!(
            FluentIcon::StarFilled.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
        );
        for (i, cmd) in normal.icons.iter().enumerate() {
            let binding = cmd.motion_slot.expect("rating star must bind motion slot");
            assert_eq!(binding.slot_id, i as u16);
            assert_eq!(binding.max_tier(), IconMotionTier::M3);
            assert_eq!(binding.state_target, Some(if i < 3 { 1.0 } else { 0.0 }));
        }

        // 禁用态：全部星星强制归零 M0。
        let disabled = emit_rating(
            1,
            &desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
        );
        for cmd in &disabled.icons {
            let binding = cmd.motion_slot.expect("disabled star keeps slot");
            assert!(binding.slot.is_silent());
            assert_eq!(binding.max_tier(), IconMotionTier::M0);
        }

        // 只读态：本体交互强制归零 M0。
        let mut ro_desc = desc.clone();
        ro_desc.read_only = true;
        let read_only = emit_rating(1, &ro_desc, ControlState::default());
        for cmd in &read_only.icons {
            let binding = cmd.motion_slot.expect("read_only star keeps slot");
            assert!(binding.slot.is_silent());
            assert_eq!(binding.max_tier(), IconMotionTier::M0);
        }

        // reduced_motion 下 StarPop 瞬切静息态，且解析图元数跨态恒定。
        assert_eq!(
            AnimatedIconSource::new(AnimatedIconPreset::StarPop, 0.5).effective_progress(true),
            0.0
        );
        let mut atlas = IconAtlas::new();
        let mut out_normal = normal;
        let mut out_disabled = disabled;
        let mut out_ro = read_only;
        IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut out_normal, &mut vec![GpuTransform::IDENTITY]);
        IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut out_disabled, &mut vec![GpuTransform::IDENTITY]);
        IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut out_ro, &mut vec![GpuTransform::IDENTITY]);
        assert_eq!(out_normal.primitives.len(), out_disabled.primitives.len());
        assert_eq!(out_normal.primitives.len(), out_ro.primitives.len());
    }
}
