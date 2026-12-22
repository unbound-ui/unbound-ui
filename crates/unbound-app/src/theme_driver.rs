//! 框架级统一主题过渡驱动器（ADR 0034）。
//!
//! 所有交互式宿主（单窗运行器 `WindowedRunner`、多窗协调器 `MultiWindowCoordinator`、
//! 展厅 `apps/showcase` 及自定义主循环宿主）均通过 [`ThemeTransitionDriver`] 驱动主题切换与
//! 4 KiB LUT 上传，避免各自重复维护 `ThemeState` / 时钟 / 减弱动画逻辑而漏掉过渡动画。

use std::time::Instant;

use unbound_anim::MotionPolicy;

use unbound_gpu::frame::Renderer;
use unbound_math::color::Color;
use unbound_theme::{
    AccentBrand, Palette, ProductPreset, ThemeKind, ThemeLut, ThemeSet, ThemeState,
    ThemeTransition, ThemeTransitionConfig, Win11AccentPalette,
};

fn build_theme_set(
    preset: ProductPreset,
    accent: AccentBrand,
    system_accent: Option<Color>,
) -> ThemeSet {
    if let Some(color) = system_accent {
        if let Some(pal) = unbound_platform::read_system_accent_palette() {
            let base = pal.base_color();
            if (base.r - color.r).abs() < 1e-3
                && (base.g - color.g).abs() < 1e-3
                && (base.b - color.b).abs() < 1e-3
            {
                let win11_pal = Win11AccentPalette {
                    light3: pal.light3_color(),
                    light2: pal.light2_color(),
                    light1: pal.light1_color(),
                    base,
                    dark1: pal.dark1_color(),
                    dark2: pal.dark2_color(),
                    dark3: pal.dark3_color(),
                };
                return ThemeSet::for_product_with_win11_accent_palette(
                    preset,
                    accent,
                    Some(win11_pal),
                );
            }
        }
    }
    ThemeSet::for_product_with_system_accent(preset, accent, system_accent)
}

/// 主题快照识别键（明暗种类、产品预设、品牌强调色与系统强调色比特表示）。
pub type ThemeSnapshotKey = (ThemeKind, ProductPreset, AccentBrand, Option<[u32; 4]>);

/// 从主题配置构造标准 [`ThemeSnapshotKey`]。
#[must_use]
pub fn make_theme_snapshot_key(
    theme: ThemeKind,
    preset: ProductPreset,
    accent: AccentBrand,
    system_accent: Option<Color>,
) -> ThemeSnapshotKey {
    let sys_bits =
        system_accent.map(|c| [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()]);
    (theme, preset, accent, sys_bits)
}

/// 单次主题同步的结果摘要。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThemeSyncOutcome {
    /// 本帧是否需要向渲染器上传（或已上传）4 KiB LUT。
    pub lut_updated: bool,
    /// 主题过渡是否仍在进行中（为 `true` 时宿主必须继续请求下一帧）。
    pub animating: bool,
    /// 当前过渡剩余时长（秒），供自绘后景双纹理叠化继承。
    pub remaining_secs: f32,
    /// 原生后景（如 DWM `DWMWA_USE_IMMERSIVE_DARK_MODE`）应同步的目标主题。
    pub backdrop_theme: ThemeKind,
}

/// 生成自定义调色板同步身份键：由单调递增 `custom_palette_revision` 与解析后的 [`ThemeKind`] 组合而成。
pub const fn make_custom_palette_sync_id(revision: u64, theme: ThemeKind) -> u64 {
    let kind_bits = match theme {
        ThemeKind::Light => 0u64,
        ThemeKind::Dark => 1u64,
        ThemeKind::HighContrast => 2u64,
    };
    (revision << 2) | kind_bits
}

/// 统一主题过渡驱动器。
///
/// 持有内部 [`ThemeTransition`] 与单调时钟，支持两种使用模式：
/// - 通用预设模式（[`Self::sync_preset`]）：面向 `WindowedRunner` / `MultiWindowCoordinator`；
/// - 自定义调色板模式（[`Self::sync_palette`]）：面向持有自有 `ThemeSet` 的自定义宿主（如 `apps/showcase`）。
#[derive(Clone, Debug)]
pub struct ThemeTransitionDriver {
    theme: ThemeState,
    transition: ThemeTransition,
    clock_epoch: Instant,
    /// 最近一次已同步的通用预设快照键；`None` 表示尚未完成首帧同步或已失效（触发强制瞬切）。
    uploaded_preset: Option<ThemeSnapshotKey>,
    /// 最近一次已上传至主窗渲染器的后景透明态；与 `uploaded_preset` 解耦以避免透明性翻转误触瞬切。
    uploaded_transparent_backdrop: Option<bool>,
    /// 最近一次已刷新至内部 `ThemeState` 的通用预设快照键（含无渲染器刷新）。
    state_preset: Option<ThemeSnapshotKey>,
    /// 最近一次已刷新至内部 `ThemeState` 的后景透明态（含无渲染器刷新）。
    state_transparent_backdrop: Option<bool>,
    /// 最近一次已同步的自定义调色板标识；`None` 表示尚未完成首帧同步或已失效（触发强制瞬切）。
    uploaded_custom_id: Option<u64>,
    /// 当前窗口是否处于透明 DWM（Mica/Tabbed）后景态；开启时对深色调色板应用 `mica_veil` 校准。
    transparent_backdrop: bool,
    /// 透明云母开启时同步维护的未校准不透明 `ThemeState`；不透明窗口恒为 `None`（零开销）。
    opaque_theme: Option<ThemeState>,
    /// 透明云母开启时与主 `transition` 共享同一 240ms Oklab 时钟的不透明副 `ThemeTransition`。
    opaque_transition: Option<ThemeTransition>,
}

impl ThemeTransitionDriver {
    /// 使用指定 [`ThemeSet`] 与初始主题构造驱动器（初始处于静止态，首帧强制瞬切）。
    #[must_use]
    pub fn new(set: ThemeSet, initial: ThemeKind) -> Self {
        let theme = ThemeState::new(set, initial);
        let transition = ThemeTransition::new(theme.active_palette());
        Self {
            theme,
            transition,
            clock_epoch: Instant::now(),
            uploaded_preset: None,
            uploaded_transparent_backdrop: None,
            state_preset: None,
            state_transparent_backdrop: None,
            uploaded_custom_id: None,
            transparent_backdrop: false,
            opaque_theme: None,
            opaque_transition: None,
        }
    }

    /// 同步透明 DWM（Mica/Tabbed）后景标志。
    ///
    /// 仅记录目标透明态，不清空首帧/设备丢失瞬切哨兵（`uploaded_preset` / `state_preset` /
    /// `uploaded_custom_id`），避免 `Light/Dark <-> HighContrast` 伴随透明性翻转时次帧强杀过渡。
    pub fn set_transparent_backdrop(&mut self, transparent: bool) {
        self.transparent_backdrop = transparent;
    }

    /// 返回当前是否启用透明 DWM（Mica/Tabbed）深色薄纱校准。
    #[must_use]
    pub const fn transparent_backdrop(&self) -> bool {
        self.transparent_backdrop
    }

    /// 标记已上传快照失效（如 Vulkan 设备重建后），确保下一帧强制瞬切重传 4 KiB LUT。
    pub fn invalidate_uploaded(&mut self) {
        self.uploaded_preset = None;
        self.uploaded_transparent_backdrop = None;
        self.uploaded_custom_id = None;
    }

