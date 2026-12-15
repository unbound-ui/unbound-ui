//! 顶层通用 Fluent 景深叠层迁移流转舞台组件（`TransferStage`）。
//!
//! 采用「Fluent 景深叠层（Isometric Deck Portal）」设计语言，用于软件安装、版本升级、
//! 资产库迁移、备份同步等全生命周期流转场景：
//!
//! - **未配置 / 设置就绪（`Unconfigured` / `Setup`）**：双端三层玻璃文件夹保持静态，中央展示
//!   静态 Fluent 方向图标，绝不分散设置表单注意力；
//! - **扫描 / 预演（`Probing`）**：光桥呈现柔和扫描高光脉冲，提示只读探测中；
//! - **正在迁移（`Active`）**：源文件夹内部纸页叠层随 `progress` 逐步减少，目标文件夹叠层逐步充盈；
//!   微缩玻璃文件卡片从源文件夹前袋抽出、沿柔和弧线滑过光桥并收纳入目标文件夹；
//! - **速率通道语义**：支持 [`TransferPace::StandardCopy`] 与 [`TransferPace::FastLink`]（如硬链接零拷贝），
//!   并严格响应 [`MotionPolicy::reduced()`] 降级；
//! - **暂停 / 完成 / 异常（`Paused` / `Done` / `Error`）**：切换对应语义令牌、中心状态徽标与目标端完成勾选。
//!
//! 图元数量在全部阶段与帧相位下保持严格恒定（`Stable Shape` / ADR-0031），通过不透明度与几何变换驱动。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetTickOutcome};
use unbound_anim::MotionPolicy;
use unbound_icons::IconRenderOptions;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::{curve_stroke, glyphs_with_opacity, instance, outlined_exempt, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetIcon, WidgetOutput};

/// 组件推荐默认高度（逻辑像素）。
pub const TRANSFER_STAGE_DEFAULT_HEIGHT: f32 = 168.0;
/// 组件最小宽度（逻辑像素）。
pub const TRANSFER_STAGE_MIN_WIDTH: f32 = 340.0;
/// 每个文件夹内部的纸页叠层最大槽位数（保持恒定图元数）。
pub const TRANSFER_STAGE_SHEET_SLOTS: usize = 4;
/// 同时在光桥上流转的微缩玻璃文件卡槽位数（保持恒定图元数）。
pub const TRANSFER_STAGE_FLYER_SLOTS: usize = 4;

/// 迁移流转舞台生命周期阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransferStagePhase {
    /// 尚未选定完整源/目标路径：双端柔暗静默，中央静态箭头。
    #[default]
    Unconfigured,
    /// 路径与策略已就绪（设置阶段）：双端微启待命，中央静态强调箭头，零位移动效。
    Setup,
    /// 只读扫描或预演校验中：光桥呈柔和扫描脉冲。
    Probing,
    /// 正在迁移流转：纸页叠层动态消长，微缩文件卡持续飞渡。
    Active,
    /// 已暂停（支持断点续传）：保留当前叠层比例与容量进度，中心显示暂停徽标。
    Paused,
    /// 全部完成：目标叠层满载，目标端与中心显示成功勾选。
    Done,
    /// 发生异常：中心切换错误语义徽标。
    Error,
}

impl TransferStagePhase {
    /// 当前阶段是否需要持续动画保活。
    #[must_use]
    pub const fn is_animated(self) -> bool {
        matches!(self, Self::Probing | Self::Active)
    }
}

/// 流转速率通道语义。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransferPace {
    /// 标准复制通道（稳健柔和的飞页节奏）。
    #[default]
    StandardCopy,
    /// 高速通道（如同卷硬链接/零拷贝，更轻快密集的流转节奏）。
    FastLink,
}

/// 迁移流转舞台的单侧端点描述（源端或目标端）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferEndpoint {
    /// 端点主标题（如 `"Source Library"` 或文件夹名称）。
    pub title: String,
    /// 端点副标题（如路径摘要或条目统计）。
    pub subtitle: String,
    /// 可选端点图标（支持系统文件夹纹理句柄或 Fluent 图标）；为 `None` 时显示纯玻璃文件夹叠层。
    pub icon: WidgetIcon,
}

impl TransferEndpoint {
    /// 构造迁移端点描述。
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            icon: WidgetIcon::None,
        }
    }

    /// 绑定端点图标（支持 `ExternalTexture` / `Fluent` / `FluentColor` 等）。
    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }
}

