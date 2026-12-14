//! 通用 2D 视口状态原语：可逆 1:1 像素切换状态机与渐进式清晰度纹理过渡。
//!
//! - [`PixelZoomToggleState`]：首次触发时原子保存视口几何/适应态/平移约束快照，并以光标位置为锚点
//!   切换至 1:1 像素倍率（支持任意旋转与镜像组合下的零漂移计算）；二次触发时在同源前提下完整还原快照。
//! - [`ProgressiveTextureTransition`]：追踪同一渲染槽位从低清占位纹理升级至高清/原图纹理的过渡，
//!   过渡期间保留低清层以 `opacity = 1.0` 垫底绘制，同时将新高清层从 `0.0 → 1.0` 平滑淡入，
//!   消除双层半透明交叉造成的透底暗闪，并严格遵循 `reduced_motion`。

use rustc_hash::FxHashMap;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_asset::AssetId;
use unbound_math::Vec2;

use crate::ExternalTextureHandle;
use crate::canvas_camera::{apply_ortho_view_inverse, apply_ortho_view_matrix};

/// 2D 视口自适应模式三态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ViewportFitMode {
    /// 完整包含在视口内（Contain）。
    #[default]
    Contain,
    /// 短边铺满视口（Cover）。
    Cover,
    /// 自由缩放与平移（Free）。
    Free,
}

/// Cover 短边铺满下的单轴平移约束。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanConstraint {
    /// 无单轴约束，允许任意方向平移。
    #[default]
    None,
    /// 仅允许水平方向平移，垂直方向锁定。
    HorizontalOnly,
    /// 仅允许垂直方向平移，水平方向锁定。
    VerticalOnly,
}

/// 视口几何、适应三态、单轴平移约束与源标识快照。
#[derive(Clone, Debug, PartialEq)]
pub struct ViewportSnapshot {
    /// 当前缩放倍率（`1.0` 表示 100% 原始像素）。
    pub scale: f32,
    /// 相对视口中心的水平平移量（逻辑像素）。
    pub pan_x: f32,
    /// 相对视口中心的垂直平移量（逻辑像素）。
    pub pan_y: f32,
    /// 当前顺时针旋转角度（度）。
    pub rotation_deg: f32,
    /// 当前是否水平镜像。
    pub flip_x: bool,
    /// 当前是否垂直镜像。
    pub flip_y: bool,
    /// 是否处于自适应窗口模式。
    pub fit_mode: bool,
    /// 当前自适应三态（Contain / Cover / Free）。
    pub fit_state: ViewportFitMode,
    /// Cover 短边铺满下的单轴平移约束。
    pub pan_constraint: PanConstraint,
    /// 单轴平移约束下另一轴的锁定坐标。
    pub locked_pan_coord: f32,
    /// 单轴平移约束下的最小合法偏移。
    pub constraint_min_pan: f32,
    /// 单轴平移约束下的最大合法偏移。
    pub constraint_max_pan: f32,
    /// 快照所属内容源标识（用于跨源切换漏清理时的防呆校验）。
    pub source_key: Option<String>,
}

impl Default for ViewportSnapshot {
    fn default() -> Self {
        Self {
            scale: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            fit_mode: true,
            fit_state: ViewportFitMode::Contain,
            pan_constraint: PanConstraint::None,
            locked_pan_coord: 0.0,
            constraint_min_pan: 0.0,
            constraint_max_pan: 0.0,
            source_key: None,
        }
    }
}

impl ViewportSnapshot {
    /// 以指定基础几何构造默认无单轴约束的视口快照。
    #[must_use]
    pub fn basic(scale: f32, pan_x: f32, pan_y: f32, rotation_deg: f32, fit_mode: bool) -> Self {
        Self {
            scale,
            pan_x,
            pan_y,
            rotation_deg,
            flip_x: false,
            flip_y: false,
            fit_mode,
            fit_state: if fit_mode {
                ViewportFitMode::Contain
            } else {
                ViewportFitMode::Free
            },
            pan_constraint: PanConstraint::None,
            locked_pan_coord: 0.0,
            constraint_min_pan: 0.0,
            constraint_max_pan: 0.0,
            source_key: None,
        }
    }

