//! 窗口外观意图账本与系统写入去重接缝。
//!
//! 职责恰好三件：
//! 1. 把外观意图、平台能力与当前主题收敛成一份后景计划（复用既有的 [`BackdropPlan::derive`]）；
//! 2. 把后景计划翻译成系统写入请求与状态标记；
//! 3. 按「已下发值」逐帧去重，仅输出需要执行的写入增量（[`AppearanceDiff`]）。
//!
//! 组件本身纯值进、Diff 出，不执行任何系统调用或 GPU 操作，在无窗口、无 GPU 环境下可完全自动化断言。

use unbound_backdrop::{
    BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource, DEFAULT_BACKDROP_STRENGTH,
    DwmMaterial, MaterialKind, sanitize_backdrop_strength,
};
use unbound_platform::{
    FrameHitMetrics, NativeWindow, WindowBackdropMaterial, accent_policy_export_available,
    clear_window_accent_tint, set_window_accent_tint, set_window_backdrop, set_window_dark_mode,
    windows_build,
};
use unbound_theme::ThemeKind;

/// 平台后景通道请求。
///
/// 具备互斥语义：
/// - `Dwm(material)`：走 `DWMWA_SYSTEMBACKDROP_TYPE` 通道，执行方先清除 accent policy 再设置 DWM；
/// - `AccentTint(argb)`：走 `SetWindowCompositionAttribute` 的 accent policy 通道，执行方不碰 DWM；
/// - `Off`：关闭后景，执行方清除 accent policy 并将 DWM 材质设为 None。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackdropChannel {
    /// 走 `DWMWA_SYSTEMBACKDROP_TYPE` 系统材质通道。
    Dwm(WindowBackdropMaterial),
    /// 走 `SetWindowCompositionAttribute` 的 accent policy 通道（ABGR 格式）。
    AccentTint(u32),
    /// 关闭后景通道（恢复不透明）。
    Off,
}

/// 窗口外观意图账本所需的平台能力输入（纯值，无系统查询）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AppearanceCaps {
    /// Windows 系统内部版本构建号（如 22621）。
    pub windows_build: Option<u32>,
    /// 当前 Vulkan 表面是否支持/启用了预乘 Alpha 合成。
    pub premultiplied_alpha_supported: bool,
    /// `SetWindowCompositionAttribute`（accent policy）导出函数是否可用。
    pub accent_policy_export: bool,
}

impl AppearanceCaps {
    /// 构造新的外观能力集。
    #[must_use]
    pub const fn new(
        windows_build: Option<u32>,
        premultiplied_alpha_supported: bool,
        accent_policy_export: bool,
    ) -> Self {
        Self {
            windows_build,
            premultiplied_alpha_supported,
            accent_policy_export,
        }
    }

    /// 自动探测宿主系统的外观能力集（Windows 构建号与 Accent Policy 导出可用性）。
    #[must_use]
    pub fn detect(premultiplied_alpha_supported: bool) -> Self {
        Self {
            windows_build: windows_build(),
            premultiplied_alpha_supported,
            accent_policy_export: accent_policy_export_available(),
        }
    }
}

/// 一次外观同步需要执行的系统写入；`None` 表示与已下发值一致，不必再写。
#[derive(Clone, Debug, PartialEq)]
pub struct AppearanceDiff {
    /// 系统后景通道变更；`None` 表示通道与参数无变化。
    pub channel: Option<BackdropChannel>,
    /// 沉浸式深色模式标记；`None` 表示深色状态无变化。
    pub dark_mode: Option<bool>,
    /// 清屏 Alpha；`None` 表示清屏透明度无变化。
    pub clear_alpha: Option<f32>,
}

impl AppearanceDiff {
    /// 是否存在任何需要执行的变更。
    #[must_use]
    pub fn has_changes(&self) -> bool {
        self.channel.is_some() || self.dark_mode.is_some() || self.clear_alpha.is_some()
    }
}

/// 外观意图种类。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AppearanceIntent {
    /// 标准 DWM 材质意图（`None` 或 `Some(WindowBackdropMaterial::None)` 表示关闭）。
    Material(Option<WindowBackdropMaterial>),
    /// 亚克力自定义色调（走 accent policy 通道，ABGR 格式）。
    AccentTint(u32),
    /// 完整后景选择（支持指定来源：Auto / Native / SelfDrawn / Off 与可选自定义色调）。
    Selection {
        /// 后景选择项（材质种类与来源路径）。
        selection: BackdropSelection,
        /// 可选的自定义色调（ABGR 格式）。
        accent_tint: Option<u32>,
    },
}

