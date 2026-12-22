//! 统一分层背景与云母合成宿主（Layered Background + Mica Host）。
//!
//! 职责：将窗口底层后景材质（原生 DWM 与自绘 [`MicaBackdrop`] 回退）、上层背景内容
//! （纯色、图片、幻灯片、实时动效 `LiveMotion`、视频）与前景可读性薄纱收敛到单一管线，
//! 并同步产出结构化的 [`BackdropDegradationReason`] 供设置页内联展示。
//!
//! 设计红线：
//! - 默认 `BackgroundMode::None` 透出底层云母/后景材质，严禁在非 `SolidColor` 模式下
//!   绘制硬编码 `alpha = 1.0` 的不透明底板遮死云母；
//! - 绝不擅自改写用户显式持久化的 `opacity = 1.0`：当 `mode != BackgroundMode::None`
//!   且 `opacity >= 1.0` 时，自动挂起底层 DWM 合成开销并通过
//!   [`BackdropDegradationReason::OccludedByOpaqueContent`] 向用户透明解释原因。

use unbound_backdrop::{
    BackdropDegradationReason, BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource,
    FallbackReason, MaterialKind, PixelRect, UnavailableReason, primary_screen_rect,
    primary_screen_scale,
};
use unbound_math::{Color, Rect};
use unbound_settings_core::BackdropPreference;
use unbound_theme::{
    BackgroundMode, BackgroundSettings, ThemeKind, compute_readability_scrim,
    resolve_effective_backdrop_preference_layered,
};

use crate::appearance::AppearanceCaps;
use crate::backdrop::MicaBackdrop;
use crate::{AppEventSender, ViewBuilder, mix_key};

/// 将设置层的 [`BackdropPreference`] 映射为后景计划层的 [`BackdropSelection`]。
///
/// 默认使用 [`BackdropSource::Auto`]，确保原生 DWM 可用时走系统原生通道、
/// 不可用时平滑回退至 [`MicaBackdrop`] 自绘云母而不退化成死板纯色。
#[must_use]
pub const fn backdrop_preference_to_selection(preference: BackdropPreference) -> BackdropSelection {
    match preference {
        BackdropPreference::None | BackdropPreference::Transparent => {
            BackdropSelection::new(MaterialKind::None, BackdropSource::Auto)
        }
        BackdropPreference::System => {
            BackdropSelection::new(MaterialKind::FollowSystem, BackdropSource::Auto)
        }
        BackdropPreference::Mica => {
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto)
        }
        BackdropPreference::Tabbed => {
            BackdropSelection::new(MaterialKind::MicaAlt, BackdropSource::Auto)
        }
        BackdropPreference::Acrylic => {
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::Auto)
        }
    }
}

/// 综合用户请求的材质偏好、主题、系统透明策略、上层背景配置与 [`BackdropPlan`]
/// 推导出结构化退化原因（6 态，零自由文本拼装）。
///
/// 仅当用户显式请求了非 `None` / 非 `Transparent` 材质时返回 `Some(reason)`。
#[must_use]
pub fn derive_backdrop_degradation_reason(
    requested_preference: BackdropPreference,
    background: &BackgroundSettings,
    theme: ThemeKind,
    system_transparency_enabled: bool,
    premultiplied_alpha_supported: bool,
    plan: &BackdropPlan,
) -> Option<BackdropDegradationReason> {
    if matches!(
        requested_preference,
        BackdropPreference::None | BackdropPreference::Transparent
    ) {
        return None;
    }
    if matches!(theme, ThemeKind::HighContrast) {
        return Some(BackdropDegradationReason::HighContrast);
    }
    if !system_transparency_enabled {
        return Some(BackdropDegradationReason::SystemTransparencyDisabled);
    }
    if !matches!(background.mode, BackgroundMode::None)
        && background.clamped_opacity() >= 1.0 - f32::EPSILON
    {
        return Some(BackdropDegradationReason::OccludedByOpaqueContent);
    }
    if matches!(
        plan.unavailable,
        Some(UnavailableReason::PremultipliedAlphaUnsupported)
    ) || (!premultiplied_alpha_supported && plan.source != BackdropSource::SelfDrawn)
    {
        return Some(BackdropDegradationReason::PremultipliedAlphaUnavailable);
    }
    match plan.fallback {
        Some(FallbackReason::NoSelfDrawnVariant { .. }) => {
            Some(BackdropDegradationReason::NoSelfDrawnVariant)
        }
        Some(FallbackReason::NativeUnavailable { .. }) => {
            Some(BackdropDegradationReason::NativeUnavailable)
        }
        None => {
            if plan.unavailable.is_some() {
                Some(BackdropDegradationReason::NativeUnavailable)
            } else {
                None
            }
        }
    }
}

