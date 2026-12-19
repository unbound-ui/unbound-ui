//! 无状态应用更新提示横幅（[`UpdateBannerDesc`] / [`emit_update_banner`]）。
//!
//! 严格遵循纯视图零 I/O 边界：本模块不持有网络、磁盘或定时器状态，也不反向依赖
//! `unbound-updater`。外部更新运行时仅需将当前更新阶段投影为 [`UpdateBannerState`]，
//! 即可跨应用复用一致的 Fluent 2 紧凑四态更新横幅（`Available` / `Downloading` /
//! `ReadyToRestart` / `Failed`）。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::primitive::{curve_stroke, glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 更新横幅默认推荐高度（单位：dp）。
pub const UPDATE_BANNER_DEFAULT_HEIGHT: f32 = 44.0;

/// 主动作按钮子节点 ID 偏移。
const PRIMARY_NODE_SALT: u64 = 0x5550_4442_0000_0001;
/// 次动作按钮子节点 ID 偏移。
const SECONDARY_NODE_SALT: u64 = 0x5550_4442_0000_0002;
/// 关闭按钮子节点 ID 偏移。
const DISMISS_NODE_SALT: u64 = 0x5550_4442_0000_0003;

/// 推导主动作按钮的稳定子节点 ID。
#[must_use]
pub const fn update_banner_primary_node(base: u64) -> u64 {
    base.wrapping_add(PRIMARY_NODE_SALT)
}

/// 推导次动作按钮的稳定子节点 ID。
#[must_use]
pub const fn update_banner_secondary_node(base: u64) -> u64 {
    base.wrapping_add(SECONDARY_NODE_SALT)
}

/// 推导关闭按钮的稳定子节点 ID。
#[must_use]
pub const fn update_banner_dismiss_node(base: u64) -> u64 {
    base.wrapping_add(DISMISS_NODE_SALT)
}

/// 将命中的子节点 ID 映射为 [`UpdateBannerAction`]。
#[must_use]
pub const fn update_banner_action_for_hit(base: u64, hit_node: u64) -> Option<UpdateBannerAction> {
    if hit_node == update_banner_primary_node(base) {
        Some(UpdateBannerAction::Primary)
    } else if hit_node == update_banner_secondary_node(base) {
        Some(UpdateBannerAction::Secondary)
    } else if hit_node == update_banner_dismiss_node(base) {
        Some(UpdateBannerAction::Dismiss)
    } else {
        None
    }
}

/// 更新横幅的四态纯视图状态。
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateBannerState {
    /// 发现可用新版本，引导用户开始更新或稍后处理。
    Available {
        /// 新版本号标签（例如 `"v1.4.0"`）。
        version: String,
        /// 可选简短版本摘要。
        summary: Option<String>,
    },
    /// 正在后台下载更新包，展示紧凑进度条与取消入口。
    Downloading {
        /// 目标版本号标签。
        version: String,
        /// 归一化下载进度（`0.0..=1.0`；`None` 表示不确定进度）。
        progress: Option<f32>,
        /// 可选速率或字节数详情（例如 `"12.4 / 24.0 MB"`）。
        detail: Option<String>,
    },
    /// 更新包已校验就绪，引导用户立即重启应用完成安装。
    ReadyToRestart {
        /// 已就绪版本号标签。
        version: String,
    },
    /// 更新检查或下载失败，展示错误摘要并提供重试入口。
    Failed {
        /// 面向用户的错误摘要。
        reason: String,
    },
}

/// 更新横幅的用户点击动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UpdateBannerAction {
    /// 主动作（`Available` 开始更新、`Downloading` 取消、`ReadyToRestart` 立即重启、`Failed` 重试）。
    Primary,
    /// 次动作（例如稍后提醒）。
    Secondary,
    /// 关闭或忽略当前横幅。
    Dismiss,
}

/// 更新横幅的可本地化文案表（默认英文，宿主可按语言覆写）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateBannerLabels {
    /// `Available` 态标题前缀。
    pub available_prefix: String,
    /// `Downloading` 态标题前缀。
    pub downloading_prefix: String,
    /// `ReadyToRestart` 态标题前缀。
    pub ready_prefix: String,
    /// `Failed` 态标题前缀。
    pub failed_prefix: String,
    /// `Available` 态主按钮文案。
    pub action_update: String,
    /// `Downloading` 态主按钮文案。
    pub action_cancel: String,
    /// `ReadyToRestart` 态主按钮文案。
    pub action_restart: String,
    /// `Failed` 态主按钮文案。
    pub action_retry: String,
    /// 次动作按钮文案。
    pub action_later: String,
    /// 关闭按钮无障碍标签。
    pub action_dismiss: String,
}