impl From<BackdropSelection> for AppearanceIntent {
    fn from(selection: BackdropSelection) -> Self {
        Self::Selection {
            selection,
            accent_tint: None,
        }
    }
}

impl From<(BackdropSelection, u32)> for AppearanceIntent {
    fn from((selection, tint): (BackdropSelection, u32)) -> Self {
        Self::Selection {
            selection,
            accent_tint: Some(tint),
        }
    }
}

/// 将 DWM 内部材质枚举映射为平台层公开的 [`WindowBackdropMaterial`]。
#[must_use]
pub const fn dwm_material_to_platform(dwm: DwmMaterial) -> WindowBackdropMaterial {
    match dwm {
        DwmMaterial::None => WindowBackdropMaterial::None,
        DwmMaterial::System => WindowBackdropMaterial::System,
        DwmMaterial::Mica => WindowBackdropMaterial::Mica,
        DwmMaterial::MicaAlt => WindowBackdropMaterial::Tabbed,
        DwmMaterial::Acrylic => WindowBackdropMaterial::Acrylic,
        DwmMaterial::Immersive => WindowBackdropMaterial::None,
    }
}

/// 把后景计划翻译为平台后景通道请求。
#[must_use]
pub fn backdrop_channel_request(plan: &BackdropPlan) -> BackdropChannel {
    if let Some(argb) = plan.accent_tint {
        BackdropChannel::AccentTint(argb)
    } else if plan.source == BackdropSource::Native && plan.material != DwmMaterial::None {
        let mat = dwm_material_to_platform(plan.material);
        if mat == WindowBackdropMaterial::None {
            BackdropChannel::Off
        } else {
            BackdropChannel::Dwm(mat)
        }
    } else {
        BackdropChannel::Off
    }
}

/// 窗口外观意图账本。
///
/// 维护当前窗口的外观意图与已下发状态，通过 [`Self::set`] 纯值输入推导并产生增量 Diff。
#[derive(Clone, Debug)]
pub struct WindowAppearance {
    applied_channel: BackdropChannel,
    applied_dark_mode: Option<bool>,
    applied_clear_alpha: f32,
    host_clear_alpha: Option<f32>,
    backdrop_strength: f32,
    window_active: bool,
    plan: Option<BackdropPlan>,
}

impl Default for WindowAppearance {
    fn default() -> Self {
        Self {
            applied_channel: BackdropChannel::Off,
            applied_dark_mode: None,
            applied_clear_alpha: 1.0,
            host_clear_alpha: None,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
            plan: None,
        }
    }
}

impl WindowAppearance {
    /// 创建初始外观意图账本。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置宿主显式指定的清屏 Alpha（供兼容与自绘路径使用；当意图开启且生效时被计划派生值覆盖）。
    pub fn set_host_clear_alpha(&mut self, alpha: f32) {
        self.host_clear_alpha = Some(alpha.clamp(0.0, 1.0));
    }

    /// 设置后景效果强度（`0.0..=1.0`，默认 `1.0`；非有限值自动回退 `1.0` 并钳制）。
    pub fn set_backdrop_strength(&mut self, strength: f32) {
        self.backdrop_strength = sanitize_backdrop_strength(strength);
    }