    /// 附带水平/垂直镜像状态。
    #[must_use]
    pub fn with_flips(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    /// 附带内容源标识（用于防呆校验）。
    #[must_use]
    pub fn with_source_key(mut self, key: Option<String>) -> Self {
        self.source_key = key;
        self
    }

    /// 附带自适应三态与单轴平移约束参数。
    #[must_use]
    pub fn with_fit_constraint(
        mut self,
        fit_state: ViewportFitMode,
        pan_constraint: PanConstraint,
        locked_pan_coord: f32,
        constraint_min_pan: f32,
        constraint_max_pan: f32,
    ) -> Self {
        self.fit_state = fit_state;
        self.pan_constraint = pan_constraint;
        self.locked_pan_coord = locked_pan_coord;
        self.constraint_min_pan = constraint_min_pan;
        self.constraint_max_pan = constraint_max_pan;
        self
    }

    /// 检查两份快照是否指向不同内容源（双方均携带非空标识且不相等时返回 `true`）。
    #[must_use]
    pub fn is_different_source(&self, other: &Self) -> bool {
        matches!(
            (&self.source_key, &other.source_key),
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && a != b
        )
    }
}

/// 可逆 1:1 像素切换状态机。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PixelZoomToggleState {
    saved_snapshot: Option<ViewportSnapshot>,
    last_transition_instant: bool,
}

