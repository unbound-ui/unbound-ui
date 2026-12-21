//! 顶层通用 Fluent 景深叠层迁移流转舞台组件（`TransferStage`）。
//!
//! 采用「Fluent 景深叠层（Isometric Deck Portal）」设计语言，用于软件安装、版本升级、
//! 资产库迁移、备份同步等全生命周期流转场景：
//!
//! - **未配置 / 设置就绪（`Unconfigured` / `Setup`）**：双端默认柔和变淡待命，中央展示
//!   静态 Fluent 方向图标，绝不分散设置表单注意力；
//! - **扫描 / 预演（`Probing`）**：仅源文件夹激活清晰态并在其上方呈现动态巡检放大镜，
//!   目标文件夹保持变淡，中间传输轨道保持静止低存在感（不播放流光与飞渡卡片）；
//! - **正在迁移（`Active`）**：源与目标文件夹双端均激活清晰，内部多格式微缩文件叠层随
//!   `progress` 消长；中间轨道播放流光，微缩玻璃文件卡片从源端抽出沿弧线飞渡至目标端；
//! - **速率通道语义**：支持 [`TransferPace::StandardCopy`] 与 [`TransferPace::FastLink`]（如硬链接零拷贝），
//!   并严格响应 [`MotionPolicy::reduced()`] 降级；
//! - **暂停 / 完成 / 异常（`Paused` / `Done` / `Error`）**：切换对应语义令牌、中心状态徽标与目标端完成勾选。
//!
//! 图元数量与 payload 数量在全部阶段与帧相位下保持严格恒定（`Stable Shape` / ADR-0031），
//! 通过不透明度与几何变换驱动。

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
use crate::primitive::{
    arc_stroke, curve_stroke, glyphs_with_opacity, instance, outlined_exempt, surface,
};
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

/// 非激活端点文件夹的柔和变淡不透明度（类禁用态，激活时恢复 `1.0`）。
const ENDPOINT_DIMMED_ALPHA: f32 = 0.48;

/// 迁移流转舞台生命周期阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransferStagePhase {
    /// 尚未选定完整源/目标路径：双端柔暗静默，中央静态箭头。
    #[default]
    Unconfigured,
    /// 路径与策略已就绪（设置阶段）：双端柔和变淡待命，中央静态强调箭头，零位移动效。
    Setup,
    /// 只读扫描或预演校验中：仅源端激活并在源图标上方展示动态放大镜，中间传输条保持静止。
    Probing,
    /// 正在迁移流转：双端激活清晰，中间传输条播流光，多格式叠层动态消长且微缩文件卡持续飞渡。
    Active,
    /// 已暂停（支持断点续传）：保留当前叠层比例与容量进度，中心显示暂停徽标。
    Paused,
    /// 全部完成：双端清晰，目标叠层满载并显示成功勾选。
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

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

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
#[expect(clippy::too_many_arguments)]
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

/// 根据生命周期阶段决定源端与目标端是否处于激活清晰态（非激活端柔和变淡）。
const fn resolve_endpoint_activity(phase: TransferStagePhase) -> (bool, bool) {
    match phase {
        TransferStagePhase::Probing => (true, false),
        TransferStagePhase::Active | TransferStagePhase::Done => (true, true),
        TransferStagePhase::Unconfigured
        | TransferStagePhase::Setup
        | TransferStagePhase::Paused
        | TransferStagePhase::Error => (false, false),
    }
}

/// 单侧文件夹叠层渲染参数。
struct FolderDeckParams<'a> {
    center: Vec2,
    folder_w: f32,
    folder_h: f32,
    fill_level: f32,
    is_target: bool,
    endpoint_active: bool,
    accent_token: Token,
    show_check: bool,
    icon: &'a WidgetIcon,
    z_base: u16,
}

