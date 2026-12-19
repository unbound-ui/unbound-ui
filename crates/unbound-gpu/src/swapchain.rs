//! 低延迟窗口呈现的交换链策略（M4）。
//!
//! 本 crate 的渲染器刻意保持无表面（surface-free）：所有测试均渲染至离屏图像，
//! 从而使 GPU 测试套件可在 CI 上运行。此处存放并供平台层使用的，是呈现策略本身：
//! 哪些设备扩展必需、默认采用何种呈现模式，以及窗口缩放时如何处理以避免黑边或拉伸。
//!
//! `VK_EXT_swapchain_maintenance1` 尤为关键：它允许应用向操作系统提交围栏，
//! 确保已销毁的交换链在仍在扫描输出时不被复用，并允许指定交换链尺寸与窗口不匹配时的
//! 缩放方式。
//!
//! 默认 `Auto` 策略全平台优先请求真无撕裂且非阻塞的 `VK_PRESENT_MODE_MAILBOX_KHR`；
//! `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT`（来自 `VK_EXT/KHR_present_mode_fifo_latest_ready`）
//! 作为缺失 `MAILBOX` 时的次级无撕裂回退。此处策略仅表达*偏好*；
//! 实际 Vulkan 模式在 [`crate::surface`] 中结合平台无撕裂边界与驱动真实能力解析。

#![forbid(unsafe_op_in_unsafe_fn)]

/// 窗口化后端在渲染器基础扩展集之外额外所需的扩展。
pub const REQUIRED_SWAPCHAIN_EXTENSIONS: [&str; 2] =
    ["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"];

/// 窗口呈现同步策略。
///
/// 决定交换链请求的 Vulkan 呈现模式、是否启用 `VK_KHR_present_wait` 步调等待，
/// 以及运行期切换同步模式时是否需要重建交换链。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresentSyncMode {
    /// 自动模式（默认）：全平台优先 `Mailbox`（真无撕裂且不阻塞提交）；不支持时
    /// Windows 窗口化（非独占全屏）回退 `Immediate → FifoLatestReady → Fifo`，
    /// Linux Wayland / X11 与独占全屏跳过 `Immediate` 回退 `FifoLatestReady → Fifo`；
    /// 常规与交互帧率预算切换零交换链重建，帧率上限由上层 CPU 节拍器守住。
    #[default]
    Auto,
    /// 严格垂直同步：强制 `VK_PRESENT_MODE_FIFO_KHR` 并在设备支持时启用
    /// `VK_KHR_present_wait`，由硬件 VSync 自动钳制有效帧率不超过显示器刷新率。
    StrictVSync,
    /// 低延迟（允许撕裂）：优先 `VK_PRESENT_MODE_IMMEDIATE_KHR`，表面不支持时回退
    /// `Mailbox → Fifo`，面向极致低延迟场景显式开启。
    LowLatencyTearing,
}

impl PresentSyncMode {
    /// 是否允许撕裂呈现。
    #[must_use]
    pub const fn allows_tearing(self) -> bool {
        matches!(self, Self::LowLatencyTearing)
    }

    /// 是否处于硬件强制垂直同步模式。
    #[must_use]
    pub const fn is_strict_vsync(self) -> bool {
        matches!(self, Self::StrictVSync)
    }

    /// 从布尔撕裂标志映射为呈现同步策略。
    #[must_use]
    pub const fn from_allow_tearing(allow_tearing: bool) -> Self {
        if allow_tearing {
            Self::LowLatencyTearing
        } else {
            Self::Auto
        }
    }

    /// 判定从当前同步策略切换至 `target` 时是否需要重建交换链。
    ///
    /// 同模式切换（例如 `Auto` 下常规与交互帧率预算切换）返回 `false`，保证零重建；
    /// 仅当同步策略本身发生变化时返回 `true`，提示上层在下一帧触发干净的交换链重建。
    #[must_use]
    pub const fn needs_swapchain_recreate(self, target: Self) -> bool {
        !matches!(
            (self, target),
            (Self::Auto, Self::Auto)
                | (Self::StrictVSync, Self::StrictVSync)
                | (Self::LowLatencyTearing, Self::LowLatencyTearing)
        )
    }
}

