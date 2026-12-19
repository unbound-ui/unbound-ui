//! TeachingTip：带 Tail 尖角的引导气泡。
//!
//! 完整形态包含：圆角卡片、指向目标的小尖角、标题与正文、主 / 次操作按钮与右上角
//! 关闭按钮。所有部件始终输出，关闭与禁用只通过令牌与命中区域表达，不改变图元数量。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use unbound_gpu::data::GpuClipNode;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};

use crate::button::BUTTON_LAYER;
use crate::icon_renderer::IconDrawCommand;
use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::{ControlState, PointerPhase, WidgetOutput};

const TEACHING_TIP_CONTENT_CLIP_IDX: u32 = 0;
const TEACHING_TIP_CLOSE_ICON_SIZE: f32 = 12.0;

/// 卡片圆角。对齐 WinUI `OverlayCornerRadius = 8`（TeachingTip 的 CornerRadius）。
pub const TEACHING_TIP_RADIUS: f32 = 8.0;
/// 尖角尺寸。
pub const TEACHING_TIP_TAIL: f32 = 10.0;
/// 操作按钮高度。
pub const TEACHING_TIP_BUTTON_HEIGHT: f32 = 28.0;
/// 关闭按钮边长。
pub const TEACHING_TIP_CLOSE: f32 = 16.0;
/// 引导气泡阴影模糊半径。对齐 WinUI 3 `FlyoutElevation`（24px 解析阴影）。
pub const TEACHING_TIP_SHADOW: f32 = OverlayElevationTier::Flyout.shadow_radius();
/// 引导气泡外描边厚度。对齐 WinUI 3 `SurfaceStroke`（1px 微描边）。
pub const TEACHING_TIP_BORDER_WIDTH: f32 = 1.0;

/// 尖角所在的边。
///
/// 尖角表示气泡指向目标的方向，因此 `Top` 意味着尖角位于卡片上沿、指向更上方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TeachingTipTail {
    /// 尖角居中于卡片上沿。
    #[default]
    Top,
    /// 尖角居中于卡片下沿。
    Bottom,
    /// 尖角居中于卡片左沿。
    Left,
    /// 尖角居中于卡片右沿。
    Right,
}

/// 引导气泡描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TeachingTipDesc {
    /// 卡片矩形（不含尖角）。
    pub rect: Rect,
    /// 尖角所在的边。
    pub tail: TeachingTipTail,
    /// 标题文本。
    pub title: String,
    /// 正文文本。
    pub body: String,
    /// 主操作按钮文本。
    pub primary_label: String,
    /// 次操作按钮文本。
    pub secondary_label: Option<String>,
    /// 是否显示关闭按钮。
    pub closable: bool,
    /// 圆角半径。
    pub radius: f32,
    /// 禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl TeachingTipDesc {
    /// 创建带标题与正文的引导气泡。
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            rect,
            tail: TeachingTipTail::Top,
            title: title.into(),
            body: body.into(),
            primary_label: "Got it".to_owned(),
            secondary_label: None,
            closable: true,
            radius: TEACHING_TIP_RADIUS,
            disabled: false,
            z: 780,
        }
    }

    /// 指定尖角方向。
    #[must_use]
    pub fn tail(mut self, tail: TeachingTipTail) -> Self {
        self.tail = tail;
        self
    }

    /// 设置主 / 次操作按钮文本。
    #[must_use]
    pub fn with_actions(
        mut self,
        primary: impl Into<String>,
        secondary: impl Into<String>,
    ) -> Self {
        self.primary_label = primary.into();
        self.secondary_label = Some(secondary.into());
        self
    }

    /// 隐藏关闭按钮。
    #[must_use]
    pub fn without_close(mut self) -> Self {
        self.closable = false;
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 尖角矩形。
    #[must_use]
    pub fn tail_rect(&self) -> Rect {
        let half = TEACHING_TIP_TAIL * 0.5;
        match self.tail {
            TeachingTipTail::Top => Rect::new(
                self.rect.center().x - half,
                self.rect.origin.y - half.max(0.0),
                TEACHING_TIP_TAIL,
                half,
            ),
            TeachingTipTail::Bottom => Rect::new(
                self.rect.center().x - half,
                self.rect.max().y,
                TEACHING_TIP_TAIL,
                half,
            ),
            TeachingTipTail::Left => Rect::new(
                self.rect.origin.x - half,
                self.rect.center().y - half,
                half,
                TEACHING_TIP_TAIL,
            ),
            TeachingTipTail::Right => Rect::new(
                self.rect.max().x,
                self.rect.center().y - half,
                half,
                TEACHING_TIP_TAIL,
            ),
        }
    }

    /// 关闭按钮矩形。
    #[must_use]
    pub fn close_rect(&self) -> Rect {
        Rect::new(
            self.rect.max().x - TEACHING_TIP_CLOSE - 8.0,
            self.rect.origin.y + 8.0,
            TEACHING_TIP_CLOSE,
            TEACHING_TIP_CLOSE,
        )
    }

    /// 主操作按钮矩形。
    #[must_use]
    pub fn primary_rect(&self) -> Rect {
        let width = 84.0_f32.min(self.rect.width() * 0.5);
        Rect::new(
            self.rect.max().x - width - 12.0,
            self.rect.max().y - TEACHING_TIP_BUTTON_HEIGHT - 12.0,
            width.max(0.0),
            TEACHING_TIP_BUTTON_HEIGHT,
        )
    }

    /// 次操作按钮矩形；没有次操作时返回零尺寸矩形。
    #[must_use]
    pub fn secondary_rect(&self) -> Rect {
        let primary = self.primary_rect();
        let width = 76.0_f32.min(self.rect.width() * 0.5);
        Rect::new(
            primary.origin.x - width - 8.0,
            primary.origin.y,
            if self.secondary_label.is_some() {
                width.max(0.0)
            } else {
                0.0
            },
            TEACHING_TIP_BUTTON_HEIGHT,
        )
    }
}