    /// 当前主题过渡是否正在进行中。
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.transition.is_active()
            || self
                .opaque_transition
                .as_ref()
                .is_some_and(ThemeTransition::is_active)
    }

    /// 读取内部 [`ThemeState`] 只读视图（含外框与焦点标准化度量）。
    #[must_use]
    pub const fn theme_state(&self) -> &ThemeState {
        &self.theme
    }

    /// 同步外框与焦点几何度量配置至内部 [`ThemeState`]。
    pub fn sync_outline_settings(&mut self, settings: unbound_theme::OutlineSettings) -> bool {
        let mut changed = self.theme.set_outline_settings(settings);
        if let Some(opaque_theme) = &mut self.opaque_theme {
            changed |= opaque_theme.set_outline_settings(settings);
        }
        changed
    }

    fn rebuild_theme_preserving_outline(
        &mut self,
        key: ThemeSnapshotKey,
        system_accent: Option<Color>,
    ) {
        let prev_outline = self.theme.outline_settings();
        let raw_set = build_theme_set(key.1, key.2, system_accent);
        if self.transparent_backdrop {
            let mut opaque_state = ThemeState::new(raw_set.clone(), key.0);
            let _ = opaque_state.set_outline_settings(prev_outline);
            self.opaque_theme = Some(opaque_state);
            let calibrated_set = raw_set.with_transparent_mica_calibration(true);
            self.theme = ThemeState::new(calibrated_set, key.0);
            let _ = self.theme.set_outline_settings(prev_outline);
        } else {
            self.opaque_theme = None;
            self.opaque_transition = None;
            self.theme = ThemeState::new(raw_set, key.0);
            let _ = self.theme.set_outline_settings(prev_outline);
        }
    }

    /// 当前线性进度（`0.0..=1.0`，静止时恒为 `1.0`）。
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.transition.progress()
    }

    /// 当前目标主题种类。
    #[must_use]
    pub const fn target_kind(&self) -> ThemeKind {
        self.transition.target_kind()
    }

    /// 当前原生后景应采用的主题（按 ADR 0034 修订版，从 `t = 0` 即刻返回目标主题）。
    #[must_use]
    pub const fn effective_backdrop_theme(&self) -> ThemeKind {
        self.transition.effective_backdrop_theme()
    }

    /// 当前帧可直接上传至 GPU 的 4 KiB 主题 LUT。
    #[must_use]
    pub const fn lut(&self) -> &ThemeLut {
        self.transition.lut()
    }

    /// 透明云母开启时可供 `PrimFlags::OPAQUE_SURFACE` 图元采样的未校准不透明副 4 KiB LUT；
    /// 不透明窗口恒返回 `None`。
    #[must_use]
    pub fn opaque_lut(&self) -> Option<&ThemeLut> {
        self.opaque_transition.as_ref().map(ThemeTransition::lut)
    }

    /// 将当前主 LUT 与（若存在）不透明副 LUT 同步写入渲染器。
    ///
    /// 当无不透明副 LUT（如不透明窗口）时调用 `clear_opaque_theme_lut()`，保证副 LUT 槽位恒清空。
    ///
    /// # Errors
    /// 透传 `Renderer::write_theme_lut` 或 `Renderer::write_opaque_theme_lut` 的错误。
    pub fn upload_luts_to_renderer(
        &self,
        renderer: &mut Renderer,
    ) -> Result<(), unbound_gpu::GpuError> {
        renderer.write_theme_lut(self.transition.lut())?;
        if let Some(opaque_lut) = self.opaque_lut() {
            renderer.write_opaque_theme_lut(opaque_lut)?;
        } else {
            renderer.clear_opaque_theme_lut();
        }
        Ok(())
    }

    /// 依据托盘外观主题模式解析对应的 4 KiB 主题 LUT 与深色窗口标志。
    ///
    /// - `TrayThemeMode::Light` / `Dark` / `HighContrast` 使用当前产品预设与强调色的对应调色板；
    /// - `TrayThemeMode::System` 复用当前主窗口生效的主题 LUT。
    #[must_use]
    pub fn lut_for_tray_theme(&self, mode: unbound_platform::TrayThemeMode) -> (ThemeLut, bool) {
        match mode {
            unbound_platform::TrayThemeMode::Light => (
                ThemeLut::from_palette(self.theme.palette(ThemeKind::Light)),
                false,
            ),
            unbound_platform::TrayThemeMode::Dark => (
                ThemeLut::from_palette(self.theme.palette(ThemeKind::Dark)),
                true,
            ),
            unbound_platform::TrayThemeMode::HighContrast => (
                ThemeLut::from_palette(self.theme.palette(ThemeKind::HighContrast)),
                true,
            ),
            unbound_platform::TrayThemeMode::System => {
                if !self.transition.is_active()
                    && self.state_preset.is_some()
                    && (self.state_preset != self.uploaded_preset
                        || self.state_transparent_backdrop != self.uploaded_transparent_backdrop)
                {
                    (
                        ThemeLut::from_palette(self.theme.active_palette()),
                        self.theme.active_palette().kind() != ThemeKind::Light,
                    )
                } else {
                    (
                        self.transition.lut().clone(),
                        self.transition.target_kind() != ThemeKind::Light,
                    )
                }
            }
        }
    }

    /// 返回自驱动器创建以来的单调时间（秒）。
    #[must_use]
    pub fn elapsed_secs(&self) -> f64 {
        self.clock_epoch.elapsed().as_secs_f64()
    }

    /// 立即将主题与过渡状态吸附至给定预设快照（用于 `Suspended` 恢复或无头/差分强制瞬切）。
    pub fn snap_preset(
        &mut self,
        key: ThemeSnapshotKey,
        system_accent: Option<Color>,
        renderer: Option<&mut Renderer>,
    ) {
        self.rebuild_theme_preserving_outline(key, system_accent);
        self.transition.snap_to(self.theme.active_palette());
        if let Some(opaque_theme) = &self.opaque_theme {
            if let Some(opaque_tr) = &mut self.opaque_transition {
                opaque_tr.snap_to(opaque_theme.active_palette());
            } else {
                self.opaque_transition = Some(ThemeTransition::new(opaque_theme.active_palette()));
            }
        } else {
            self.opaque_transition = None;
        }
        self.uploaded_preset = Some(key);
        self.uploaded_transparent_backdrop = Some(self.transparent_backdrop);
        self.state_preset = Some(key);
        self.state_transparent_backdrop = Some(self.transparent_backdrop);
        if let Some(renderer) = renderer {
            let _ = self.upload_luts_to_renderer(renderer);
        }
    }

    /// 确保内部 `ThemeState` 与目标预设快照及当前透明后景校准状态一致。
    ///
    /// 仅当产品预设、强调色或 `transparent_backdrop` 校准状态变化时重建 `ThemeSet`，
    /// 否则直接原地切换 `ThemeKind`。
    fn ensure_theme_state(&mut self, key: ThemeSnapshotKey, system_accent: Option<Color>) {
        let prev_preset_accent = self
            .state_preset
            .or(self.uploaded_preset)
            .map(|(_, p, a, sa)| (p, a, sa));
        let prev_transparent = self
            .state_transparent_backdrop
            .or(self.uploaded_transparent_backdrop);
        if prev_preset_accent != Some((key.1, key.2, key.3))
            || prev_transparent != Some(self.transparent_backdrop)
        {
            self.rebuild_theme_preserving_outline(key, system_accent);
        } else {
            let _ = self.theme.switch(key.0);
            if let Some(opaque_theme) = &mut self.opaque_theme {
                let _ = opaque_theme.switch(key.0);
            }
        }
    }

    /// 无渲染器依赖地刷新内部 `ThemeState`（供主窗隐藏/休眠期间自绘托盘菜单等独立表面使用）。
    ///
    /// 仅更新内部 `ThemeState` 与 `state_preset` / `state_transparent_backdrop`，
    /// 绝不调用 `self.transition.snap_to` 覆写进行中或待启动的主窗过渡，
    /// 也绝不覆写主窗 GPU 上传账本 `uploaded_preset`，确保主窗恢复出帧时仍能按需补传 4 KiB LUT。
    /// 返回 `true` 表示状态确有更新。
    pub fn sync_preset_without_renderer(
        &mut self,
        key: ThemeSnapshotKey,
        system_accent: Option<Color>,
    ) -> bool {
        if self.state_preset == Some(key)
            && self.state_transparent_backdrop == Some(self.transparent_backdrop)
        {
            return false;
        }
        self.ensure_theme_state(key, system_accent);
        self.state_preset = Some(key);
        self.state_transparent_backdrop = Some(self.transparent_backdrop);
        true
    }

    /// 同步通用预设主题并在需要时推进过渡（不绑定真实渲染器，便于无头单测与多窗复用）。
    pub fn sync_preset_at(
        &mut self,
        key: ThemeSnapshotKey,
        system_accent: Option<Color>,
        config: ThemeTransitionConfig,
        now_secs: f64,
        trigger_secs: f64,
        policy: MotionPolicy,
    ) -> ThemeSyncOutcome {
        let key_changed = self.uploaded_preset != Some(key);
        let backdrop_changed =
            self.uploaded_transparent_backdrop != Some(self.transparent_backdrop);
        let needs_sync = key_changed || backdrop_changed;
        if !needs_sync && !self.is_active() {
            return ThemeSyncOutcome {
                lut_updated: false,
                animating: false,
                remaining_secs: 0.0,
                backdrop_theme: self.transition.effective_backdrop_theme(),
            };
        }

        let mut transition_mutated = false;
        if needs_sync {
            self.ensure_theme_state(key, system_accent);
            if self.uploaded_preset.is_none() {
                self.transition.snap_to(self.theme.active_palette());
                if let Some(opaque_theme) = &self.opaque_theme {
                    if let Some(opaque_tr) = &mut self.opaque_transition {
                        opaque_tr.snap_to(opaque_theme.active_palette());
                    } else {
                        self.opaque_transition =
                            Some(ThemeTransition::new(opaque_theme.active_palette()));
                    }
                } else {
                    self.opaque_transition = None;
                }
                transition_mutated = true;
            } else if !key_changed && backdrop_changed && self.transition.is_active() {
                // 过渡进行中且目标主题未变，仅因后景透明态翻转触发 `mica_veil` 校准微调：
                // 原地更新目标色板而不重置起始时间、起始色板与已走进度。
                transition_mutated = self
                    .transition
                    .retarget_without_reset(self.theme.active_palette());
                if let Some(opaque_theme) = &self.opaque_theme {
                    if let Some(opaque_tr) = &mut self.opaque_transition {
                        let _ = opaque_tr.retarget_without_reset(opaque_theme.active_palette());
                    } else {
                        // 从不透明态切入透明云母：克隆主过渡以无缝继承起始时间、起点与已走进度。
                        let mut opaque_tr = self.transition.clone();
                        let _ = opaque_tr.retarget_without_reset(opaque_theme.active_palette());
                        self.opaque_transition = Some(opaque_tr);
                        transition_mutated = true;
                    }
                } else {
                    self.opaque_transition = None;
                }
            } else {
                let duration = config.effective_duration_for_policy(policy);
                let prev_main_snapshot = (self.opaque_theme.is_some()
                    && self.opaque_transition.is_none())
                .then(|| self.transition.clone());
                transition_mutated =
                    self.transition
                        .begin(self.theme.active_palette(), trigger_secs, duration);
                if let Some(opaque_theme) = &self.opaque_theme {
                    if let Some(opaque_tr) = &mut self.opaque_transition {
                        let opaque_mutated =
                            opaque_tr.begin(opaque_theme.active_palette(), trigger_secs, duration);
                        transition_mutated |= opaque_mutated;
                    } else if let Some(mut opaque_tr) = prev_main_snapshot {
                        let _ =
                            opaque_tr.begin(opaque_theme.active_palette(), trigger_secs, duration);
                        self.opaque_transition = Some(opaque_tr);
                    } else {
                        self.opaque_transition =
                            Some(ThemeTransition::new(opaque_theme.active_palette()));
                    }
                } else {
                    self.opaque_transition = None;
                }
            }
        }

        let was_active = self.is_active();
        let still_active_main = self.transition.advance_with_policy(now_secs, policy);
        let still_active_opaque = self
            .opaque_transition
            .as_mut()
            .is_some_and(|tr| tr.advance_with_policy(now_secs, policy));
        let still_active = still_active_main || still_active_opaque;
        self.uploaded_preset = Some(key);
        self.uploaded_transparent_backdrop = Some(self.transparent_backdrop);
        self.state_preset = Some(key);
        self.state_transparent_backdrop = Some(self.transparent_backdrop);
        self.uploaded_custom_id = None;
        ThemeSyncOutcome {
            lut_updated: was_active || still_active || transition_mutated,
            animating: still_active,
            remaining_secs: self.transition.remaining_secs(now_secs),
            backdrop_theme: self.transition.effective_backdrop_theme(),
        }
    }

    /// 同步通用预设主题并直接上传 4 KiB LUT 至渲染器（透明云母模式下同步上传双 LUT）。
    pub fn sync_preset(
        &mut self,
        key: ThemeSnapshotKey,
        system_accent: Option<Color>,
        config: ThemeTransitionConfig,
        policy: MotionPolicy,
        renderer: Option<&mut Renderer>,
    ) -> ThemeSyncOutcome {
        let now_secs = self.elapsed_secs();
        let outcome = self.sync_preset_at(key, system_accent, config, now_secs, now_secs, policy);
        if outcome.lut_updated {
            if let Some(renderer) = renderer {
                if let Err(error) = self.upload_luts_to_renderer(renderer) {
                    eprintln!("[unbound-app] Could not upload the theme LUT: {error:?}");
                }
            }
        }
        outcome
    }

    /// 同步自定义调色板（供 `apps/showcase` 及应用自定义双套调色板宿主使用）并推进过渡。
    ///
    /// 当 `force_instant` 为 `true`（如屏幕捕获对照或差分采集）或首帧同步时强制瞬切。
    /// 若当前窗口启用了透明 DWM（Mica/Tabbed）后景，自动对 `Light`/`Dark` 应用 `mica_veil` 校准。
    pub fn sync_palette_at(
        &mut self,
        id: u64,
        palette: &Palette,
        config: ThemeTransitionConfig,
        now_secs: f64,
        policy: MotionPolicy,
        force_instant: bool,
    ) -> ThemeSyncOutcome {
        let id_changed = self.uploaded_custom_id != Some(id);
        let backdrop_changed =
            self.uploaded_transparent_backdrop != Some(self.transparent_backdrop);
        let needs_sync = id_changed || backdrop_changed;
        if !needs_sync && !self.transition.is_active() {
            return ThemeSyncOutcome {
                lut_updated: false,
                animating: false,
                remaining_secs: 0.0,
                backdrop_theme: self.transition.effective_backdrop_theme(),
            };
        }

        let mut transition_mutated = false;
        if needs_sync {
            let calibrated = palette.with_transparent_mica_calibration(self.transparent_backdrop);
            self.opaque_theme = None;
            self.opaque_transition = None;
            let is_first_sync = self.uploaded_custom_id.is_none() && self.uploaded_preset.is_none();
            if is_first_sync || force_instant {
                self.transition.snap_to(&calibrated);
                transition_mutated = true;
            } else if !id_changed && backdrop_changed && self.transition.is_active() {
                transition_mutated = self.transition.retarget_without_reset(&calibrated);
            } else {
                let duration = config.effective_duration_for_policy(policy);
                transition_mutated = self.transition.begin(&calibrated, now_secs, duration);
            }
        }

        let was_active = self.transition.is_active();
        let still_active = self.transition.advance_with_policy(now_secs, policy);
        self.uploaded_custom_id = Some(id);
        self.uploaded_transparent_backdrop = Some(self.transparent_backdrop);
        self.uploaded_preset = None;
        self.state_preset = None;
        ThemeSyncOutcome {
            lut_updated: was_active || still_active || transition_mutated,
            animating: still_active,
            remaining_secs: self.transition.remaining_secs(now_secs),
            backdrop_theme: self.transition.effective_backdrop_theme(),
        }
    }

    /// 同步自定义调色板并直接上传 4 KiB LUT 至渲染器。
    pub fn sync_palette(
        &mut self,
        id: u64,
        palette: &Palette,
        config: ThemeTransitionConfig,
        policy: MotionPolicy,
        force_instant: bool,
        renderer: Option<&mut Renderer>,
    ) -> ThemeSyncOutcome {
        let now_secs = self.elapsed_secs();
        let outcome = self.sync_palette_at(id, palette, config, now_secs, policy, force_instant);
        if outcome.lut_updated {
            if let Some(renderer) = renderer {
                if let Err(error) = self.upload_luts_to_renderer(renderer) {
                    eprintln!("[unbound-app] Could not upload the theme LUT: {error:?}");
                }
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::MotionPolicy;

    #[test]
    fn custom_palette_driver_snaps_first_frame_and_animates_runtime_switch() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let cfg = ThemeTransitionConfig::default();

        let mut driver = ThemeTransitionDriver::new(set.clone(), ThemeKind::Dark);
        // 首帧强制瞬切。
        let first = driver.sync_palette_at(1, dark, cfg, 0.0, MotionPolicy::normal(), false);
        assert!(first.lut_updated);
        assert!(!first.animating);
        assert_eq!(first.backdrop_theme, ThemeKind::Dark);

        // 运行期切至浅色：启动 240ms 过渡，且原生后景在 t = 0 立即返回 Light。
        let start = driver.sync_palette_at(2, light, cfg, 1.0, MotionPolicy::normal(), false);
        assert!(start.lut_updated);
        assert!(start.animating);
        assert_eq!(start.backdrop_theme, ThemeKind::Light);

        // 中段仍在动画中。
        let mid = driver.sync_palette_at(2, light, cfg, 1.12, MotionPolicy::normal(), false);
        assert!(mid.lut_updated);
        assert!(mid.animating);
        assert!(mid.remaining_secs > 0.0);

        // 收敛后停止唤醒。
        let end = driver.sync_palette_at(2, light, cfg, 1.25, MotionPolicy::normal(), false);
        assert!(!end.animating);
        assert_eq!(end.remaining_secs, 0.0);

        // 稳态帧不再上传 LUT。
        let idle = driver.sync_palette_at(2, light, cfg, 1.30, MotionPolicy::normal(), false);
        assert!(!idle.lut_updated);
        assert!(!idle.animating);
    }

    #[test]
    fn force_instant_bypasses_animation_for_capture_compare_mode() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let cfg = ThemeTransitionConfig::default();

        let mut driver = ThemeTransitionDriver::new(set.clone(), ThemeKind::Dark);
        let _ = driver.sync_palette_at(1, dark, cfg, 0.0, MotionPolicy::normal(), false);
        let snapped = driver.sync_palette_at(2, light, cfg, 1.0, MotionPolicy::normal(), true);
        assert!(snapped.lut_updated);
        assert!(!snapped.animating);
        assert_eq!(snapped.backdrop_theme, ThemeKind::Light);
    }

    #[test]
    fn invalidate_uploaded_forces_instant_preset_reupload_on_next_sync() {
        let set = ThemeSet::default_set();
        let cfg = ThemeTransitionConfig::default();
        let key = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver = ThemeTransitionDriver::new(set, ThemeKind::Dark);

        // 首次同步：强制瞬切并需要上传 4 KiB LUT。
        let first = driver.sync_preset_at(key, None, cfg, 0.0, 0.0, MotionPolicy::normal());
        assert!(first.lut_updated);
        assert!(!first.animating);

        // 稳态同步：主题未变化，不再上传 LUT。
        let steady = driver.sync_preset_at(key, None, cfg, 0.5, 0.5, MotionPolicy::normal());
        assert!(!steady.lut_updated);
        assert!(!steady.animating);

        // 模拟 DeviceLost 重建 Renderer：失效已上传快照后，同主题下一帧必须强制瞬切重传。
        driver.invalidate_uploaded();
        let recovered = driver.sync_preset_at(key, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(
            recovered.lut_updated,
            "invalidate_uploaded must force preset LUT re-upload on next sync"
        );
        assert!(
            !recovered.animating,
            "post-invalidation re-upload must snap immediately without transition"
        );
        assert_eq!(recovered.backdrop_theme, ThemeKind::Dark);

        // 重传后再次回到稳态，不再重复上传。
        let steady_after = driver.sync_preset_at(key, None, cfg, 1.1, 1.1, MotionPolicy::normal());
        assert!(!steady_after.lut_updated);
        assert!(!steady_after.animating);

        // 经 snap_preset 写入后同样可被 invalidate_uploaded 触发重传。
        driver.snap_preset(key, None, None);
        let after_snap = driver.sync_preset_at(key, None, cfg, 1.2, 1.2, MotionPolicy::normal());
        assert!(!after_snap.lut_updated);
        driver.invalidate_uploaded();
        let reuploaded = driver.sync_preset_at(key, None, cfg, 1.3, 1.3, MotionPolicy::normal());
        assert!(reuploaded.lut_updated);
        assert!(!reuploaded.animating);
    }

    #[test]
    fn invalidate_uploaded_forces_instant_custom_palette_reupload_on_next_sync() {
        let set = ThemeSet::default_set();
        let dark = set.palette(ThemeKind::Dark);
        let cfg = ThemeTransitionConfig::default();

        let mut driver = ThemeTransitionDriver::new(set.clone(), ThemeKind::Dark);
        let first = driver.sync_palette_at(42, dark, cfg, 0.0, MotionPolicy::normal(), false);
        assert!(first.lut_updated);
        assert!(!first.animating);

        let steady = driver.sync_palette_at(42, dark, cfg, 0.5, MotionPolicy::normal(), false);
        assert!(!steady.lut_updated);
        assert!(!steady.animating);

        driver.invalidate_uploaded();
        let recovered = driver.sync_palette_at(42, dark, cfg, 1.0, MotionPolicy::normal(), false);
        assert!(
            recovered.lut_updated,
            "invalidate_uploaded must force custom palette LUT re-upload on next sync"
        );
        assert!(!recovered.animating);
        assert_eq!(recovered.backdrop_theme, ThemeKind::Dark);

        let steady_after =
            driver.sync_palette_at(42, dark, cfg, 1.1, MotionPolicy::normal(), false);
        assert!(!steady_after.lut_updated);
    }

    #[test]
    fn lut_for_tray_theme_returns_exact_high_contrast_lut() {
        let set = ThemeSet::default_set();
        let expected_hc = ThemeLut::from_palette(set.palette(ThemeKind::HighContrast));
        let expected_light = ThemeLut::from_palette(set.palette(ThemeKind::Light));
        let expected_dark = ThemeLut::from_palette(set.palette(ThemeKind::Dark));

        let driver = ThemeTransitionDriver::new(set, ThemeKind::Light);
        let (hc_lut, hc_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::HighContrast);
        assert_eq!(hc_lut, expected_hc);
        assert!(hc_dark);

        let (light_lut, light_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::Light);
        assert_eq!(light_lut, expected_light);
        assert!(!light_dark);

        let (dark_lut, dark_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::Dark);
        assert_eq!(dark_lut, expected_dark);
        assert!(dark_dark);
    }

    #[test]
    fn sync_preset_without_renderer_updates_tray_lut_without_masking_main_renderer_upload() {
        let cfg = ThemeTransitionConfig::default();
        let initial_accent = Some(Color::from_srgb8(0, 120, 212, 255));
        let updated_accent = Some(Color::from_srgb8(232, 17, 35, 255));
        let key_light = make_theme_snapshot_key(
            ThemeKind::Light,
            ProductPreset::Win11,
            AccentBrand::Blue,
            initial_accent,
        );
        let key_dark_red = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            updated_accent,
        );

        let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Light);
        let first = driver.sync_preset_at(
            key_light,
            initial_accent,
            cfg,
            0.0,
            0.0,
            MotionPolicy::normal(),
        );
        assert!(first.lut_updated);

        let (before_lut, before_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::System);
        assert!(!before_dark);

        assert!(driver.sync_preset_without_renderer(key_dark_red, updated_accent));
        assert!(
            !driver.sync_preset_without_renderer(key_dark_red, updated_accent),
            "identical snapshot key should be a no-op on repeated headless refresh"
        );

        let (after_lut, after_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::System);
        assert!(after_dark);
        assert_ne!(after_lut, before_lut);

        let expected_dark_red = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, updated_accent)
                .palette(ThemeKind::Dark),
        );
        let (dark_tray_lut, _) = driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::Dark);
        assert_eq!(dark_tray_lut, expected_dark_red);
        assert_eq!(after_lut, expected_dark_red);

        // 主窗恢复后仍须感知到 LUT 相对主窗渲染器已变化，不得漏传 GPU。
        let resumed = driver.sync_preset_at(
            key_dark_red,
            updated_accent,
            cfg,
            1.0,
            1.0,
            MotionPolicy::normal(),
        );
        assert!(
            resumed.lut_updated,
            "headless refresh must not mask pending main-renderer LUT upload"
        );
    }

    #[test]
    fn dark_to_high_contrast_with_backdrop_flip_preserves_smooth_transition() {
        let cfg = ThemeTransitionConfig::default();
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_hc = make_theme_snapshot_key(
            ThemeKind::HighContrast,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
        driver.set_transparent_backdrop(true);

        // 首帧瞬切至启用透明云母校准的 Dark。
        let first = driver.sync_preset_at(key_dark, None, cfg, 0.0, 0.0, MotionPolicy::normal());
        assert!(first.lut_updated);
        assert!(!first.animating);
        let dark_surface = driver.lut().color(unbound_theme::Token::SURFACE);

        // 第 N 帧：切入 HighContrast，先执行 sync_preset_at 启动 240ms 过渡。
        let start = driver.sync_preset_at(key_hc, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(start.lut_updated);
        assert!(start.animating);
        assert_eq!(start.backdrop_theme, ThemeKind::HighContrast);
        assert!((start.remaining_secs - 0.24).abs() < 1e-4);

        // 同帧 sync_appearance 挂起透明后景：不得清空首帧哨兵或打断过渡。
        driver.set_transparent_backdrop(false);

        // 第 N+1 帧：过渡保持进行中且进度连续，绝不次帧瞬切。
        let next = driver.sync_preset_at(key_hc, None, cfg, 1.016, 1.0, MotionPolicy::normal());
        assert!(next.lut_updated);
        assert!(
            next.animating,
            "transparent_backdrop flip must not snap Dark -> HighContrast transition"
        );
        assert!((next.remaining_secs - 0.224).abs() < 1e-3);

        // 中段处于 Dark 与 HighContrast 的中间渐变色。
        let mid = driver.sync_preset_at(key_hc, None, cfg, 1.12, 1.0, MotionPolicy::normal());
        assert!(mid.lut_updated);
        assert!(mid.animating);
        let mid_surface = driver.lut().color(unbound_theme::Token::SURFACE);
        let expected_hc_lut = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .palette(ThemeKind::HighContrast),
        );
        let hc_surface = expected_hc_lut.color(unbound_theme::Token::SURFACE);
        assert_ne!(mid_surface, dark_surface);
        assert_ne!(mid_surface, hc_surface);

        // 240ms 终态收敛至精确 HighContrast LUT，并上传最终帧。
        let end = driver.sync_preset_at(key_hc, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(end.lut_updated);
        assert!(!end.animating);
        assert_eq!(end.remaining_secs, 0.0);
        assert_eq!(driver.lut(), &expected_hc_lut);

        // 稳态帧不再上传。
        let idle = driver.sync_preset_at(key_hc, None, cfg, 1.30, 1.0, MotionPolicy::normal());
        assert!(!idle.lut_updated);
        assert!(!idle.animating);
    }

    #[test]
    fn high_contrast_to_dark_and_light_with_backdrop_flip_retargets_calibration_without_reset() {
        let cfg = ThemeTransitionConfig::default();
        let key_hc = make_theme_snapshot_key(
            ThemeKind::HighContrast,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_light = make_theme_snapshot_key(
            ThemeKind::Light,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver =
            ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::HighContrast);
        let _ = driver.sync_preset_at(key_hc, None, cfg, 0.0, 0.0, MotionPolicy::normal());

        // HighContrast (transparent=false) -> Dark (transparent=true)。
        let start = driver.sync_preset_at(key_dark, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(start.animating);
        assert_eq!(start.backdrop_theme, ThemeKind::Dark);

        // 同帧 sync_appearance 恢复透明后景。
        driver.set_transparent_backdrop(true);

        // 次帧走 retarget_without_reset 原地校准目标色板，不重置起始时间。
        let next = driver.sync_preset_at(key_dark, None, cfg, 1.016, 1.0, MotionPolicy::normal());
        assert!(next.lut_updated);
        assert!(next.animating);
        assert!(
            (next.remaining_secs - 0.224).abs() < 1e-3,
            "retarget_without_reset must preserve transition clock, got remaining={}",
            next.remaining_secs
        );

        // 终态必须精确收敛至含 mica_veil 校准的 Dark LUT（区别于不透明 Dark LUT）。
        let end = driver.sync_preset_at(key_dark, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(end.lut_updated);
        assert!(!end.animating);
        let expected_calibrated_dark = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(true)
                .palette(ThemeKind::Dark),
        );
        let uncalibrated_dark = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(false)
                .palette(ThemeKind::Dark),
        );
        assert_ne!(expected_calibrated_dark, uncalibrated_dark);
        assert_eq!(driver.lut(), &expected_calibrated_dark);

        // 切回 HighContrast (transparent=false) 后再测试 HighContrast -> Light (transparent=true)。
        driver.set_transparent_backdrop(false);
        driver.snap_preset(key_hc, None, None);

        let to_light =
            driver.sync_preset_at(key_light, None, cfg, 2.0, 2.0, MotionPolicy::normal());
        assert!(to_light.animating);
        assert_eq!(to_light.backdrop_theme, ThemeKind::Light);
        driver.set_transparent_backdrop(true);

        let light_mid =
            driver.sync_preset_at(key_light, None, cfg, 2.12, 2.0, MotionPolicy::normal());
        assert!(light_mid.lut_updated);
        assert!(light_mid.animating);
        assert!((light_mid.remaining_secs - 0.12).abs() < 1e-3);

        let light_end =
            driver.sync_preset_at(key_light, None, cfg, 2.24, 2.0, MotionPolicy::normal());
        assert!(light_end.lut_updated);
        assert!(!light_end.animating);
        let expected_light = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(true)
                .palette(ThemeKind::Light),
        );
        assert_eq!(driver.lut(), &expected_light);
    }

    #[test]
    fn tray_sync_without_renderer_does_not_kill_active_high_contrast_transition() {
        let cfg = ThemeTransitionConfig::default();
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_hc = make_theme_snapshot_key(
            ThemeKind::HighContrast,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
        driver.set_transparent_backdrop(true);
        let _ = driver.sync_preset_at(key_dark, None, cfg, 0.0, 0.0, MotionPolicy::normal());

        // 主窗启动 Dark -> HighContrast 过渡。
        let start = driver.sync_preset_at(key_hc, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(start.animating);

        // 同帧 sync_appearance 翻转透明态并触发打开态托盘菜单同步。
        driver.set_transparent_backdrop(false);
        assert!(driver.sync_preset_without_renderer(key_hc, None));

        // 主窗过渡绝不能被 sync_preset_without_renderer 强杀。
        assert!(
            driver.is_active(),
            "sync_preset_without_renderer must not snap an active main-window transition"
        );

        // 推进至中段：托盘 System 模式必须跟随主窗进行中的过渡 LUT。
        let mid = driver.sync_preset_at(key_hc, None, cfg, 1.12, 1.0, MotionPolicy::normal());
        assert!(mid.animating);
        let (tray_lut, tray_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::System);
        assert!(tray_dark);
        assert_eq!(tray_lut, *driver.lut());

        let expected_hc = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .palette(ThemeKind::HighContrast),
        );
        assert_ne!(tray_lut, expected_hc);

        // 终态收敛后托盘与主窗共同到达 HighContrast。
        let end = driver.sync_preset_at(key_hc, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(!end.animating);
        let (tray_end_lut, tray_end_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::System);
        assert!(tray_end_dark);
        assert_eq!(tray_end_lut, expected_hc);
    }

    #[test]
    fn custom_palette_transition_survives_transparent_backdrop_flip() {
        let set = ThemeSet::default_set();
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);
        let cfg = ThemeTransitionConfig::default();

        let mut driver = ThemeTransitionDriver::new(set.clone(), ThemeKind::Dark);
        driver.set_transparent_backdrop(true);
        let first = driver.sync_palette_at(1, dark, cfg, 0.0, MotionPolicy::normal(), false);
        assert!(first.lut_updated);
        assert!(!first.animating);

        // 启动自定义调色板 Dark -> HighContrast 过渡后翻转透明后景。
        let start = driver.sync_palette_at(2, hc, cfg, 1.0, MotionPolicy::normal(), false);
        assert!(start.animating);
        driver.set_transparent_backdrop(false);

        // 次帧不得因 transparent_backdrop 翻转而瞬切或重置。
        let mid = driver.sync_palette_at(2, hc, cfg, 1.12, MotionPolicy::normal(), false);
        assert!(mid.lut_updated);
        assert!(mid.animating);
        assert!((mid.remaining_secs - 0.12).abs() < 1e-3);

        // 自定义调色板模式下托盘 System LUT 跟随当前过渡 LUT。
        let (tray_lut, tray_dark) =
            driver.lut_for_tray_theme(unbound_platform::TrayThemeMode::System);
        assert!(tray_dark);
        assert_eq!(tray_lut, *driver.lut());

        let end = driver.sync_palette_at(2, hc, cfg, 1.24, MotionPolicy::normal(), false);
        assert!(!end.animating);
        assert_eq!(driver.lut(), &ThemeLut::from_palette(hc));
    }

    #[test]
    fn reduced_motion_snaps_high_contrast_transitions_immediately() {
        let cfg = ThemeTransitionConfig::default();
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_hc = make_theme_snapshot_key(
            ThemeKind::HighContrast,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
        driver.set_transparent_backdrop(true);
        let _ = driver.sync_preset_at(key_dark, None, cfg, 0.0, 0.0, MotionPolicy::reduced());

        // reduced_motion == true 下 Dark -> HighContrast 严格瞬切。
        let to_hc = driver.sync_preset_at(key_hc, None, cfg, 1.0, 1.0, MotionPolicy::reduced());
        assert!(to_hc.lut_updated);
        assert!(!to_hc.animating);
        assert_eq!(to_hc.backdrop_theme, ThemeKind::HighContrast);
        driver.set_transparent_backdrop(false);
        let after_flip =
            driver.sync_preset_at(key_hc, None, cfg, 1.016, 1.0, MotionPolicy::reduced());
        assert!(!after_flip.animating);

        // reduced_motion == true 下 HighContrast -> Dark 同样严格瞬切并收敛至校准色板。
        let to_dark = driver.sync_preset_at(key_dark, None, cfg, 2.0, 2.0, MotionPolicy::reduced());
        assert!(to_dark.lut_updated);
        assert!(!to_dark.animating);
        driver.set_transparent_backdrop(true);
        let calibrated =
            driver.sync_preset_at(key_dark, None, cfg, 2.016, 2.0, MotionPolicy::reduced());
        assert!(calibrated.lut_updated);
        assert!(!calibrated.animating);
        let expected_calibrated_dark = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(true)
                .palette(ThemeKind::Dark),
        );
        assert_eq!(driver.lut(), &expected_calibrated_dark);
    }

    #[test]
    fn idle_transparent_backdrop_flip_animates_dark_and_short_circuits_light_and_high_contrast() {
        let cfg = ThemeTransitionConfig::default();
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_light = make_theme_snapshot_key(
            ThemeKind::Light,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_hc = make_theme_snapshot_key(
            ThemeKind::HighContrast,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
        let first = driver.sync_preset_at(key_dark, None, cfg, 0.0, 0.0, MotionPolicy::normal());
        assert!(first.lut_updated);
        assert!(!first.animating);

        // Dark 静止态仅翻转 transparent_backdrop：因 mica_veil 校准产生色板差异，走平滑过渡。
        driver.set_transparent_backdrop(true);
        let dark_flip =
            driver.sync_preset_at(key_dark, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(
            dark_flip.lut_updated,
            "idle Dark backdrop flip must trigger LUT update"
        );
        assert!(
            dark_flip.animating,
            "idle Dark backdrop flip must animate via transition.begin"
        );
        assert_eq!(dark_flip.backdrop_theme, ThemeKind::Dark);
        assert!((dark_flip.remaining_secs - 0.24).abs() < 1e-4);

        let dark_end =
            driver.sync_preset_at(key_dark, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(dark_end.lut_updated);
        assert!(!dark_end.animating);
        let expected_calibrated_dark = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(true)
                .palette(ThemeKind::Dark),
        );
        let uncalibrated_dark = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(false)
                .palette(ThemeKind::Dark),
        );
        assert_ne!(expected_calibrated_dark, uncalibrated_dark);
        assert_eq!(driver.lut(), &expected_calibrated_dark);

        // Light 静止态仅翻转 transparent_backdrop：ADR-0128 全量浅色黑纱校准生效，
        // 触发渐变动画并最终收敛至校准后浅色 LUT。
        driver.set_transparent_backdrop(false);
        driver.snap_preset(key_light, None, None);
        driver.set_transparent_backdrop(true);
        let light_flip =
            driver.sync_preset_at(key_light, None, cfg, 2.0, 2.0, MotionPolicy::normal());
        assert!(
            light_flip.lut_updated,
            "idle Light backdrop flip must upload calibrated Light LUT"
        );
        assert!(light_flip.animating);
        assert!((light_flip.remaining_secs - 0.24).abs() < 1e-4);

        let light_end =
            driver.sync_preset_at(key_light, None, cfg, 2.24, 2.0, MotionPolicy::normal());
        assert!(light_end.lut_updated);
        assert!(!light_end.animating);
        let expected_calibrated_light = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(true)
                .palette(ThemeKind::Light),
        );
        let uncalibrated_light = ThemeLut::from_palette(
            build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None)
                .with_transparent_mica_calibration(false)
                .palette(ThemeKind::Light),
        );
        assert_ne!(expected_calibrated_light, uncalibrated_light);
        assert_eq!(driver.lut(), &expected_calibrated_light);

        // HighContrast 静止态仅翻转 transparent_backdrop：校准色板无变化，短路且不触发上传或动画。
        driver.set_transparent_backdrop(false);
        driver.snap_preset(key_hc, None, None);
        driver.set_transparent_backdrop(true);
        let hc_flip = driver.sync_preset_at(key_hc, None, cfg, 3.0, 3.0, MotionPolicy::normal());
        assert!(
            !hc_flip.lut_updated,
            "idle HighContrast backdrop flip must short-circuit without LUT upload"
        );
        assert!(!hc_flip.animating);
        assert_eq!(hc_flip.remaining_secs, 0.0);
    }

    #[test]
    fn opaque_window_keeps_secondary_opaque_lut_absent() {
        let cfg = ThemeTransitionConfig::default();
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_light = make_theme_snapshot_key(
            ThemeKind::Light,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
        assert!(!driver.transparent_backdrop());
        assert!(driver.opaque_lut().is_none());

        let first = driver.sync_preset_at(key_dark, None, cfg, 0.0, 0.0, MotionPolicy::normal());
        assert!(first.lut_updated);
        assert!(driver.opaque_lut().is_none());

        let start = driver.sync_preset_at(key_light, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(start.animating);
        assert!(driver.opaque_lut().is_none());

        let end = driver.sync_preset_at(key_light, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(!end.animating);
        assert!(driver.opaque_lut().is_none());
    }

    #[test]
    fn transparent_backdrop_syncs_dual_luts_on_same_clock_and_converges_exactly() {
        let cfg = ThemeTransitionConfig::default();
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_light = make_theme_snapshot_key(
            ThemeKind::Light,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );

        let raw_set = build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None);
        let calibrated_set = raw_set.clone().with_transparent_mica_calibration(true);
        let expected_dark_cal = ThemeLut::from_palette(calibrated_set.palette(ThemeKind::Dark));
        let expected_dark_op = ThemeLut::from_palette(raw_set.palette(ThemeKind::Dark));
        let expected_light_cal = ThemeLut::from_palette(calibrated_set.palette(ThemeKind::Light));
        let expected_light_op = ThemeLut::from_palette(raw_set.palette(ThemeKind::Light));
        assert_ne!(expected_dark_cal, expected_dark_op);
        assert_ne!(expected_light_cal, expected_light_op);

        let mut driver = ThemeTransitionDriver::new(raw_set.clone(), ThemeKind::Dark);
        driver.set_transparent_backdrop(true);

        // 首帧瞬切：双 LUT 同时存在并分别命中校准态与不透明态。
        let first = driver.sync_preset_at(key_dark, None, cfg, 0.0, 0.0, MotionPolicy::normal());
        assert!(first.lut_updated);
        assert!(!first.animating);
        assert_eq!(driver.lut(), &expected_dark_cal);
        assert_eq!(driver.opaque_lut(), Some(&expected_dark_op));

        // 切至 Light：共享同一 240ms Oklab 过渡时钟推进。
        let start = driver.sync_preset_at(key_light, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(start.lut_updated);
        assert!(start.animating);
        assert!((start.remaining_secs - 0.24).abs() < 1e-4);

        let mid = driver.sync_preset_at(key_light, None, cfg, 1.12, 1.0, MotionPolicy::normal());
        assert!(mid.lut_updated);
        assert!(mid.animating);
        assert!((mid.remaining_secs - 0.12).abs() < 1e-3);
        let mid_opaque = driver
            .opaque_lut()
            .expect("opaque_lut must stay populated during transparent transition");
        assert_ne!(driver.lut(), &expected_dark_cal);
        assert_ne!(driver.lut(), &expected_light_cal);
        assert_ne!(mid_opaque, &expected_dark_op);
        assert_ne!(mid_opaque, &expected_light_op);

        // 终态精准收敛至各自目标 LUT。
        let end = driver.sync_preset_at(key_light, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(end.lut_updated);
        assert!(!end.animating);
        assert_eq!(driver.lut(), &expected_light_cal);
        assert_eq!(driver.opaque_lut(), Some(&expected_light_op));

        // 关闭透明后景后，副 LUT 清空回归零开销单 LUT。
        driver.set_transparent_backdrop(false);
        let _ = driver.sync_preset_at(key_light, None, cfg, 2.0, 2.0, MotionPolicy::normal());
        assert!(driver.opaque_lut().is_none());
    }

    #[test]
    fn mid_transition_backdrop_enable_initializes_opaque_lut_without_clock_reset() {
        let cfg = ThemeTransitionConfig::default();
        let key_hc = make_theme_snapshot_key(
            ThemeKind::HighContrast,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let key_dark = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let raw_set = build_theme_set(ProductPreset::Win11, AccentBrand::Blue, None);
        let calibrated_set = raw_set.clone().with_transparent_mica_calibration(true);
        let expected_dark_cal = ThemeLut::from_palette(calibrated_set.palette(ThemeKind::Dark));
        let expected_dark_op = ThemeLut::from_palette(raw_set.palette(ThemeKind::Dark));

        let mut driver = ThemeTransitionDriver::new(raw_set, ThemeKind::HighContrast);
        let _ = driver.sync_preset_at(key_hc, None, cfg, 0.0, 0.0, MotionPolicy::normal());
        assert!(driver.opaque_lut().is_none());

        // 从不透明 HighContrast 启动向 Dark 过渡，次帧翻转透明后景开启。
        let start = driver.sync_preset_at(key_dark, None, cfg, 1.0, 1.0, MotionPolicy::normal());
        assert!(start.animating);
        driver.set_transparent_backdrop(true);

        let mid = driver.sync_preset_at(key_dark, None, cfg, 1.12, 1.0, MotionPolicy::normal());
        assert!(mid.lut_updated);
        assert!(mid.animating);
        assert!((mid.remaining_secs - 0.12).abs() < 1e-3);
        assert!(driver.opaque_lut().is_some());

        let end = driver.sync_preset_at(key_dark, None, cfg, 1.24, 1.0, MotionPolicy::normal());
        assert!(!end.animating);
        assert_eq!(driver.lut(), &expected_dark_cal);
        assert_eq!(driver.opaque_lut(), Some(&expected_dark_op));
    }

    #[test]
    fn app_context_custom_palettes_stash_presets_and_increment_revision() {
        let mut ctx = crate::AppContext::new(unbound_math::Vec2::new(800.0, 600.0));
        assert_eq!(ctx.custom_palette_revision(), 0);
        assert!(ctx.custom_palettes().is_none());

        let base_hc = ThemeSet::for_product_with_system_accent(
            ctx.preset,
            ctx.accent,
            ctx.resolved_system_accent(),
        )
        .palette(ThemeKind::HighContrast)
        .clone();

        let custom_accent_light = Color::from_srgb8(0x10, 0x80, 0x40, 0xFF);
        let custom_accent_dark = Color::from_srgb8(0x40, 0xC0, 0x80, 0xFF);
        let custom_slot_0 = Color::from_srgb8(0xEE, 0x55, 0x22, 0xFF);

        let light = unbound_theme::win11::light()
            .with_color(unbound_theme::Token::PRIMARY, custom_accent_light)
            .with_custom_color(0, custom_slot_0);
        let dark = unbound_theme::win11::dark()
            .with_color(unbound_theme::Token::PRIMARY, custom_accent_dark)
            .with_custom_color(0, custom_slot_0);
        let custom_set = unbound_theme::CustomPaletteSet::new(light.clone(), dark.clone());

        ctx.set_custom_palettes(custom_set);
        assert_eq!(ctx.custom_palette_revision(), 1);
        assert!(ctx.custom_palettes().is_some());

        // 自定义激活期间，Preset/Accent 变更必须被暂存而不覆盖正在生效的自定义调色板。
        let prev_preset = ctx.preset;
        let prev_accent = ctx.accent;
        ctx.set_theme_preset(ProductPreset::Standard, AccentBrand::Emerald);
        ctx.set_accent_brand(AccentBrand::Rose);
        assert_eq!(ctx.preset, prev_preset);
        assert_eq!(ctx.accent, prev_accent);

        // Dark / Light 使用自定义调色板。
        ctx.theme = ThemeKind::Dark;
        assert_eq!(
            ctx.active_palette().color(unbound_theme::Token::PRIMARY),
            custom_accent_dark
        );
        assert_eq!(
            ctx.active_palette().color(unbound_theme::Token::custom(0)),
            custom_slot_0
        );
        ctx.theme = ThemeKind::Light;
        assert_eq!(
            ctx.active_palette().color(unbound_theme::Token::PRIMARY),
            custom_accent_light
        );

        // HighContrast 缺省时强制回退框架内置高对比度调色板。
        ctx.theme = ThemeKind::HighContrast;
        assert_eq!(ctx.active_palette(), base_hc);

        // 更新自定义调色板并显式提供 HighContrast：修订号递增且显式 HC 生效。
        let explicit_hc = base_hc.clone().with_color(
            unbound_theme::Token::PRIMARY,
            Color::from_srgb8(0xFF, 0xFF, 0x00, 0xFF),
        );
        ctx.set_custom_palettes(
            unbound_theme::CustomPaletteSet::new(light, dark)
                .with_high_contrast(explicit_hc.clone()),
        );
        assert_eq!(ctx.custom_palette_revision(), 2);
        assert_eq!(ctx.active_palette(), explicit_hc);

        // 清除自定义调色板：修订号递增且此前暂存的 Standard + Rose 自动恢复生效。
        assert!(ctx.clear_custom_palettes());
        assert_eq!(ctx.custom_palette_revision(), 3);
        assert!(ctx.custom_palettes().is_none());
        assert_eq!(ctx.preset, ProductPreset::Standard);
        assert_eq!(ctx.accent, AccentBrand::Rose);
        assert!(!ctx.clear_custom_palettes());
        assert_eq!(ctx.custom_palette_revision(), 3);
    }

    #[test]
    fn custom_palette_revision_drives_sync_palette_with_mica_calibration_and_preset_handoff() {
        let cfg = ThemeTransitionConfig::default();
        let base_set = ThemeSet::default_set();
        let custom_dark = unbound_theme::win11::dark()
            .with_custom_color(5, Color::from_srgb8(0x22, 0x99, 0xEE, 0xFF));
        let custom_dark_v2 = unbound_theme::win11::dark()
            .with_custom_color(5, Color::from_srgb8(0xEE, 0x44, 0x11, 0xFF));

        let mut driver = ThemeTransitionDriver::new(base_set, ThemeKind::Dark);
        driver.set_transparent_backdrop(true);

        // 首帧自定义调色板同步：瞬切并应用透明云母校准。
        let id_v1 = make_custom_palette_sync_id(1, ThemeKind::Dark);
        let first =
            driver.sync_palette_at(id_v1, &custom_dark, cfg, 0.0, MotionPolicy::normal(), false);
        assert!(first.lut_updated);
        assert!(!first.animating);
        let expected_v1_cal =
            ThemeLut::from_palette(&custom_dark.with_transparent_mica_calibration(true));
        assert_eq!(driver.lut(), &expected_v1_cal);

        // 修订号递增触发 240ms Oklab 过渡。
        let id_v2 = make_custom_palette_sync_id(2, ThemeKind::Dark);
        assert_ne!(id_v1, id_v2);
        let start = driver.sync_palette_at(
            id_v2,
            &custom_dark_v2,
            cfg,
            1.0,
            MotionPolicy::normal(),
            false,
        );
        assert!(start.lut_updated);
        assert!(start.animating);
        assert_eq!(start.backdrop_theme, ThemeKind::Dark);

        let end = driver.sync_palette_at(
            id_v2,
            &custom_dark_v2,
            cfg,
            1.25,
            MotionPolicy::normal(),
            false,
        );
        assert!(!end.animating);

        // 切回预设路径：sync_preset_at 不被旧 custom_id 屏蔽。
        let preset_key = make_theme_snapshot_key(
            ThemeKind::Dark,
            ProductPreset::Win11,
            AccentBrand::Blue,
            None,
        );
        let back_to_preset =
            driver.sync_preset_at(preset_key, None, cfg, 2.0, 2.0, MotionPolicy::normal());
        assert!(back_to_preset.lut_updated);
    }

    #[test]
    fn custom_layout_emit_context_resolves_standard_and_custom_tokens() {
        let custom_color = Color::from_srgb8(0x33, 0xCC, 0x99, 0xFF);
        let palette = unbound_theme::win11::dark().with_custom_color(12, custom_color);
        let emit_ctx = crate::CustomLayoutEmitContext {
            key: 99,
            rect: unbound_math::Rect::new(0.0, 0.0, 120.0, 40.0),
            state: unbound_widgets::ControlState::default(),
            theme: ThemeKind::Dark,
            palette: palette.clone(),
            effective_scale: 1.0,
            z_base: 10,
        };
        assert_eq!(emit_ctx.palette(), &palette);
        assert_eq!(
            emit_ctx.resolve_token(unbound_theme::Token::PRIMARY),
            palette.color(unbound_theme::Token::PRIMARY)
        );
        assert_eq!(
            emit_ctx.resolve_token(unbound_theme::Token::custom(12)),
            custom_color
        );
    }

    #[test]
    fn app_context_widget_style_defaults_set_and_clear() {
        let mut ctx = crate::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        assert!(ctx.widget_style_defaults().is_none());
        assert!(!ctx.clear_widget_style_defaults());

        let defaults = std::sync::Arc::new(
            unbound_widgets::WidgetStyleDefaults::new().with_button(
                unbound_widgets::StylePatch::new()
                    .with_bg(unbound_theme::Token::custom(7))
                    .with_radius(10.0),
            ),
        );
        ctx.set_widget_style_defaults(std::sync::Arc::clone(&defaults));
        let active = ctx
            .widget_style_defaults()
            .expect("widget_style_defaults must be set");
        assert!(std::sync::Arc::ptr_eq(active, &defaults));
        assert_eq!(active.button().bg, Some(unbound_theme::Token::custom(7)));
        assert_eq!(active.button().radius, Some(10.0));
        assert!(active.checkbox().is_empty());

        assert!(ctx.clear_widget_style_defaults());
        assert!(ctx.widget_style_defaults().is_none());
        assert!(!ctx.clear_widget_style_defaults());
    }
}