/// 当交换链尺寸与窗口不再匹配时（重建交换链前的缩放过渡帧），呈现引擎应采用的缩放策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeBehaviour {
    /// 拉伸至窗口尺寸：无黑边，仅单帧存在轻微纵横比失真。
    Stretch,
    /// 保持纵横比：可能出现黑边，无失真。
    PreserveAspect,
    /// 永不缩放：将旧图像锚定在左上角，在交换链重建前由新窗口区域显示清屏色。
    ///
    /// 拖拽缩放时的拉伸帧正是用户看到的“果冻感”；而锚定单帧几乎不可察觉，
    /// 因为紧接着的下一帧已按新尺寸渲染完成。
    OneToOne,
}

/// 交换链在呈现缩放过渡帧中沿单个轴向的锚定重力（对应 `VkPresentGravityFlagBitsEXT`）。
///
/// 拖拽窗口上/左边框时应使用 [`Self::Max`] 将旧图像锚定在右/下不动边，
/// 空闲或拖拽下/右边框时保持默认的 [`Self::Min`]（左上锚定）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresentGravityAxis {
    /// 锚定在轴向最小端（左 / 上，默认）。
    #[default]
    Min,
    /// 锚定在轴向最大端（右 / 下）。
    Max,
}

/// 交换链在呈现缩放过渡帧中的二维锚定重力。
///
/// 零平台依赖，由上层根据窗口缩放不动边映射后写入 [`PresentConfig`]。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PresentGravity {
    /// 水平轴向呈现重力（默认 `Min`，即左对齐）。
    pub x: PresentGravityAxis,
    /// 垂直轴向呈现重力（默认 `Min`，即上对齐）。
    pub y: PresentGravityAxis,
}

impl PresentGravity {
    /// 左上角锚定（`Min / Min`），默认空闲态。
    pub const TOP_LEFT: Self = Self {
        x: PresentGravityAxis::Min,
        y: PresentGravityAxis::Min,
    };
    /// 右上角锚定（`Max / Min`），对应拖拽左边缩放。
    pub const TOP_RIGHT: Self = Self {
        x: PresentGravityAxis::Max,
        y: PresentGravityAxis::Min,
    };
    /// 左下角锚定（`Min / Max`），对应拖拽上边缩放。
    pub const BOTTOM_LEFT: Self = Self {
        x: PresentGravityAxis::Min,
        y: PresentGravityAxis::Max,
    };
    /// 右下角锚定（`Max / Max`），对应拖拽左上角缩放。
    pub const BOTTOM_RIGHT: Self = Self {
        x: PresentGravityAxis::Max,
        y: PresentGravityAxis::Max,
    };

    /// 由水平与垂直轴向重力构建二维呈现重力。
    #[must_use]
    pub const fn new(x: PresentGravityAxis, y: PresentGravityAxis) -> Self {
        Self { x, y }
    }
}

/// 交换链的合成方式（`VkCompositeAlphaFlagBitsKHR`）。
///
/// 只有预乘 alpha 合成才能让 DWM 系统背景材质透过客户区；不透明合成则是既有默认行为。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CompositeAlphaMode {
    /// 客户区像素完全不透明（`VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR`）。
    #[default]
    Opaque,
    /// 客户区像素按预乘 alpha 与下层合成（`VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR`）。
    PreMultiplied,
}

impl CompositeAlphaMode {
    /// 以表面声明的合成能力为准解析实际采用的合成方式。
    ///
    /// 请求预乘但表面不支持时安全回退到不透明，调用方无需自行判断能力。
    #[must_use]
    pub const fn resolve(self, supports_premultiplied: bool) -> Self {
        match self {
            Self::PreMultiplied if supports_premultiplied => Self::PreMultiplied,
            Self::PreMultiplied | Self::Opaque => Self::Opaque,
        }
    }