/// 绘制文件夹内部单张微缩多格式文件卡片（每张固定槽位拥有独立视觉语义与严谨 Z-order）。
///
/// - 槽位 `0`（最底层）：归档/辅助资料卡（顶部色带 + 标签块 + 横条）；
/// - 槽位 `1`（次底层）：图片文件卡（缩略画框 + 太阳圆点 + 山峰折线）；
/// - 槽位 `2`（中前层）：媒体/视频文件卡（视窗色带 + 进度条 + 播放标记）；
/// - 槽位 `3`（最前层）：文档文件卡（标题强调条 + 两行正文骨架线）。
#[expect(clippy::too_many_arguments)]
fn emit_internal_format_card(
    slot: usize,
    card_rect: Rect,
    alpha: f32,
    accent_token: Token,
    z_card: u16,
    z_detail: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let a = alpha.clamp(0.0, 1.0);
    let x = card_rect.origin.x;
    let y = card_rect.origin.y;
    let w = card_rect.size.x;
    let h = card_rect.size.y;

    // 卡片纸面底板
    primitives.push(glass_panel(
        card_rect,
        4.5,
        Token::SURFACE_RAISED,
        Token::OUTLINE,
        0.8,
        0.0,
        a,
        z_card,
    ));

    match slot {
        // 0: 归档/辅助卡片（顶部色带 + 左侧标签块 + 右侧短条）
        0 => {
            primitives.push(surface_alpha(
                Rect::new(x + 3.5, y + 3.5, (w - 7.0).max(4.0), 4.0),
                2.0,
                Token::SECONDARY_SOFT,
                a * 0.95,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 3.5, y + 9.5, (w * 0.28).max(4.0), 4.5),
                1.5,
                Token::OUTLINE_STRONG,
                a * 0.72,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 6.5 + w * 0.28, y + 10.5, (w * 0.42).max(4.0), 2.2),
                1.1,
                Token::OUTLINE,
                a * 0.68,
                z_detail,
            ));
        }
        // 1: 图片文件卡（缩略画框 + 高光圆点 + 山峰折线）
        1 => {
            let thumb_x = x + 3.5;
            let thumb_y = y + 3.5;
            let thumb_w = (w - 7.0).max(8.0);
            let thumb_h = (h * 0.44).clamp(11.0, 17.0);
            primitives.push(surface_alpha(
                Rect::new(thumb_x, thumb_y, thumb_w, thumb_h),
                2.5,
                Token::PRIMARY_SOFT,
                a * 0.95,
                z_detail,
            ));
            // 太阳/亮点圆标
            let sun_d = (thumb_h * 0.28).clamp(3.0, 4.4);
            primitives.push(surface_alpha(
                Rect::new(
                    thumb_x + thumb_w - sun_d - 3.0,
                    thumb_y + 2.4,
                    sun_d,
                    sun_d,
                ),
                sun_d * 0.5,
                Token::WARNING,
                a * 0.92,
                z_detail,
            ));
            // 山峰轮廓（两段折线）
            let base_y = thumb_y + thumb_h - 2.2;
            let peak_x = thumb_x + thumb_w * 0.42;
            let peak_y = thumb_y + thumb_h * 0.34;
            stroke_alpha(
                [thumb_x + 3.0, base_y],
                [peak_x, peak_y],
                1.5,
                accent_token,
                a * 0.9,
                z_detail,
                primitives,
                payloads,
            );
            stroke_alpha(
                [peak_x, peak_y],
                [thumb_x + thumb_w * 0.78, base_y],
                1.5,
                accent_token,
                a * 0.9,
                z_detail,
                primitives,
                payloads,
            );
        }
        // 2: 媒体/视频文件卡（视窗色带 + 底部进度条 + 播放尖角）
        2 => {
            let view_x = x + 3.5;
            let view_y = y + 3.5;
            let view_w = (w - 7.0).max(8.0);
            let view_h = (h * 0.42).clamp(10.5, 16.0);
            primitives.push(surface_alpha(
                Rect::new(view_x, view_y, view_w, view_h),
                2.5,
                Token::WARNING_SOFT,
                a * 0.95,
                z_detail,
            ));
            // 底部播放进度强调条
            primitives.push(surface_alpha(
                Rect::new(view_x + 2.5, view_y + view_h - 3.2, view_w * 0.52, 2.0),
                1.0,
                Token::WARNING,
                a * 0.95,
                z_detail,
            ));
            // 居中播放标记（> 形状）
            let play_cx = view_x + view_w * 0.5;
            let play_cy = view_y + view_h * 0.44;
            let play_r = (view_h * 0.22).clamp(2.2, 3.4);
            stroke_alpha(
                [play_cx - play_r * 0.65, play_cy - play_r],
                [play_cx + play_r * 0.85, play_cy],
                1.6,
                Token::WARNING,
                a * 0.95,
                z_detail,
                primitives,
                payloads,
            );
            stroke_alpha(
                [play_cx - play_r * 0.65, play_cy + play_r],
                [play_cx + play_r * 0.85, play_cy],
                1.6,
                Token::WARNING,
                a * 0.95,
                z_detail,
                primitives,
                payloads,
            );
        }
        // 3: 文档文件卡（标题强调块 + 两行正文横线）
        _ => {
            primitives.push(surface_alpha(
                Rect::new(x + 4.0, y + 4.0, (w * 0.46).max(6.0), 3.0),
                1.5,
                accent_token,
                a * 0.95,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 4.0, y + 9.2, (w - 8.0).max(6.0), 2.0),
                1.0,
                Token::OUTLINE_STRONG,
                a * 0.78,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 4.0, y + 13.2, (w * 0.68).max(5.0), 2.0),
                1.0,
                Token::OUTLINE,
                a * 0.65,
                z_detail,
            ));
        }
    }
}

