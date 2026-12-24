//! 框架级主题过渡状态机（ADR 0034）。
//!
//! 本模块在纯值层实现基于 4 KiB 语义颜色 LUT 的逐帧插值：
//! - 默认时长 240ms，采用与 `unbound-anim` 一致的 `CubicBezier::EASE_OUT` 曲线；
//! - RGB 在 Oklab 感知均匀空间插值，Alpha 线性插值；
//! - `Token::NONE`（槽位 0）恒为全透明，单侧 `alpha == 0` 端点沿用非透明端 RGB 避免黑边；
//! - 过渡中途重入时冻结当前视觉调色板为新起点，反向折返按已走进度按比例缩短时长；
//! - 首帧、减弱动画、时长为 0 或无头/差分模式均走 `snap_to` 强制瞬切。

use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::color::Color;

use crate::{MAX_TOKENS, Palette, ThemeKind, ThemeLut, Token};

/// 框架默认主题过渡时长（秒）：240ms，兼顾暗光护眼与桌面响应速度。
pub const DEFAULT_THEME_TRANSITION_DURATION_SECS: f32 = 0.24;

/// 主题过渡配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThemeTransitionConfig {
    /// 过渡时长（秒）；`<= 0.0` 表示关闭过渡并直接瞬切。
    pub duration_secs: f32,
    /// 是否启用运行期主题过渡。
    pub enabled: bool,
}

impl Default for ThemeTransitionConfig {
    fn default() -> Self {
        Self {
            duration_secs: DEFAULT_THEME_TRANSITION_DURATION_SECS,
            enabled: true,
        }
    }
}

impl ThemeTransitionConfig {
    /// 禁用主题过渡（强制瞬切）。
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            duration_secs: 0.0,
            enabled: false,
        }
    }

    /// 按自定义毫秒数构造主题过渡配置（`0` 表示瞬切）。
    #[must_use]
    pub fn from_millis(ms: u32) -> Self {
        if ms == 0 {
            Self::disabled()
        } else {
            Self {
                duration_secs: ms as f32 / 1000.0,
                enabled: true,
            }
        }
    }

    /// 结合四分类 [`MotionPolicy`]（归属 [`MotionCategory::SurfaceFade`]）解析最终生效的过渡时长（秒）；
    /// 返回 `0.0` 表示强制瞬切。
    #[must_use]
    pub fn effective_duration_for_policy(&self, policy: MotionPolicy) -> f32 {
        if !self.enabled || !self.duration_secs.is_finite() || self.duration_secs <= 0.0 {
            return 0.0;
        }
        let speed = policy.effective_speed_for(MotionCategory::SurfaceFade);
        if speed <= 0.0 {
            0.0
        } else {
            self.duration_secs / speed
        }
    }
}

/// 与 `unbound_anim::CubicBezier::EASE_OUT`（`0.0, 0.0, 0.58, 1.0`）完全一致的缓动求值。
#[must_use]
pub fn ease_out_cubic_bezier(t: f32) -> f32 {
    if !t.is_finite() {
        return 0.0;
    }
    let u = t.clamp(0.0, 1.0);
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    const X1: f32 = 0.0;
    const Y1: f32 = 0.0;
    const X2: f32 = 0.58;
    const Y2: f32 = 1.0;

    fn bezier(s: f32, p1: f32, p2: f32) -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * s * p1 + 3.0 * inv * s * s * p2 + s * s * s
    }

    fn bezier_deriv(s: f32, p1: f32, p2: f32) -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * p1 + 6.0 * inv * s * (p2 - p1) + 3.0 * s * s * (1.0 - p2)
    }

    let mut guess = u;
    for _ in 0..8 {
        let x = bezier(guess, X1, X2) - u;
        let dx = bezier_deriv(guess, X1, X2);
        if dx.abs() < 1e-6 {
            break;
        }
        guess = (guess - x / dx).clamp(0.0, 1.0);
    }
    bezier(guess, Y1, Y2).clamp(0.0, 1.0)
}