    /// 是否允许提交呈现缩放参数。
    ///
    /// 平台硬限制：预乘 alpha 合成与呈现缩放不能共存，因此透明模式下必须放弃缩放请求。
    #[must_use]
    pub const fn allows_present_scaling(self) -> bool {
        matches!(self, Self::Opaque)
    }
}

/// 请求使用的呈现模式。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentMode {
    /// 无撕裂，配合 `VK_EXT/KHR_present_mode_fifo_latest_ready` 可获得最低延迟。
    FifoLatestReady,
    /// 无撕裂低延迟三缓冲：丢弃排队中的旧帧以避免 VSync 掉半帧。
    Mailbox,
    /// 无撕裂，但可能排队缓冲多帧。
    Fifo,
    /// 允许撕裂，延迟最低。
    Immediate,
}

impl PresentMode {
    /// 根据呈现同步策略与设备低延迟扩展候选能力选择请求的呈现模式。
    ///
    /// - [`PresentSyncMode::Auto`]：全平台统一优先选择 `Mailbox`（不被 `FifoLatestReady` 压过），
    ///   表面不支持时由 [`crate::surface`] 按平台无撕裂边界执行回退。
    /// - [`PresentSyncMode::StrictVSync`]：强制选择 `Fifo`。
    /// - [`PresentSyncMode::LowLatencyTearing`]：优先选择 `Immediate`，表面不支持时由
    ///   [`crate::surface`] 回退 `Mailbox → Fifo`。
    #[must_use]
    pub const fn choose_for_sync(
        sync_mode: PresentSyncMode,
        _has_latest_ready_candidate: bool,
    ) -> Self {
        match sync_mode {
            PresentSyncMode::Auto => Self::Mailbox,
            PresentSyncMode::StrictVSync => Self::Fifo,
            PresentSyncMode::LowLatencyTearing => Self::Immediate,
        }
    }

    /// 根据表面支持情况决定请求的呈现模式。
    ///
    /// 当低延迟维护/最新就绪扩展存在时优先选择 `FifoLatestReady`；否则优先选择 `Mailbox`
    /// 以避免 VSync 掉半帧，实际驱动不支持时由 [`crate::surface`] 安全回退至 `Fifo`。
    ///
    /// `allow_tearing` 优先于垂直同步：无帧率上限运行（`0` FPS 限制）意味着
    /// 希望受 GPU 性能而非显示器刷新率限制，而 FIFO 会将其静默锁死在 60 Hz。
    #[must_use]
    pub fn choose(has_maintenance1: bool, allow_tearing: bool) -> Self {
        Self::choose_for_sync(
            PresentSyncMode::from_allow_tearing(allow_tearing),
            have_extension(&["VK_EXT_swapchain_maintenance1"], has_maintenance1),
        )
    }

    /// 用于日志输出的 Vulkan 模式名称。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::FifoLatestReady => "VK_PRESENT_MODE_FIFO_LATEST_READY_EXT",
            Self::Mailbox => "VK_PRESENT_MODE_MAILBOX_KHR",
            Self::Fifo => "VK_PRESENT_MODE_FIFO_KHR",
            Self::Immediate => "VK_PRESENT_MODE_IMMEDIATE_KHR",
        }
    }
}

fn have_extension(_names: &[&str], available: bool) -> bool {
    available
}

/// 根据设备能力推导出的呈现策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PresentConfig {
    /// 上层请求的呈现同步策略。
    pub sync_mode: PresentSyncMode,
    pub mode: PresentMode,
    pub resize: ResizeBehaviour,
    /// 呈现缩放过渡帧的二维锚定重力；默认左上角（`Min / Min`）。
    pub present_gravity: PresentGravity,
    /// 请求的交换链合成方式；创建时按表面能力解析，默认不透明。
    pub composite_alpha: CompositeAlphaMode,
    /// 请求呈现围栏，确保仅当 GPU 完成扫描输出后才销毁交换链。
    pub present_fence: bool,
    /// 阻塞等待直至画面真正呈现到屏幕。
    ///
    /// 这是 `VK_KHR_present_wait` 的低延迟路径：CPU 等待真实呈现而非仅等待渲染完成，
    /// 从而在用户刚能看到上一帧的时刻采样输入队列。
    pub wait_for_present: bool,
}