/// 绘制单侧三层景深玻璃文件夹（恒定 26 个图元、6 个 payload）。
///
/// 严格 Z-order：`z_base` 背板 `<` `z_base + 1..=8` 四张错落多格式文件卡
/// `<` `z_base + 9` 磨砂玻璃前袋 `<` `z_base + 10..=11` 前袋顶部高光与容量条
/// `<` `z_base + 12..=13` 完成勾选角标。
fn emit_folder_deck(
    params: &FolderDeckParams<'_>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
    icon_commands: &mut Vec<IconDrawCommand>,
) {
    let center = params.center;
    let folder_w = params.folder_w;
    let folder_h = params.folder_h;
    let x = center.x - folder_w * 0.5;
    let y = center.y - folder_h * 0.5;
    let base_alpha = if params.endpoint_active {
        1.0
    } else {
        ENDPOINT_DIMMED_ALPHA
    };
    let z = params.z_base;

    // 1. 第一层：简洁文件夹背板（无左上角多余圆角胶囊）
    let back_fill = if params.is_target {
        Token::ACCENT_SOFT
    } else {
        Token::SURFACE_SUNKEN
    };
    primitives.push(glass_panel(
        Rect::new(x, y - 2.0, folder_w, folder_h),
        11.0,
        back_fill,
        Token::OUTLINE_STRONG,
        1.0,
        if params.endpoint_active { 8.0 } else { 2.0 },
        base_alpha,
        z,
    ));

    // 2. 第二层：内部 4 张多格式微缩文件卡（错落叠放，严格背板 < 文件卡 < 前袋）
    let visible_sheets = (params.fill_level * TRANSFER_STAGE_SHEET_SLOTS as f32).round() as usize;
    let first_visible = TRANSFER_STAGE_SHEET_SLOTS.saturating_sub(visible_sheets);
    let slot_layouts: [(f32, f32, f32); TRANSFER_STAGE_SHEET_SLOTS] = [
        (-5.5, 11.5, 0.72), // 槽位 0：归档卡（靠左最高）
        (5.5, 8.5, 0.80),   // 槽位 1：图片卡（靠右次高）
        (-3.5, 5.0, 0.88),  // 槽位 2：媒体卡（偏左中层）
        (2.0, 1.5, 0.96),   // 槽位 3：文档卡（居中微偏右最前）
    ];
    let card_w = (folder_w * 0.66).max(26.0);
    let card_h = (folder_h * 0.58).max(22.0);
    for (i, &(dx, lift, depth_alpha)) in slot_layouts.iter().enumerate() {
        let active = i >= first_visible;
        let sheet_alpha = if active {
            base_alpha * depth_alpha
        } else {
            0.0
        };
        let card_x = center.x - card_w * 0.5 + dx;
        let card_y = y - lift + 3.0;
        let z_card = z + 1 + (i as u16) * 2;
        let z_detail = z_card + 1;
        emit_internal_format_card(
            i,
            Rect::new(card_x, card_y, card_w, card_h),
            sheet_alpha,
            params.accent_token,
            z_card,
            z_detail,
            primitives,
            payloads,
        );
    }

    // 3. 第三层：磨砂玻璃前袋（无高亮边框，统一采用中性轮廓色）
    let pocket_h = folder_h * 0.68;
    let pocket_y = center.y + folder_h * 0.5 - pocket_h;
    let pocket_rect = Rect::new(x - 1.5, pocket_y, folder_w + 3.0, pocket_h);
    primitives.push(glass_panel(
        pocket_rect,
        11.0,
        Token::SURFACE_RAISED,
        Token::OUTLINE_STRONG,
        1.0,
        if params.endpoint_active { 10.0 } else { 3.0 },
        base_alpha * 0.96,
        z + 9,
    ));

    // 4. 第四层：前袋顶部 1px 镜面高光条 + 内置容量进度槽与充盈条
    primitives.push(surface_alpha(
        Rect::new(x + 10.0, pocket_y + 1.0, (folder_w - 20.0).max(6.0), 1.0),
        0.5,
        Token::OUTLINE_STRONG,
        base_alpha * 0.75,
        z + 10,
    ));

    let bar_w = folder_w * 0.54;
    let bar_x = center.x - bar_w * 0.5;
    let bar_y = pocket_y + pocket_h * 0.62;
    primitives.push(surface_alpha(
        Rect::new(bar_x, bar_y, bar_w, 4.0),
        2.0,
        Token::CONTROL_TRACK,
        base_alpha * 0.8,
        z + 10,
    ));
    let bar_fill_w =
        (bar_w * params.fill_level).max(if params.fill_level > 0.02 { 4.0 } else { 0.0 });
    let bar_fill_color = if params.is_target {
        params.accent_token
    } else {
        Token::WARNING
    };
    primitives.push(surface_alpha(
        Rect::new(bar_x, bar_y, bar_fill_w, 4.0),
        2.0,
        bar_fill_color,
        if params.fill_level > 0.02 {
            base_alpha
        } else {
            0.0
        },
        z + 11,
    ));

    // 如果外部注入了真实文件夹/应用图标，在前袋上方居中呈现（不遮挡容量槽）
    if let WidgetIcon::Source(ref source) = *params.icon {
        let icon_box = Rect::new(center.x - 10.0, pocket_y + 4.0, 20.0, 20.0);
        icon_commands.push(IconDrawCommand::centered(
            source.clone(),
            icon_box,
            18.0,
            IconRenderOptions::default(),
        ));
    }

    // 5. 第五层：目标端完成勾选角标（恒定图元数，非完成态 alpha = 0）
    let check_alpha = if params.show_check { 1.0 } else { 0.0 };
    let badge_cx = x + folder_w - 3.0;
    let badge_cy = pocket_y + 3.0;
    primitives.push(surface_alpha(
        Rect::new(badge_cx - 8.5, badge_cy - 8.5, 17.0, 17.0),
        8.5,
        Token::SUCCESS,
        check_alpha,
        z + 12,
    ));
    stroke_alpha(
        [badge_cx - 3.5, badge_cy + 0.2],
        [badge_cx - 0.8, badge_cy + 2.8],
        1.8,
        Token::ON_ACCENT,
        check_alpha,
        z + 13,
        primitives,
        payloads,
    );
    stroke_alpha(
        [badge_cx - 0.8, badge_cy + 2.8],
        [badge_cx + 4.0, badge_cy - 2.6],
        1.8,
        Token::ON_ACCENT,
        check_alpha,
        z + 13,
        primitives,
        payloads,
    );
}