impl Default for UpdateBannerLabels {
    fn default() -> Self {
        Self {
            available_prefix: "Update available".to_owned(),
            downloading_prefix: "Downloading update".to_owned(),
            ready_prefix: "Update ready to install".to_owned(),
            failed_prefix: "Update failed".to_owned(),
            action_update: "Update".to_owned(),
            action_cancel: "Cancel".to_owned(),
            action_restart: "Restart now".to_owned(),
            action_retry: "Retry".to_owned(),
            action_later: "Later".to_owned(),
            action_dismiss: "Dismiss".to_owned(),
        }
    }
}

/// 更新横幅各交互子部件的视觉状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpdateBannerPartStates {
    /// 横幅整体状态（禁用与焦点环）。
    pub container: ControlState,
    /// 主动作按钮状态。
    pub primary: ControlState,
    /// 次动作按钮状态。
    pub secondary: ControlState,
    /// 关闭按钮状态。
    pub dismiss: ControlState,
}

/// 更新横幅几何布局切分结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UpdateBannerLayout {
    /// 左侧 16×16 圆形状态徽章区域。
    pub badge_rect: Rect,
    /// 中间主文案区域。
    pub text_rect: Rect,
    /// 下载态进度条底轨区域（非下载态为 `None`）。
    pub progress_track_rect: Option<Rect>,
    /// 下载态进度条填充区域（非下载态为 `None`）。
    pub progress_fill_rect: Option<Rect>,
    /// 右侧主动作按钮区域。
    pub primary_button_rect: Rect,
    /// 可选次动作按钮区域。
    pub secondary_button_rect: Option<Rect>,
    /// 可选关闭按钮区域。
    pub dismiss_button_rect: Option<Rect>,
}

/// 无状态更新横幅描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateBannerDesc {
    /// 横幅外框矩形。
    pub rect: Rect,
    /// 当前四态更新视图状态。
    pub state: UpdateBannerState,
    /// 本地化文案表。
    pub labels: UpdateBannerLabels,
    /// 是否显示右侧关闭按钮（默认 `true`）。
    pub dismissible: bool,
    /// 是否在适用状态（`Available` / `ReadyToRestart`）显示次动作按钮（默认 `true`）。
    pub show_secondary: bool,
    /// 基础绘制层级 z-index。
    pub z: u16,
}

impl UpdateBannerDesc {
    /// 构造默认配置的更新横幅描述符。
    #[must_use]
    pub fn new(rect: Rect, state: UpdateBannerState) -> Self {
        Self {
            rect,
            state,
            labels: UpdateBannerLabels::default(),
            dismissible: true,
            show_secondary: true,
            z: 700,
        }
    }

    /// 替换本地化文案表。
    #[must_use]
    pub fn with_labels(mut self, labels: UpdateBannerLabels) -> Self {
        self.labels = labels;
        self
    }