impl PresentConfig {
    /// 根据设备实际暴露的扩展与呈现同步策略构建呈现策略。
    ///
    /// - [`PresentSyncMode::Auto`]：全平台优先 `Mailbox`（表面不支持时由 [`crate::surface`]
    ///   在 Windows 窗口化回退 `Immediate → FifoLatestReady → Fifo`，Linux / 独占全屏回退
    ///   `FifoLatestReady → Fifo`），保持无撕裂、不阻塞提交，常规与交互预算切换不触发交换链重建。
    /// - [`PresentSyncMode::StrictVSync`]：强制 `Fifo`，并在设备暴露 `VK_KHR_present_wait`
    ///   时开启呈现等待。
    /// - [`PresentSyncMode::LowLatencyTearing`]：优先 `Immediate`（回退 `Mailbox → Fifo`），
    ///   关闭呈现等待。
    #[must_use]
    pub fn from_sync_mode(extensions: &[String], sync_mode: PresentSyncMode) -> Self {
        let has_maintenance1 = extensions
            .iter()
            .any(|name| name == "VK_EXT_swapchain_maintenance1");
        let has_latest_ready = extensions.iter().any(|name| {
            name == "VK_KHR_present_mode_fifo_latest_ready"
                || name == "VK_EXT_present_mode_fifo_latest_ready"
        });
        let has_present_wait = extensions.iter().any(|name| name == "VK_KHR_present_wait");
        Self {
            sync_mode,
            mode: PresentMode::choose_for_sync(sync_mode, has_maintenance1 || has_latest_ready),
            // 在尺寸变更与交换链重建之间的单帧内，按 `present_gravity` 锚定旧图像而非拉伸铺满
            // 新窗口；默认空闲态为左上角（`Min / Min`）。
            resize: ResizeBehaviour::OneToOne,
            present_gravity: PresentGravity::default(),
            composite_alpha: CompositeAlphaMode::Opaque,
            present_fence: has_maintenance1,
            // 仅 `StrictVSync` 开启 `VK_KHR_present_wait` 硬件 VSync 步调等待；
            // `Auto` 与 `LowLatencyTearing` 保持无阻塞提交。
            wait_for_present: sync_mode.is_strict_vsync() && has_present_wait,
        }
    }

    /// 根据设备实际暴露的扩展构建呈现策略（兼容入口，建议统一迁移至 [`Self::from_sync_mode`]）。
    #[deprecated(note = "use PresentConfig::from_sync_mode instead")]
    #[must_use]
    pub fn from_capabilities(extensions: &[String], allow_tearing: bool) -> Self {
        let sync_mode = PresentSyncMode::from_allow_tearing(allow_tearing);
        let mut config = Self::from_sync_mode(extensions, sync_mode);
        let has_maintenance1 = extensions
            .iter()
            .any(|name| name == "VK_EXT_swapchain_maintenance1");
        let has_latest_ready = extensions.iter().any(|name| {
            name == "VK_KHR_present_mode_fifo_latest_ready"
                || name == "VK_EXT_present_mode_fifo_latest_ready"
        });
        let has_present_wait = extensions.iter().any(|name| name == "VK_KHR_present_wait");
        // 保持既有调用方字段语义直至上层节拍器与运行器统一迁移至 `from_sync_mode`。
        if !allow_tearing && (has_maintenance1 || has_latest_ready) {
            config.mode = PresentMode::FifoLatestReady;
        }
        config.wait_for_present = has_present_wait && !allow_tearing;
        config
    }

    /// 覆盖请求的交换链合成方式。
    ///
    /// 表面能力不足时由创建流程回退为不透明，调用方只需表达意图。
    #[must_use]
    pub const fn with_composite_alpha(mut self, alpha: CompositeAlphaMode) -> Self {
        self.composite_alpha = alpha;
        self
    }