/// 迁移流转舞台描述符（[`TransferStageDesc`]）。
#[derive(Clone, Debug, PartialEq)]
pub struct TransferStageDesc {
    /// 绘制区域（声明式挂载由布局引擎自动填充）。
    pub rect: Rect,
    /// 源端描述。
    pub source: TransferEndpoint,
    /// 目标端描述。
    pub target: TransferEndpoint,
    /// 当前生命周期阶段。
    pub phase: TransferStagePhase,
    /// 落盘/传输通道节奏。
    pub pace: TransferPace,
    /// 当前进度（`0.0..=1.0`）；`None` 表示不定长进度（按稳态流动）。
    pub progress: Option<f32>,
    /// 底部或状态徽标辅助说明文案（可选）。
    pub caption: Option<String>,
}

impl TransferStageDesc {
    /// 以源/目标端点构造默认迁移舞台描述符（默认处于 [`TransferStagePhase::Setup`] 静态待命）。
    #[must_use]
    pub fn new(source: TransferEndpoint, target: TransferEndpoint) -> Self {
        Self {
            rect: Rect::new(0.0, 0.0, 560.0, TRANSFER_STAGE_DEFAULT_HEIGHT),
            source,
            target,
            phase: TransferStagePhase::Setup,
            pace: TransferPace::StandardCopy,
            progress: None,
            caption: None,
        }
    }

    /// 构造用于目录展台与基线测试的默认描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self {
            rect,
            source: TransferEndpoint::new("Source Library", "D:\\Assets\\Source"),
            target: TransferEndpoint::new("Target Vault", "Z:\\Assets\\Target"),
            phase: TransferStagePhase::Active,
            pace: TransferPace::StandardCopy,
            progress: Some(0.58),
            caption: Some("Transferring assets · 58%".to_owned()),
        }
    }

    /// 指定绘制区域。
    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    /// 设置生命周期阶段。
    #[must_use]
    pub const fn with_phase(mut self, phase: TransferStagePhase) -> Self {
        self.phase = phase;
        self
    }

    /// 设置传输通道节奏。
    #[must_use]
    pub const fn with_pace(mut self, pace: TransferPace) -> Self {
        self.pace = pace;
        self
    }

    /// 设置归一化进度（`0.0..=1.0`）。
    #[must_use]
    pub fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress.map(|p| p.clamp(0.0, 1.0));
        self
    }

    /// 设置状态说明文案。
    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        let text = caption.into();
        self.caption = if text.trim().is_empty() {
            None
        } else {
            Some(text)
        };
        self
    }
}

/// 迁移流转舞台运行期动画状态（存储在 `WidgetStateStore`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferStageState {
    /// 连续归一化相位计时器（秒）。
    pub phase_time: f32,
}

impl TransferStageState {
    /// 构造初始动画状态。
    #[must_use]
    pub const fn new() -> Self {
        Self { phase_time: 0.0 }
    }
}

impl UiWidget for TransferStageDesc {
    type State = TransferStageState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.rect.width().max(TRANSFER_STAGE_MIN_WIDTH),
            self.rect.height().max(TRANSFER_STAGE_DEFAULT_HEIGHT),
        )
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.phase.is_animated() || !policy.enabled || policy.reduced_motion {
            return WidgetTickOutcome::IDLE;
        }
        if dt > 0.0 {
            let speed = match (self.phase, self.pace) {
                (TransferStagePhase::Active, TransferPace::FastLink) => 1.65,
                (TransferStagePhase::Active, TransferPace::StandardCopy) => 1.0,
                (TransferStagePhase::Probing, _) => 1.25,
                _ => 0.0,
            };
            state.phase_time = (state.phase_time + dt * speed).rem_euclid(1000.0);
        }
        WidgetTickOutcome {
            repaint: dt > 0.0,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.phase.is_animated()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_transfer_stage_with_shaper(node, &desc, control, state, |text, bounds, size, bold| {
            let weight = if bold { 600 } else { 400 };
            text_ctx.shape_line_ellipsized(
                text,
                bounds,
                size,
                weight,
                AlignX::Center,
                AlignY::Middle,
            )
        })
    }
}

/// 辅助构建带自定义透明度的圆角表面图元。
fn surface_alpha(rect: Rect, radius: f32, fill: Token, alpha: f32, z: u16) -> GpuPrimitiveInstance {
    let mut prim = surface(rect, radius, fill, z);
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha.clamp(0.0, 1.0));
    prim
}