/// 分层背景宿主同步输入（纯值，无系统调用）。
#[derive(Copy, Clone, Debug)]
pub struct LayeredBackgroundInputs<'a> {
    /// 用户持久化的窗口后景材质偏好。
    pub backdrop_preference: BackdropPreference,
    /// 用户持久化的后景效果强度（`0.0..=1.0`）。
    pub backdrop_strength: f32,
    /// 托管背景配置节（直接嵌入，禁止手工投影）。
    pub background: &'a BackgroundSettings,
    /// 当前解析生效的主题类型。
    pub theme: ThemeKind,
    /// 操作系统全局透明效果开关。
    pub system_transparency_enabled: bool,
    /// 当前窗口与渲染管线能力。
    pub caps: AppearanceCaps,
    /// 窗口在桌面坐标系中的物理矩形（用于自绘云母 UV 裁切）。
    pub window_screen_rect: Option<PixelRect>,
    /// 窗口当前是否处于激活前景态。
    pub window_active: bool,
}

/// 单帧分层背景合成计划（供窗口清屏、根背景绘制、LiveMotion 激活与设置页退化提示统一消费）。
#[derive(Clone, Debug, PartialEq)]
pub struct LayeredBackgroundFrame {
    /// 经双层叠加规则解析后的运行期生效后景材质偏好。
    pub effective_backdrop: BackdropPreference,
    /// 后景计划（含清屏 Alpha、DWM 材质请求、自绘纹理参数与 UV）。
    pub plan: BackdropPlan,
    /// 根背景是否必须透明以透出底层云母或 GPU LiveMotion Pass。
    pub root_background_transparent: bool,
    /// 上层实时动效（LiveMotion）是否处于活跃可见状态。
    pub live_motion_active: bool,
    /// 纯色模式上层叠色与不透明度（仅 `BackgroundMode::SolidColor` 且 `opacity > 0.001` 时为 `Some`）。
    pub solid_overlay: Option<([u8; 4], f32)>,
    /// 自定义媒体模式下的前景可读性保护薄纱（颜色与不透明度）。
    pub readability_scrim: Option<(Color, f32)>,
    /// 结构化后景退化原因（`None` 表示后景按预期生效，零退化）。
    pub degradation_reason: Option<BackdropDegradationReason>,
}

/// 统一分层背景与云母合成宿主。
///
/// 封装 [`MicaBackdrop`] 自绘云母回退、双层后景计划推导、退化原因计算与上层按 `opacity` 混合，
/// 供所有桌面应用宿主直接复用，消除各应用手写背景底板导致的云母遮挡与状态漂移。
#[derive(Debug, Default)]
pub struct LayeredBackgroundHost {
    mica: MicaBackdrop,
    last_plan: Option<BackdropPlan>,
}

impl LayeredBackgroundHost {
    /// 创建新的分层背景合成宿主。
    #[must_use]
    pub fn new() -> Self {
        Self {
            mica: MicaBackdrop::new(),
            last_plan: None,
        }
    }

    /// 只读访问内置自绘云母背板。
    #[must_use]
    pub fn mica(&self) -> &MicaBackdrop {
        &self.mica
    }