impl PixelZoomToggleState {
    /// 创建处于未激活态的 1:1 像素切换状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            saved_snapshot: None,
            last_transition_instant: false,
        }
    }

    /// 当前是否处于 1:1 像素切换激活态。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.saved_snapshot.is_some()
    }

    /// 读取进入 1:1 切换态前保存的原始视口快照。
    #[must_use]
    pub const fn saved_snapshot(&self) -> Option<&ViewportSnapshot> {
        self.saved_snapshot.as_ref()
    }

    /// 最近一次触发切换是否应采用无缓动瞬切（`reduced_motion == true`）。
    #[must_use]
    pub const fn last_transition_instant(&self) -> bool {
        self.last_transition_instant
    }

    /// 计算 1:1 切换的目标缩放倍率。
    ///
    /// - 常规模式返回 `1.0`；
    /// - 条带/嵌套缩放模式下当 `item_scale` 为 `Some(s)` 且 `s.is_finite() && s.abs() > 1e-6` 时，
    ///   按倒数映射返回 `(1.0_f64 / f64::from(s.abs())) as f32`。
    #[must_use]
    pub fn compute_target_100_scale(item_scale: Option<f32>) -> f32 {
        match item_scale {
            Some(s) if s.is_finite() && s.abs() > 1e-6 => (1.0_f64 / f64::from(s.abs())) as f32,
            _ => 1.0,
        }
    }

    /// 将光标坐标安全归一化至视口范围 `[0.0, w] × [0.0, h]`。
    ///
    /// 非有限光标坐标安全回退到视口中心 `(w * 0.5, h * 0.5)`，有限坐标钳制在视口矩形内。
    #[must_use]
    pub fn normalize_cursor(cursor: (f32, f32), viewport_size: (f32, f32)) -> (f32, f32) {
        let w = if viewport_size.0.is_finite() && viewport_size.0 > 0.0 {
            viewport_size.0
        } else {
            0.0
        };
        let h = if viewport_size.1.is_finite() && viewport_size.1 > 0.0 {
            viewport_size.1
        } else {
            0.0
        };
        let x = if cursor.0.is_finite() {
            cursor.0.clamp(0.0, w)
        } else {
            w * 0.5
        };
        let y = if cursor.1.is_finite() {
            cursor.1.clamp(0.0, h)
        } else {
            h * 0.5
        };
        (x, y)
    }

    /// 原子取出已保存的原始视口快照并退出 1:1 激活态。
    #[must_use]
    pub fn cancel_and_restore(&mut self) -> Option<ViewportSnapshot> {
        self.saved_snapshot.take()
    }

    /// 触发一次 1:1 像素切换。
    ///
    /// - 未激活时：原子保存 `current`，以 `cursor_in_viewport` 为锚点计算目标 1:1 视口，
    ///   保证任意旋转角度与水平/垂直镜像组合下光标下像素严格零漂移；
    /// - 已激活时：先校验 `source_key` 防呆一致性；若来源一致则完整还原 `saved_snapshot` 并退出激活态；
    ///   若跨内容源则自动作废旧快照并对新内容重新执行首次 1:1 进入。
    #[must_use]
    pub fn trigger(
        &mut self,
        current: ViewportSnapshot,
        cursor_in_viewport: (f32, f32),
        viewport_size: (f32, f32),
        item_scale: Option<f32>,
        policy: MotionPolicy,
    ) -> ViewportSnapshot {
        self.last_transition_instant = policy.should_snap_for(MotionCategory::Movement, false);

        if let Some(restored) = self.saved_snapshot.take()
            && !restored.is_different_source(&current)
        {
            return restored;
        }

        let target_scale_f32 = Self::compute_target_100_scale(item_scale);
        let target_scale = f64::from(target_scale_f32);
        let norm_cursor = Self::normalize_cursor(cursor_in_viewport, viewport_size);

        let current_scale = if current.scale.is_finite() && current.scale.abs() > 1e-6 {
            f64::from(current.scale)
        } else {
            1.0_f64
        };

        let center_x = viewport_size.0 * 0.5;
        let center_y = viewport_size.1 * 0.5;
        let anchor = Vec2::new(norm_cursor.0 - center_x, norm_cursor.1 - center_y);
        let rel_before = Vec2::new(
            ((f64::from(anchor.x) - f64::from(current.pan_x)) / current_scale) as f32,
            ((f64::from(anchor.y) - f64::from(current.pan_y)) / current_scale) as f32,
        );
        let content_pt = apply_ortho_view_inverse(
            rel_before,
            current.rotation_deg,
            current.flip_x,
            current.flip_y,
        );
        let mapped_after = apply_ortho_view_matrix(
            content_pt,
            current.rotation_deg,
            current.flip_x,
            current.flip_y,
        );
        let new_pan_x = f64::from(anchor.x) - f64::from(mapped_after.x) * target_scale;
        let new_pan_y = f64::from(anchor.y) - f64::from(mapped_after.y) * target_scale;

        let rotation_deg = current.rotation_deg;
        let flip_x = current.flip_x;
        let flip_y = current.flip_y;
        let source_key = current.source_key.clone();
        self.saved_snapshot = Some(current);

        ViewportSnapshot {
            scale: target_scale_f32,
            pan_x: new_pan_x as f32,
            pan_y: new_pan_y as f32,
            rotation_deg,
            flip_x,
            flip_y,
            fit_mode: false,
            fit_state: ViewportFitMode::Free,
            pan_constraint: PanConstraint::None,
            locked_pan_coord: 0.0,
            constraint_min_pan: 0.0,
            constraint_max_pan: 0.0,
            source_key,
        }
    }

    /// 作废白名单 1：用户主动执行缩放、平移、旋转、翻转或适应窗口时作废已保存快照。
    pub fn on_user_viewport_changed(&mut self) {
        self.saved_snapshot = None;
    }

    /// 作废白名单 2：切换内容条目或源时作废已保存快照。
    pub fn on_source_switched(&mut self) {
        self.saved_snapshot = None;
    }
}

/// 清晰度渐进过渡可追踪的纹理源（压缩纹理资产或外部 GPU 纹理句柄）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureSource {
    /// 压缩缩略图资产（`AssetId`, `width`, `height`, `pre_rotated_cw90`）。
    Bc7 {
        /// 上游纹理资产标识。
        asset: AssetId,
        /// 原始逻辑宽。
        width: u32,
        /// 原始逻辑高。
        height: u32,
        /// 底层像素是否以顺时针 90° 预旋转方式存储。
        pre_rotated_cw90: bool,
    },
    /// 外部 GPU 纹理句柄（RGBA 缩略图或全分辨率解码纹理）。
    External(ExternalTextureHandle),
}