/// 辅助构建带阴影与自定义透明度的描边面板图元。
#[allow(clippy::too_many_arguments)]
fn glass_panel(
    rect: Rect,
    radius: f32,
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    alpha: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        fill,
        border,
        border_width,
        shadow,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha.clamp(0.0, 1.0));
    prim
}

/// 辅助构建带自定义透明度的直线段描边。
#[expect(clippy::too_many_arguments)]
fn stroke_alpha(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    color: Token,
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let before = primitives.len();
    curve_stroke(start, end, thickness, color, z, primitives, payloads);
    for prim in &mut primitives[before..] {
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha.clamp(0.0, 1.0));
    }
}

/// 根据阶段与进度计算源端/目标端叠层充盈度（`0.0..=1.0`）。
fn resolve_deck_fills(phase: TransferStagePhase, progress: Option<f32>) -> (f32, f32) {
    let p = progress.unwrap_or(0.5).clamp(0.0, 1.0);
    match phase {
        TransferStagePhase::Unconfigured => (0.25, 0.0),
        TransferStagePhase::Setup | TransferStagePhase::Probing => (0.95, 0.2),
        TransferStagePhase::Active | TransferStagePhase::Paused | TransferStagePhase::Error => {
            ((1.0 - p * 0.8).max(0.2), p.max(0.15))
        }
        TransferStagePhase::Done => (0.15, 1.0),
    }
}