    /// 当前后景效果强度。
    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    /// 设置顶层窗口激活态（默认 `true`；与客户区键盘焦点解耦）。
    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
    }

    /// 当前顶层窗口激活态。
    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.window_active
    }

    /// 最近一次推导计划的自绘后景绘制不透明度（非自绘路径或尚无计划时为 `0.0`）。
    #[must_use]
    pub fn self_drawn_opacity(&self) -> f32 {
        self.plan
            .as_ref()
            .map_or(0.0, |plan| plan.self_drawn_opacity)
    }

    /// 最近一次推导的后景计划引用（供自绘路径判断是否需要纹理）。
    #[must_use]
    pub fn plan(&self) -> Option<&BackdropPlan> {
        self.plan.as_ref()
    }

    /// 当前实际生效的清屏 Alpha。
    #[must_use]
    pub const fn applied_clear_alpha(&self) -> f32 {
        self.applied_clear_alpha
    }

    /// 核心同步入口：输入意图、能力与主题，计算并返回本次需要执行的系统写入增量。
    pub fn set(
        &mut self,
        intent: Option<WindowBackdropMaterial>,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        self.set_intent(AppearanceIntent::Material(intent), caps, theme)
    }

    /// 亚克力自定义色调快捷入口。
    pub fn set_accent_tint(
        &mut self,
        argb: u32,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        self.set_intent(AppearanceIntent::AccentTint(argb), caps, theme)
    }

    /// 完整后景选择快捷入口。
    pub fn set_selection(
        &mut self,
        selection: BackdropSelection,
        accent_tint: Option<u32>,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        self.set_intent(
            AppearanceIntent::Selection {
                selection,
                accent_tint,
            },
            caps,
            theme,
        )
    }

    /// 直接从已推导的后景计划同步外观。
    pub fn set_plan(
        &mut self,
        plan: &BackdropPlan,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        let is_open = plan.material_kind != MaterialKind::None;
        self.sync_with_plan(plan, is_open, caps, theme)
    }

    /// 全功能意图同步入口。
    pub fn set_intent(
        &mut self,
        intent: AppearanceIntent,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        if matches!(
            intent,
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent))
        ) {
            let plan = BackdropPlan::transparent(caps.premultiplied_alpha_supported);
            let target_channel = if caps.premultiplied_alpha_supported {
                BackdropChannel::Dwm(WindowBackdropMaterial::Transparent)
            } else {
                BackdropChannel::Off
            };
            let target_clear_alpha = plan.clear_alpha;
            return self.sync_targets(&plan, target_channel, target_clear_alpha, theme);
        }

        let (selection, accent_tint_argb, is_open) = match intent {
            AppearanceIntent::Material(None | Some(WindowBackdropMaterial::None)) => (
                BackdropSelection {
                    material: MaterialKind::None,
                    source: BackdropSource::Auto,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                false,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)) => {
                unreachable!("Transparent intent handled above")
            }
            AppearanceIntent::Material(Some(WindowBackdropMaterial::System)) => (
                BackdropSelection {
                    material: MaterialKind::FollowSystem,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)) => (
                BackdropSelection {
                    material: MaterialKind::Mica,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Tabbed)) => (
                BackdropSelection {
                    material: MaterialKind::MicaAlt,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Acrylic)) => (
                BackdropSelection {
                    material: MaterialKind::Acrylic,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::AccentTint(argb) => (
                BackdropSelection {
                    material: MaterialKind::AcrylicTint,
                    source: BackdropSource::Native,
                },
                argb,
                true,
            ),
            AppearanceIntent::Selection {
                selection,
                accent_tint,
            } => {
                let tint = accent_tint.unwrap_or(unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB);
                let open = selection.material != MaterialKind::None;
                (selection, tint, open)
            }
        };

        let dark = matches!(theme, ThemeKind::Dark | ThemeKind::HighContrast);
        let plan = BackdropPlan::derive(BackdropInputs {
            selection,
            windows_build: caps.windows_build,
            premultiplied_alpha_supported: caps.premultiplied_alpha_supported,
            accent_policy_export: caps.accent_policy_export,
            accent_tint_argb,
            window_screen_rect: None,
            primary_screen_rect: None,
            primary_screen_scale: 1.0,
            dark,
            self_drawn_ready: false,
            strength: self.backdrop_strength,
            window_active: self.window_active,
        });

        self.sync_with_plan(&plan, is_open, caps, theme)
    }

    /// 使用后景计划与平台能力执行增量比对与状态更新。
    fn sync_with_plan(
        &mut self,
        plan: &BackdropPlan,
        is_open: bool,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        let target_channel = backdrop_channel_request(plan);

        // 优先级：意图关闭 -> 保留宿主设置值（默认 1.0）；意图开启 -> 计划派生值，且非预乘强制 1.0。
        let target_clear_alpha = if is_open {
            if !caps.premultiplied_alpha_supported {
                1.0
            } else {
                plan.clear_alpha
            }
        } else {
            self.host_clear_alpha.unwrap_or(1.0)
        };

        self.sync_targets(plan, target_channel, target_clear_alpha, theme)
    }

    /// 按已解析的目标通道与清屏 Alpha 执行增量比对与账本落账。
    fn sync_targets(
        &mut self,
        plan: &BackdropPlan,
        target_channel: BackdropChannel,
        target_clear_alpha: f32,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        // Windows 窗口沉浸式深色模式（DWMWA_USE_IMMERSIVE_DARK_MODE）是所有窗口通用的系统外观，
        // 无论是否开启原生后景材质，深色标记都必须在首帧或主题切换时正常同步并逐帧去重。
        let target_dark_mode = matches!(theme, ThemeKind::Dark | ThemeKind::HighContrast);

        let diff_channel = if target_channel != self.applied_channel {
            Some(target_channel)
        } else {
            None
        };

        let diff_dark_mode = if self.applied_dark_mode != Some(target_dark_mode) {
            Some(target_dark_mode)
        } else {
            None
        };

        let diff_clear_alpha = if (target_clear_alpha - self.applied_clear_alpha).abs() > 1e-6 {
            Some(target_clear_alpha)
        } else {
            None
        };

        self.applied_channel = target_channel;
        self.applied_dark_mode = Some(target_dark_mode);
        self.applied_clear_alpha = target_clear_alpha;
        self.plan = Some(plan.clone());

        AppearanceDiff {
            channel: diff_channel,
            dark_mode: diff_dark_mode,
            clear_alpha: diff_clear_alpha,
        }
    }
}