/// 绘制源端扫描态动态放大镜（恒定 3 个图元、2 个 payload，严格置于前袋与高光条之上）。
///
/// 仅在 `Probing` 相位下可见（`alpha = 1.0`），其余相位保持 `alpha = 0.0` 以严守 ADR-0031。
#[expect(clippy::too_many_arguments)]
fn emit_probe_magnifier(
    source_center: Vec2,
    folder_w: f32,
    folder_h: f32,
    phase_time: f32,
    visible: bool,
    accent_token: Token,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let alpha = if visible { 1.0 } else { 0.0 };
    let angle = phase_time * core::f32::consts::TAU * 0.55;
    let orbit_rx = folder_w * 0.16;
    let orbit_ry = folder_h * 0.14;
    let lens_cx = source_center.x + angle.cos() * orbit_rx;
    let lens_cy = (source_center.y - folder_h * 0.06) + angle.sin() * orbit_ry;

    let lens_r = (folder_w * 0.135).clamp(8.5, 13.0);
    let rim_thickness = (lens_r * 0.22).max(2.0);
    let handle_thickness = (lens_r * 0.26).max(2.4);

    // 1. 半透明镜片底色
    primitives.push(surface_alpha(
        Rect::new(
            lens_cx - lens_r,
            lens_cy - lens_r,
            lens_r * 2.0,
            lens_r * 2.0,
        ),
        lens_r,
        Token::SURFACE_RAISED,
        alpha * 0.55,
        z_base,
    ));

    // 2. 单图元解析圆环镜框（`PRIM_ARC`）
    arc_stroke(
        [lens_cx, lens_cy],
        lens_r,
        0.0,
        core::f32::consts::TAU,
        rim_thickness,
        accent_token,
        alpha,
        z_base + 1,
        primitives,
        payloads,
    );

    // 3. 右下 45° 镜柄
    let diag = core::f32::consts::FRAC_1_SQRT_2;
    let start_r = lens_r + rim_thickness * 0.2;
    let end_r = lens_r + lens_r * 0.92;
    stroke_alpha(
        [lens_cx + diag * start_r, lens_cy + diag * start_r],
        [lens_cx + diag * end_r, lens_cy + diag * end_r],
        handle_thickness,
        accent_token,
        alpha,
        z_base + 1,
        primitives,
        payloads,
    );
}