/// 绘制单侧三层景深玻璃文件夹（恒定图元数）。
#[allow(clippy::too_many_arguments)]
fn emit_folder_deck(
    center: Vec2,
    folder_w: f32,
    folder_h: f32,
    fill_level: f32,
    is_target: bool,
    ready: bool,
    active_glow: f32,
    accent_token: Token,
    show_check: bool,
    icon: &WidgetIcon,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
    icon_commands: &mut Vec<IconDrawCommand>,
) {
    let x = center.x - folder_w * 0.5;
    let y = center.y - folder_h * 0.5;
    let base_alpha = if ready { 1.0 } else { 0.48 };

    // 0. 激活态外围柔和光晕槽位
    let halo_r = folder_w * 0.86;
    primitives.push(surface_alpha(
        Rect::new(
            center.x - halo_r * 0.5,
            center.y - halo_r * 0.5,
            halo_r,
            halo_r,
        ),
        halo_r * 0.5,
        accent_token,
        (active_glow * 0.18).clamp(0.0, 0.25),
        z_base,
    ));

    // 1. 第一层：文件夹背板与顶部页签
    let back_fill = if is_target {
        Token::ACCENT_SOFT
    } else {
        Token::SURFACE_SUNKEN
    };
    primitives.push(glass_panel(
        Rect::new(x, y - 9.0, folder_w * 0.42, 13.0),
        5.0,
        back_fill,
        Token::OUTLINE,
        1.0,
        0.0,
        base_alpha,
        z_base + 1,
    ));
    primitives.push(glass_panel(
        Rect::new(x, y - 3.0, folder_w, folder_h),
        11.0,
        back_fill,
        Token::OUTLINE_STRONG,
        1.0,
        if ready { 8.0 } else { 2.0 },
        base_alpha,
        z_base + 1,
    ));

    // 2. 第二层：文件夹内部 4 层纸页（高度与数量随充盈度动态升降）
    let visible_sheets = (fill_level * TRANSFER_STAGE_SHEET_SLOTS as f32).round() as usize;
    for i in 0..TRANSFER_STAGE_SHEET_SLOTS {
        let active = i < visible_sheets;
        let slot_rev = visible_sheets.saturating_sub(i);
        let offset = (slot_rev as f32) * 3.5;
        let inset = 7.0 + (i as f32) * 1.1;
        let sheet_alpha = if active {
            base_alpha * (0.68 + (i as f32) * 0.08).min(0.96)
        } else {
            0.0
        };
        primitives.push(glass_panel(
            Rect::new(
                x + inset,
                y - offset + 4.0,
                (folder_w - inset * 2.0).max(8.0),
                folder_h * 0.58,
            ),
            5.0,
            Token::SURFACE_RAISED,
            Token::OUTLINE,
            0.8,
            0.0,
            sheet_alpha,
            z_base + 2,
        ));
    }

    // 3. 第三层：磨砂玻璃前袋 + 顶部 1px 镜面高光条
    let pocket_h = folder_h * 0.72;
    let pocket_y = center.y + folder_h * 0.5 - pocket_h;
    let pocket_rect = Rect::new(x - 1.5, pocket_y, folder_w + 3.0, pocket_h);
    let pocket_border = if active_glow > 0.2 {
        accent_token
    } else {
        Token::OUTLINE_STRONG
    };
    primitives.push(glass_panel(
        pocket_rect,
        11.0,
        Token::SURFACE_RAISED,
        pocket_border,
        1.0,
        if ready { 10.0 } else { 3.0 },
        base_alpha * 0.96,
        z_base + 3,
    ));

    // 顶部镜面高光细线
    primitives.push(surface_alpha(
        Rect::new(x + 10.0, pocket_y + 1.0, (folder_w - 20.0).max(6.0), 1.0),
        0.5,
        Token::OUTLINE_STRONG,
        base_alpha * 0.75,
        z_base + 4,
    ));

    // 前袋内置容量进度槽与充盈条
    let bar_w = folder_w * 0.54;
    let bar_x = center.x - bar_w * 0.5;
    let bar_y = pocket_y + pocket_h * 0.62;
    primitives.push(surface_alpha(
        Rect::new(bar_x, bar_y, bar_w, 4.0),
        2.0,
        Token::CONTROL_TRACK,
        base_alpha * 0.8,
        z_base + 4,
    ));
    let bar_fill_w = (bar_w * fill_level).max(if fill_level > 0.02 { 4.0 } else { 0.0 });
    let bar_fill_color = if is_target {
        accent_token
    } else {
        Token::WARNING
    };
    primitives.push(surface_alpha(
        Rect::new(bar_x, bar_y, bar_fill_w, 4.0),
        2.0,
        bar_fill_color,
        if fill_level > 0.02 { base_alpha } else { 0.0 },
        z_base + 5,
    ));

    // 如果外部注入了真实文件夹/应用图标，在前袋左上方小巧呈现（不遮挡容量槽）
    if let WidgetIcon::Source(ref source) = *icon {
        let icon_box = Rect::new(center.x - 10.0, pocket_y + 5.0, 20.0, 20.0);
        icon_commands.push(IconDrawCommand::centered(
            source.clone(),
            icon_box,
            18.0,
            IconRenderOptions::default(),
        ));
    }

    // 目标端完成勾选角标（恒定图元数，非完成态 alpha = 0）
    let check_alpha = if show_check { 1.0 } else { 0.0 };
    let badge_cx = x + folder_w - 3.0;
    let badge_cy = pocket_y + 3.0;
    primitives.push(surface_alpha(
        Rect::new(badge_cx - 8.5, badge_cy - 8.5, 17.0, 17.0),
        8.5,
        Token::SUCCESS,
        check_alpha,
        z_base + 6,
    ));
    stroke_alpha(
        [badge_cx - 3.5, badge_cy + 0.2],
        [badge_cx - 0.8, badge_cy + 2.8],
        1.8,
        Token::ON_ACCENT,
        check_alpha,
        z_base + 7,
        primitives,
        payloads,
    );
    stroke_alpha(
        [badge_cx - 0.8, badge_cy + 2.8],
        [badge_cx + 4.0, badge_cy - 2.6],
        1.8,
        Token::ON_ACCENT,
        check_alpha,
        z_base + 7,
        primitives,
        payloads,
    );
}

/// 绘制微缩玻璃文件卡片（恒定 4 个图元：底座、类型色条、两行骨架线）。
#[allow(clippy::too_many_arguments)]
fn emit_mini_file_card(
    center: Vec2,
    w: f32,
    h: f32,
    alpha: f32,
    accent_token: Token,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
) {
    let x = center.x - w * 0.5;
    let y = center.y - h * 0.5;
    let a = alpha.clamp(0.0, 1.0);

    // 卡片毛玻璃底座
    primitives.push(glass_panel(
        Rect::new(x, y, w, h),
        5.0,
        Token::SURFACE_RAISED,
        accent_token,
        1.0,
        if a > 0.1 { 6.0 } else { 0.0 },
        a,
        z_base,
    ));
    // 顶部文件类型强调色条
    primitives.push(surface_alpha(
        Rect::new(x + 4.0, y + 4.5, (w * 0.44).max(4.0), 2.8),
        1.4,
        accent_token,
        a,
        z_base + 1,
    ));
    // 内容骨架线 1
    primitives.push(surface_alpha(
        Rect::new(x + 4.0, y + 10.0, (w - 8.0).max(4.0), 2.0),
        1.0,
        Token::OUTLINE_STRONG,
        a * 0.75,
        z_base + 1,
    ));
    // 内容骨架线 2
    primitives.push(surface_alpha(
        Rect::new(x + 4.0, y + 14.2, (w * 0.62).max(4.0), 2.0),
        1.0,
        Token::OUTLINE,
        a * 0.65,
        z_base + 1,
    ));
}