    /// 覆盖呈现缩放过渡帧的二维锚定重力。
    #[must_use]
    pub const fn with_present_gravity(mut self, gravity: PresentGravity) -> Self {
        self.present_gravity = gravity;
        self
    }

    /// 判定从当前呈现配置切换至 `target` 时是否需要重建交换链。
    ///
    /// 当 `sync_mode`、请求呈现模式、缩放策略、合成方式或呈现等待标志任一变化时返回 `true`；
    /// `Auto` 模式下常规与交互帧率预算切换不会改变配置，返回 `false`（零交换链重建）。
    /// 呈现重力变化刻意不纳入重建触发条件：结束拖拽清零锚点时不得引发多余的交换链重建，
    /// 新重力会在下次尺寸变更重建交换链时自动生效。
    #[must_use]
    pub const fn needs_swapchain_recreate(&self, target: &Self) -> bool {
        self.sync_mode.needs_swapchain_recreate(target.sync_mode)
            || !matches!(
                (self.mode, target.mode),
                (PresentMode::FifoLatestReady, PresentMode::FifoLatestReady)
                    | (PresentMode::Mailbox, PresentMode::Mailbox)
                    | (PresentMode::Fifo, PresentMode::Fifo)
                    | (PresentMode::Immediate, PresentMode::Immediate)
            )
            || !matches!(
                (self.resize, target.resize),
                (ResizeBehaviour::Stretch, ResizeBehaviour::Stretch)
                    | (
                        ResizeBehaviour::PreserveAspect,
                        ResizeBehaviour::PreserveAspect
                    )
                    | (ResizeBehaviour::OneToOne, ResizeBehaviour::OneToOne)
            )
            || !matches!(
                (self.composite_alpha, target.composite_alpha),
                (CompositeAlphaMode::Opaque, CompositeAlphaMode::Opaque)
                    | (
                        CompositeAlphaMode::PreMultiplied,
                        CompositeAlphaMode::PreMultiplied
                    )
            )
            || self.wait_for_present != target.wait_for_present
    }

    /// `extensions` 中仍缺失的扩展列表。
    #[must_use]
    pub fn missing_extensions(extensions: &[String]) -> Vec<&'static str> {
        REQUIRED_SWAPCHAIN_EXTENSIONS
            .iter()
            .copied()
            .filter(|required| !extensions.iter().any(|name| name == required))
            .collect()
    }
}