    /// 按指定 [`crate::Locale`] 注入内置本地化文案表。
    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_labels(UpdateBannerLabels::for_locale(locale))
    }

    /// 判断当前更新横幅是否已显式覆盖默认文案表。
    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.labels != UpdateBannerLabels::default()
    }

    /// 设置是否显示关闭按钮。
    #[must_use]
    pub fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// 设置是否显示次动作按钮。
    #[must_use]
    pub fn with_secondary(mut self, show_secondary: bool) -> Self {
        self.show_secondary = show_secondary;
        self
    }

    /// 设置基础绘制层级 z-index。
    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 返回当前状态对应的语义严重级别。
    #[must_use]
    pub const fn severity(&self) -> Severity {
        match self.state {
            UpdateBannerState::Available { .. } | UpdateBannerState::Downloading { .. } => {
                Severity::Info
            }
            UpdateBannerState::ReadyToRestart { .. } => Severity::Success,
            UpdateBannerState::Failed { .. } => Severity::Error,
        }
    }

    /// 生成面向用户的紧凑标题文本。
    #[must_use]
    pub fn headline_text(&self) -> String {
        match &self.state {
            UpdateBannerState::Available { version, summary } => match summary {
                Some(s) if !s.trim().is_empty() => {
                    format!("{} {version} — {s}", self.labels.available_prefix)
                }
                _ => format!("{} {version}", self.labels.available_prefix),
            },
            UpdateBannerState::Downloading {
                version,
                progress,
                detail,
            } => {
                let pct = progress.map(|p| format!(" {:.0}%", p.clamp(0.0, 1.0) * 100.0));
                let pct_str = pct.as_deref().unwrap_or("");
                match detail {
                    Some(d) if !d.trim().is_empty() => {
                        format!(
                            "{} {version}{pct_str} ({d})",
                            self.labels.downloading_prefix
                        )
                    }
                    _ => format!("{} {version}{pct_str}", self.labels.downloading_prefix),
                }
            }
            UpdateBannerState::ReadyToRestart { version } => {
                format!("{} ({version})", self.labels.ready_prefix)
            }
            UpdateBannerState::Failed { reason } => {
                if reason.trim().is_empty() {
                    self.labels.failed_prefix.clone()
                } else {
                    format!("{}: {reason}", self.labels.failed_prefix)
                }
            }
        }
    }

    /// 返回当前状态对应的主动作按钮文案。
    #[must_use]
    pub fn primary_label(&self) -> &str {
        match self.state {
            UpdateBannerState::Available { .. } => &self.labels.action_update,
            UpdateBannerState::Downloading { .. } => &self.labels.action_cancel,
            UpdateBannerState::ReadyToRestart { .. } => &self.labels.action_restart,
            UpdateBannerState::Failed { .. } => &self.labels.action_retry,
        }
    }

    /// 返回当前状态对应的可选次动作按钮文案。
    #[must_use]
    pub fn secondary_label(&self) -> Option<&str> {
        if !self.show_secondary {
            return None;
        }
        match self.state {
            UpdateBannerState::Available { .. } | UpdateBannerState::ReadyToRestart { .. } => {
                Some(&self.labels.action_later)
            }
            UpdateBannerState::Downloading { .. } | UpdateBannerState::Failed { .. } => None,
        }
    }

    /// 计算横幅内部各子区域几何布局。
    #[must_use]
    pub fn layout(&self) -> UpdateBannerLayout {
        let r = self.rect;
        let badge_size = 16.0;
        let badge_rect = Rect::new(
            r.origin.x + 14.0,
            r.origin.y + (r.height() - badge_size) * 0.5,
            badge_size,
            badge_size,
        );

        let mut right_cursor = r.max().x - 10.0;

        let dismiss_button_rect = if self.dismissible {
            let close_size = 24.0_f32.min(r.height().max(16.0));
            let rect = Rect::new(
                right_cursor - close_size,
                r.origin.y + (r.height() - close_size) * 0.5,
                close_size,
                close_size,
            );
            right_cursor = rect.origin.x - 8.0;
            Some(rect)
        } else {
            None
        };

        let btn_h = 26.0_f32.min((r.height() - 10.0).max(18.0));
        let btn_y = r.origin.y + (r.height() - btn_h) * 0.5;
        let primary_w = ((self.primary_label().chars().count() as f32) * 7.2 + 24.0)
            .clamp(68.0, (r.width() * 0.30).max(68.0));
        let primary_button_rect = Rect::new(right_cursor - primary_w, btn_y, primary_w, btn_h);
        right_cursor = primary_button_rect.origin.x - 8.0;

        let secondary_button_rect = self.secondary_label().map(|label| {
            let sec_w = ((label.chars().count() as f32) * 7.2 + 20.0)
                .clamp(56.0, (r.width() * 0.22).max(56.0));
            let rect = Rect::new(right_cursor - sec_w, btn_y, sec_w, btn_h);
            right_cursor = rect.origin.x - 8.0;
            rect
        });

        let text_left = badge_rect.max().x + 10.0;
        let text_w = (right_cursor - text_left).max(24.0);

        let (text_rect, progress_track_rect, progress_fill_rect) = match self.state {
            UpdateBannerState::Downloading { progress, .. } => {
                let track_h = 3.0;
                let text_r = Rect::new(
                    text_left,
                    r.origin.y + 4.0,
                    text_w,
                    (r.height() - 14.0).max(14.0),
                );
                let track_r = Rect::new(text_left, r.max().y - 7.0, text_w, track_h);
                let ratio = progress.unwrap_or(0.35).clamp(0.0, 1.0);
                let fill_r = Rect::new(
                    track_r.origin.x,
                    track_r.origin.y,
                    track_r.size.x * ratio,
                    track_h,
                );
                (text_r, Some(track_r), Some(fill_r))
            }
            _ => (
                Rect::new(text_left, r.origin.y, text_w, r.height()),
                None,
                None,
            ),
        };

        UpdateBannerLayout {
            badge_rect,
            text_rect,
            progress_track_rect,
            progress_fill_rect,
            primary_button_rect,
            secondary_button_rect,
            dismiss_button_rect,
        }
    }
}