    /// 可变访问内置自绘云母背板（用于壁纸变更失效通知等）。
    pub fn mica_mut(&mut self) -> &mut MicaBackdrop {
        &mut self.mica
    }

    /// 仅推导本帧分层背景计划（不触发异步纹理生成，适合无头单元测试与纯值推导）。
    #[must_use]
    pub fn evaluate(&self, inputs: LayeredBackgroundInputs<'_>) -> LayeredBackgroundFrame {
        let opacity = inputs.background.clamped_opacity();
        let effective_backdrop = resolve_effective_backdrop_preference_layered(
            inputs.background.mode,
            opacity,
            inputs.backdrop_preference,
            inputs.theme,
            inputs.system_transparency_enabled,
        );
        let selection = backdrop_preference_to_selection(effective_backdrop);
        let plan = BackdropPlan::derive(BackdropInputs {
            selection,
            windows_build: inputs.caps.windows_build,
            premultiplied_alpha_supported: inputs.caps.premultiplied_alpha_supported,
            accent_policy_export: inputs.caps.accent_policy_export,
            accent_tint_argb: 0,
            window_screen_rect: inputs.window_screen_rect,
            primary_screen_rect: primary_screen_rect(),
            primary_screen_scale: primary_screen_scale(),
            dark: matches!(inputs.theme, ThemeKind::Dark | ThemeKind::HighContrast),
            self_drawn_ready: self.mica.visible(),
            strength: inputs.backdrop_strength,
            window_active: inputs.window_active,
        });

        let live_motion_active =
            inputs.background.mode == BackgroundMode::LiveMotion && opacity > 0.001;
        let root_background_transparent = plan.root_background_transparent || live_motion_active;

        let solid_overlay =
            if inputs.background.mode == BackgroundMode::SolidColor && opacity > 0.001 {
                let rgb = inputs.background.solid_color & 0x00FF_FFFF;
                Some((
                    [
                        ((rgb >> 16) & 0xFF) as u8,
                        ((rgb >> 8) & 0xFF) as u8,
                        (rgb & 0xFF) as u8,
                        255,
                    ],
                    opacity,
                ))
            } else {
                None
            };

        let scrim_strength = inputs.background.effective_scrim_strength();
        let readability_scrim = if scrim_strength > 0.001 {
            Some(compute_readability_scrim(
                inputs.theme,
                inputs.system_transparency_enabled,
                scrim_strength,
            ))
        } else {
            None
        };

        let degradation_reason = derive_backdrop_degradation_reason(
            inputs.backdrop_preference,
            inputs.background,
            inputs.theme,
            inputs.system_transparency_enabled,
            inputs.caps.premultiplied_alpha_supported,
            &plan,
        );

        LayeredBackgroundFrame {
            effective_backdrop,
            plan,
            root_background_transparent,
            live_motion_active,
            solid_overlay,
            readability_scrim,
            degradation_reason,
        }
    }

    /// 同步后景计划并驱动自绘云母异步生成管线，返回本帧完整合成计划。
    pub fn sync(
        &mut self,
        inputs: LayeredBackgroundInputs<'_>,
        event_sender: Option<AppEventSender>,
    ) -> LayeredBackgroundFrame {
        let frame = self.evaluate(inputs);
        self.mica.set_strength(frame.plan.self_drawn_opacity);
        self.mica
            .sync(frame.plan.texture, frame.plan.uv, event_sender);
        self.last_plan = Some(frame.plan.clone());
        frame
    }

    /// 在视图树最底层绘制自绘云母背板（当走自绘路径时返回 `true`）。
    pub fn draw_mica_layer(&mut self, view: &mut ViewBuilder<'_>, root_key: u64) -> bool {
        self.mica.draw(view, mix_key(root_key, 0x4D49_4341))
    }

    /// 计算根背景矩形应使用的填充令牌（云母或实时动效透出时强制返回透明槽位 `Token::NONE`）。
    #[must_use]
    pub const fn root_fill_token(
        frame: &LayeredBackgroundFrame,
        opaque_background_token: u16,
    ) -> u16 {
        if frame.root_background_transparent {
            unbound_theme::Token::NONE.raw()
        } else {
            opaque_background_token
        }
    }