/// 将外观差异中的操作系统平台级设置下发到 Win32 原生窗口。
///
/// 涵盖 DWM 后景材质、Accent Policy 自定义色调与 DWM 沉浸式深色模式。
/// 注意：`diff.clear_alpha` 属于 GPU 渲染器状态，由调用方在持有渲染器可变引用时单独设置。
pub fn apply_appearance_diff_to_platform(
    diff: &AppearanceDiff,
    hwnd: isize,
    _metrics: Option<&FrameHitMetrics>,
) {
    // 优先同步 DWM 沉浸式深色模式，避免开启系统后景材质的首帧出现浅色闪白。
    if let Some(dark) = diff.dark_mode {
        set_window_dark_mode(hwnd, dark);
    }
    if let Some(channel) = diff.channel {
        match channel {
            BackdropChannel::Dwm(material) => {
                let _ = clear_window_accent_tint(hwnd);
                let _ = set_window_backdrop(hwnd, material);
            }
            BackdropChannel::AccentTint(argb) => {
                let _ = set_window_backdrop(hwnd, WindowBackdropMaterial::None);
                let _ = set_window_accent_tint(hwnd, argb);
            }
            BackdropChannel::Off => {
                let _ = clear_window_accent_tint(hwnd);
                let _ = set_window_backdrop(hwnd, WindowBackdropMaterial::None);
            }
        }
    }
}