/// 便捷方法：表面扩展栈是否完全受支持？
#[must_use]
pub fn is_supported(extensions: &[String]) -> bool {
    PresentConfig::missing_extensions(extensions).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exts(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn present_sync_mode_defaults_to_auto_and_classifies_modes() {
        assert_eq!(PresentSyncMode::default(), PresentSyncMode::Auto);

        assert!(!PresentSyncMode::Auto.allows_tearing());
        assert!(!PresentSyncMode::Auto.is_strict_vsync());

        assert!(!PresentSyncMode::StrictVSync.allows_tearing());
        assert!(PresentSyncMode::StrictVSync.is_strict_vsync());

        assert!(PresentSyncMode::LowLatencyTearing.allows_tearing());
        assert!(!PresentSyncMode::LowLatencyTearing.is_strict_vsync());

        assert_eq!(
            PresentSyncMode::from_allow_tearing(false),
            PresentSyncMode::Auto
        );
        assert_eq!(
            PresentSyncMode::from_allow_tearing(true),
            PresentSyncMode::LowLatencyTearing
        );
    }

    /// 验证 `PresentSyncMode` × 设备扩展能力矩阵的呈现模式与 `wait_for_present` 推导。
    #[test]
    fn present_sync_mode_matrix_across_extension_capabilities() {
        let bare = exts(&["VK_KHR_swapchain"]);
        let with_maint = exts(&["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]);
        let with_ext_latest = exts(&["VK_KHR_swapchain", "VK_EXT_present_mode_fifo_latest_ready"]);
        let with_khr_latest = exts(&["VK_KHR_swapchain", "VK_KHR_present_mode_fifo_latest_ready"]);
        let with_wait = exts(&["VK_KHR_swapchain", "VK_KHR_present_wait"]);
        let full = exts(&[
            "VK_KHR_swapchain",
            "VK_EXT_swapchain_maintenance1",
            "VK_KHR_present_mode_fifo_latest_ready",
            "VK_KHR_present_wait",
        ]);

        // Auto：全平台始终优先 Mailbox（真无撕裂且不阻塞提交），不被 FifoLatestReady 压过；始终不阻塞提交。
        let auto_bare = PresentConfig::from_sync_mode(&bare, PresentSyncMode::Auto);
        assert_eq!(auto_bare.sync_mode, PresentSyncMode::Auto);
        assert_eq!(auto_bare.mode, PresentMode::Mailbox);
        assert!(!auto_bare.wait_for_present);
        assert!(!auto_bare.present_fence);

        let auto_maint = PresentConfig::from_sync_mode(&with_maint, PresentSyncMode::Auto);
        assert_eq!(auto_maint.mode, PresentMode::Mailbox);
        assert!(!auto_maint.wait_for_present);
        assert!(auto_maint.present_fence);

        let auto_ext = PresentConfig::from_sync_mode(&with_ext_latest, PresentSyncMode::Auto);
        assert_eq!(auto_ext.mode, PresentMode::Mailbox);
        assert!(!auto_ext.wait_for_present);

        let auto_khr = PresentConfig::from_sync_mode(&with_khr_latest, PresentSyncMode::Auto);
        assert_eq!(auto_khr.mode, PresentMode::Mailbox);
        assert!(!auto_khr.wait_for_present);

        let auto_full = PresentConfig::from_sync_mode(&full, PresentSyncMode::Auto);
        assert_eq!(auto_full.mode, PresentMode::Mailbox);
        assert!(!auto_full.wait_for_present);
        assert!(auto_full.present_fence);

        // StrictVSync：无论扩展组合如何均强制 Fifo，仅在存在 `VK_KHR_present_wait` 时开启等待。
        for (stack, expected_wait) in [
            (&bare, false),
            (&with_maint, false),
            (&with_ext_latest, false),
            (&with_khr_latest, false),
            (&with_wait, true),
            (&full, true),
        ] {
            let strict = PresentConfig::from_sync_mode(stack, PresentSyncMode::StrictVSync);
            assert_eq!(strict.sync_mode, PresentSyncMode::StrictVSync);
            assert_eq!(strict.mode, PresentMode::Fifo);
            assert_eq!(strict.wait_for_present, expected_wait);
        }

        // LowLatencyTearing：无论扩展组合如何均优先 Immediate 且永不开启 `wait_for_present`。
        for stack in [
            &bare,
            &with_maint,
            &with_ext_latest,
            &with_khr_latest,
            &with_wait,
            &full,
        ] {
            let tearing = PresentConfig::from_sync_mode(stack, PresentSyncMode::LowLatencyTearing);
            assert_eq!(tearing.sync_mode, PresentSyncMode::LowLatencyTearing);
            assert_eq!(tearing.mode, PresentMode::Immediate);
            assert!(!tearing.wait_for_present);
        }
    }

    /// 验证同步策略切换准确触发重建判定，而 `Auto` 内同模式切换保持零重建。
    #[test]
    fn sync_mode_change_triggers_recreate_while_auto_stays_zero_recreate() {
        let modes = [
            PresentSyncMode::Auto,
            PresentSyncMode::StrictVSync,
            PresentSyncMode::LowLatencyTearing,
        ];
        for current in modes {
            for target in modes {
                assert_eq!(
                    current.needs_swapchain_recreate(target),
                    current != target,
                    "sync mode transition {current:?} -> {target:?}"
                );
            }
        }

        let stack = exts(&[
            "VK_KHR_swapchain",
            "VK_EXT_swapchain_maintenance1",
            "VK_KHR_present_wait",
        ]);
        let auto_base = PresentConfig::from_sync_mode(&stack, PresentSyncMode::Auto);
        let auto_interactive = PresentConfig::from_sync_mode(&stack, PresentSyncMode::Auto);
        let strict = PresentConfig::from_sync_mode(&stack, PresentSyncMode::StrictVSync);
        let tearing = PresentConfig::from_sync_mode(&stack, PresentSyncMode::LowLatencyTearing);

        assert!(
            !auto_base.needs_swapchain_recreate(&auto_interactive),
            "switching between base and interactive budgets in Auto must not recreate swapchain"
        );
        assert!(auto_base.needs_swapchain_recreate(&strict));
        assert!(auto_base.needs_swapchain_recreate(&tearing));
        assert!(strict.needs_swapchain_recreate(&auto_base));
        assert!(strict.needs_swapchain_recreate(&tearing));
        assert!(tearing.needs_swapchain_recreate(&auto_base));
        assert!(tearing.needs_swapchain_recreate(&strict));

        let auto_transparent = auto_base.with_composite_alpha(CompositeAlphaMode::PreMultiplied);
        assert!(auto_base.needs_swapchain_recreate(&auto_transparent));
    }

    #[test]
    #[expect(deprecated)]
    fn maintenance1_enables_the_low_latency_mode() {
        let config = PresentConfig::from_capabilities(
            &exts(&["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]),
            false,
        );
        assert_eq!(config.sync_mode, PresentSyncMode::Auto);
        assert_eq!(config.mode, PresentMode::FifoLatestReady);
        assert!(config.present_fence);
        assert_eq!(config.resize, ResizeBehaviour::OneToOne);
    }

    #[test]
    #[expect(deprecated)]
    fn without_maintenance1_it_falls_back_to_mailbox() {
        let config = PresentConfig::from_capabilities(&exts(&["VK_KHR_swapchain"]), false);
        assert_eq!(config.mode, PresentMode::Mailbox);
        assert!(!config.present_fence);
    }

    #[test]
    #[expect(deprecated)]
    fn fifo_latest_ready_extension_enables_low_latency_mode() {
        let config = PresentConfig::from_capabilities(
            &exts(&["VK_KHR_swapchain", "VK_EXT_present_mode_fifo_latest_ready"]),
            false,
        );
        assert_eq!(config.mode, PresentMode::FifoLatestReady);
    }

    /// 低延迟呈现路径仅在支持 `VK_KHR_present_wait` 时可用；缺乏该扩展时 CPU 无法获知图像何时上屏。
    #[test]
    #[expect(deprecated)]
    fn the_present_wait_path_needs_its_extension() {
        let without = PresentConfig::from_capabilities(&exts(&["VK_KHR_swapchain"]), false);
        assert!(!without.wait_for_present);

        let with = PresentConfig::from_capabilities(
            &exts(&["VK_KHR_swapchain", "VK_KHR_present_wait"]),
            false,
        );
        assert!(with.wait_for_present);
    }

    #[test]
    fn tearing_is_only_used_when_allowed() {
        assert_eq!(PresentMode::choose(false, true), PresentMode::Immediate);
        assert_eq!(PresentMode::choose(false, false), PresentMode::Mailbox);
        assert_eq!(PresentMode::choose(true, false), PresentMode::Mailbox);
        assert_eq!(
            PresentMode::choose_for_sync(PresentSyncMode::Auto, true),
            PresentMode::Mailbox
        );
        assert_eq!(
            PresentMode::choose_for_sync(PresentSyncMode::Auto, false),
            PresentMode::Mailbox
        );
    }

    #[test]
    fn missing_extensions_are_reported() {
        let missing = PresentConfig::missing_extensions(&exts(&["VK_KHR_surface"]));
        assert_eq!(
            missing,
            vec!["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]
        );
        assert!(!is_supported(&exts(&["VK_KHR_surface"])));
    }

    #[test]
    fn a_complete_stack_is_supported() {
        let extensions = exts(&[
            "VK_KHR_surface",
            "VK_KHR_swapchain",
            "VK_EXT_swapchain_maintenance1",
        ]);
        assert!(is_supported(&extensions));
        assert!(PresentConfig::missing_extensions(&extensions).is_empty());
    }

    #[test]
    fn present_mode_names_are_vulkan_strings() {
        assert_eq!(
            PresentMode::FifoLatestReady.name(),
            "VK_PRESENT_MODE_FIFO_LATEST_READY_EXT"
        );
        assert_eq!(PresentMode::Mailbox.name(), "VK_PRESENT_MODE_MAILBOX_KHR");
        assert_eq!(PresentMode::Fifo.name(), "VK_PRESENT_MODE_FIFO_KHR");
        assert_eq!(
            PresentMode::Immediate.name(),
            "VK_PRESENT_MODE_IMMEDIATE_KHR"
        );
    }

    /// 交换链默认保持不透明合成，既有调用方无需了解新能力。
    #[test]
    #[expect(deprecated)]
    fn the_default_composition_is_opaque() {
        let config = PresentConfig::from_capabilities(&exts(&["VK_KHR_swapchain"]), false);
        assert_eq!(config.composite_alpha, CompositeAlphaMode::Opaque);
    }

    /// 请求预乘合成时以表面能力为准，不支持则安全回退为不透明。
    #[test]
    fn premultiplied_composition_falls_back_without_surface_support() {
        assert_eq!(
            CompositeAlphaMode::PreMultiplied.resolve(false),
            CompositeAlphaMode::Opaque,
            "a surface without premultiplied support must stay opaque"
        );
        assert_eq!(
            CompositeAlphaMode::PreMultiplied.resolve(true),
            CompositeAlphaMode::PreMultiplied,
            "a capable surface must honour the premultiplied request"
        );
        assert_eq!(
            CompositeAlphaMode::Opaque.resolve(true),
            CompositeAlphaMode::Opaque,
            "an opaque request must never switch to premultiplied"
        );
    }

    /// 预乘合成与呈现缩放互斥，透明模式下不得提交任何缩放参数。
    #[test]
    fn premultiplied_composition_forbids_present_scaling() {
        assert!(
            !CompositeAlphaMode::PreMultiplied.allows_present_scaling(),
            "transparent presentation must not request present scaling"
        );
        assert!(
            CompositeAlphaMode::Opaque.allows_present_scaling(),
            "opaque presentation keeps the existing scaling behaviour"
        );
    }

    /// 呈现重力默认为左上角（`Min / Min`），且支持四象限常量与构建器覆盖。
    #[test]
    fn present_gravity_defaults_to_min_min_and_does_not_trigger_recreate() {
        assert_eq!(PresentGravityAxis::default(), PresentGravityAxis::Min);
        assert_eq!(
            PresentGravity::default(),
            PresentGravity::new(PresentGravityAxis::Min, PresentGravityAxis::Min)
        );
        assert_eq!(PresentGravity::default(), PresentGravity::TOP_LEFT);
        assert_eq!(
            PresentGravity::TOP_RIGHT,
            PresentGravity::new(PresentGravityAxis::Max, PresentGravityAxis::Min)
        );
        assert_eq!(
            PresentGravity::BOTTOM_LEFT,
            PresentGravity::new(PresentGravityAxis::Min, PresentGravityAxis::Max)
        );
        assert_eq!(
            PresentGravity::BOTTOM_RIGHT,
            PresentGravity::new(PresentGravityAxis::Max, PresentGravityAxis::Max)
        );

        let stack = exts(&["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]);
        let base = PresentConfig::from_sync_mode(&stack, PresentSyncMode::Auto);
        assert_eq!(base.present_gravity, PresentGravity::TOP_LEFT);

        let updated = base.with_present_gravity(PresentGravity::BOTTOM_RIGHT);
        assert_eq!(updated.present_gravity, PresentGravity::BOTTOM_RIGHT);
        assert!(
            !base.needs_swapchain_recreate(&updated),
            "changing present gravity must not trigger an extra swapchain recreate"
        );
    }
}