/// 发射无状态更新横幅图元、多部件命中区域与无障碍节点。
#[must_use]
pub fn emit_update_banner(
    node: u64,
    desc: &UpdateBannerDesc,
    states: UpdateBannerPartStates,
    text_glyphs: &[GlyphQuad],
    primary_glyphs: &[GlyphQuad],
    secondary_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let localized;
    let desc = if !desc.has_custom_labels() && crate::global_locale() != crate::Locale::EnUs {
        localized = desc.clone().with_locale(crate::global_locale());
        &localized
    } else {
        desc
    };
    let layout = desc.layout();
    let mut primitives =
        Vec::with_capacity(16 + text_glyphs.len() + primary_glyphs.len() + secondary_glyphs.len());
    let mut payloads =
        Vec::with_capacity(8 + text_glyphs.len() + primary_glyphs.len() + secondary_glyphs.len());

    let (fill, accent) = match desc.severity() {
        Severity::Info => (Token::INFO_SOFT, Token::INFO),
        Severity::Success => (Token::SUCCESS_SOFT, Token::SUCCESS),
        Severity::Warning => (Token::WARNING_SOFT, Token::WARNING),
        Severity::Error => (Token::ERROR_SOFT, Token::ERROR),
    };

    // 1. 横幅主容器：对齐 WinUI InfoBar 的 4px 圆角与柔和语义底色。
    primitives.push(outlined(
        desc.rect,
        4.0,
        fill,
        Token::CARD_BORDER,
        1.0,
        0.0,
        desc.z,
    ));

    // 2. 左侧 16×16 语义圆形徽章与状态符号。
    primitives.push(surface(
        layout.badge_rect,
        layout.badge_rect.size.x * 0.5,
        accent,
        desc.z + 1,
    ));
    let bx = layout.badge_rect.center().x;
    let by = layout.badge_rect.center().y;
    match desc.state {
        UpdateBannerState::Available { .. } | UpdateBannerState::Downloading { .. } => {
            // 向下箭头符号，清晰表达“有更新/下载中”。
            curve_stroke(
                [bx, by - 3.6],
                [bx, by + 3.2],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx - 2.8, by + 0.6],
                [bx, by + 3.4],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx + 2.8, by + 0.6],
                [bx, by + 3.4],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        UpdateBannerState::ReadyToRestart { .. } => {
            // 勾选符号，表达更新包已验证就绪。
            curve_stroke(
                [bx - 3.5, by + 0.2],
                [bx - 1.0, by + 2.8],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx - 1.0, by + 2.8],
                [bx + 3.8, by - 2.6],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        UpdateBannerState::Failed { .. } => {
            // 叉号符号，表达更新失败。
            curve_stroke(
                [bx - 3.0, by - 3.0],
                [bx + 3.0, by + 3.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx + 3.0, by - 3.0],
                [bx - 3.0, by + 3.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 3. 下载态紧凑进度条（仅 Downloading 态绘制）。
    if let Some(track) = layout.progress_track_rect {
        primitives.push(surface(track, 1.5, Token::SURFACE_SUNKEN, desc.z + 1));
    }
    if let Some(fill_rect) = layout.progress_fill_rect
        && fill_rect.size.x > 0.0
    {
        primitives.push(surface(fill_rect, 1.5, Token::ACCENT, desc.z + 2));
    }

    let mut sub_hits = smallvec::SmallVec::new();
    let mut sub_a11y = smallvec::SmallVec::new();

    // 4. 次动作按钮（Subtle 风格）。
    if let (Some(sec_rect), Some(sec_label)) =
        (layout.secondary_button_rect, desc.secondary_label())
    {
        let sec_disabled = states.container.disabled || states.secondary.disabled;
        let sec_fill = if sec_disabled {
            Token::NONE
        } else if states.secondary.phase == PointerPhase::Pressed {
            Token::PRESSED
        } else if states.secondary.phase == PointerPhase::Hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        let sec_ink = if sec_disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        primitives.push(outlined(
            sec_rect,
            4.0,
            sec_fill,
            Token::CARD_BORDER,
            1.0,
            0.0,
            desc.z + 1,
        ));
        if !secondary_glyphs.is_empty() {
            glyphs(
                secondary_glyphs,
                sec_ink,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        let sec_node = update_banner_secondary_node(node);
        if !sec_disabled {
            sub_hits.push(
                HitRegion::new(sec_node, CONTROL_LAYER, u32::from(desc.z + 2), sec_rect)
                    .with_cursor(CursorKind::Pointer),
            );
        }
        sub_a11y.push((
            sec_node,
            A11yNode::new(Role::Button, sec_label.to_owned(), sec_rect)
                .clickable()
                .disabled(sec_disabled),
        ));
    }

    // 5. 主动作按钮（强调色或柔和按钮）。
    let pri_disabled = states.container.disabled || states.primary.disabled;
    let is_cancel = matches!(desc.state, UpdateBannerState::Downloading { .. });
    let (pri_fill, pri_ink, pri_border) = if pri_disabled {
        (
            Token::SURFACE_SUNKEN,
            Token::TEXT_DISABLED,
            Token::CARD_BORDER,
        )
    } else if is_cancel {
        let bg = match states.primary.phase {
            PointerPhase::Pressed => Token::PRESSED,
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Idle => Token::CARD_BG,
        };
        (bg, Token::TEXT_PRIMARY, Token::CARD_BORDER)
    } else {
        let bg = match states.primary.phase {
            PointerPhase::Pressed => Token::PRIMARY_PRESSED,
            PointerPhase::Hovered => Token::PRIMARY_HOVER,
            PointerPhase::Idle => Token::PRIMARY,
        };
        (bg, Token::ON_PRIMARY, Token::NONE)
    };
    primitives.push(outlined(
        layout.primary_button_rect,
        4.0,
        pri_fill,
        pri_border,
        if pri_border == Token::NONE { 0.0 } else { 1.0 },
        0.0,
        desc.z + 1,
    ));
    if !primary_glyphs.is_empty() {
        glyphs(
            primary_glyphs,
            pri_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    let pri_node = update_banner_primary_node(node);
    if !pri_disabled {
        sub_hits.push(
            HitRegion::new(
                pri_node,
                CONTROL_LAYER,
                u32::from(desc.z + 2),
                layout.primary_button_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
    }
    sub_a11y.push((
        pri_node,
        A11yNode::new(
            Role::Button,
            desc.primary_label().to_owned(),
            layout.primary_button_rect,
        )
        .clickable()
        .disabled(pri_disabled),
    ));

    // 6. 右侧关闭按钮（Subtle 风格）。
    if let Some(close_r) = layout.dismiss_button_rect {
        let close_disabled = states.container.disabled || states.dismiss.disabled;
        let close_fill = if close_disabled {
            Token::NONE
        } else if states.dismiss.phase == PointerPhase::Pressed {
            Token::PRESSED
        } else if states.dismiss.phase == PointerPhase::Hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        let close_ink = if close_disabled {
            Token::TEXT_DISABLED
        } else if matches!(
            states.dismiss.phase,
            PointerPhase::Hovered | PointerPhase::Pressed
        ) {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        primitives.push(surface(close_r, 4.0, close_fill, desc.z + 1));
        let cx = close_r.center().x;
        let cy = close_r.center().y;
        curve_stroke(
            [cx - 3.5, cy - 3.5],
            [cx + 3.5, cy + 3.5],
            1.25,
            close_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            [cx + 3.5, cy - 3.5],
            [cx - 3.5, cy + 3.5],
            1.25,
            close_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
        let dismiss_node = update_banner_dismiss_node(node);
        if !close_disabled {
            sub_hits.push(
                HitRegion::new(dismiss_node, CONTROL_LAYER, u32::from(desc.z + 2), close_r)
                    .with_cursor(CursorKind::Pointer),
            );
        }
        sub_a11y.push((
            dismiss_node,
            A11yNode::new(Role::Button, desc.labels.action_dismiss.clone(), close_r)
                .clickable()
                .disabled(close_disabled),
        ));
    }

    // 7. 焦点环与主文案字形（硬件裁剪在文本安全区内，避开左侧徽章与右侧按钮/关闭按钮）。
    let focus_visual =
        (states.container.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));
    let clip_left = (layout.text_rect.origin.x - 1.0)
        .max(layout.badge_rect.max().x + 2.0)
        .max(desc.rect.origin.x + 1.0)
        .min(desc.rect.max().x);
    let mut clip_right = (layout.text_rect.max().x + 1.0)
        .min(layout.primary_button_rect.origin.x - 2.0)
        .min(desc.rect.max().x - 2.0);
    if let Some(sec_r) = layout.secondary_button_rect {
        clip_right = clip_right.min(sec_r.origin.x - 2.0);
    }
    if let Some(close_r) = layout.dismiss_button_rect {
        clip_right = clip_right.min(close_r.origin.x - 2.0);
    }
    let clip_right = clip_right.max(clip_left);
    let clip_top = (desc.rect.origin.y + 2.0).min(desc.rect.max().y);
    let clip_bottom = (desc.rect.max().y - 2.0).max(clip_top);
    let text_clip_idx = 0_u32;
    let clips = vec![GpuClipNode::from_aabb([
        clip_left,
        clip_top,
        clip_right,
        clip_bottom,
    ])];
    if !text_glyphs.is_empty() {
        let ink = if states.container.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        let glyph_start = primitives.len();
        glyphs(text_glyphs, ink, desc.z + 3, &mut primitives, &mut payloads);
        if let Some(slice) = primitives.get_mut(glyph_start..) {
            for prim in slice {
                prim.clip_idx = text_clip_idx.min(CLIP_NONE - 1);
            }
        }
    }

    let hit = (!states.container.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Default)
    });
    let live = match desc.state {
        UpdateBannerState::Failed { .. } => Live::Assertive,
        _ => Live::Polite,
    };
    let a11y = A11yNode::new(Role::Alert, desc.headline_text(), desc.rect)
        .with_live(live)
        .disabled(states.container.disabled);

    WidgetOutput {
        primitives,
        payloads,
        clips,
        hit,
        sub_hits,
        a11y: Some(a11y),
        sub_a11y,
        focusable: !states.container.disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 借助调用方提供的字形塑形闭包直接发射完整更新横幅。
#[must_use]
pub fn emit_update_banner_with_shaper<F>(
    node: u64,
    desc: &UpdateBannerDesc,
    states: UpdateBannerPartStates,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32) -> Vec<GlyphQuad>,
{
    let layout = desc.layout();
    let headline = desc.headline_text();
    let text_glyphs = shape(&headline, layout.text_rect, 12.5);
    let primary_glyphs = shape(desc.primary_label(), layout.primary_button_rect, 12.0);
    let secondary_glyphs = match (layout.secondary_button_rect, desc.secondary_label()) {
        (Some(rect), Some(label)) => shape(label, rect, 12.0),
        _ => Vec::new(),
    };
    emit_update_banner(
        node,
        desc,
        states,
        &text_glyphs,
        &primary_glyphs,
        &secondary_glyphs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::PrimType;

    #[test]
    fn update_banner_binds_hardware_clip_for_text_glyphs() {
        let desc = UpdateBannerDesc::new(
            Rect::new(0.0, 10.0, 480.0, UPDATE_BANNER_DEFAULT_HEIGHT),
            UpdateBannerState::Available {
                version: "2.1.0".to_owned(),
                summary: None,
            },
        );
        let layout = desc.layout();
        let text_glyph = GlyphQuad {
            rect: Rect::new(
                layout.text_rect.origin.x,
                layout.text_rect.origin.y + 4.0,
                12.0,
                12.0,
            ),
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let out = emit_update_banner(
            12,
            &desc,
            UpdateBannerPartStates::default(),
            &[text_glyph],
            &[],
            &[],
        );
        assert!(!out.clips.is_empty());
        let [l, t, r, b] = out.clips[0].aabb_clip;
        assert!(l >= desc.rect.origin.x);
        assert!(t >= desc.rect.origin.y);
        assert!(r <= desc.rect.max().x);
        assert!(b <= desc.rect.max().y);
        assert!(r <= layout.primary_button_rect.origin.x);
        if let Some(sec_r) = layout.secondary_button_rect {
            assert!(r <= sec_r.origin.x);
        }
        if let Some(close_r) = layout.dismiss_button_rect {
            assert!(r <= close_r.origin.x);
        }
        let glyph_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert_eq!(glyph_prims.len(), 1);
        assert_ne!(glyph_prims[0].clip_idx, CLIP_NONE);
        assert!((glyph_prims[0].clip_idx as usize) < out.clips.len());
    }
}