/// 绘制飞渡微缩玻璃文件卡片（恒定 4 个图元：底座、类型色条、两行骨架线）。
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
    let neutral_badge = matches!(
        phase,
        TransferStagePhase::Unconfigured | TransferStagePhase::Probing
    );
    let border_token = if neutral_badge {
        Token::OUTLINE
    } else {
        accent_token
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

    let icon_color = if neutral_badge {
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
    let (src_active, dst_active) = resolve_endpoint_activity(desc.phase);

    let accent_token = match desc.phase {
        TransferStagePhase::Done => Token::SUCCESS,
        TransferStagePhase::Paused => Token::WARNING,
        TransferStagePhase::Error => Token::ERROR,
        _ => Token::ACCENT,
    };

    let (src_fill, dst_fill) = resolve_deck_fills(desc.phase, desc.progress);

    let mut primitives = Vec::with_capacity(96);
    let mut payloads = Vec::with_capacity(24);
    let mut icon_commands = Vec::with_capacity(2);
    let z_base = u16::from(CONTROL_LAYER.as_u8());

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

    // 2. 中间传输轨道与流光滑块（恒定 2 个图元；仅 Active 态播放流光，Probing 保持静止低存在感）
    let bridge_x = left_x + folder_w * 0.34;
    let bridge_w = (span - folder_w * 0.68).max(24.0);
    let bridge_alpha = if is_active {
        0.55
    } else if is_probing {
        0.16
    } else if ready {
        0.22
    } else {
        0.10
    };
    primitives.push(surface_alpha(
        Rect::new(bridge_x, cy - 2.5, bridge_w, 5.0),
        2.5,
        if is_active || desc.phase == TransferStagePhase::Done {
            Token::ACCENT_SOFT
        } else {
            Token::DIVIDER
        },
        bridge_alpha,
        z_base + 1,
    ));

    // 中间传输流光高亮滑块（仅 Active 态可见并移动，Probing 等其余阶段 alpha = 0）
    let pulse_u = ((state.phase_time * 0.7).sin() + 1.0) * 0.5;
    let pulse_w = (bridge_w * 0.28).max(20.0);
    let pulse_x = bridge_x + pulse_u * (bridge_w - pulse_w).max(0.0);
    primitives.push(surface_alpha(
        Rect::new(pulse_x, cy - 2.5, pulse_w, 5.0),
        2.5,
        accent_token,
        if is_active { 0.65 } else { 0.0 },
        z_base + 2,
    ));

    // 3. 左右双端三层玻璃文件夹（恒定图元与 payload）
    let z_deck = z_base + 3;
    emit_folder_deck(
        &FolderDeckParams {
            center: Vec2::new(left_x, cy),
            folder_w,
            folder_h,
            fill_level: src_fill,
            is_target: false,
            endpoint_active: src_active,
            accent_token,
            show_check: false,
            icon: &desc.source.icon,
            z_base: z_deck,
        },
        &mut primitives,
        &mut payloads,
        &mut icon_commands,
    );

    emit_folder_deck(
        &FolderDeckParams {
            center: Vec2::new(right_x, cy),
            folder_w,
            folder_h,
            fill_level: dst_fill,
            is_target: true,
            endpoint_active: dst_active,
            accent_token,
            show_check: desc.phase == TransferStagePhase::Done,
            icon: &desc.target.icon,
            z_base: z_deck,
        },
        &mut primitives,
        &mut payloads,
        &mut icon_commands,
    );

    // 4. 源端扫描态动态放大镜（恒定 3 图元、2 payload，位于源文件夹前袋之上）
    emit_probe_magnifier(
        Vec2::new(left_x, cy),
        folder_w,
        folder_h,
        state.phase_time,
        is_probing,
        accent_token,
        z_deck + 12,
        &mut primitives,
        &mut payloads,
    );

    // 5. 飞渡的微缩玻璃文件卡片（恒定 4 槽位，仅 Active 态可见）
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
            z_base + 18,
            &mut primitives,
        );
    }

    // 6. 中央静态状态徽标（非 Active 时展示）
    emit_center_badge(
        Vec2::new(cx, cy),
        desc.phase,
        accent_token,
        z_base + 21,
        &mut primitives,
        &mut payloads,
    );

    // 7. 端点标题与副标题文本排版（与端点激活/变淡状态协调）
    let label_y = cy + folder_h * 0.5 + 8.0;
    let label_w = (span * 0.55).max(110.0);
    let src_title_rect = Rect::new(left_x - label_w * 0.5, label_y, label_w, 18.0);
    let src_sub_rect = Rect::new(left_x - label_w * 0.5, label_y + 17.0, label_w, 15.0);
    let dst_title_rect = Rect::new(right_x - label_w * 0.5, label_y, label_w, 18.0);
    let dst_sub_rect = Rect::new(right_x - label_w * 0.5, label_y + 17.0, label_w, 15.0);

    let src_title_quads = shape_text(&desc.source.title, src_title_rect, 12.5, true);
    let src_sub_quads = shape_text(&desc.source.subtitle, src_sub_rect, 11.0, false);
    let dst_title_quads = shape_text(&desc.target.title, dst_title_rect, 12.5, true);
    let dst_sub_quads = shape_text(&desc.target.subtitle, dst_sub_rect, 11.0, false);

    glyphs_with_opacity(
        &src_title_quads,
        if src_active {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        if src_active { 1.0 } else { 0.72 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &src_sub_quads,
        Token::TEXT_SECONDARY,
        if src_active { 0.85 } else { 0.62 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &dst_title_quads,
        if dst_active {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        if dst_active { 1.0 } else { 0.72 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &dst_sub_quads,
        Token::TEXT_SECONDARY,
        if dst_active { 0.85 } else { 0.62 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );

    // 8. 底部状态胶囊（恒定 2 个背景图元：胶囊底 + 前导状态点）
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
        z_base + 23,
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
        z_base + 24,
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
            z_base + 24,
            &mut primitives,
            &mut payloads,
        );
    }

    // 9. 无障碍语义节点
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

    /// 单侧文件夹固定发射图元数（背板 1 + 内部四卡 18 + 前袋 1 + 高光/容量 3 + 完成标 3）。
    const FOLDER_DECK_PRIM_COUNT: usize = 26;
    /// 中间传输流光滑块在无文字发射输出中的固定图元索引。
    const IDX_BRIDGE_PULSE: usize = 2;
    /// 源端文件夹背板图元索引。
    const IDX_SRC_DECK_START: usize = 3;
    /// 目标端文件夹背板图元索引。
    const IDX_DST_DECK_START: usize = IDX_SRC_DECK_START + FOLDER_DECK_PRIM_COUNT;
    /// 源端放大镜图元起始索引（镜片底 + 圆环镜框 + 镜柄，共 3 个图元）。
    const IDX_MAGNIFIER_START: usize = IDX_DST_DECK_START + FOLDER_DECK_PRIM_COUNT;
    /// 飞渡微缩文件卡片图元起始索引（4 槽位 × 4 图元 = 16 个图元）。
    const IDX_FLYERS_START: usize = IDX_MAGNIFIER_START + 3;
    /// 单侧文件夹中前袋图元相对偏移（背板 1 + 四张内部多格式卡 18 = 19）。
    const DECK_OFFSET_POCKET: usize = 19;

    fn prim_z(prim: &GpuPrimitiveInstance) -> u16 {
        (prim.z_and_opacity >> 16) as u16
    }

    fn prim_opacity(prim: &GpuPrimitiveInstance) -> f32 {
        f32::from((prim.z_and_opacity & 0xFFFF) as u16) / 65535.0
    }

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
        let mut prim_counts = Vec::new();
        let mut payload_counts = Vec::new();
        for phase in phases {
            let desc = sample_desc(phase);
            let out = emit_transfer_stage(
                100,
                &desc,
                ControlState::default(),
                &TransferStageState { phase_time: 0.35 },
            );
            assert!(out.a11y.is_some());
            prim_counts.push(out.primitives.len());
            payload_counts.push(out.payloads.len());
        }
        let first_prims = prim_counts[0];
        let first_payloads = payload_counts[0];
        assert!(
            prim_counts.iter().all(|&c| c == first_prims),
            "primitive counts differed across phases: {prim_counts:?}"
        );
        assert!(
            payload_counts.iter().all(|&c| c == first_payloads),
            "payload counts differed across phases: {payload_counts:?}"
        );
    }

    #[test]
    fn probing_activates_source_with_magnifier_and_keeps_bridge_static() {
        let desc = sample_desc(TransferStagePhase::Probing);
        let out_t0 = emit_transfer_stage(
            101,
            &desc,
            ControlState::default(),
            &TransferStageState { phase_time: 0.0 },
        );
        let out_t1 = emit_transfer_stage(
            101,
            &desc,
            ControlState::default(),
            &TransferStageState { phase_time: 0.45 },
        );

        // 源端背板清晰不变淡，目标端背板保持柔和变淡
        let src_alpha = prim_opacity(&out_t0.primitives[IDX_SRC_DECK_START]);
        let dst_alpha = prim_opacity(&out_t0.primitives[IDX_DST_DECK_START]);
        assert!(
            (src_alpha - 1.0).abs() < 0.01,
            "source should be active in Probing, got {src_alpha}"
        );
        assert!(
            (dst_alpha - ENDPOINT_DIMMED_ALPHA).abs() < 0.02,
            "target should be dimmed in Probing, got {dst_alpha}"
        );

        // 源端放大镜可见（镜片底 + 圆环镜框 + 镜柄），且随时间移动
        let mag_t0 = &out_t0.primitives[IDX_MAGNIFIER_START..IDX_MAGNIFIER_START + 3];
        let mag_t1 = &out_t1.primitives[IDX_MAGNIFIER_START..IDX_MAGNIFIER_START + 3];
        assert!(prim_opacity(&mag_t0[0]) > 0.4);
        assert!((prim_opacity(&mag_t0[1]) - 1.0).abs() < 0.01);
        assert!((prim_opacity(&mag_t0[2]) - 1.0).abs() < 0.01);
        assert_ne!(
            mag_t0[1].local_pos, mag_t1[1].local_pos,
            "probing magnifier should move smoothly over time"
        );

        // 中间传输流光与全部 4 张飞渡卡片在 Probing 阶段严格不可见（alpha == 0）
        assert_eq!(
            prim_opacity(&out_t0.primitives[IDX_BRIDGE_PULSE]),
            0.0,
            "bridge pulse must be hidden during Probing"
        );
        let flyers = &out_t0.primitives[IDX_FLYERS_START..IDX_FLYERS_START + 16];
        assert!(
            flyers.iter().all(|p| prim_opacity(p) == 0.0),
            "all flying cards must be hidden during Probing"
        );
    }

    #[test]
    fn active_lights_both_endpoints_with_bridge_pulse_and_flyers() {
        let desc = sample_desc(TransferStagePhase::Active);
        let out = emit_transfer_stage(
            102,
            &desc,
            ControlState::default(),
            &TransferStageState { phase_time: 0.4 },
        );

        // 源端与目标端双双处于激活清晰态（不变淡）
        let src_alpha = prim_opacity(&out.primitives[IDX_SRC_DECK_START]);
        let dst_alpha = prim_opacity(&out.primitives[IDX_DST_DECK_START]);
        assert!(
            (src_alpha - 1.0).abs() < 0.01,
            "source should be active in Active phase, got {src_alpha}"
        );
        assert!(
            (dst_alpha - 1.0).abs() < 0.01,
            "target should be active in Active phase, got {dst_alpha}"
        );

        // 放大镜在 Active 阶段隐藏
        let mag = &out.primitives[IDX_MAGNIFIER_START..IDX_MAGNIFIER_START + 3];
        assert!(
            mag.iter().all(|p| prim_opacity(p) == 0.0),
            "magnifier must be hidden during Active phase"
        );

        // 中间流光与飞渡文件卡在 Active 阶段可见
        assert!(
            prim_opacity(&out.primitives[IDX_BRIDGE_PULSE]) > 0.5,
            "bridge pulse must be visible during Active phase"
        );
        let flyers = &out.primitives[IDX_FLYERS_START..IDX_FLYERS_START + 16];
        assert!(
            flyers.iter().any(|p| prim_opacity(p) > 0.2),
            "at least one flying card must be visible during Active phase"
        );
    }

    #[test]
    fn folder_deck_z_order_is_strictly_layered() {
        let desc = sample_desc(TransferStagePhase::Probing);
        let out = emit_transfer_stage(
            103,
            &desc,
            ControlState::default(),
            &TransferStageState::new(),
        );

        let src_deck = &out.primitives[IDX_SRC_DECK_START..IDX_SRC_DECK_START + FOLDER_DECK_PRIM_COUNT];
        let back_z = prim_z(&src_deck[0]);
        let pocket_z = prim_z(&src_deck[DECK_OFFSET_POCKET]);
        let highlight_z = prim_z(&src_deck[DECK_OFFSET_POCKET + 1]);
        let mag_lens_z = prim_z(&out.primitives[IDX_MAGNIFIER_START]);
        let mag_rim_z = prim_z(&out.primitives[IDX_MAGNIFIER_START + 1]);

        // 背板 < 内部全部多格式文件图元 < 磨砂玻璃前袋 < 前袋高光/容量条 < 放大镜
        for prim in &src_deck[1..DECK_OFFSET_POCKET] {
            let z = prim_z(prim);
            assert!(
                z > back_z && z < pocket_z,
                "internal file card z ({z}) must be strictly between back ({back_z}) and pocket ({pocket_z})"
            );
        }
        assert!(pocket_z < highlight_z);
        assert!(highlight_z < mag_lens_z);
        assert!(mag_lens_z < mag_rim_z);
    }

    #[test]
    fn unconfigured_and_setup_dim_inactive_endpoints_while_done_keeps_both_clear() {
        for phase in [TransferStagePhase::Unconfigured, TransferStagePhase::Setup] {
            let desc = sample_desc(phase);
            let out = emit_transfer_stage(
                104,
                &desc,
                ControlState::default(),
                &TransferStageState::new(),
            );
            let src_alpha = prim_opacity(&out.primitives[IDX_SRC_DECK_START]);
            let dst_alpha = prim_opacity(&out.primitives[IDX_DST_DECK_START]);
            assert!((src_alpha - ENDPOINT_DIMMED_ALPHA).abs() < 0.02);
            assert!((dst_alpha - ENDPOINT_DIMMED_ALPHA).abs() < 0.02);
        }

        let done_desc = sample_desc(TransferStagePhase::Done);
        let done_out = emit_transfer_stage(
            105,
            &done_desc,
            ControlState::default(),
            &TransferStageState::new(),
        );
        assert!((prim_opacity(&done_out.primitives[IDX_SRC_DECK_START]) - 1.0).abs() < 0.01);
        assert!((prim_opacity(&done_out.primitives[IDX_DST_DECK_START]) - 1.0).abs() < 0.01);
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