#[inline]
fn sanitize_interp_color(c: Color) -> Color {
    let r = if c.r.is_finite() { c.r } else { 0.0 };
    let g = if c.g.is_finite() { c.g } else { 0.0 };
    let b = if c.b.is_finite() { c.b } else { 0.0 };
    let a = if c.a.is_finite() {
        c.a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Color::new(r, g, b, a)
}

/// 在 Oklab 感知空间插值 RGB、线性插值 Alpha，并对单侧全透明端点做防黑边处理。
#[must_use]
pub fn interpolate_color_oklab(from: Color, to: Color, t: f32) -> Color {
    let from = sanitize_interp_color(from);
    let to = sanitize_interp_color(to);
    if !t.is_finite() {
        return from;
    }
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    const ALPHA_EPS: f32 = 1e-6;
    let from_transparent = from.a <= ALPHA_EPS;
    let to_transparent = to.a <= ALPHA_EPS;
    if from_transparent && to_transparent {
        return Color::TRANSPARENT;
    }
    if from_transparent {
        return Color::new(to.r, to.g, to.b, to.a * t);
    }
    if to_transparent {
        return Color::new(from.r, from.g, from.b, from.a * (1.0 - t));
    }
    let rgb = from.lerp_oklab(to, t);
    let alpha = (from.a + (to.a - from.a) * t).clamp(0.0, 1.0);
    Color::new(rgb.r, rgb.g, rgb.b, alpha)
}

/// 将颜色数组打包为 4 KiB [`ThemeLut`]（确保 `Token::NONE` 恒定透明）。
fn pack_lut(colors: &[Color; MAX_TOKENS]) -> ThemeLut {
    let mut entries = Vec::with_capacity(MAX_TOKENS);
    let mut bytes = Vec::with_capacity(crate::LUT_BYTES);
    for (idx, color) in colors.iter().enumerate() {
        let c = if idx == Token::NONE.index() {
            Color::TRANSPARENT
        } else {
            *color
        };
        let packed = c.to_rgba16f();
        entries.push(packed);
        for ch in packed {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
    }
    ThemeLut::from_raw(entries, bytes)
}

/// 在堆上分配并零初始化完整颜色表，避免在调用栈上构造 8 KiB 临时数组。
fn alloc_color_table() -> Box<[Color; MAX_TOKENS]> {
    let boxed_slice: Box<[Color]> = vec![Color::TRANSPARENT; MAX_TOKENS].into_boxed_slice();
    match boxed_slice.try_into() {
        Ok(arr) => arr,
        Err(_) => unreachable!("vec initialized with exact MAX_TOKENS length"),
    }
}

/// 在堆上克隆颜色表，避免调试构建在栈上临时组装 8 KiB 数组。
fn clone_color_table(src: &[Color; MAX_TOKENS]) -> Box<[Color; MAX_TOKENS]> {
    let mut dst = alloc_color_table();
    dst.copy_from_slice(src.as_slice());
    dst
}

/// 将调色板颜色直接写入已分配的堆颜色表，并强制固定 `Token::NONE` 为全透明。
fn write_palette_to_table(dst: &mut [Color; MAX_TOKENS], palette: &Palette) {
    dst.fill(Color::TRANSPARENT);
    for (slot, src) in dst.iter_mut().zip(palette.entries().iter()) {
        *slot = *src;
    }
    dst[Token::NONE.index()] = Color::TRANSPARENT;
}

/// 在堆上构造与调色板对应的颜色表，避免在栈上生成 8 KiB 临时数组。
fn palette_to_boxed_array(palette: &Palette) -> Box<[Color; MAX_TOKENS]> {
    let mut arr = alloc_color_table();
    write_palette_to_table(&mut arr, palette);
    arr
}

#[inline]
fn color_approx_eq(x: Color, y: Color) -> bool {
    const EPS: f32 = 1e-5;
    (x.r - y.r).abs() <= EPS
        && (x.g - y.g).abs() <= EPS
        && (x.b - y.b).abs() <= EPS
        && (x.a - y.a).abs() <= EPS
}

/// 零堆分配地比较内部颜色表与目标 [`Palette`] 是否近似一致（自动按 `Token::NONE` 透明规则对齐）。
fn colors_approx_eq_palette(table: &[Color; MAX_TOKENS], palette: &Palette) -> bool {
    let entries = palette.entries();
    for (idx, slot) in table.iter().enumerate() {
        let target = if idx == Token::NONE.index() {
            Color::TRANSPARENT
        } else {
            entries.get(idx).copied().unwrap_or(Color::TRANSPARENT)
        };
        if !color_approx_eq(*slot, target) {
            return false;
        }
    }
    true
}

#[derive(Clone, Debug)]
struct ActiveTransition {
    from_colors: Box<[Color; MAX_TOKENS]>,
    from_kind: ThemeKind,
    /// 本次过渡启动前的原始起点，用于识别连续反向折返。
    origin_colors: Box<[Color; MAX_TOKENS]>,
    start_time_secs: f64,
    duration_secs: f32,
    raw_progress: f32,
}

/// 框架级主题过渡状态机。
///
/// 维护起止调色板快照与当前已打包的 4 KiB [`ThemeLut`]，支持多窗口共享时间戳推进、
/// 中途平滑折返以及原生后景中点翻转判定。内部颜色表与过渡态均驻留堆上，以保持结构体栈尺寸精简。
#[derive(Clone, Debug)]
pub struct ThemeTransition {
    current_colors: Box<[Color; MAX_TOKENS]>,
    target_colors: Box<[Color; MAX_TOKENS]>,
    target_kind: ThemeKind,
    active: Option<Box<ActiveTransition>>,
    lut: ThemeLut,
}

impl ThemeTransition {
    /// 以初始调色板构建静止态过渡器（首帧无动画）。
    #[must_use]
    pub fn new(initial: &Palette) -> Self {
        let current_colors = palette_to_boxed_array(initial);
        let target_colors = clone_color_table(&current_colors);
        let lut = pack_lut(&current_colors);
        Self {
            current_colors,
            target_colors,
            target_kind: initial.kind(),
            active: None,
            lut,
        }
    }

    /// 强制瞬切到目标调色板并清空进行中的过渡（用于首帧、减弱动画、无头/差分模式与 `Suspended` 恢复）。
    pub fn snap_to(&mut self, target: &Palette) {
        write_palette_to_table(&mut self.current_colors, target);
        self.target_colors
            .copy_from_slice(self.current_colors.as_slice());
        self.target_kind = target.kind();
        self.active = None;
        self.lut.update_from_colors(&self.current_colors);
    }

    /// 启动一次向 `target` 的主题过渡。
    ///
    /// 返回 `true` 表示目标色板发生了有效变更（需要至少上传一帧 LUT）；
    /// 返回 `false` 表示目标与当前完全一致（无操作，不唤醒帧调度器）。
    pub fn begin(&mut self, target: &Palette, now_secs: f64, duration_secs: f32) -> bool {
        let next_kind = target.kind();

        // 目标与当前终态一致且未处于过渡中：零分配直接返回无操作。
        if self.active.is_none()
            && self.target_kind == next_kind
            && colors_approx_eq_palette(&self.target_colors, target)
        {
            return false;
        }

        // 时长或时间戳无效或时长为 0：直接强制瞬切（零堆分配），避免非有限时间戳卡死过渡。
        if !duration_secs.is_finite() || duration_secs <= 0.0 || !now_secs.is_finite() {
            self.snap_to(target);
            return true;
        }

        // 若当前已有进行中的过渡，先推进到 `now_secs` 冻结当前视觉调色板作为新起点。
        let (from_kind, scaled_duration) = if self.active.is_some() {
            let _ = self.advance_inner(now_secs);
            if let Some(prev) = &self.active {
                let is_reversal = colors_approx_eq_palette(&prev.origin_colors, target)
                    || (next_kind == prev.from_kind && next_kind != self.target_kind);
                let dur = if is_reversal {
                    (duration_secs * prev.raw_progress.clamp(0.05, 1.0)).max(0.016)
                } else {
                    duration_secs
                };
                // 中途折返时保留原起点语义供原生后景判断。
                let eff_from_kind = if prev.raw_progress < 0.5 {
                    prev.from_kind
                } else {
                    self.target_kind
                };
                (eff_from_kind, dur)
            } else {
                (self.target_kind, duration_secs)
            }
        } else {
            (self.target_kind, duration_secs)
        };

        let origin_colors = clone_color_table(&self.current_colors);
        let from_colors = clone_color_table(&self.current_colors);
        self.active = Some(Box::new(ActiveTransition {
            from_colors,
            from_kind,
            origin_colors,
            start_time_secs: now_secs,
            duration_secs: scaled_duration,
            raw_progress: 0.0,
        }));
        write_palette_to_table(&mut self.target_colors, target);
        self.target_kind = next_kind;
        true
    }

    /// 结合 [`ThemeTransitionConfig`] 与四分类 [`MotionPolicy`]（归属 [`MotionCategory::SurfaceFade`]）
    /// 启动一次向 `target` 的主题过渡。
    ///
    /// 当总开关关闭、`SurfaceFade` 分类禁用或减弱动态效果生效时，直接瞬切至目标色板。
    pub fn begin_with_policy(
        &mut self,
        target: &Palette,
        now_secs: f64,
        config: ThemeTransitionConfig,
        policy: MotionPolicy,
    ) -> bool {
        let duration_secs = config.effective_duration_for_policy(policy);
        self.begin(target, now_secs, duration_secs)
    }

    /// 在进行中的同目标主题过渡内原地替换目标色板，不重置起始时间、起始色板与已走进度。
    ///
    /// 典型用于同目标主题下因后景透明态翻转触发 `mica_veil` 校准微调的次帧接续：
    /// - 仅当当前存在进行中的过渡、`target.kind() == self.target_kind` 且新目标色板与当前目标存在差异时，
    ///   原地更新 `target_colors` 并返回 `true`；
    /// - 若当前处于静止态、目标主题种类不同或目标色板近似相等，则无副作用返回 `false`。
    pub fn retarget_without_reset(&mut self, target: &Palette) -> bool {
        if self.active.is_none() || target.kind() != self.target_kind {
            return false;
        }
        if colors_approx_eq_palette(&self.target_colors, target) {
            return false;
        }
        write_palette_to_table(&mut self.target_colors, target);
        true
    }

    /// 内部时间轴步进：按既定时长推进至 `now_secs` 并更新当前 4 KiB LUT。
    fn advance_inner(&mut self, now_secs: f64) -> bool {
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        let elapsed = (now_secs - active.start_time_secs).max(0.0) as f32;
        let raw = if active.duration_secs <= 0.0 {
            1.0
        } else {
            (elapsed / active.duration_secs).clamp(0.0, 1.0)
        };
        active.raw_progress = raw;

        if raw >= 1.0 {
            self.current_colors
                .copy_from_slice(self.target_colors.as_slice());
            self.active = None;
            self.lut.update_from_colors(&self.current_colors);
            return false;
        }

        let eased = ease_out_cubic_bezier(raw);
        self.current_colors[Token::NONE.index()] = Color::TRANSPARENT;
        for i in 1..MAX_TOKENS {
            self.current_colors[i] =
                interpolate_color_oklab(active.from_colors[i], self.target_colors[i], eased);
        }
        self.lut.update_from_colors(&self.current_colors);
        true
    }

    /// 在四分类 [`MotionPolicy`] 约束下将过渡推进至 `now_secs` 并更新当前 4 KiB LUT。
    ///
    /// 若过渡进行中策略切为瞬切（总开关关闭、`SurfaceFade` 禁用或减弱动态生效），
    /// 立即吸附至目标色板并返回 `false`。
    pub fn advance_with_policy(&mut self, now_secs: f64, policy: MotionPolicy) -> bool {
        if self.active.is_some() && policy.should_snap_for(MotionCategory::SurfaceFade, false) {
            self.current_colors
                .copy_from_slice(self.target_colors.as_slice());
            self.active = None;
            self.lut.update_from_colors(&self.current_colors);
            return false;
        }
        self.advance_inner(now_secs)
    }

    /// 是否正在执行主题过渡。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// 当前线性时间进度（`0.0..=1.0`，静止时恒为 `1.0`）。
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.active.as_ref().map_or(1.0, |a| a.raw_progress)
    }

    /// 当前缓动进度（`0.0..=1.0`，静止时恒为 `1.0`）。
    #[must_use]
    pub fn eased_progress(&self) -> f32 {
        self.active
            .as_ref()
            .map_or(1.0, |a| ease_out_cubic_bezier(a.raw_progress))
    }

    /// 当前过渡在 `now_secs` 时刻的剩余时长（秒）；静止时为 `0.0`。
    #[must_use]
    pub fn remaining_secs(&self, now_secs: f64) -> f32 {
        let Some(active) = &self.active else {
            return 0.0;
        };
        let elapsed = (now_secs - active.start_time_secs).max(0.0) as f32;
        (active.duration_secs - elapsed).max(0.0)
    }

    /// 目标主题种类。
    #[must_use]
    pub const fn target_kind(&self) -> ThemeKind {
        self.target_kind
    }

    /// 原生后景（如 DWM `DWMWA_USE_IMMERSIVE_DARK_MODE`）在当前时刻应采用的主题。
    ///
    /// 按修订后的 ADR 0034：Win11 原生 Mica 在收到深色模式切换后本身自带约 200–300ms 的
    /// 系统级渐变，因此在过渡起点（`t = 0`）即刻返回目标主题，使原生后景与前景 240ms
    /// Oklab LUT 渐变同步起跑，避免前后错拍。
    #[must_use]
    pub const fn effective_backdrop_theme(&self) -> ThemeKind {
        self.target_kind
    }

    /// 当前帧可直接上传至 GPU 的 4 KiB 主题 LUT。
    #[must_use]
    pub const fn lut(&self) -> &ThemeLut {
        &self.lut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeSet;

    #[test]
    fn default_config_is_240ms_and_respects_reduced_motion() {
        let cfg = ThemeTransitionConfig::default();
        assert!((cfg.duration_secs - 0.24).abs() < 1e-6);
        assert!((cfg.effective_duration_for_policy(MotionPolicy::normal()) - 0.24).abs() < 1e-6);
        assert_eq!(
            cfg.effective_duration_for_policy(MotionPolicy::reduced()),
            0.0
        );
        assert_eq!(
            ThemeTransitionConfig::from_millis(0)
                .effective_duration_for_policy(MotionPolicy::normal()),
            0.0
        );
        assert!(
            (ThemeTransitionConfig::from_millis(300)
                .effective_duration_for_policy(MotionPolicy::normal())
                - 0.3)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn oklab_interpolation_keeps_none_transparent_and_avoids_dark_fringe() {
        let transparent_black = Color::new(0.0, 0.0, 0.0, 0.0);
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let mid = interpolate_color_oklab(transparent_black, white, 0.5);
        // 单侧透明端点必须沿用非透明端 RGB，仅插值 Alpha。
        assert!((mid.r - 1.0).abs() < 1e-5);
        assert!((mid.g - 1.0).abs() < 1e-5);
        assert!((mid.b - 1.0).abs() < 1e-5);
        assert!((mid.a - 0.5).abs() < 1e-5);

        let mid_rev = interpolate_color_oklab(white, transparent_black, 0.5);
        assert!((mid_rev.r - 1.0).abs() < 1e-5);
        assert!((mid_rev.a - 0.5).abs() < 1e-5);
    }

    #[test]
    fn transition_converges_monotonically_and_flips_backdrop_at_midpoint() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let mut tr = ThemeTransition::new(light);
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Light);

        // 切到相同主题是无操作。
        assert!(!tr.begin(light, 1.0, 0.24));
        assert!(!tr.is_active());

        // 启动 Light -> Dark 过渡。
        assert!(tr.begin(dark, 1.0, 0.24));
        assert!(tr.is_active());

        // 按修订后的 ADR 0034：t = 0 起跑即刻返回目标主题 Dark，与 DWM 原生渐变同步起跑。
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
        assert!(tr.advance_with_policy(1.06, MotionPolicy::normal()));
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
        assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);
        let mid_surface = tr.lut().color(Token::SURFACE);
        let light_surface = light.color(Token::SURFACE);
        let dark_surface = dark.color(Token::SURFACE);
        assert!(mid_surface.r < light_surface.r && mid_surface.r > dark_surface.r);

        // t = 0.50：后景翻转至 Dark。
        assert!(tr.advance_with_policy(1.12, MotionPolicy::normal()));
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);

        // t = 1.00：收敛静止，色值精确到达目标。
        assert!(!tr.advance_with_policy(1.24, MotionPolicy::normal()));
        assert!(!tr.is_active());
        assert_eq!(tr.progress(), 1.0);
        let end_surface = tr.lut().color(Token::SURFACE);
        assert!((end_surface.r - dark_surface.r).abs() < 1e-2);
    }

    #[test]
    fn mid_transition_reversal_scales_duration_and_preserves_continuity() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let mut tr = ThemeTransition::new(light);
        assert!(tr.begin(dark, 10.0, 0.24));
        // 推进 40%（0.096s）。
        assert!(tr.advance_with_policy(10.096, MotionPolicy::normal()));
        let visual_at_reversal = tr.lut().color(Token::SURFACE);

        // 中途反向切回 Light：应从当前视觉色平滑折返，且时长按 0.4 比例缩短至约 0.096s。
        assert!(tr.begin(light, 10.096, 0.24));
        let rem = tr.remaining_secs(10.096);
        assert!(
            rem < 0.12 && rem > 0.08,
            "reversed duration should scale with elapsed progress, got {rem}"
        );
        // 折返瞬间（dt = 0）颜色不得跳变。
        assert!(tr.advance_with_policy(10.096, MotionPolicy::normal()));
        let visual_after_reversal = tr.lut().color(Token::SURFACE);
        assert!((visual_after_reversal.r - visual_at_reversal.r).abs() < 1e-2);
        // 经过缩减后的时长应收敛回 Light。
        assert!(!tr.advance_with_policy(10.096 + rem as f64 + 0.005, MotionPolicy::normal()));
        assert!(!tr.is_active());
    }

    #[test]
    fn zero_duration_snaps_immediately() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let mut tr = ThemeTransition::new(light);
        assert!(tr.begin(dark, 1.0, 0.0));
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
        let end = tr.lut().color(Token::SURFACE);
        let expected = dark.color(Token::SURFACE);
        assert!((end.r - expected.r).abs() < 1e-2);

        // 非有限时间戳（NaN / Inf）同样必须强制瞬切，避免 start_time_secs 污染导致过渡永不收敛。
        assert!(tr.begin(light, f64::NAN, 0.24));
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Light);

        assert!(tr.begin(dark, f64::INFINITY, 0.24));
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
    }
    #[test]
    fn theme_transition_stack_footprint_stays_compact() {
        let size = std::mem::size_of::<ThemeTransition>();
        assert!(
            size <= 256,
            "ThemeTransition must keep its color tables on the heap (expected <= 256 bytes, got {size} bytes)"
        );
    }

    #[test]
    fn boxed_theme_transition_midpoint_endpoint_snap_and_clone_isolation() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let light_surface = light.color(Token::SURFACE);
        let dark_surface = dark.color(Token::SURFACE);

        let mut tr = ThemeTransition::new(light);
        assert!(!tr.is_active());
        assert_eq!(tr.target_kind(), ThemeKind::Light);
        assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);
        let init_surface = tr.lut().color(Token::SURFACE);
        assert!((init_surface.r - light_surface.r).abs() < 1e-2);
        assert!((init_surface.g - light_surface.g).abs() < 1e-2);
        assert!((init_surface.b - light_surface.b).abs() < 1e-2);
        assert!((init_surface.a - light_surface.a).abs() < 1e-2);

        // 启动 Light -> Dark 过渡并推进至中点（t = 0.50）。
        assert!(tr.begin(dark, 2.0, 0.24));
        assert!(tr.is_active());
        assert!(tr.advance_with_policy(2.12, MotionPolicy::normal()));
        assert!(tr.is_active());
        assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);

        let expected_mid =
            interpolate_color_oklab(light_surface, dark_surface, ease_out_cubic_bezier(0.5));
        let mid_surface = tr.lut().color(Token::SURFACE);
        assert!((mid_surface.r - expected_mid.r).abs() < 1e-2);
        assert!((mid_surface.g - expected_mid.g).abs() < 1e-2);
        assert!((mid_surface.b - expected_mid.b).abs() < 1e-2);
        assert!((mid_surface.a - expected_mid.a).abs() < 1e-2);

        // 在中点克隆：验证堆上颜色表与活动过渡态深拷贝后互不干扰。
        let mut cloned = tr.clone();
        cloned.snap_to(light);
        assert!(!cloned.is_active());
        assert_eq!(cloned.target_kind(), ThemeKind::Light);
        let cloned_snapped = cloned.lut().color(Token::SURFACE);
        assert!((cloned_snapped.r - light_surface.r).abs() < 1e-2);
        assert!((cloned_snapped.g - light_surface.g).abs() < 1e-2);
        assert!((cloned_snapped.b - light_surface.b).abs() < 1e-2);

        // 原实例必须保持中点过渡态与中点色值不受克隆体影响。
        assert!(tr.is_active());
        assert_eq!(tr.target_kind(), ThemeKind::Dark);
        let orig_still_mid = tr.lut().color(Token::SURFACE);
        assert!((orig_still_mid.r - mid_surface.r).abs() < 1e-5);
        assert!((orig_still_mid.g - mid_surface.g).abs() < 1e-5);
        assert!((orig_still_mid.b - mid_surface.b).abs() < 1e-5);

        // 原实例推进至终点收敛到 Dark，同时克隆体仍保持 Light。
        assert!(!tr.advance_with_policy(2.24, MotionPolicy::normal()));
        assert!(!tr.is_active());
        assert!((tr.progress() - 1.0).abs() < 1e-6);
        let end_surface = tr.lut().color(Token::SURFACE);
        assert!((end_surface.r - dark_surface.r).abs() < 1e-2);
        assert!((end_surface.g - dark_surface.g).abs() < 1e-2);
        assert!((end_surface.b - dark_surface.b).abs() < 1e-2);
        assert!((end_surface.a - dark_surface.a).abs() < 1e-2);
        let cloned_after_orig_end = cloned.lut().color(Token::SURFACE);
        assert!((cloned_after_orig_end.r - light_surface.r).abs() < 1e-2);

        // 从进行中的过渡态执行 snap_to，应立即清空过渡态并精确收敛到目标色板。
        assert!(tr.begin(light, 5.0, 0.24));
        assert!(tr.advance_with_policy(5.06, MotionPolicy::normal()));
        assert!(tr.is_active());
        tr.snap_to(dark);
        assert!(!tr.is_active());
        assert_eq!(tr.target_kind(), ThemeKind::Dark);
        let snapped_dark = tr.lut().color(Token::SURFACE);
        assert!((snapped_dark.r - dark_surface.r).abs() < 1e-2);
        assert!((snapped_dark.g - dark_surface.g).abs() < 1e-2);
        assert!((snapped_dark.b - dark_surface.b).abs() < 1e-2);
    }

    #[test]
    fn retarget_without_reset_updates_target_in_place_without_resetting_clock() {
        let base_set = ThemeSet::default_set();
        let calibrated_set = base_set.with_transparent_mica_calibration(true);
        let high_contrast = base_set.palette(ThemeKind::HighContrast);
        let dark_opaque = base_set.palette(ThemeKind::Dark);
        let dark_calibrated = calibrated_set.palette(ThemeKind::Dark);
        let light = base_set.palette(ThemeKind::Light);

        // 静止态下调用 retarget_without_reset 必须无操作返回 false。
        let mut tr = ThemeTransition::new(high_contrast);
        assert!(!tr.retarget_without_reset(dark_calibrated));
        assert!(!tr.is_active());

        // 启动 HighContrast -> Dark（未校准）240ms 过渡，推进 0.08s。
        assert!(tr.begin(dark_opaque, 5.0, 0.24));
        assert!(tr.advance_with_policy(5.08, MotionPolicy::normal()));
        let progress_before = tr.progress();
        let rem_before = tr.remaining_secs(5.08);
        assert!(
            (progress_before - (0.08 / 0.24)).abs() < 1e-4,
            "expected progress around 1/3, got {progress_before}"
        );

        // 目标主题种类不同（Dark 过渡中传入 Light）不得原地替换，返回 false。
        assert!(!tr.retarget_without_reset(light));
        assert_eq!(tr.target_kind(), ThemeKind::Dark);

        // 传入与当前目标完全一致的色板应短路返回 false。
        assert!(!tr.retarget_without_reset(dark_opaque));

        // 同目标 Dark 下传入透明云母校准后的色板应原地更新并返回 true，不重置时钟与进度。
        assert!(tr.retarget_without_reset(dark_calibrated));
        assert!(tr.is_active());
        assert!((tr.progress() - progress_before).abs() < 1e-6);
        assert!((tr.remaining_secs(5.08) - rem_before).abs() < 1e-6);

        // 在原定结束时刻（5.24s）准时收敛，且终态为校准后的 CARD_BG 而非未校准色值。
        assert!(!tr.advance_with_policy(5.24, MotionPolicy::normal()));
        assert!(!tr.is_active());
        let end_card = tr.lut().color(Token::CARD_BG);
        let expected_card = dark_calibrated.color(Token::CARD_BG);
        let opaque_card = dark_opaque.color(Token::CARD_BG);
        assert!(
            (end_card.a - expected_card.a).abs() < 1e-3,
            "expected calibrated card alpha {}, got {}",
            expected_card.a,
            end_card.a
        );
        assert!(
            (end_card.a - opaque_card.a).abs() > 1e-3,
            "retargeted transition must not stay at uncalibrated alpha {}",
            opaque_card.a
        );
    }

    #[test]
    fn retarget_without_reset_is_noop_when_calibration_leaves_palette_unchanged() {
        let base_set = ThemeSet::default_set();
        let calibrated_set = base_set.with_transparent_mica_calibration(true);
        let light_opaque = base_set.palette(ThemeKind::Light);
        let light_calibrated = calibrated_set.palette(ThemeKind::Light);
        let hc_opaque = base_set.palette(ThemeKind::HighContrast);
        let hc_calibrated = calibrated_set.palette(ThemeKind::HighContrast);

        // HighContrast 不受透明 Mica 校准影响，色板完全一致时应短路返回 false。
        let mut tr_hc = ThemeTransition::new(light_opaque);
        assert!(tr_hc.begin(hc_opaque, 2.0, 0.24));
        assert!(tr_hc.advance_with_policy(2.06, MotionPolicy::normal()));
        let hc_progress = tr_hc.progress();
        assert!(!tr_hc.retarget_without_reset(hc_calibrated));
        assert!(tr_hc.is_active());
        assert!((tr_hc.progress() - hc_progress).abs() < 1e-6);

        // Light 在透明 Mica 下启用全量 sRGB 对偶校准，应原地更新目标且不重置过渡时钟。
        let mut tr_light = ThemeTransition::new(hc_opaque);
        assert!(tr_light.begin(light_opaque, 2.0, 0.24));
        assert!(tr_light.advance_with_policy(2.06, MotionPolicy::normal()));
        let light_progress = tr_light.progress();
        assert!(tr_light.retarget_without_reset(light_calibrated));
        assert!(tr_light.is_active());
        assert!((tr_light.progress() - light_progress).abs() < 1e-6);
    }

    #[test]
    fn high_contrast_bidirectional_transitions_converge_smoothly() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);

        // 覆盖 Light <-> HighContrast 与 Dark <-> HighContrast 四条 240ms Oklab 过渡路径。
        let pairs = [
            (light, hc, ThemeKind::HighContrast),
            (hc, light, ThemeKind::Light),
            (dark, hc, ThemeKind::HighContrast),
            (hc, dark, ThemeKind::Dark),
        ];

        for (from, to, expected_kind) in pairs {
            let mut tr = ThemeTransition::new(from);
            assert!(tr.begin(to, 1.0, DEFAULT_THEME_TRANSITION_DURATION_SECS));
            assert!(tr.is_active());
            assert_eq!(tr.target_kind(), expected_kind);
            assert_eq!(tr.effective_backdrop_theme(), expected_kind);

            // 中间帧（60ms 与 120ms）必须保持活跃、Token::NONE 恒为透明，且 SURFACE 严格介于起止值之间。
            assert!(tr.advance_with_policy(1.06, MotionPolicy::normal()));
            assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);
            let early_surface = tr.lut().color(Token::SURFACE);
            assert!(tr.advance_with_policy(1.12, MotionPolicy::normal()));
            let mid_surface = tr.lut().color(Token::SURFACE);

            let from_surface = from.color(Token::SURFACE);
            let to_surface = to.color(Token::SURFACE);
            if from_surface.r > to_surface.r {
                assert!(from_surface.r > early_surface.r);
                assert!(early_surface.r > mid_surface.r);
                assert!(mid_surface.r > to_surface.r);
            } else {
                assert!(from_surface.r < early_surface.r);
                assert!(early_surface.r < mid_surface.r);
                assert!(mid_surface.r < to_surface.r);
            }

            // 240ms 终态收敛静止，SURFACE 与 TEXT_PRIMARY 精确到达目标调色板。
            assert!(!tr.advance_with_policy(1.24, MotionPolicy::normal()));
            assert!(!tr.is_active());
            assert_eq!(tr.progress(), 1.0);
            let end_surface = tr.lut().color(Token::SURFACE);
            let end_text = tr.lut().color(Token::TEXT_PRIMARY);
            let expected_text = to.color(Token::TEXT_PRIMARY);
            assert!((end_surface.r - to_surface.r).abs() < 1e-2);
            assert!((end_text.r - expected_text.r).abs() < 1e-2);
        }
    }

    #[test]
    fn high_contrast_mid_transition_reversal_preserves_continuity_and_scales_duration() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);

        for start in [light, dark] {
            let mut tr = ThemeTransition::new(start);
            assert!(tr.begin(hc, 20.0, DEFAULT_THEME_TRANSITION_DURATION_SECS));
            // 推进 40%（0.096s）后反向切回原主题。
            assert!(tr.advance_with_policy(20.096, MotionPolicy::normal()));
            let visual_at_reversal = tr.lut().color(Token::SURFACE);

            assert!(tr.begin(start, 20.096, DEFAULT_THEME_TRANSITION_DURATION_SECS));
            let rem = tr.remaining_secs(20.096);
            assert!(
                rem < 0.12 && rem > 0.08,
                "reversed high-contrast duration should scale with elapsed progress, got {rem}"
            );

            // 折返瞬间颜色连续不跳变。
            assert!(tr.advance_with_policy(20.096, MotionPolicy::normal()));
            let visual_after_reversal = tr.lut().color(Token::SURFACE);
            assert!((visual_after_reversal.r - visual_at_reversal.r).abs() < 1e-2);

            // 经过缩短后的时长应平滑收敛回起点主题。
            assert!(!tr.advance_with_policy(20.096 + rem as f64 + 0.005, MotionPolicy::normal()));
            assert!(!tr.is_active());
            assert_eq!(tr.target_kind(), start.kind());
            let end_surface = tr.lut().color(Token::SURFACE);
            assert!((end_surface.r - start.color(Token::SURFACE).r).abs() < 1e-2);
        }
    }

    #[test]
    fn high_contrast_snaps_immediately_for_zero_duration_and_reduced_motion() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);

        let reduced_duration =
            ThemeTransitionConfig::default().effective_duration_for_policy(MotionPolicy::reduced());
        assert_eq!(reduced_duration, 0.0);

        for (from, to, duration) in [
            (light, hc, 0.0),
            (hc, light, reduced_duration),
            (dark, hc, reduced_duration),
            (hc, dark, 0.0),
        ] {
            let mut tr = ThemeTransition::new(from);
            assert!(tr.begin(to, 3.0, duration));
            assert!(!tr.is_active());
            assert_eq!(tr.target_kind(), to.kind());
            assert_eq!(tr.effective_backdrop_theme(), to.kind());
            let end_surface = tr.lut().color(Token::SURFACE);
            assert!((end_surface.r - to.color(Token::SURFACE).r).abs() < 1e-2);
        }
    }

    #[test]
    fn theme_transition_consumes_surface_fade_motion_policy() {
        use unbound_anim::CategoryMotionPolicy;

        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let cfg = ThemeTransitionConfig::default();

        // 1. 关闭 Movement 不影响 SurfaceFade：按 SurfaceFade 2.0x 速率将 240ms 缩短至 120ms。
        let fast_fade = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 2.0),
            );
        assert!((cfg.effective_duration_for_policy(fast_fade) - 0.12).abs() < 1e-6);

        let mut tr = ThemeTransition::new(light);
        assert!(tr.begin_with_policy(dark, 1.0, cfg, fast_fade));
        assert!(tr.is_active());
        assert!(tr.advance_with_policy(1.06, fast_fade));
        assert!(!tr.advance_with_policy(1.12, fast_fade));
        assert!(!tr.is_active());

        // 2. 关闭 SurfaceFade 分类直接瞬切。
        let fade_off = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        assert_eq!(cfg.effective_duration_for_policy(fade_off), 0.0);
        let mut tr_snap = ThemeTransition::new(light);
        assert!(tr_snap.begin_with_policy(dark, 2.0, cfg, fade_off));
        assert!(!tr_snap.is_active());
        assert_eq!(tr_snap.target_kind(), ThemeKind::Dark);

        // 3. 过渡中途关闭总开关或禁用 SurfaceFade，advance_with_policy 立即吸附终态。
        let mut tr_mid = ThemeTransition::new(light);
        assert!(tr_mid.begin_with_policy(dark, 3.0, cfg, MotionPolicy::normal()));
        assert!(tr_mid.advance_with_policy(3.06, MotionPolicy::normal()));
        assert!(tr_mid.is_active());
        assert!(!tr_mid.advance_with_policy(3.08, MotionPolicy::disabled()));
        assert!(!tr_mid.is_active());
        let end = tr_mid.lut().color(Token::SURFACE);
        let expected = dark.color(Token::SURFACE);
        assert!((end.r - expected.r).abs() < 1e-2);
    }

    #[test]
    fn easing_and_oklab_interpolation_guard_nan_inf_and_alpha_bounds() {
        for t in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 5.0] {
            let e = ease_out_cubic_bezier(t);
            assert!(
                e.is_finite() && (0.0..=1.0).contains(&e),
                "ease_out_cubic_bezier({t}) must be finite in [0, 1], got {e}"
            );
        }

        let clean = Color::from_srgb8(0x00, 0x67, 0xC0, 255);
        let dirty_from = Color::new(f32::NAN, 0.5, f32::INFINITY, 2.5);
        let dirty_to = Color::new(0.2, f32::NEG_INFINITY, 0.8, -0.5);
        for t in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, 0.5, 1.0] {
            for (a, b) in [
                (dirty_from, dirty_to),
                (dirty_from, clean),
                (clean, dirty_to),
            ] {
                let c = interpolate_color_oklab(a, b, t);
                assert!(
                    c.r.is_finite()
                        && c.g.is_finite()
                        && c.b.is_finite()
                        && c.a.is_finite()
                        && (0.0..=1.0).contains(&c.a),
                    "interpolate_color_oklab({a:?}, {b:?}, {t}) produced invalid color {c:?}"
                );
            }
        }
    }

    #[test]
    fn transition_advance_and_snap_reuse_lut_buffers_in_place() {
        let light = crate::win11::light();
        let dark = crate::win11::dark();
        let mut tr = ThemeTransition::new(&light);
        let bytes_ptr = tr.lut().bytes().as_ptr();
        let entries_ptr = tr.lut().entries().as_ptr();

        assert!(tr.begin(&dark, 1.0, 0.24));
        assert!(tr.advance_with_policy(1.12, MotionPolicy::normal()));
        assert_eq!(tr.lut().bytes().as_ptr(), bytes_ptr);
        assert_eq!(tr.lut().entries().as_ptr(), entries_ptr);

        assert!(!tr.advance_with_policy(1.30, MotionPolicy::normal()));
        assert_eq!(tr.lut().bytes().as_ptr(), bytes_ptr);
        assert_eq!(tr.lut().entries().as_ptr(), entries_ptr);
        assert_eq!(tr.lut().bytes(), ThemeLut::from_palette(&dark).bytes());

        tr.snap_to(&light);
        assert_eq!(tr.lut().bytes().as_ptr(), bytes_ptr);
        assert_eq!(tr.lut().bytes(), ThemeLut::from_palette(&light).bytes());
    }
}