/// 将外观差异中的平台级设置通过跨平台 [`NativeWindow`] 下发到原生窗口。
///
/// Windows 侧转发至 DWM / Accent Policy / 沉浸式深色模式；Linux/Wayland 侧对不支持的
/// 原生后景能力安全无操作，不向业务层暴露裸 `hwnd`。
pub fn apply_appearance_diff_to_window(
    diff: &AppearanceDiff,
    window: &NativeWindow,
    _metrics: Option<&FrameHitMetrics>,
) {
    // 优先同步 DWM 沉浸式深色模式，避免开启系统后景材质的首帧出现浅色闪白。
    if let Some(dark) = diff.dark_mode {
        window.set_dark_mode(dark);
    }
    if let Some(channel) = diff.channel {
        match channel {
            BackdropChannel::Dwm(material) => {
                let _ = window.clear_accent_tint();
                let _ = window.set_backdrop(material);
            }
            BackdropChannel::AccentTint(argb) => {
                let _ = window.set_backdrop(WindowBackdropMaterial::None);
                let _ = window.set_accent_tint(argb);
            }
            BackdropChannel::Off => {
                let _ = window.clear_accent_tint();
                let _ = window.set_backdrop(WindowBackdropMaterial::None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_backdrop_dark_mode_flips_once_at_transition_start() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();
        let set = unbound_theme::ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        // 初始 Light 状态。
        let init = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Light,
        );
        assert_eq!(init.dark_mode, Some(false));

        let mut tr = unbound_theme::ThemeTransition::new(light);
        assert!(tr.begin(dark, 0.0, 0.24));

        // 修订后 ADR 0034：t = 0 起跑立即下发一次 DWM 深色标记，与系统 Mica 渐变同步起跑。
        assert!(tr.advance_with_policy(0.01, unbound_anim::MotionPolicy::normal()));
        let start = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            tr.effective_backdrop_theme(),
        );
        assert_eq!(start.dark_mode, Some(true));

        // 后续中间帧与终态帧继续去重，不再重复下发。
        assert!(tr.advance_with_policy(0.12, unbound_anim::MotionPolicy::normal()));
        let mid = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            tr.effective_backdrop_theme(),
        );
        assert_eq!(mid.dark_mode, None);

        assert!(!tr.advance_with_policy(0.24, unbound_anim::MotionPolicy::normal()));
        let done = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            tr.effective_backdrop_theme(),
        );
        assert_eq!(done.dark_mode, None);
    }

    #[test]
    fn transparent_intent_round_trips_with_mica_tabbed_and_none() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();

        let to_transparent = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(
            to_transparent.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Transparent))
        );
        assert_eq!(to_transparent.clear_alpha, Some(0.0));
        assert_eq!(ledger.applied_clear_alpha(), 0.0);

        // 重复同步幂等零写入。
        let repeat = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            caps,
            ThemeKind::Dark,
        );
        assert!(!repeat.has_changes());

        // 切换至 Tabbed：通道切换且清屏保持 0.0。
        let to_tabbed = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Tabbed)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(
            to_tabbed.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Tabbed))
        );
        assert_eq!(to_tabbed.clear_alpha, None);

        // 切回 Transparent：清屏仍为 0.0。
        let back_transparent = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(
            back_transparent.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Transparent))
        );
        assert_eq!(back_transparent.clear_alpha, None);

        // 切换至 None：恢复不透明清屏 1.0。
        let to_none = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::None)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(to_none.channel, Some(BackdropChannel::Off));
        assert_eq!(to_none.clear_alpha, Some(1.0));
        assert_eq!(ledger.applied_clear_alpha(), 1.0);

        // 表面不支持预乘 Alpha 时，Transparent 安全回退为 Off + clear_alpha = 1.0。
        let opaque_caps = AppearanceCaps::new(Some(22631), false, true);
        let mut opaque_ledger = WindowAppearance::new();
        let fallback = opaque_ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            opaque_caps,
            ThemeKind::Dark,
        );
        assert_eq!(fallback.channel, None);
        assert_eq!(fallback.clear_alpha, None);
        assert_eq!(opaque_ledger.applied_clear_alpha(), 1.0);
    }

    #[test]
    fn high_contrast_uses_dark_mode_without_light_border_flash() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();

        // 初始 Dark + Mica：下发 dark_mode = true。
        let init = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(init.dark_mode, Some(true));
        assert_eq!(init.clear_alpha, Some(0.0));

        // 切入 HighContrast + None：保持 dark_mode = true（不反向翻白闪烁）。
        let to_hc = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::None)),
            caps,
            ThemeKind::HighContrast,
        );
        assert_eq!(to_hc.dark_mode, None);
        assert_eq!(to_hc.channel, Some(BackdropChannel::Off));
        assert_eq!(to_hc.clear_alpha, Some(1.0));

        // 切回 Dark + Mica：依然保持 dark_mode = true。
        let back_dark = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(back_dark.dark_mode, None);
        assert_eq!(
            back_dark.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
        );
        assert_eq!(back_dark.clear_alpha, Some(0.0));

        // Light -> HighContrast：正确下发 dark_mode = true。
        let mut light_ledger = WindowAppearance::new();
        let light_init = light_ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Light,
        );
        assert_eq!(light_init.dark_mode, Some(false));
        let light_to_hc = light_ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::None)),
            caps,
            ThemeKind::HighContrast,
        );
        assert_eq!(light_to_hc.dark_mode, Some(true));
    }

    #[test]
    fn continuous_backdrop_strength_updates_clear_alpha_and_retains_system_channel_at_zero() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();

        // 默认强度 1.0：下发 DWM 材质、深色标记与 clear_alpha = 0.0。
        let init = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(
            init.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
        );
        assert_eq!(init.dark_mode, Some(true));
        assert_eq!(init.clear_alpha, Some(0.0));
        assert_eq!(ledger.applied_clear_alpha(), 0.0);

        // 强度降至 0.5：仅下发 clear_alpha = 0.5，通道均去重。
        ledger.set_backdrop_strength(0.5);
        let half = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(half.channel, None);
        assert_eq!(half.dark_mode, None);
        assert_eq!(half.clear_alpha, Some(0.5));
        assert!((ledger.applied_clear_alpha() - 0.5).abs() < 1e-6);

        // 相同强度重复同步：完全幂等零写入。
        let repeat_half = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert!(!repeat_half.has_changes());

        // 拖拽触底至 0.0：保留 DWM 材质通道（不关闭 DWM 通道），仅清屏回到 1.0。
        ledger.set_backdrop_strength(0.0);
        let zero = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(zero.channel, None);
        assert_eq!(zero.clear_alpha, Some(1.0));
        assert_eq!(ledger.applied_clear_alpha(), 1.0);
        let zero_plan = ledger.plan().expect("plan must be recorded");
        assert_eq!(zero_plan.material, DwmMaterial::Mica);
        assert!(!zero_plan.root_background_transparent);

        // 从 0.0 回拉至 0.25：无通道重建，仅下发 clear_alpha = 0.75。
        ledger.set_backdrop_strength(0.25);
        let pull_back = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(pull_back.channel, None);
        assert_eq!(pull_back.clear_alpha, Some(0.75));
        assert!((ledger.applied_clear_alpha() - 0.75).abs() < 1e-6);

        // 非有限值回退 1.0，越界值钳制到 [0.0, 1.0]。
        ledger.set_backdrop_strength(f32::NAN);
        assert_eq!(ledger.backdrop_strength(), 1.0);
        ledger.set_backdrop_strength(-0.5);
        assert_eq!(ledger.backdrop_strength(), 0.0);
        ledger.set_backdrop_strength(1.5);
        assert_eq!(ledger.backdrop_strength(), 1.0);
        let restored = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(restored.clear_alpha, Some(0.0));
    }

    #[test]
    fn self_drawn_selection_propagates_self_drawn_opacity_and_keeps_opaque_clear() {
        let caps = AppearanceCaps::new(None, false, false);
        let mut ledger = WindowAppearance::new();
        ledger.set_backdrop_strength(0.4);
        let diff = ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(diff.channel, None);
        assert_eq!(diff.clear_alpha, None);
        assert_eq!(ledger.applied_clear_alpha(), 1.0);
        assert!((ledger.self_drawn_opacity() - 0.4).abs() < 1e-6);
    }

    #[test]
    fn window_active_degrades_accent_tint_and_self_drawn_without_dropping_channel() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let tint = 0xCCD07800;

        // 1. AccentTint 失活：保留通道不闪烁，清屏 alpha 覆盖为 1.0；重新激活恢复 0.0。
        let mut accent_ledger = WindowAppearance::new();
        let d_on = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(d_on.channel, Some(BackdropChannel::AccentTint(tint)));
        assert_eq!(d_on.clear_alpha, Some(0.0));

        accent_ledger.set_window_active(false);
        let d_off = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(d_off.channel, None);
        assert_eq!(d_off.clear_alpha, Some(1.0));
        assert_eq!(accent_ledger.applied_clear_alpha(), 1.0);

        accent_ledger.set_window_active(true);
        let d_back = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(d_back.channel, None);
        assert_eq!(d_back.clear_alpha, Some(0.0));

        // 2. 原生 DWM（Mica）失活：不强写 clear_alpha，交给 Win11 DWM 原生过渡。
        let mut mica_ledger = WindowAppearance::new();
        let m_on = mica_ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(m_on.clear_alpha, Some(0.0));
        mica_ledger.set_window_active(false);
        let m_off = mica_ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(m_off.channel, None);
        assert_eq!(m_off.clear_alpha, None);
        assert_eq!(mica_ledger.applied_clear_alpha(), 0.0);

        // 3. 自绘路径失活：self_drawn_opacity 归零，重新激活恢复原强度。
        let mut self_ledger = WindowAppearance::new();
        self_ledger.set_backdrop_strength(0.6);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert!((self_ledger.self_drawn_opacity() - 0.6).abs() < 1e-6);

        self_ledger.set_window_active(false);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(self_ledger.self_drawn_opacity(), 0.0);

        self_ledger.set_window_active(true);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert!((self_ledger.self_drawn_opacity() - 0.6).abs() < 1e-6);
    }
}