/// 纹理源所处的清晰度档位（严格单调：仅当档位提升时触发渐进淡入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureQualityTier {
    /// 低清占位缩略图。
    LowThumbnail = 0,
    /// 高清缩略图。
    HighThumbnail = 1,
    /// 全分辨率原始纹理。
    Original = 2,
}

/// 单个表面槽位的清晰度渐进过渡状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureTransitionEntry {
    /// 当前正在展示的目标纹理源。
    pub current_source: TextureSource,
    /// 当前目标纹理源所属清晰度档位。
    pub current_tier: TextureQualityTier,
    /// 升级期间保持 `opacity = 1.0` 垫底绘制的旧低清纹理源；未过渡或已完成时为 `None`。
    pub base_source: Option<TextureSource>,
    /// 已流逝过渡时间（毫秒）。
    pub elapsed_ms: f32,
    /// 过渡总时长（毫秒）。
    pub duration_ms: f32,
}

impl TextureTransitionEntry {
    /// 当前是否处于活跃过渡期。
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.base_source.is_some()
            && self.duration_ms.is_finite()
            && self.duration_ms > 0.0
            && self.elapsed_ms < self.duration_ms
    }

    /// 返回新高清层的当前覆盖不透明度（`0.0..=1.0`；非活跃态返回 `1.0`）。
    #[must_use]
    pub fn incoming_alpha(&self) -> f32 {
        if !self.is_active() {
            return 1.0;
        }
        (self.elapsed_ms / self.duration_ms).clamp(0.0, 1.0)
    }
}

/// 单次观测并解析后返回给渲染层的双层描述：`(垫底低清源, 当前主层源, 主层不透明度)`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressiveTextureResolve {
    /// 若处于升级过渡中，返回保持 `opacity = 1.0` 垫底绘制的旧低清层；否则为 `None`。
    pub base_low_source: Option<TextureSource>,
    /// 当前主层纹理源（处于过渡中时为新就绪的高清/原图层）。
    pub primary_source: TextureSource,
    /// 主层不透明度（`0.0..=1.0`，垫底低清层恒为 `1.0`）。
    pub primary_opacity: f32,
}

/// 通用 2D 表面清晰度渐进过渡状态机（低清层垫底 + 高清层淡入，遵循 `reduced_motion`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgressiveTextureTransition {
    entries: FxHashMap<String, TextureTransitionEntry>,
}