/// 绘制中央静态/状态徽标（恒定图元数：圆形背板 + 4 条 `curve_stroke` 矢量笔画覆盖箭头/暂停/勾选/错误）。
fn emit_center_badge(
    center: Vec2,
    phase: TransferStagePhase,
    accent_token: Token,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let visible = !matches!(phase, TransferStagePhase::Active);
    let badge_alpha = if visible { 1.0 } else { 0.0 };
    let r = 16.0;
    let border_token = match phase {
        TransferStagePhase::Unconfigured => Token::OUTLINE,
        _ => accent_token,
    };
    primitives.push(glass_panel(
        Rect::new(center.x - r, center.y - r, r * 2.0, r * 2.0),
        r,
        Token::SURFACE_RAISED,
        border_token,
        1.2,
        if visible { 6.0 } else { 0.0 },
        badge_alpha,
        z_base,
    ));

    let icon_color = if phase == TransferStagePhase::Unconfigured {
        Token::TEXT_SECONDARY
    } else {
        accent_token
    };

    // 通过 4 条恒定笔画 slot 表达不同静态状态图标（未用 slot 置 alpha = 0）
    let (s0, s1, s2, s3) = match phase {
        TransferStagePhase::Done => (
            (
                [center.x - 5.5, center.y + 0.5],
                [center.x - 1.2, center.y + 4.8],
                badge_alpha,
            ),
            (
                [center.x - 1.2, center.y + 4.8],
                [center.x + 6.0, center.y - 4.2],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
        TransferStagePhase::Paused => (
            (
                [center.x - 3.5, center.y - 5.0],
                [center.x - 3.5, center.y + 5.0],
                badge_alpha,
            ),
            (
                [center.x + 3.5, center.y - 5.0],
                [center.x + 3.5, center.y + 5.0],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
        TransferStagePhase::Error => (
            (
                [center.x - 4.5, center.y - 4.5],
                [center.x + 4.5, center.y + 4.5],
                badge_alpha,
            ),
            (
                [center.x + 4.5, center.y - 4.5],
                [center.x - 4.5, center.y + 4.5],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
        _ => (
            (
                [center.x - 5.5, center.y],
                [center.x + 5.0, center.y],
                badge_alpha,
            ),
            (
                [center.x + 1.2, center.y - 4.2],
                [center.x + 5.5, center.y],
                badge_alpha,
            ),
            (
                [center.x + 1.2, center.y + 4.2],
                [center.x + 5.5, center.y],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
    };

    for (a, b, alpha) in [s0, s1, s2, s3] {
        stroke_alpha(
            a,
            b,
            1.8,
            icon_color,
            alpha,
            z_base + 1,
            primitives,
            payloads,
        );
    }
}

/// 发射迁移流转舞台（支持外部自定义文字排版闭包）。
#[must_use]
pub fn emit_transfer_stage_with_shaper<F>(
    _node: u64,
    desc: &TransferStageDesc,
    control: ControlState,
    state: &TransferStageState,
    mut shape_text: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, bool) -> Vec<GlyphQuad>,
{
    let rect = desc.rect;
    let cx = rect.origin.x + rect.size.x * 0.5;
    let cy = rect.origin.y + rect.size.y * 0.43;
    let compact = rect.size.y < 148.0 || rect.size.x < 420.0;

    let span = (rect.size.x * 0.58).clamp(160.0, 420.0);
    let left_x = cx - span * 0.5;
    let right_x = cx + span * 0.5;
    let folder_w = if compact { 68.0 } else { 88.0 };
    let folder_h = if compact { 48.0 } else { 62.0 };

    let ready = !matches!(desc.phase, TransferStagePhase::Unconfigured);
    let is_active = matches!(desc.phase, TransferStagePhase::Active);
    let is_probing = matches!(desc.phase, TransferStagePhase::Probing);

    let accent_token = match desc.phase {
        TransferStagePhase::Done => Token::SUCCESS,
        TransferStagePhase::Paused => Token::WARNING,
        TransferStagePhase::Error => Token::ERROR,
        _ => Token::ACCENT,
    };

    let (src_fill, dst_fill) = resolve_deck_fills(desc.phase, desc.progress);

    let mut primitives = Vec::with_capacity(64);
    let mut payloads = Vec::with_capacity(16);
    let mut icon_commands = Vec::with_capacity(2);
    let z_base = u16::from(CONTROL_LAYER);

    // 1. 外框隐形容器（保持语义矩形清晰与可选焦点环）
    if control.focused && control.focus_visible {
        primitives.push(outlined_exempt(
            rect,
            12.0,
            Token::SURFACE,
            Token::FOCUS_RING,
            2.0,
            0.0,
            z_base,
        ));
    } else {
        primitives.push(surface_alpha(rect, 12.0, Token::SURFACE, 0.0, z_base));
    }

    // 2. 地面柔和光桥与扫描脉冲（恒定 2 个图元）
    let bridge_x = left_x + folder_w * 0.34;
    let bridge_w = (span - folder_w * 0.68).max(24.0);
    let bridge_alpha = if is_active {
        0.55
    } else if is_probing {
        0.45
    } else if ready {
        0.22
    } else {
        0.10
    };
    primitives.push(surface_alpha(
        Rect::new(bridge_x, cy - 2.5, bridge_w, 5.0),
        2.5,
        if ready {
            Token::ACCENT_SOFT
        } else {
            Token::DIVIDER
        },
        bridge_alpha,
        z_base + 1,
    ));

    // 光桥扫描/流光高亮滑块（Probing 或 Active 时移动）
    let pulse_u = ((state.phase_time * 0.7).sin() + 1.0) * 0.5;
    let pulse_w = (bridge_w * 0.28).max(20.0);
    let pulse_x = bridge_x + pulse_u * (bridge_w - pulse_w).max(0.0);
    primitives.push(surface_alpha(
        Rect::new(pulse_x, cy - 2.5, pulse_w, 5.0),
        2.5,
        accent_token,
        if is_active || is_probing { 0.65 } else { 0.0 },
        z_base + 2,
    ));

    // 3. 左右双端三层玻璃文件夹
    emit_folder_deck(
        Vec2::new(left_x, cy),
        folder_w,
        folder_h,
        src_fill,
        false,
        ready,
        if is_probing {
            0.7
        } else if is_active {
            0.32
        } else {
            0.0
        },
        accent_token,
        false,
        &desc.source.icon,
        z_base + 3,
        &mut primitives,
        &mut payloads,
        &mut icon_commands,
    );

    emit_folder_deck(
        Vec2::new(right_x, cy),
        folder_w,
        folder_h,
        dst_fill,
        true,
        ready,
        if is_active {
            0.72
        } else if desc.phase == TransferStagePhase::Done {
            0.82
        } else {
            0.0
        },
        accent_token,
        desc.phase == TransferStagePhase::Done,
        &desc.target.icon,
        z_base + 3,
        &mut primitives,
        &mut payloads,
        &mut icon_commands,
    );

    // 4. 飞渡的微缩玻璃文件卡片（恒定 4 槽位）
    let visible_flyers = if is_active {
        match desc.pace {
            TransferPace::FastLink => 4,
            TransferPace::StandardCopy => 3,
        }
    } else {
        0
    };
    let card_w = if compact { 22.0 } else { 28.0 };
    let card_h = if compact { 25.0 } else { 32.0 };
    let lift_h = if compact { 24.0 } else { 34.0 };
    let arc_extra = if compact { 10.0 } else { 18.0 };
    let base_t = state.phase_time * 0.48;

    for i in 0..TRANSFER_STAGE_FLYER_SLOTS {
        let active = i < visible_flyers;
        let u = (base_t + (i as f32) / (visible_flyers.max(1) as f32)).rem_euclid(1.0);
        let (fx, fy, alpha) = if !active {
            (cx, cy, 0.0)
        } else if u < 0.22 {
            let k = u / 0.22;
            let ease = 1.0 - (1.0 - k).powi(3);
            (left_x + ease * 12.0, cy - 8.0 - ease * lift_h, k)
        } else if u < 0.78 {
            let k = (u - 0.22) / 0.56;
            let ease = if k < 0.5 {
                2.0 * k * k
            } else {
                1.0 - (-2.0 * k + 2.0).powi(2) * 0.5
            };
            (
                (left_x + 12.0) + ease * (span - 24.0),
                cy - 8.0 - lift_h - (k * core::f32::consts::PI).sin() * arc_extra,
                1.0,
            )
        } else {
            let k = (u - 0.78) / 0.22;
            let ease = k * k;
            (
                (right_x - 12.0) + ease * 12.0,
                cy - 8.0 - lift_h + ease * lift_h,
                1.0 - k,
            )
        };

        let flyer_accent = match i % 3 {
            0 => accent_token,
            1 => Token::SUCCESS,
            _ => Token::WARNING,
        };
        emit_mini_file_card(
            Vec2::new(fx, fy),
            card_w,
            card_h,
            alpha,
            flyer_accent,
            z_base + 11,
            &mut primitives,
        );
    }

    // 5. 中央静态状态徽标（非 Active 时展示）
    emit_center_badge(
        Vec2::new(cx, cy),
        desc.phase,
        accent_token,
        z_base + 13,
        &mut primitives,
        &mut payloads,
    );

    // 6. 端点标题与副标题文本排版
    let label_y = cy + folder_h * 0.5 + 8.0;
    let label_w = (span * 0.55).max(110.0);
    let src_title_rect = Rect::new(left_x - label_w * 0.5, label_y, label_w, 18.0);
    let src_sub_rect = Rect::new(left_x - label_w * 0.5, label_y + 17.0, label_w, 15.0);
    let dst_title_rect = Rect::new(right_x - label_w * 0.5, label_y, label_w, 18.0);
    let dst_sub_rect = Rect::new(right_x - label_w * 0.5, label_y + 17.0, label_w, 15.0);

    let title_color = if ready {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    let sub_color = Token::TEXT_SECONDARY;

    let mut all_title_quads = Vec::new();
    let mut all_sub_quads = Vec::new();
    all_title_quads.extend(shape_text(&desc.source.title, src_title_rect, 12.5, true));
    all_sub_quads.extend(shape_text(&desc.source.subtitle, src_sub_rect, 11.0, false));
    all_title_quads.extend(shape_text(&desc.target.title, dst_title_rect, 12.5, true));
    all_sub_quads.extend(shape_text(&desc.target.subtitle, dst_sub_rect, 11.0, false));

    glyphs_with_opacity(
        &all_title_quads,
        title_color,
        1.0,
        z_base + 14,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &all_sub_quads,
        sub_color,
        0.85,
        z_base + 14,
        &mut primitives,
        &mut payloads,
    );

    // 7. 底部状态胶囊（恒定 2 个背景图元：胶囊底 + 前导状态点）
    let has_caption = desc.caption.is_some();
    let pill_alpha = if has_caption { 1.0 } else { 0.0 };
    let pill_w = (rect.size.x * 0.52).clamp(180.0, 360.0);
    let pill_h = 24.0;
    let pill_rect = Rect::new(
        cx - pill_w * 0.5,
        rect.origin.y + rect.size.y - pill_h - 4.0,
        pill_w,
        pill_h,
    );
    primitives.push(glass_panel(
        pill_rect,
        pill_h * 0.5,
        Token::SURFACE_RAISED,
        if is_active {
            accent_token
        } else {
            Token::OUTLINE
        },
        1.0,
        0.0,
        pill_alpha,
        z_base + 14,
    ));
    primitives.push(surface_alpha(
        Rect::new(
            pill_rect.origin.x + 11.0,
            pill_rect.origin.y + 8.5,
            7.0,
            7.0,
        ),
        3.5,
        if ready {
            accent_token
        } else {
            Token::TEXT_DISABLED
        },
        pill_alpha,
        z_base + 15,
    ));
    if let Some(ref caption) = desc.caption {
        let cap_rect = Rect::new(
            pill_rect.origin.x + 22.0,
            pill_rect.origin.y + 2.0,
            (pill_rect.size.x - 30.0).max(20.0),
            pill_h - 4.0,
        );
        let cap_quads = shape_text(caption, cap_rect, 11.5, false);
        glyphs_with_opacity(
            &cap_quads,
            Token::TEXT_PRIMARY,
            1.0,
            z_base + 15,
            &mut primitives,
            &mut payloads,
        );
    }

    // 8. 无障碍语义节点
    let phase_word = match desc.phase {
        TransferStagePhase::Unconfigured => "unconfigured",
        TransferStagePhase::Setup => "ready",
        TransferStagePhase::Probing => "scanning",
        TransferStagePhase::Active => "transferring",
        TransferStagePhase::Paused => "paused",
        TransferStagePhase::Done => "completed",
        TransferStagePhase::Error => "error",
    };
    let a11y_label = if let Some(p) = desc.progress {
        format!(
            "{} to {}: {} ({}%)",
            desc.source.title,
            desc.target.title,
            phase_word,
            (p * 100.0).round() as u32
        )
    } else {
        format!(
            "{} to {}: {}",
            desc.source.title, desc.target.title, phase_word
        )
    };
    let mut a11y = A11yNode::new(Role::ProgressIndicator, a11y_label, rect);
    if let Some(p) = desc.progress {
        a11y.value = format!("{}%", (p * 100.0).round() as u32);
    }
    if desc.phase.is_animated() {
        a11y.live = Some(Live::Polite);
    }

    WidgetOutput {
        primitives,
        payloads,
        a11y: Some(a11y),
        icons: icon_commands,
        ..WidgetOutput::default()
    }
}

/// 发射迁移流转舞台（直接传入空文字回调或预排版版本；声明式推荐使用 `view.add(key, desc)`）。
#[must_use]
pub fn emit_transfer_stage(
    node: u64,
    desc: &TransferStageDesc,
    control: ControlState,
    state: &TransferStageState,
) -> WidgetOutput {
    emit_transfer_stage_with_shaper(node, desc, control, state, |_, _, _, _| Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_desc(phase: TransferStagePhase) -> TransferStageDesc {
        TransferStageDesc::new(
            TransferEndpoint::new("Source", "D:\\Source"),
            TransferEndpoint::new("Target", "Z:\\Target"),
        )
        .with_phase(phase)
        .with_progress(Some(0.5))
    }

    #[test]
    fn setup_phase_is_static_while_active_animates() {
        let setup_desc = sample_desc(TransferStagePhase::Setup);
        let mut state = TransferStageState::new();
        let outcome = setup_desc.tick(&mut state, 0.016, MotionPolicy::normal());
        assert!(!outcome.keep_animating);
        assert!(!outcome.repaint);
        assert_eq!(state.phase_time, 0.0);

        let active_desc = sample_desc(TransferStagePhase::Active);
        let outcome = active_desc.tick(&mut state, 0.016, MotionPolicy::normal());
        assert!(outcome.keep_animating);
        assert!(outcome.repaint);
        assert!(state.phase_time > 0.0);
    }

    #[test]
    fn reduced_motion_disables_continuous_tick() {
        let active_desc = sample_desc(TransferStagePhase::Active);
        let mut state = TransferStageState::new();
        let outcome = active_desc.tick(&mut state, 0.016, MotionPolicy::reduced());
        assert!(!outcome.keep_animating);
        assert!(!outcome.repaint);
        assert_eq!(state.phase_time, 0.0);
    }

    #[test]
    fn fast_link_advances_faster_than_standard_copy() {
        let mut s_std = TransferStageState::new();
        let mut s_fast = TransferStageState::new();
        let d_std = sample_desc(TransferStagePhase::Active).with_pace(TransferPace::StandardCopy);
        let d_fast = sample_desc(TransferStagePhase::Active).with_pace(TransferPace::FastLink);

        let _ = d_std.tick(&mut s_std, 0.1, MotionPolicy::normal());
        let _ = d_fast.tick(&mut s_fast, 0.1, MotionPolicy::normal());
        assert!(s_fast.phase_time > s_std.phase_time);
    }

    #[test]
    fn stable_shape_across_all_phases() {
        let phases = [
            TransferStagePhase::Unconfigured,
            TransferStagePhase::Setup,
            TransferStagePhase::Probing,
            TransferStagePhase::Active,
            TransferStagePhase::Paused,
            TransferStagePhase::Done,
            TransferStagePhase::Error,
        ];
        let mut counts = Vec::new();
        for phase in phases {
            let desc = sample_desc(phase);
            let out = emit_transfer_stage(
                100,
                &desc,
                ControlState::default(),
                &TransferStageState::new(),
            );
            assert!(out.a11y.is_some());
            counts.push(out.primitives.len());
        }
        let first = counts[0];
        assert!(
            counts.iter().all(|&c| c == first),
            "primitive counts differed: {counts:?}"
        );
    }

    #[test]
    fn endpoint_icon_emits_icon_commands() {
        let desc = TransferStageDesc::new(
            TransferEndpoint::new("Source", "D:\\A").with_icon(WidgetIcon::external_texture(7)),
            TransferEndpoint::new("Target", "Z:\\B").with_icon(WidgetIcon::external_texture(8)),
        );
        let out = emit_transfer_stage(
            1,
            &desc,
            ControlState::default(),
            &TransferStageState::new(),
        );
        assert_eq!(out.icons.len(), 2);
    }
}