    /// 构造 `SolidColor` 模式的上层按 `opacity` 混合图元输出（非纯色模式或透明度为 0 时返回 `None`，
    /// 严禁在非纯色模式下绘制硬编码 `alpha = 1.0` 底板遮死云母）。
    #[must_use]
    pub fn build_solid_overlay_output(
        viewport: Rect,
        z: u16,
        frame: &LayeredBackgroundFrame,
    ) -> Option<unbound_widgets::WidgetOutput> {
        let (rgba, opacity) = frame.solid_overlay?;
        let prim = unbound_gpu::GpuPrimitiveInstance {
            local_pos: [viewport.origin.x, viewport.origin.y],
            size: [viewport.size.x, viewport.size.y],
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: u32::from(unbound_theme::Token::NONE.raw()),
            prim_type_and_flags: unbound_gpu::GpuPrimitiveInstance::pack_type(
                unbound_gpu::PrimType::RoundedRect,
                unbound_gpu::BlendMode::Normal,
                unbound_gpu::PrimFlags::with_sub(
                    unbound_gpu::SubElement::Background,
                    unbound_gpu::PrimFlags::GRADIENT_LINEAR,
                )
                .bits(),
            ),
            extra_payload_idx: 0,
            z_and_opacity: unbound_gpu::GpuPrimitiveInstance::pack_z_opacity(z, opacity),
            ..Default::default()
        };
        Some(unbound_widgets::WidgetOutput {
            primitives: vec![prim],
            payloads: vec![unbound_gpu::GpuPayload::gradient_linear_rgba(
                [0.0, 0.0],
                [1.0, 1.0],
                rgba,
                rgba,
                1.0,
            )],
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_caps() -> AppearanceCaps {
        AppearanceCaps::new(Some(22621), true, true)
    }

    #[test]
    fn default_none_background_keeps_mica_transparent_with_no_degradation() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();
        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
        });
        assert_eq!(frame.effective_backdrop, BackdropPreference::Mica);
        assert!(frame.root_background_transparent);
        assert!(frame.solid_overlay.is_none());
        assert_eq!(frame.degradation_reason, None);
    }

    #[test]
    fn opaque_upper_content_reports_occluded_reason_without_mutating_opacity() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings {
            mode: BackgroundMode::Picture,
            opacity: 1.0,
            ..BackgroundSettings::default()
        };

        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
        });
        assert_eq!(frame.effective_backdrop, BackdropPreference::None);
        assert_eq!(
            frame.degradation_reason,
            Some(BackdropDegradationReason::OccludedByOpaqueContent)
        );
        assert!((bg.opacity - 1.0).abs() < 1e-6);
    }

    #[test]
    fn high_contrast_and_system_transparency_off_report_structured_reasons() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();

        let hc = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::HighContrast,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
        });
        assert_eq!(
            hc.degradation_reason,
            Some(BackdropDegradationReason::HighContrast)
        );

        let trans_off = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: false,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
        });
        assert_eq!(
            trans_off.degradation_reason,
            Some(BackdropDegradationReason::SystemTransparencyDisabled)
        );
    }

    #[test]
    fn live_motion_activates_transparent_root_without_solid_overlay() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings {
            mode: BackgroundMode::LiveMotion,
            opacity: 0.75,
            ..BackgroundSettings::default()
        };

        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
        });
        assert!(frame.live_motion_active);
        assert!(frame.root_background_transparent);
        assert!(frame.solid_overlay.is_none());
        assert_eq!(frame.degradation_reason, None);
    }

    #[test]
    fn native_unavailable_on_non_windows_reports_native_unavailable_reason() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();
        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: AppearanceCaps::new(None, false, false),
            window_screen_rect: None,
            window_active: true,
        });
        assert_eq!(
            frame.degradation_reason,
            Some(BackdropDegradationReason::NativeUnavailable)
        );
    }
}