/// 输出引导气泡的图元、命中区域与语义节点。
#[must_use]
pub fn emit_teaching_tip(
    node: u64,
    desc: &TeachingTipDesc,
    control: ControlState,
    text_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;

    let mut primitives = Vec::with_capacity(5 + text_glyphs.len());
    let mut payloads = Vec::with_capacity(text_glyphs.len());

    // 1. 气泡卡片表面、1px 微描边与 24px 海拔阴影统一交由 `SurfaceChrome::overlay` 解析。
    let mut chrome = SurfaceChrome::overlay(rect, z)
        .with_node(node)
        .with_radius(desc.radius)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_border_width(TEACHING_TIP_BORDER_WIDTH);
    if disabled {
        chrome = chrome
            .with_fill_token(Token::CONTROL_DISABLED_BG)
            .with_border_token(Token::CONTROL_DISABLED_BORDER)
            .with_opacity(crate::WINUI_DISABLED_OPACITY);
    } else if hovered {
        chrome = chrome.with_border_token(Token::FOCUS_RING);
    }
    // 2. 尖角底板同步经由 `SurfaceChrome::overlay` 解析，避免手写静态 `Token::OVERLAY_BG`。
    let tail_node = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x7A11;
    let mut tail_chrome = SurfaceChrome::overlay(desc.tail_rect(), z + 1)
        .with_node(tail_node)
        .with_radius(2.0)
        .with_shadow(0.0)
        .with_border_width(0.0);
    if disabled {
        tail_chrome = tail_chrome
            .with_fill_token(Token::CONTROL_DISABLED_BG)
            .with_opacity(crate::WINUI_DISABLED_OPACITY);
    }
    primitives.push(outlined(
        desc.primary_rect(),
        4.0,
        if disabled {
            Token::CONTROL_DISABLED_BG
        } else {
            Token::PRIMARY
        },
        Token::NONE,
        0.0,
        0.0,
        z + 2,
    ));
    primitives.push(outlined(
        desc.secondary_rect(),
        4.0,
        Token::NONE,
        if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else {
            Token::CONTROL_STROKE
        },
        if desc.secondary_label.is_some() {
            1.0
        } else {
            0.0
        },
        0.0,
        z + 3,
    ));
    primitives.push(outlined(
        desc.close_rect(),
        3.0,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        z + 4,
    ));
    let mut icons = Vec::new();
    if desc.closable {
        let close_icon_color = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Close),
            desc.close_rect(),
            TEACHING_TIP_CLOSE_ICON_SIZE,
            IconRenderOptions::new(close_icon_color)
                .with_disabled(disabled)
                .with_z(z + 5),
        ));
    }

    let clip_left = (rect.origin.x + 4.0).min(rect.max().x);
    let clip_right = (rect.max().x - 4.0).max(clip_left);
    let clip_top = (rect.origin.y + 4.0).min(rect.max().y);
    let clip_bottom = (rect.max().y - 4.0).max(clip_top);
    let clips = vec![GpuClipNode::from_aabb([
        clip_left,
        clip_top,
        clip_right,
        clip_bottom,
    ])];

    let glyph_start = primitives.len();
    emit_glyphs(
        text_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 5,
        &mut primitives,
        &mut payloads,
    );
    for prim in &mut primitives[glyph_start..] {
        prim.clip_idx = TEACHING_TIP_CONTENT_CLIP_IDX;
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        clips,
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Group, desc.title.clone(), rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(chrome)
    .with_surface(tail_chrome);

    if !disabled {
        let primary_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x800;
        out.with_sub_control(
            primary_key,
            HitRegion::new(
                primary_key,
                BUTTON_LAYER,
                u32::from(z) + 2,
                desc.primary_rect(),
            )
            .with_cursor(CursorKind::Pointer),
            A11yNode::new(
                Role::Button,
                desc.primary_label.clone(),
                desc.primary_rect(),
            )
            .clickable(),
            true,
        );
        if let Some(secondary) = &desc.secondary_label {
            let key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x801;
            out.with_sub_control(
                key,
                HitRegion::new(key, BUTTON_LAYER, u32::from(z) + 3, desc.secondary_rect())
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, secondary.clone(), desc.secondary_rect()).clickable(),
                true,
            );
        }
        if desc.closable {
            let key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x802;
            out.with_sub_control(
                key,
                HitRegion::new(key, BUTTON_LAYER, u32::from(z) + 4, desc.close_rect())
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(
                    Role::Button,
                    crate::BuiltinWidgetLabels::current().close,
                    desc.close_rect(),
                )
                .clickable(),
                true,
            );
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_theme::SurfaceStyle;

    fn desc() -> TeachingTipDesc {
        TeachingTipDesc::new(
            Rect::new(40.0, 40.0, 300.0, 160.0),
            "New feature",
            "Frame pacing now adapts to display refresh.",
        )
        .with_actions("Try it", "Later")
    }

    #[test]
    fn the_tail_sticks_out_of_the_card() {
        let d = desc();
        let tail = d.tail_rect();
        assert!(tail.max().y <= d.rect.origin.y);
        assert!((tail.center().x - d.rect.center().x).abs() < 1e-4);
    }

    #[test]
    fn the_buttons_sit_inside_the_card() {
        let d = desc();
        assert!(d.rect.contains_rect(&d.primary_rect()));
        assert!(d.rect.contains_rect(&d.secondary_rect()));
        assert!(d.secondary_rect().max().x <= d.primary_rect().origin.x);
    }

    #[test]
    fn a_tip_without_secondary_has_no_secondary_hit() {
        let d = TeachingTipDesc::new(Rect::new(0.0, 0.0, 300.0, 160.0), "Title", "Body");
        let output = emit_teaching_tip(1, &d, ControlState::default(), &mut []);
        // 主按钮与关闭按钮各一个子命中区域。
        assert_eq!(output.sub_hits.len(), 2);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_teaching_tip(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn card_and_tail_use_surface_chrome_overlay_and_respond_to_surface_style() {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole};
        use unbound_theme::ThemeKind;

        let d = desc();
        let output = emit_teaching_tip(11, &d, ControlState::default(), &mut []);
        assert_eq!(
            output.surfaces.len(),
            2,
            "card + tail must both use SurfaceChrome::overlay"
        );
        assert!(
            output
                .surfaces
                .iter()
                .all(|s| s.role == SurfaceRole::Overlay && s.fill_override.is_none())
        );
        assert!(
            !output
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::OVERLAY_BG.raw()))
        );

        // Acrylic：卡片与尖角均走统一材质通道并产生背板模糊请求与半透明底板。
        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(
            11,
            emit_teaching_tip(11, &d, ControlState::default(), &mut []),
        );
        assert!(!acrylic.backdrops.is_empty());
        assert!(acrylic.primitives[0].opacity() < 1.0);

        // Translucent：无背板模糊请求，保留半透明底板。
        let mut translucent = SceneCollector::default();
        translucent.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Translucent,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        translucent.push(
            11,
            emit_teaching_tip(11, &d, ControlState::default(), &mut []),
        );
        assert!(translucent.backdrops.is_empty());
        assert!(translucent.primitives[0].opacity() < 1.0);

        // Flat：无背板模糊请求，不透明且海拔阴影归零。
        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(
            11,
            emit_teaching_tip(11, &d, ControlState::default(), &mut []),
        );
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        // HighContrast 与关闭系统透明：均降级为无模糊不透明实色表面。
        for ctx in [
            SurfaceContext {
                theme: ThemeKind::HighContrast,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            },
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: false,
                ..SurfaceContext::default()
            },
        ] {
            let mut collector = SceneCollector::default();
            collector.set_surface_context(ctx);
            collector.push(
                11,
                emit_teaching_tip(11, &d, ControlState::default(), &mut []),
            );
            assert!(collector.backdrops.is_empty());
            assert_eq!(collector.primitives[0].opacity(), 1.0);
        }
    }

    #[test]
    fn close_icon_and_glyph_hardware_clip_are_emitted() {
        let d = desc();
        let raw_glyphs = [GlyphQuad {
            rect: Rect::new(50.0, 50.0, 12.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let out = emit_teaching_tip(42, &d, ControlState::default(), &mut raw_glyphs.clone());
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::Close));
        assert!(d.close_rect().contains_rect(&out.icons[0].rect));

        assert_eq!(out.clips.len(), 1);
        let [min_x, min_y, max_x, max_y] = out.clips[0].aabb_clip;
        assert!(min_x >= d.rect.origin.x);
        assert!(min_y >= d.rect.origin.y);
        assert!(max_x <= d.rect.max().x);
        assert!(max_y <= d.rect.max().y);

        let glyph_start = out.primitives.len() - raw_glyphs.len();
        assert!(
            out.primitives[glyph_start..]
                .iter()
                .all(|p| p.clip_idx == TEACHING_TIP_CONTENT_CLIP_IDX
                    && p.clip_idx != unbound_gpu::data::CLIP_NONE)
        );

        let no_close = desc().without_close();
        let out_no_close = emit_teaching_tip(43, &no_close, ControlState::default(), &mut []);
        assert!(out_no_close.icons.is_empty());
    }
}