impl ProgressiveTextureTransition {
    /// 创建空的渐进式清晰度过渡状态机。
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: FxHashMap::default(),
        }
    }

    /// 清空全部槽位状态。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// 移除指定槽位的渐进过渡状态。
    pub fn remove_slot(&mut self, slot_key: &str) -> bool {
        self.entries.remove(slot_key).is_some()
    }

    /// 批量移除指定前缀下的全部槽位。
    pub fn remove_prefix(&mut self, prefix: &str) {
        self.entries.retain(|key, _| !key.starts_with(prefix));
    }

    /// 在渲染期观测某槽位的纹理变化，返回本帧应当渲染的垫底低清层与主层及其不透明度。
    pub fn observe_and_resolve(
        &mut self,
        slot_key: &str,
        new_source: TextureSource,
        new_tier: TextureQualityTier,
        enabled: bool,
        duration_ms: u16,
        policy: MotionPolicy,
    ) -> ProgressiveTextureResolve {
        let speed = policy.effective_speed_for(MotionCategory::SurfaceFade);
        let clamped_duration = if speed > 0.0 {
            ((f32::from(duration_ms.min(600)) / speed).round() as u16).max(1)
        } else {
            0
        };
        let can_transition = enabled
            && !policy.should_snap_for(MotionCategory::SurfaceFade, false)
            && clamped_duration > 0;

        if let Some(entry) = self.entries.get_mut(slot_key) {
            if entry.current_source == new_source {
                if entry.is_active() {
                    let alpha = entry.incoming_alpha();
                    return ProgressiveTextureResolve {
                        base_low_source: entry.base_source,
                        primary_source: new_source,
                        primary_opacity: alpha,
                    };
                }
                entry.base_source = None;
                return ProgressiveTextureResolve {
                    base_low_source: None,
                    primary_source: new_source,
                    primary_opacity: 1.0,
                };
            }

            if can_transition && new_tier > entry.current_tier {
                let prev_source = entry.current_source;
                entry.base_source = Some(prev_source);
                entry.current_source = new_source;
                entry.current_tier = new_tier;
                entry.elapsed_ms = 0.0;
                entry.duration_ms = f32::from(clamped_duration);
                return ProgressiveTextureResolve {
                    base_low_source: Some(prev_source),
                    primary_source: new_source,
                    primary_opacity: 0.0,
                };
            }

            entry.current_source = new_source;
            entry.current_tier = new_tier;
            entry.base_source = None;
            entry.elapsed_ms = 0.0;
            entry.duration_ms = 0.0;
            return ProgressiveTextureResolve {
                base_low_source: None,
                primary_source: new_source,
                primary_opacity: 1.0,
            };
        }

        self.entries.insert(
            slot_key.to_owned(),
            TextureTransitionEntry {
                current_source: new_source,
                current_tier: new_tier,
                base_source: None,
                elapsed_ms: 0.0,
                duration_ms: 0.0,
            },
        );
        ProgressiveTextureResolve {
            base_low_source: None,
            primary_source: new_source,
            primary_opacity: 1.0,
        }
    }

    /// 推进所有活跃清晰度渐进过渡时钟 `dt_ms`（毫秒）；返回是否有动画处于活跃状态或本帧刚收尾。
    pub fn step(&mut self, dt_ms: f32) -> bool {
        let mut any_progressed = false;
        for entry in self.entries.values_mut() {
            if !entry.is_active() {
                continue;
            }
            any_progressed = true;
            if dt_ms.is_finite() && dt_ms > 0.0 {
                entry.elapsed_ms += dt_ms;
            }
            if entry.elapsed_ms >= entry.duration_ms {
                entry.base_source = None;
                entry.elapsed_ms = 0.0;
                entry.duration_ms = 0.0;
            }
        }
        any_progressed
    }

    /// 返回当前是否存在尚未收敛的清晰度渐进过渡。
    #[must_use]
    pub fn has_active(&self) -> bool {
        self.entries.values().any(TextureTransitionEntry::is_active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::MotionPolicy;

    #[test]
    fn pixel_zoom_toggle_preserves_cursor_anchor_across_rotations_and_flips() {
        let viewport = (1280.0, 800.0);
        let cursor = (812.0, 265.0);
        for &deg in &[0.0_f32, 45.0, 135.0, 225.0, 315.0] {
            for &fx in &[false, true] {
                for &fy in &[false, true] {
                    let mut toggle = PixelZoomToggleState::new();
                    let initial = ViewportSnapshot::basic(0.45, -28.0, 42.0, deg, true)
                        .with_flips(fx, fy)
                        .with_source_key(Some("item://a.png".to_owned()));
                    let anchor =
                        Vec2::new(cursor.0 - viewport.0 * 0.5, cursor.1 - viewport.1 * 0.5);
                    let before_pt = apply_ortho_view_inverse(
                        Vec2::new(
                            (anchor.x - initial.pan_x) / initial.scale,
                            (anchor.y - initial.pan_y) / initial.scale,
                        ),
                        initial.rotation_deg,
                        initial.flip_x,
                        initial.flip_y,
                    );
                    let zoomed = toggle.trigger(
                        initial.clone(),
                        cursor,
                        viewport,
                        None,
                        MotionPolicy::normal(),
                    );
                    assert!(toggle.is_active());
                    assert!((zoomed.scale - 1.0).abs() < 1e-5);
                    let after_pt = apply_ortho_view_inverse(
                        Vec2::new(
                            (anchor.x - zoomed.pan_x) / zoomed.scale,
                            (anchor.y - zoomed.pan_y) / zoomed.scale,
                        ),
                        zoomed.rotation_deg,
                        zoomed.flip_x,
                        zoomed.flip_y,
                    );
                    assert!((before_pt.x - after_pt.x).abs() < 1e-2);
                    assert!((before_pt.y - after_pt.y).abs() < 1e-2);

                    let restored =
                        toggle.trigger(zoomed, cursor, viewport, None, MotionPolicy::normal());
                    assert!(!toggle.is_active());
                    assert_eq!(restored, initial);
                }
            }
        }
    }

    #[test]
    fn pixel_zoom_toggle_respects_source_guard_and_invalidation_whitelist() {
        let mut toggle = PixelZoomToggleState::new();
        let a = ViewportSnapshot::basic(0.5, 10.0, -5.0, 0.0, true)
            .with_source_key(Some("source_a".to_owned()));
        let _ = toggle.trigger(
            a,
            (400.0, 300.0),
            (800.0, 600.0),
            None,
            MotionPolicy::normal(),
        );
        assert!(toggle.is_active());

        let b = ViewportSnapshot::basic(0.6, 0.0, 0.0, 0.0, true)
            .with_source_key(Some("source_b".to_owned()));
        let reentered = toggle.trigger(
            b.clone(),
            (400.0, 300.0),
            (800.0, 600.0),
            None,
            MotionPolicy::normal(),
        );
        assert!(toggle.is_active());
        assert_eq!(reentered.source_key.as_deref(), Some("source_b"));
        assert_eq!(toggle.saved_snapshot(), Some(&b));

        toggle.on_user_viewport_changed();
        assert!(!toggle.is_active());
    }

    #[test]
    fn progressive_texture_transition_fades_in_over_opaque_base_and_respects_reduced_motion() {
        let mut state = ProgressiveTextureTransition::new();
        let low = TextureSource::Bc7 {
            asset: AssetId(10),
            width: 256,
            height: 256,
            pre_rotated_cw90: false,
        };
        let high = TextureSource::External(ExternalTextureHandle(200));

        let r0 = state.observe_and_resolve(
            "stage:/a",
            low,
            TextureQualityTier::LowThumbnail,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert!(r0.base_low_source.is_none());
        assert!((r0.primary_opacity - 1.0).abs() < 1e-6);

        let r1 = state.observe_and_resolve(
            "stage:/a",
            high,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert_eq!(r1.base_low_source, Some(low));
        assert_eq!(r1.primary_source, high);
        assert!((r1.primary_opacity - 0.0).abs() < 1e-6);
        assert!(state.has_active());

        assert!(state.step(75.0));
        let r2 = state.observe_and_resolve(
            "stage:/a",
            high,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert_eq!(r2.base_low_source, Some(low));
        assert!((r2.primary_opacity - 0.5).abs() < 1e-4);

        assert!(state.step(80.0));
        assert!(!state.has_active());
        let r3 = state.observe_and_resolve(
            "stage:/a",
            high,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert!(r3.base_low_source.is_none());
        assert!((r3.primary_opacity - 1.0).abs() < 1e-6);

        // reduced_motion == true 时直接瞬切
        let low2 = TextureSource::External(ExternalTextureHandle(11));
        let high2 = TextureSource::External(ExternalTextureHandle(22));
        let _ = state.observe_and_resolve(
            "stage:/b",
            low2,
            TextureQualityTier::HighThumbnail,
            true,
            150,
            MotionPolicy::reduced(),
        );
        let r_inst = state.observe_and_resolve(
            "stage:/b",
            high2,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::reduced(),
        );
        assert!(r_inst.base_low_source.is_none());
        assert!((r_inst.primary_opacity - 1.0).abs() < 1e-6);
    }
}
