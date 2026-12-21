//! 统一无焦点拖拽反馈胶囊（`DragFeedbackHud`）的纯渲染描述、图元发射与多屏避让定位。
//!
//! 本模块覆盖全部四类拖拽交互维度：
//! - 进程内文件/数据拖拽（含 [`HoldGate`](unbound_workspace::HoldGate) 武装进度与禁止原因）；
//! - 进程内向外拖往外部程序（目标进程名 + 禁止态）；
//! - 外部拖入（非管理员精确计数 / 管理员 `WM_DROPFILES` 通用导入提示）；
//! - 工作区标签页拖拽（意图 + 层级面包屑 + `+ Copy` 角标）。
//!
//! 严格非交互穿透（`hit = None`、`a11y = None`、`focusable = false`），绝不抢占焦点。

use unbound_gpu::data::{TRANSFORM_ANIMATED_BIT, TRANSFORM_INDEX_MASK};
use unbound_gpu::{
    CLIP_NONE, ExternalTextureFilter, GpuClipNode, GpuPayload, GpuPrimitiveInstance,
    ImageChannelMask, PrimType, SubElement,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::utf8::truncate_utf8_bytes;
use unbound_theme::Token;
use unbound_workspace::{DragGuardVisualState, DropEffect};

use crate::icon_renderer::IconDrawCommand;
use crate::overlay::ACRYLIC_OVERLAY_RADIUS;
use crate::primitive::{glyphs, instance, outlined, surface};
use crate::snapshot::DragSnapshotComposite;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use std::sync::Arc;

use crate::{AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetOutput};

/// 反馈胶囊相对光标热点的默认避让偏移（逻辑/物理同坐标系）。
pub const DRAG_HUD_CURSOR_OFFSET: Vec2 = Vec2::new(16.0, 18.0);

/// 反馈胶囊最小宽度。
pub const DRAG_HUD_MIN_WIDTH: f32 = 136.0;

/// 反馈胶囊最大宽度。
pub const DRAG_HUD_MAX_WIDTH: f32 = 440.0;

/// 单行反馈胶囊高度（含主行 CJK 安全行高与上下内边距）。
pub const DRAG_HUD_SINGLE_LINE_HEIGHT: f32 = 32.0;

/// 双行（含次级说明、面包屑、常驻按键提示或进度条）反馈胶囊高度（含 CJK 行高余量）。
pub const DRAG_HUD_TWO_LINE_HEIGHT: f32 = 56.0;

/// 三行（主文案 + 次级说明/面包屑 + 底部常驻按键提示行）反馈胶囊高度（含 CJK 行高余量）。
pub const DRAG_HUD_THREE_LINE_HEIGHT: f32 = 76.0;

/// 主文案字号（逻辑像素）。
const DRAG_HUD_PRIMARY_FONT_SIZE: f32 = 12.0;

/// 次级说明/面包屑字号（逻辑像素）。
const DRAG_HUD_SECONDARY_FONT_SIZE: f32 = 10.5;

/// 底部按键提示字号（逻辑像素）。
const DRAG_HUD_HINTS_FONT_SIZE: f32 = 10.0;

/// 反馈胶囊标准上下内边距（逻辑像素）。
const DRAG_HUD_PAD_Y: f32 = 6.0;

/// 反馈胶囊紧凑模式最小上下内边距（逻辑像素）。
const DRAG_HUD_MIN_PAD_Y: f32 = 3.0;

/// 相邻文本行之间的最小垂直间距（逻辑像素）。
const DRAG_HUD_ROW_GAP: f32 = 2.0;

/// 底部按键提示分隔线带总高度（含 1px 分隔线与上下留白，逻辑像素）。
const DRAG_HUD_HINTS_SEP_GAP: f32 = 5.0;

/// CJK 文本安全行高倍率（覆盖 CJK 字体 ascent + descent 余量）。
const DRAG_HUD_CJK_LINE_RATIO: f32 = 1.5;

/// CJK 文本额外垂直安全余量（吸收 `AlignY::Middle` 视觉偏置）。
const DRAG_HUD_CJK_LINE_EXTRA: f32 = 2.0;

/// 反馈胶囊圆角半径。
pub const DRAG_HUD_CORNER_RADIUS: f32 = ACRYLIC_OVERLAY_RADIUS;

/// 反馈胶囊边框宽度。
pub const DRAG_HUD_BORDER_WIDTH: f32 = 1.0;

/// 反馈胶囊水平内边距。
const DRAG_HUD_PAD_X: f32 = 12.0;

/// 左侧语义强调色条宽度。
const DRAG_HUD_ACCENT_BAR_WIDTH: f32 = 3.0;

/// 胶囊前置语义图标尺寸（逻辑像素）。
const DRAG_HUD_ICON_SIZE: f32 = 14.0;

/// 胶囊前置语义图标与主文案间距（逻辑像素）。
const DRAG_HUD_ICON_GAP: f32 = 6.0;

/// 底部 `HoldGate` 进度条高度。
const DRAG_HUD_PROGRESS_HEIGHT: f32 = 3.0;

/// 外部拖入提示模式：覆盖本地文件（0-ms 首帧与异步探测态）、虚拟文件、文本、URL、图片与提权降级提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalDropHint {
    /// 非管理员 OLE 拖拽：兼容精确计数与可选主文件名。
    ExactCount {
        /// 拖入条目总数。
        item_count: usize,
        /// 可选首个文件名（单文件时用于直观提示）。
        primary_name: Option<String>,
    },
    /// 本地文件列表（`CF_HDROP`）：0-ms 首帧零磁盘 I/O 展示首项文件名 + 余项计数，
    /// 后台限时异步 `symlink_metadata` 探测完成后无缝升级为文件夹/文件/混合列表语义。
    LocalFiles {
        /// 拖入路径总数。
        item_count: usize,
        /// 首项文件名（仅基于路径字符串提取，零磁盘 I/O）。
        primary_name: Option<String>,
        /// 已探测为目录的条目数。
        directory_count: usize,
        /// 已探测为普通文件的条目数。
        file_count: usize,
        /// 超时、超上限或无法判定的未知条目数。
        unknown_count: usize,
        /// 是否仍在后台异步探测中（为 `true` 时不猜测文件/文件夹类型）。
        probing: bool,
    },
    /// 虚拟文件流列表（`CFSTR_FILEDESCRIPTORW`）：直接消费零 I/O `is_directory` 位展示精确语义。
    VirtualFiles {
        /// 虚拟文件条目总数。
        item_count: usize,
        /// 可选首个虚拟条目名称。
        primary_name: Option<String>,
        /// 目录条目数。
        directory_count: usize,
        /// 文件条目数。
        file_count: usize,
    },
    /// 外部纯文本拖拽（首行经 `truncate_utf8_bytes` 安全截断预览）。
    Text {
        /// 原始或预截断文本内容。
        preview: String,
    },
    /// 外部 URL / 链接拖拽（域名或链接摘要）。
    Url {
        /// URL 摘要或域名文本。
        summary: String,
    },
    /// 外部图像拖拽（像素尺寸或格式标签）。
    Image {
        /// 可选图像像素宽度。
        width: Option<u32>,
        /// 可选图像像素高度。
        height: Option<u32>,
        /// 可选格式或自定义标签（如 `"image/png"`）。
        label: Option<String>,
    },
    /// 管理员提权窗口下的 `WM_DROPFILES` 降级通道：仅展示通用导入提示。
    ElevatedGenericImport,
}

/// 拖拽反馈胶囊（`DragFeedbackHud`）的可注入本地化文案表。
///
/// `Default` 实现提供完整英文默认文案以保持 100% 向后兼容；
/// 下游应用可按需覆写字段，并通过 [`DragFeedbackHudSpec::with_labels`] 或
/// [`build_drag_hud_layout_with_labels`] 注入本地化文案。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragHudLabels {
    /// 进程内拖拽禁止投放标题（默认 `"Drop Blocked"`）。
    pub drop_blocked: String,
    /// 外拖至外部程序禁止投放标题（默认 `"External Drop Blocked"`）。
    pub external_drop_blocked: String,
    /// 外拖至指定外部进程被阻断标题模板，支持 `{process}` 占位符（默认 `"Blocked by {process}"`）。
    pub blocked_by_process: String,
    /// 外部文件拖入禁止标题（默认 `"Import Blocked"`）。
    pub import_blocked: String,
    /// `DropEffect::None` 动作词（默认 `"Drag"`）。
    pub effect_drag: String,
    /// `DropEffect::Copy` 动作词（默认 `"Copy"`）。
    pub effect_copy: String,
    /// `DropEffect::Move` 动作词（默认 `"Move"`）。
    pub effect_move: String,
    /// `DropEffect::Link` 动作词（默认 `"Link"`）。
    pub effect_link: String,
    /// 单条目数量文案（默认 `"1 item"`）。
    pub single_item: String,
    /// 多条目数量模板，支持 `{count}` 占位符（默认 `"{count} items"`）。
    pub multiple_items: String,
    /// 目标容器后缀模板，支持 `{target}` 占位符（默认 `"to {target}"`）。
    pub to_target: String,
    /// 外拖目标进程后缀模板，支持 `{process}` 占位符（默认 `"-> {process}"`）。
    pub to_process: String,
    /// `HoldGate` 长按确认中提示（默认 `"Hold to confirm"`）。
    pub hold_to_confirm: String,
    /// `HoldGate` 武装就绪提示（默认 `"Ready to drop"`）。
    pub ready_to_drop: String,
    /// 外部拖入单个具名文件标题模板，支持 `{name}` 占位符（默认 `"Import {name}"`）。
    pub import_named: String,
    /// 外部拖入单个匿名文件标题（默认 `"Import 1 file"`）。
    pub import_single_file: String,
    /// 外部拖入多个文件标题模板，支持 `{count}` 占位符（默认 `"Import {count} files"`）。
    pub import_multiple_files: String,
    /// 管理员提权 `WM_DROPFILES` 通用导入主标题（默认 `"Drop files to import"`）。
    pub elevated_generic_primary: String,
    /// 管理员提权 `WM_DROPFILES` 通用导入次级说明（默认 `"Elevated mode (WM_DROPFILES)"`）。
    pub elevated_generic_secondary: String,
    /// 标签页拖拽空意图兜底标题（默认 `"Move Tab"`）。
    pub default_tab_intent: String,
    /// 标签页拖拽禁止态标题模板，支持 `{intent}` 占位符（默认 `"Blocked: {intent}"`）。
    pub blocked_tab_intent: String,
    /// 标签页复制模式角标文案（默认 `"+ Copy"`）。
    pub copy_badge: String,
    /// 标签页拖拽按键提示：已自动取消固定（默认 `"Unpinned"`）。
    pub hint_unpinned: String,
    /// 标签页拖拽按键提示：单例页不可复制（默认 `"Singleton cannot copy; moving instead"`）。
    pub hint_singleton_copy_blocked: String,
    /// 标签页拖拽按键提示：`Alt` 嵌套（默认 `"Alt Nest"`）。
    pub hint_alt_nest: String,
    /// 标签页拖拽按键提示：`Ctrl` 复制（默认 `"Ctrl Copy"`）。
    pub hint_ctrl_copy: String,
    /// 标签页拖拽按键提示：滚轮/方向键切层（默认 `"Wheel/Arrows Level"`）。
    pub hint_level_step: String,
    /// 标签页拖拽按键提示：`Esc` 取消（默认 `"Esc Cancel"`）。
    pub hint_esc_cancel: String,
    /// 外部拖入单个具名文件夹模板，支持 `{name}` 占位符（默认 `"Folder: {name}"`）。
    pub import_folder_named: String,
    /// 外部拖入单个匿名文件夹标题（默认 `"Import 1 folder"`）。
    pub import_single_folder: String,
    /// 外部拖入多个文件夹模板，支持 `{count}` 占位符（默认 `"{count} folders"`）。
    pub import_multiple_folders: String,
    /// 外部拖入单个具名文件模板，支持 `{name}` 占位符（默认 `"File: {name}"`）。
    pub import_file_named: String,
    /// 外部拖入混合列表模板，支持 `{folders}` 与 `{files}` 占位符（默认 `"{folders} folders, {files} files"`）。
    pub import_mixed_entries: String,
    /// 外部拖入 0-ms 首帧首项与余项计数模板，支持 `{name}` 与 `{rest}` 占位符（默认 `"{name} (+{rest} more)"`）。
    pub import_named_more: String,
    /// 外部拖入纯文本预览模板，支持 `{preview}` 占位符（默认 `"Text: {preview}"`）。
    pub import_text_preview: String,
    /// 外部拖入空文本兜底标题（默认 `"Drop text"`）。
    pub import_text_generic: String,
    /// 外部拖入 URL 摘要模板，支持 `{url}` 占位符（默认 `"Link: {url}"`）。
    pub import_url_preview: String,
    /// 外部拖入空 URL 兜底标题（默认 `"Drop link"`）。
    pub import_url_generic: String,
    /// 外部拖入带尺寸图像模板，支持 `{width}` 与 `{height}` 占位符（默认 `"Image ({width}x{height})"`）。
    pub import_image_sized: String,
    /// 外部拖入通用图像标题（默认 `"Drop image"`）。
    pub import_image_generic: String,
    /// 外部拖入超时未知项目模板，支持 `{count}` 占位符（默认 `"{count} unknown items"`）。
    pub import_unknown_items: String,
    /// 防误触守卫 `Arming` 阶段继续拖动激活提示（默认 `"Keep dragging to activate"`）。
    pub keep_dragging_to_activate: String,
    /// 防误触守卫 `OriginCancel` 回原点松手取消提示（默认 `"Release to cancel"`）。
    pub release_to_cancel: String,
    /// 防误触守卫高危落点长按确认提示（默认 `"Hold to confirm destructive action"`）。
    pub hold_to_confirm_destructive: String,
}

impl Default for DragHudLabels {
    fn default() -> Self {
        Self {
            drop_blocked: "Drop Blocked".to_owned(),
            external_drop_blocked: "External Drop Blocked".to_owned(),
            blocked_by_process: "Blocked by {process}".to_owned(),
            import_blocked: "Import Blocked".to_owned(),
            effect_drag: "Drag".to_owned(),
            effect_copy: "Copy".to_owned(),
            effect_move: "Move".to_owned(),
            effect_link: "Link".to_owned(),
            single_item: "1 item".to_owned(),
            multiple_items: "{count} items".to_owned(),
            to_target: "to {target}".to_owned(),
            to_process: "-> {process}".to_owned(),
            hold_to_confirm: "Hold to confirm".to_owned(),
            ready_to_drop: "Ready to drop".to_owned(),
            import_named: "Import {name}".to_owned(),
            import_single_file: "Import 1 file".to_owned(),
            import_multiple_files: "Import {count} files".to_owned(),
            elevated_generic_primary: "Drop files to import".to_owned(),
            elevated_generic_secondary: "Elevated mode (WM_DROPFILES)".to_owned(),
            default_tab_intent: "Move Tab".to_owned(),
            blocked_tab_intent: "Blocked: {intent}".to_owned(),
            copy_badge: "+ Copy".to_owned(),
            hint_unpinned: "Unpinned".to_owned(),
            hint_singleton_copy_blocked: "Singleton cannot copy; moving instead".to_owned(),
            hint_alt_nest: "Alt Nest".to_owned(),
            hint_ctrl_copy: "Ctrl Copy".to_owned(),
            hint_level_step: "Wheel/Arrows Level".to_owned(),
            hint_esc_cancel: "Esc Cancel".to_owned(),
            import_folder_named: "Folder: {name}".to_owned(),
            import_single_folder: "Import 1 folder".to_owned(),
            import_multiple_folders: "{count} folders".to_owned(),
            import_file_named: "File: {name}".to_owned(),
            import_mixed_entries: "{folders} folders, {files} files".to_owned(),
            import_named_more: "{name} (+{rest} more)".to_owned(),
            import_text_preview: "Text: {preview}".to_owned(),
            import_text_generic: "Drop text".to_owned(),
            import_url_preview: "Link: {url}".to_owned(),
            import_url_generic: "Drop link".to_owned(),
            import_image_sized: "Image ({width}x{height})".to_owned(),
            import_image_generic: "Drop image".to_owned(),
            import_unknown_items: "{count} unknown items".to_owned(),
            keep_dragging_to_activate: "Keep dragging to activate".to_owned(),
            release_to_cancel: "Release to cancel".to_owned(),
            hold_to_confirm_destructive: "Hold to confirm destructive action".to_owned(),
        }
    }
}

impl DragHudLabels {
    /// 返回对应 [`DropEffect`] 的本地化动作词。
    #[must_use]
    pub fn effect_label(&self, effect: DropEffect) -> &str {
        match effect {
            DropEffect::None => &self.effect_drag,
            DropEffect::Copy => &self.effect_copy,
            DropEffect::Move => &self.effect_move,
            DropEffect::Link => &self.effect_link,
        }
    }

    /// 格式化拖拽条目数文案（`<= 1` 使用 `single_item`，否则替换 `multiple_items` 中的 `{count}`）。
    #[must_use]
    pub fn format_item_count(&self, count: usize) -> String {
        let n = count.max(1);
        if n == 1 {
            self.single_item.clone()
        } else {
            self.multiple_items.replace("{count}", &n.to_string())
        }
    }

    /// 格式化目标容器后缀（替换 `to_target` 中的 `{target}`）。
    #[must_use]
    pub fn format_to_target(&self, target: &str) -> String {
        self.to_target.replace("{target}", target)
    }

    /// 格式化外拖目标进程后缀（替换 `to_process` 中的 `{process}`）。
    #[must_use]
    pub fn format_to_process(&self, process: &str) -> String {
        self.to_process.replace("{process}", process)
    }
}

/// 统一无焦点拖拽反馈胶囊的完整业务规格。
#[derive(Clone, Debug, PartialEq)]
pub enum DragFeedbackHudSpec {
    /// 进程内文件/数据拖拽（含 `HoldGate` 武装进度与禁止原因）。
    InAppFileDrag {
        /// 当前协商的操作语义（复制/移动/链接/无）。
        effect: DropEffect,
        /// 本次拖拽的条目总数。
        item_count: usize,
        /// 可选目标容器名称（例如目标目录名）。
        target_label: Option<String>,
        /// `HoldGate` 长按武装进度（`0.0..=1.0`；`None` 表示无需长按门控）。
        hold_progress: Option<f32>,
        /// 禁止投放原因（非空时切换为禁止态配色并展示原因）。
        reject_reason: Option<String>,
        /// 防误触拖拽守卫（`DragGuardSession`）实时投影的结构化视觉状态。
        guard_state: DragGuardVisualState,
    },
    /// 向外拖往操作系统外部程序（目标进程名 + 禁止态）。
    OutboundExternalDrag {
        /// 当前协商的操作语义。
        effect: DropEffect,
        /// 拖出的条目总数。
        item_count: usize,
        /// 光标下方外部目标进程名（例如 `"explorer.exe"`）。
        target_process: Option<String>,
        /// 目标进程是否处于禁止接收态。
        blocked: bool,
        /// 可选禁止原因说明。
        reject_reason: Option<String>,
    },
    /// 系统外部文件拖入本进程（支持非管理员精确计数与管理员 `WM_DROPFILES` 通用提示）。
    InboundExternalDrag {
        /// 外部拖入提示模式。
        hint: ExternalDropHint,
        /// 当前协商的操作语义。
        effect: DropEffect,
        /// 可选目标区域名称。
        target_label: Option<String>,
        /// 可选禁止原因说明。
        reject_reason: Option<String>,
    },
    /// 工作区标签页拖拽（停靠意图 + 层级面包屑 + `+ Copy` 角标）。
    TabDrag {
        /// 停靠或重排意图短标签（例如 `"Split Right"`、`"Merge Tab"`、`"Tear Out"`）。
        intent_label: String,
        /// 嵌套工作区层级面包屑（由外到内）。
        hierarchy_breadcrumb: Vec<String>,
        /// 是否处于复制模式（渲染 `+ Copy` 角标）。
        duplicate_copy: bool,
        /// 是否处于 `Alt` 嵌套模式（渲染次级强调色胶囊）。
        nest_mode: bool,
        /// 是否处于禁止停靠态。
        blocked: bool,
        /// 可选禁止原因说明。
        reject_reason: Option<String>,
        /// 常驻底部按键引导提示条目（例如 `["Alt Nest", "Ctrl Copy", "Esc Cancel"]`）。
        /// 非空时即使未按下修饰键也会在胶囊底部独立成行渲染。
        key_hints: Vec<String>,
    },
    /// 为任意拖拽反馈规格注入自定义本地化标签集（与所有既有变体 100% 向后兼容）。
    Localized {
        /// 内层原始拖拽反馈规格。
        spec: Box<Self>,
        /// 自定义本地化文案表（装箱以避免拉大枚举体积）。
        labels: Box<DragHudLabels>,
    },
}

impl DragFeedbackHudSpec {
    /// 构造默认配置的标签页拖拽反馈规格（空面包屑、无修饰态、空按键提示）。
    #[must_use]
    pub fn tab_drag(intent_label: impl Into<String>) -> Self {
        Self::TabDrag {
            intent_label: intent_label.into(),
            hierarchy_breadcrumb: Vec::new(),
            duplicate_copy: false,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: Vec::new(),
        }
    }

    /// 为当前拖拽反馈规格设置或覆盖本地化标签集（重复调用时直接覆写而不嵌套装箱）。
    #[must_use]
    pub fn with_labels(self, labels: DragHudLabels) -> Self {
        match self {
            Self::Localized { spec, .. } => Self::Localized {
                spec,
                labels: Box::new(labels),
            },
            other => Self::Localized {
                spec: Box::new(other),
                labels: Box::new(labels),
            },
        }
    }

    /// 按指定 [`crate::Locale`] 注入内置拖拽反馈 HUD 文案表。
    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_labels(DragHudLabels::for_locale(locale))
    }

    /// 判断当前拖拽反馈规格是否已显式注入自定义文案表。
    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        matches!(self, Self::Localized { .. })
    }

    /// 返回当前规格注入的自定义本地化标签集（未注入时返回 `None`，渲染回退英文默认）。
    #[must_use]
    pub fn labels(&self) -> Option<&DragHudLabels> {
        match self {
            Self::Localized { labels, .. } => Some(labels.as_ref()),
            Self::InAppFileDrag { .. }
            | Self::OutboundExternalDrag { .. }
            | Self::InboundExternalDrag { .. }
            | Self::TabDrag { .. } => None,
        }
    }

    /// 解包外层 [`Self::Localized`]，返回内层基础拖拽反馈规格引用。
    #[must_use]
    pub fn inner_spec(&self) -> &Self {
        let mut current = self;
        while let Self::Localized { spec, .. } = current {
            current = spec.as_ref();
        }
        current
    }

    /// 为标签页拖拽规格附加常驻底部按键引导提示（非 `TabDrag` 变体原样返回；自动穿透 `Localized`）。
    #[must_use]
    pub fn with_key_hints(mut self, hints: Vec<String>) -> Self {
        match &mut self {
            Self::TabDrag { key_hints, .. } => {
                *key_hints = hints;
            }
            Self::Localized { spec, .. } => {
                let updated = std::mem::replace(spec.as_mut(), Self::tab_drag(String::new()))
                    .with_key_hints(hints);
                **spec = updated;
            }
            Self::InAppFileDrag { .. }
            | Self::OutboundExternalDrag { .. }
            | Self::InboundExternalDrag { .. } => {}
        }
        self
    }

    /// 根据当前标签拖拽上下文构造常驻底部按键引导提示条目列表（默认英文）。
    ///
    /// - `can_nest`：当前是否允许按 `Alt` 嵌套为子工作台；
    /// - `can_copy`：当前是否允许按 `Ctrl` 复制标签（当 `singleton_copy_blocked` 为真时改为展示Singleton cannot copy提示）；
    /// - `can_step_level`：当前是否存在多层嵌套可供滚轮/方向键切换层级；
    /// - `singleton_copy_blocked`：用户尝试复制单例页面并被降级为移动时展示明确提示；
    /// - `unpinned_notice`：固定标签在本次拖拽中被自动取消固定时展示明确提示。
    #[must_use]
    pub fn build_tab_drag_key_hints(
        can_nest: bool,
        can_copy: bool,
        can_step_level: bool,
        singleton_copy_blocked: bool,
        unpinned_notice: bool,
    ) -> Vec<String> {
        Self::build_tab_drag_key_hints_with_labels(
            can_nest,
            can_copy,
            can_step_level,
            singleton_copy_blocked,
            unpinned_notice,
            &DragHudLabels::default(),
        )
    }

    /// 使用自定义 [`DragHudLabels`] 构造标签页拖拽常驻底部按键引导提示条目列表。
    #[must_use]
    pub fn build_tab_drag_key_hints_with_labels(
        can_nest: bool,
        can_copy: bool,
        can_step_level: bool,
        singleton_copy_blocked: bool,
        unpinned_notice: bool,
        labels: &DragHudLabels,
    ) -> Vec<String> {
        let mut hints = Vec::with_capacity(5);
        if unpinned_notice {
            hints.push(labels.hint_unpinned.clone());
        }
        if singleton_copy_blocked {
            hints.push(labels.hint_singleton_copy_blocked.clone());
        }
        if can_nest {
            hints.push(labels.hint_alt_nest.clone());
        }
        if can_copy && !singleton_copy_blocked {
            hints.push(labels.hint_ctrl_copy.clone());
        }
        if can_step_level {
            hints.push(labels.hint_level_step.clone());
        }
        hints.push(labels.hint_esc_cancel.clone());
        hints
    }
}

/// 拖拽反馈胶囊的视觉语义色调。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragHudTone {
    /// 中性默认态。
    Neutral,
    /// 允许执行/强调态。
    Accent,
    /// 复制模式态（高亮 `+ Copy` 或复制动作）。
    Copy,
    /// 嵌套停靠态（`Alt` 嵌套工作台紫色/次级强调色语义）。
    Nest,
    /// 禁止/拒绝态。
    Blocked,
}

/// 拖拽反馈胶囊的颜色令牌表（全部基于 [`Token`] 槽位，零字面颜色）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragHudTokens {
    /// 胶囊背景表面令牌。
    pub bg: Token,
    /// 胶囊外框描边令牌。
    pub border: Token,
    /// 主标题文案颜色令牌。
    pub primary_text: Token,
    /// 次级说明/面包屑颜色令牌。
    pub secondary_text: Token,
    /// 允许态强调色令牌。
    pub accent: Token,
    /// 复制态强调色令牌。
    pub copy_accent: Token,
    /// 嵌套态次级强调色令牌。
    pub nest_accent: Token,
    /// 禁止态强调色令牌。
    pub blocked_accent: Token,
    /// `+ Copy` 角标背景令牌。
    pub badge_bg: Token,
    /// `+ Copy` 角标前景文字令牌。
    pub badge_text: Token,
    /// `HoldGate` 进度条底槽令牌。
    pub progress_track: Token,
    /// `HoldGate` 进度条填充令牌。
    pub progress_fill: Token,
}

impl Default for DragHudTokens {
    fn default() -> Self {
        Self::standard()
    }
}

impl DragHudTokens {
    /// 返回标准主题语义令牌组合。
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            bg: Token::CARD_BG,
            border: Token::CARD_BORDER,
            primary_text: Token::TEXT_PRIMARY,
            secondary_text: Token::TEXT_SECONDARY,
            accent: Token::PRIMARY,
            copy_accent: Token::SUCCESS,
            nest_accent: Token::ACCENT,
            blocked_accent: Token::ERROR,
            badge_bg: Token::PRIMARY,
            badge_text: Token::ON_PRIMARY,
            progress_track: Token::CONTROL_TRACK,
            progress_fill: Token::PRIMARY,
        }
    }

    /// 根据语义色调解析强调条与边框色令牌。
    #[must_use]
    pub const fn accent_for(self, tone: DragHudTone) -> Token {
        match tone {
            DragHudTone::Neutral => self.border,
            DragHudTone::Accent => self.accent,
            DragHudTone::Copy => self.copy_accent,
            DragHudTone::Nest => self.nest_accent,
            DragHudTone::Blocked => self.blocked_accent,
        }
    }
}

/// 拖拽反馈胶囊的纯渲染描述（供无头测试断言、幽灵窗标题同步与图元发射共用）。
#[derive(Clone, Debug, PartialEq)]
pub struct DragFeedbackHudLayout {
    /// 主文案行（英文）。
    pub primary_label: String,
    /// 次级说明、禁止原因或层级面包屑（可选）。
    pub secondary_label: Option<String>,
    /// 底部常驻按键引导提示行文本（由 `key_hints` 拼接而成，可选）。
    pub key_hints_label: Option<String>,
    /// 可选角标（例如 `"+ Copy"`）。
    pub badge_label: Option<String>,
    /// 可选 `HoldGate` 武装进度（已钳制到 `0.0..=1.0`）。
    pub hold_progress: Option<f32>,
    /// 语义色调。
    pub tone: DragHudTone,
    /// 载荷分类或交互状态对应的 Fluent 单色语义图标（可选，ADR-0078）。
    pub icon: Option<FluentIcon>,
    /// 推荐胶囊逻辑尺寸。
    pub preferred_size: Vec2,
}

fn clean_optional_text(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// 外部拖入文本/URL 预览默认最大 UTF-8 字节预算。
const EXTERNAL_PREVIEW_MAX_BYTES: usize = 48;

/// 提取首条非空行并按 UTF-8 字节上限安全截断（超长时追加 `"..."`，零裸切片永不 panic）。
fn truncate_first_line_utf8(raw: &str, max_bytes: usize) -> Option<String> {
    let first_line = raw.lines().map(str::trim).find(|line| !line.is_empty())?;
    let head = truncate_utf8_bytes(first_line, max_bytes);
    if head.len() < first_line.len() {
        Some(format!("{head}..."))
    } else {
        Some(head.to_owned())
    }
}

/// 将已分类的文件/目录条目统计编译为精确语义主文案。
///
/// 当存在未探测条目（`unknown_count > 0`，通常由 64 项上限或 150ms 预算触发）时，
/// 严禁把未探测条目乐观计入已知文件夹或文件，统一退回首项+余项计数或未知项目总数文案。
fn format_classified_entries(
    item_count: usize,
    primary_name: Option<&str>,
    directory_count: usize,
    file_count: usize,
    unknown_count: usize,
    labels: &DragHudLabels,
) -> String {
    let clean_name = clean_optional_text(primary_name);
    if unknown_count == 0 {
        if directory_count > 0 && file_count > 0 {
            return labels
                .import_mixed_entries
                .replace("{folders}", &directory_count.to_string())
                .replace("{files}", &file_count.to_string());
        }
        if directory_count > 0 {
            return if directory_count == 1 {
                match clean_name {
                    Some(name) => labels.import_folder_named.replace("{name}", &name),
                    None => labels.import_single_folder.clone(),
                }
            } else {
                labels
                    .import_multiple_folders
                    .replace("{count}", &directory_count.to_string())
            };
        }
        if file_count > 0 {
            return if file_count == 1 {
                match clean_name {
                    Some(name) => labels.import_file_named.replace("{name}", &name),
                    None => labels.import_single_file.clone(),
                }
            } else {
                labels
                    .import_multiple_files
                    .replace("{count}", &file_count.to_string())
            };
        }
    }
    let total = item_count
        .max(directory_count + file_count + unknown_count)
        .max(1);
    match clean_name {
        Some(name) if total > 1 => labels
            .import_named_more
            .replace("{name}", &name)
            .replace("{rest}", &(total - 1).to_string()),
        Some(name) => labels.import_named.replace("{name}", &name),
        None => labels
            .import_unknown_items
            .replace("{count}", &total.to_string()),
    }
}

/// 估算单行文本的逻辑像素宽度（区分 ASCII 与 CJK 宽字符，避免中文按键提示被裁剪）。
fn estimate_text_width(text: &str, ascii_px: f32, wide_px: f32) -> f32 {
    text.chars()
        .map(|c| if c.is_ascii() { ascii_px } else { wide_px })
        .sum()
}

/// 按载荷分类与色调解析前置 Fluent 单色语义图标（遵循 ADR-0078 图标分层规范）。
fn resolve_drag_hud_icon(spec: &DragFeedbackHudSpec, tone: DragHudTone) -> Option<FluentIcon> {
    if let DragFeedbackHudSpec::InAppFileDrag {
        reject_reason,
        guard_state,
        ..
    } = spec.inner_spec()
        && clean_optional_text(reject_reason.as_deref()).is_none()
    {
        match guard_state {
            DragGuardVisualState::OriginCancel => return Some(FluentIcon::Undo),
            DragGuardVisualState::DwellConfirming {
                destructive: true, ..
            } => return Some(FluentIcon::Warning),
            DragGuardVisualState::Arming { .. }
            | DragGuardVisualState::Armed
            | DragGuardVisualState::DwellConfirming {
                destructive: false, ..
            } => {}
        }
    }
    if tone == DragHudTone::Blocked {
        return Some(FluentIcon::Error);
    }
    match spec.inner_spec() {
        DragFeedbackHudSpec::InboundExternalDrag { hint, .. } => match hint {
            ExternalDropHint::LocalFiles {
                item_count,
                directory_count,
                file_count,
                unknown_count,
                probing,
                ..
            } => {
                if *probing || *unknown_count > 0 {
                    Some(if *item_count > 1 {
                        FluentIcon::Documents
                    } else {
                        FluentIcon::File
                    })
                } else if *directory_count > 0 && *file_count > 0 {
                    Some(FluentIcon::Documents)
                } else if *directory_count > 0 {
                    Some(FluentIcon::Folder)
                } else {
                    Some(FluentIcon::File)
                }
            }
            ExternalDropHint::VirtualFiles {
                directory_count,
                file_count,
                ..
            } => {
                if *directory_count > 0 && *file_count > 0 {
                    Some(FluentIcon::Documents)
                } else if *directory_count > 0 {
                    Some(FluentIcon::Folder)
                } else if *file_count > 0 {
                    Some(FluentIcon::File)
                } else {
                    Some(FluentIcon::Cloud)
                }
            }
            ExternalDropHint::Text { .. } => Some(FluentIcon::FileText),
            ExternalDropHint::Url { .. } => Some(FluentIcon::Link),
            ExternalDropHint::Image { .. } => Some(FluentIcon::Image),
            ExternalDropHint::ExactCount { item_count, .. } => Some(if *item_count > 1 {
                FluentIcon::Documents
            } else {
                FluentIcon::File
            }),
            ExternalDropHint::ElevatedGenericImport => Some(FluentIcon::Download),
        },
        DragFeedbackHudSpec::InAppFileDrag {
            effect, item_count, ..
        } => match effect {
            DropEffect::Copy => Some(FluentIcon::Copy),
            DropEffect::Link => Some(FluentIcon::Link),
            DropEffect::Move | DropEffect::None => Some(if *item_count > 1 {
                FluentIcon::Documents
            } else {
                FluentIcon::File
            }),
        },
        DragFeedbackHudSpec::OutboundExternalDrag { .. } => Some(FluentIcon::ExternalLink),
        DragFeedbackHudSpec::TabDrag { .. } => None,
        DragFeedbackHudSpec::Localized { .. } => unreachable!("inner_spec unwraps Localized"),
    }
}

/// 将 [`DragFeedbackHudSpec`] 编译为确定性的纯渲染描述 [`DragFeedbackHudLayout`]。
///
/// 若 `spec` 通过 [`DragFeedbackHudSpec::with_labels`] 注入了自定义 [`DragHudLabels`]，
/// 自动使用该本地化文案表；否则回退至 [`DragHudLabels::default`]（英文）。
#[must_use]
pub fn build_drag_hud_layout(spec: &DragFeedbackHudSpec) -> DragFeedbackHudLayout {
    if let DragFeedbackHudSpec::Localized {
        spec: inner,
        labels,
    } = spec
    {
        build_drag_hud_layout_with_labels(inner, labels)
    } else {
        build_drag_hud_layout_with_labels(spec, &DragHudLabels::for_locale(crate::global_locale()))
    }
}

/// 使用显式指定的 [`DragHudLabels`] 将 [`DragFeedbackHudSpec`] 编译为纯渲染描述 [`DragFeedbackHudLayout`]。
///
/// 若 `spec` 本身携带 [`DragFeedbackHudSpec::Localized`]，本函数中的 `labels` 参数拥有更高优先级。
#[must_use]
pub fn build_drag_hud_layout_with_labels(
    spec: &DragFeedbackHudSpec,
    labels: &DragHudLabels,
) -> DragFeedbackHudLayout {
    let base_spec = spec.inner_spec();
    let (primary_label, secondary_label, key_hints_label, badge_label, hold_progress, tone) =
        match base_spec {
            DragFeedbackHudSpec::InAppFileDrag {
                effect,
                item_count,
                target_label,
                hold_progress,
                reject_reason,
                guard_state,
            } => {
                if let Some(reason) = clean_optional_text(reject_reason.as_deref()) {
                    (
                        labels.drop_blocked.clone(),
                        Some(reason),
                        None,
                        None,
                        None,
                        DragHudTone::Blocked,
                    )
                } else {
                    let verb = labels.effect_label(*effect);
                    let items = labels.format_item_count(*item_count);
                    let primary = match clean_optional_text(target_label.as_deref()) {
                        Some(target) => {
                            let suffix = labels.format_to_target(&target);
                            format!("{verb} {items} {suffix}")
                        }
                        None => format!("{verb} {items}"),
                    };
                    let effect_tone = match effect {
                        DropEffect::Copy => DragHudTone::Copy,
                        DropEffect::None => DragHudTone::Neutral,
                        DropEffect::Move | DropEffect::Link => DragHudTone::Accent,
                    };
                    let clamp_progress = |p: f32| {
                        if p.is_finite() {
                            p.clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    };
                    let (secondary, resolved_progress, tone) = match *guard_state {
                        DragGuardVisualState::Arming { progress } => (
                            Some(labels.keep_dragging_to_activate.clone()),
                            Some(clamp_progress(progress)),
                            DragHudTone::Neutral,
                        ),
                        DragGuardVisualState::OriginCancel => (
                            Some(labels.release_to_cancel.clone()),
                            None,
                            DragHudTone::Neutral,
                        ),
                        DragGuardVisualState::DwellConfirming {
                            progress,
                            destructive,
                        } => {
                            let clamped = clamp_progress(progress);
                            let sec = if clamped >= 1.0 {
                                labels.ready_to_drop.clone()
                            } else if destructive {
                                labels.hold_to_confirm_destructive.clone()
                            } else {
                                labels.hold_to_confirm.clone()
                            };
                            let tone = if destructive {
                                DragHudTone::Blocked
                            } else {
                                effect_tone
                            };
                            (Some(sec), Some(clamped), tone)
                        }
                        DragGuardVisualState::Armed => {
                            let clamped_progress = hold_progress.map(clamp_progress);
                            let sec = clamped_progress.map(|p| {
                                if p >= 1.0 {
                                    labels.ready_to_drop.clone()
                                } else {
                                    labels.hold_to_confirm.clone()
                                }
                            });
                            (sec, clamped_progress, effect_tone)
                        }
                    };
                    (primary, secondary, None, None, resolved_progress, tone)
                }
            }
            DragFeedbackHudSpec::OutboundExternalDrag {
                effect,
                item_count,
                target_process,
                blocked,
                reject_reason,
            } => {
                let proc_name = clean_optional_text(target_process.as_deref());
                let reason = clean_optional_text(reject_reason.as_deref());
                if *blocked || reason.is_some() || *effect == DropEffect::None {
                    let primary = match proc_name {
                        Some(proc_label) => {
                            labels.blocked_by_process.replace("{process}", &proc_label)
                        }
                        None => labels.external_drop_blocked.clone(),
                    };
                    (primary, reason, None, None, None, DragHudTone::Blocked)
                } else {
                    let verb = labels.effect_label(*effect);
                    let items = labels.format_item_count(*item_count);
                    let primary = match proc_name {
                        Some(proc_label) => {
                            let suffix = labels.format_to_process(&proc_label);
                            format!("{verb} {items} {suffix}")
                        }
                        None => format!("{verb} {items}"),
                    };
                    let tone = if *effect == DropEffect::Copy {
                        DragHudTone::Copy
                    } else {
                        DragHudTone::Accent
                    };
                    (primary, None, None, None, None, tone)
                }
            }
            DragFeedbackHudSpec::InboundExternalDrag {
                hint,
                effect,
                target_label,
                reject_reason,
            } => {
                if let Some(reason) = clean_optional_text(reject_reason.as_deref()) {
                    (
                        labels.import_blocked.clone(),
                        Some(reason),
                        None,
                        None,
                        None,
                        DragHudTone::Blocked,
                    )
                } else {
                    let target = clean_optional_text(target_label.as_deref());
                    match hint {
                        ExternalDropHint::ExactCount {
                            item_count,
                            primary_name,
                        } => {
                            let primary = if *item_count <= 1 {
                                match clean_optional_text(primary_name.as_deref()) {
                                    Some(name) => labels.import_named.replace("{name}", &name),
                                    None => labels.import_single_file.clone(),
                                }
                            } else {
                                labels
                                    .import_multiple_files
                                    .replace("{count}", &item_count.to_string())
                            };
                            let tone = if *effect == DropEffect::Copy {
                                DragHudTone::Copy
                            } else {
                                DragHudTone::Accent
                            };
                            (primary, target, None, None, None, tone)
                        }
                        ExternalDropHint::LocalFiles {
                            item_count,
                            primary_name,
                            directory_count,
                            file_count,
                            unknown_count,
                            probing,
                        } => {
                            let primary = if *probing {
                                let total = (*item_count).max(1);
                                match clean_optional_text(primary_name.as_deref()) {
                                    Some(name) if total > 1 => labels
                                        .import_named_more
                                        .replace("{name}", &name)
                                        .replace("{rest}", &(total - 1).to_string()),
                                    Some(name) => labels.import_named.replace("{name}", &name),
                                    None => labels.format_item_count(total),
                                }
                            } else {
                                format_classified_entries(
                                    *item_count,
                                    primary_name.as_deref(),
                                    *directory_count,
                                    *file_count,
                                    *unknown_count,
                                    labels,
                                )
                            };
                            let tone = if *effect == DropEffect::Copy {
                                DragHudTone::Copy
                            } else {
                                DragHudTone::Accent
                            };
                            (primary, target, None, None, None, tone)
                        }
                        ExternalDropHint::VirtualFiles {
                            item_count,
                            primary_name,
                            directory_count,
                            file_count,
                        } => {
                            let primary = format_classified_entries(
                                *item_count,
                                primary_name.as_deref(),
                                *directory_count,
                                *file_count,
                                0,
                                labels,
                            );
                            let tone = if *effect == DropEffect::Copy {
                                DragHudTone::Copy
                            } else {
                                DragHudTone::Accent
                            };
                            (primary, target, None, None, None, tone)
                        }
                        ExternalDropHint::Text { preview } => {
                            let primary =
                                match truncate_first_line_utf8(preview, EXTERNAL_PREVIEW_MAX_BYTES)
                                {
                                    Some(snippet) => {
                                        labels.import_text_preview.replace("{preview}", &snippet)
                                    }
                                    None => labels.import_text_generic.clone(),
                                };
                            let tone = if *effect == DropEffect::Copy {
                                DragHudTone::Copy
                            } else {
                                DragHudTone::Accent
                            };
                            (primary, target, None, None, None, tone)
                        }
                        ExternalDropHint::Url { summary } => {
                            let primary =
                                match truncate_first_line_utf8(summary, EXTERNAL_PREVIEW_MAX_BYTES)
                                {
                                    Some(url_part) => {
                                        labels.import_url_preview.replace("{url}", &url_part)
                                    }
                                    None => labels.import_url_generic.clone(),
                                };
                            let tone = if *effect == DropEffect::Copy {
                                DragHudTone::Copy
                            } else {
                                DragHudTone::Accent
                            };
                            (primary, target, None, None, None, tone)
                        }
                        ExternalDropHint::Image {
                            width,
                            height,
                            label,
                        } => {
                            let primary = match (width, height) {
                                (Some(w), Some(h)) if *w > 0 && *h > 0 => labels
                                    .import_image_sized
                                    .replace("{width}", &w.to_string())
                                    .replace("{height}", &h.to_string()),
                                _ => labels.import_image_generic.clone(),
                            };
                            let secondary =
                                target.or_else(|| clean_optional_text(label.as_deref()));
                            let tone = if *effect == DropEffect::Copy {
                                DragHudTone::Copy
                            } else {
                                DragHudTone::Accent
                            };
                            (primary, secondary, None, None, None, tone)
                        }
                        ExternalDropHint::ElevatedGenericImport => {
                            let secondary =
                                target.or_else(|| Some(labels.elevated_generic_secondary.clone()));
                            (
                                labels.elevated_generic_primary.clone(),
                                secondary,
                                None,
                                None,
                                None,
                                DragHudTone::Accent,
                            )
                        }
                    }
                }
            }
            DragFeedbackHudSpec::TabDrag {
                intent_label,
                hierarchy_breadcrumb,
                duplicate_copy,
                nest_mode,
                blocked,
                reject_reason,
                key_hints,
            } => {
                let trimmed_intent = intent_label.trim();
                let base_intent = if trimmed_intent.is_empty() {
                    labels.default_tab_intent.as_str()
                } else {
                    trimmed_intent
                };
                let reason = clean_optional_text(reject_reason.as_deref());
                let is_blocked = *blocked || reason.is_some();
                let primary = if is_blocked {
                    labels.blocked_tab_intent.replace("{intent}", base_intent)
                } else {
                    base_intent.to_owned()
                };
                let breadcrumb_text = {
                    let parts: Vec<&str> = hierarchy_breadcrumb
                        .iter()
                        .map(String::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if parts.is_empty() {
                        None
                    } else {
                        Some(parts.join(" > "))
                    }
                };
                let hints_text = {
                    let parts: Vec<&str> = key_hints
                        .iter()
                        .map(String::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if parts.is_empty() {
                        None
                    } else {
                        Some(parts.join(" · "))
                    }
                };
                let secondary = reason.or(breadcrumb_text);
                let badge = if *duplicate_copy {
                    Some(labels.copy_badge.clone())
                } else {
                    None
                };
                let tone = if is_blocked {
                    DragHudTone::Blocked
                } else if *nest_mode {
                    DragHudTone::Nest
                } else if *duplicate_copy {
                    DragHudTone::Copy
                } else {
                    DragHudTone::Accent
                };
                (primary, secondary, hints_text, badge, None, tone)
            }
            DragFeedbackHudSpec::Localized { .. } => unreachable!("inner_spec unwraps Localized"),
        };

    let icon = resolve_drag_hud_icon(base_spec, tone);
    let icon_extra = if icon.is_some() {
        DRAG_HUD_ICON_SIZE + DRAG_HUD_ICON_GAP
    } else {
        0.0
    };
    let badge_extra = badge_label
        .as_ref()
        .map_or(0.0, |b| estimate_text_width(b, 6.8, 11.0) + 20.0);
    let est_primary_w = estimate_text_width(&primary_label, 7.2, 12.2) + badge_extra + icon_extra;
    let est_secondary_w = secondary_label
        .as_deref()
        .map_or(0.0, |s| estimate_text_width(s, 6.2, 10.6));
    let est_hints_w = key_hints_label
        .as_deref()
        .map_or(0.0, |k| estimate_text_width(k, 5.8, 10.2));
    let width = (est_primary_w.max(est_secondary_w).max(est_hints_w) + DRAG_HUD_PAD_X * 2.0 + 10.0)
        .clamp(DRAG_HUD_MIN_WIDTH, DRAG_HUD_MAX_WIDTH);
    let has_secondary_band = secondary_label.is_some() || hold_progress.is_some();
    let height = if key_hints_label.is_some() && has_secondary_band {
        DRAG_HUD_THREE_LINE_HEIGHT
    } else if key_hints_label.is_some() || has_secondary_band {
        DRAG_HUD_TWO_LINE_HEIGHT
    } else {
        DRAG_HUD_SINGLE_LINE_HEIGHT
    };

    DragFeedbackHudLayout {
        primary_label,
        secondary_label,
        key_hints_label,
        badge_label,
        hold_progress,
        tone,
        icon,
        preferred_size: Vec2::new(width, height),
    }
}

/// 计算点 `p` 到矩形 `rect` 的平方距离（点在矩形内时返回 `0.0`）。
fn squared_distance_to_rect(p: Vec2, rect: Rect) -> f32 {
    let min_x = rect.origin.x;
    let max_x = rect.max().x;
    let min_y = rect.origin.y;
    let max_y = rect.max().y;
    let dx = if p.x < min_x {
        min_x - p.x
    } else if p.x > max_x {
        p.x - max_x
    } else {
        0.0
    };
    let dy = if p.y < min_y {
        min_y - p.y
    } else if p.y > max_y {
        p.y - max_y
    } else {
        0.0
    };
    dx * dx + dy * dy
}

/// 从多显示器工作区列表中选取包含光标或距离光标最近的有效工作区。
fn select_monitor_bounds(cursor: Vec2, monitor_bounds: &[Rect]) -> Option<Rect> {
    let mut best: Option<(f32, Rect)> = None;
    for &bounds in monitor_bounds {
        if bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
            continue;
        }
        let dist2 = squared_distance_to_rect(cursor, bounds);
        if dist2 == 0.0 {
            return Some(bounds);
        }
        match best {
            Some((best_dist, _)) if dist2 >= best_dist => {}
            _ => best = Some((dist2, bounds)),
        }
    }
    best.map(|(_, rect)| rect)
}

/// 计算拖拽反馈胶囊在多屏边界内的安全定位矩形，自动避让光标并在触碰右/下边界时向对侧翻转。
///
/// - `cursor`：光标位置（与 `monitor_bounds` 处于同一坐标系）；
/// - `hud_size`：胶囊期望宽高；
/// - `monitor_bounds`：多显示器工作区矩形集合（为空时仅按偏移放置不裁剪）；
/// - `cursor_offset`：默认相对光标的避让偏移（通常为正值，放置在光标右下方）。
#[must_use]
pub fn position_drag_hud_rect(
    cursor: Vec2,
    hud_size: Vec2,
    monitor_bounds: &[Rect],
    cursor_offset: Vec2,
) -> Rect {
    let ox = cursor_offset.x.abs().max(4.0);
    let oy = cursor_offset.y.abs().max(4.0);
    let raw_w = hud_size.x.max(1.0);
    let raw_h = hud_size.y.max(1.0);

    let Some(bounds) = select_monitor_bounds(cursor, monitor_bounds) else {
        return Rect::new(cursor.x + ox, cursor.y + oy, raw_w, raw_h);
    };

    let w = raw_w.min(bounds.size.x.max(1.0));
    let h = raw_h.min(bounds.size.y.max(1.0));
    let max_x = (bounds.max().x - w).max(bounds.origin.x);
    let max_y = (bounds.max().y - h).max(bounds.origin.y);

    // 默认放在光标右下方；触碰右/下边缘时翻转到光标左/上方，保证绝不遮挡光标热点且绝不越界。
    let mut x = cursor.x + ox;
    if x + w > bounds.max().x {
        x = cursor.x - ox - w;
    }
    let mut y = cursor.y + oy;
    if y + h > bounds.max().y {
        y = cursor.y - oy - h;
    }

    Rect::new(
        x.clamp(bounds.origin.x, max_x),
        y.clamp(bounds.origin.y, max_y),
        w,
        h,
    )
}

/// 发射统一拖拽反馈胶囊图元（使用可选预塑形字形，严格非交互穿透）。
#[must_use]
pub fn emit_drag_feedback_hud(
    spec: &DragFeedbackHudSpec,
    rect: Rect,
    tokens: DragHudTokens,
    primary_glyphs: &[GlyphQuad],
    secondary_glyphs: &[GlyphQuad],
    z: u16,
) -> WidgetOutput {
    emit_drag_feedback_hud_with_text(
        spec,
        rect,
        tokens,
        primary_glyphs,
        secondary_glyphs,
        None,
        z,
    )
}

/// 计算反馈胶囊单行最小安全高度（结合 CJK 行高倍率与垂直安全余量）。
fn hud_baseline_line_height(font_size: f32) -> f32 {
    (font_size * DRAG_HUD_CJK_LINE_RATIO).ceil() + DRAG_HUD_CJK_LINE_EXTRA
}

/// 在具备 [`TextCtx`] 时基于字体真实测量高度与 CJK 安全倍率计算单行最小排版高度。
fn hud_measured_line_height(
    text_ctx: Option<&mut TextCtx<'_>>,
    text: &str,
    font_size: f32,
    weight: u16,
) -> f32 {
    let base = hud_baseline_line_height(font_size);
    match text_ctx {
        Some(ctx) => {
            let measured = ctx.measure_line(text, font_size, weight).y;
            (measured.ceil() + DRAG_HUD_CJK_LINE_EXTRA).max(base)
        }
        None => base,
    }
}

/// 发射统一拖拽反馈胶囊图元，并在未提供预塑形字形时使用 [`TextCtx`] 自动塑形主/次文案与角标。
///
/// 基于真实字体行高（含 CJK 行高余量）与上下内边距进行垂直排版；当容器高度受限时，
/// 按信息优先级（主行 > 次级说明/面包屑 > 底部按键提示）逐级折叠次要行，严禁纵向半截裁切。
#[must_use]
pub fn emit_drag_feedback_hud_with_text(
    spec: &DragFeedbackHudSpec,
    rect: Rect,
    tokens: DragHudTokens,
    primary_glyphs: &[GlyphQuad],
    secondary_glyphs: &[GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
    z: u16,
) -> WidgetOutput {
    emit_drag_feedback_hud_with_surface_override(
        spec,
        rect,
        tokens,
        primary_glyphs,
        secondary_glyphs,
        text_ctx,
        z,
        None,
    )
}

/// 发射统一拖拽反馈胶囊图元，并支持可选 [`SurfaceOverride`]（用于跨窗幽灵窗 `SurfaceStyle::Translucent` 降级）。
#[expect(
    clippy::too_many_arguments,
    reason = "与 emit_drag_feedback_hud_with_text 保持参数对齐并追加可选 SurfaceOverride"
)]
#[must_use]
pub fn emit_drag_feedback_hud_with_surface_override(
    spec: &DragFeedbackHudSpec,
    rect: Rect,
    tokens: DragHudTokens,
    primary_glyphs: &[GlyphQuad],
    secondary_glyphs: &[GlyphQuad],
    mut text_ctx: Option<&mut TextCtx<'_>>,
    z: u16,
    surface_override: Option<SurfaceOverride>,
) -> WidgetOutput {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }

    let layout = build_drag_hud_layout(spec);
    let accent = tokens.accent_for(layout.tone);
    let mut primitives = Vec::with_capacity(8 + primary_glyphs.len() + secondary_glyphs.len());
    let mut payloads = Vec::with_capacity(primary_glyphs.len() + secondary_glyphs.len());
    let mut icons = Vec::with_capacity(1);

    // 1. 胶囊底板统一经 `SurfaceChrome::overlay` 解析（8px 圆角、1px 描边与 20px 解析阴影）。
    let border_token = if layout.tone == DragHudTone::Neutral {
        Token::CARD_BORDER
    } else {
        accent
    };
    let chrome = SurfaceChrome::overlay(rect, z)
        .with_radius(ACRYLIC_OVERLAY_RADIUS)
        .with_border_token(border_token)
        .with_border_width(DRAG_HUD_BORDER_WIDTH)
        .with_elevation(OverlayElevationTier::Island)
        .with_override_opt(surface_override);

    // 2. 左侧 3px 语义色条。
    let bar_inset = 6.0_f32.min((rect.size.y - 2.0).max(0.0) * 0.5);
    let bar_rect = Rect::new(
        rect.origin.x + 2.0,
        rect.origin.y + bar_inset,
        DRAG_HUD_ACCENT_BAR_WIDTH,
        (rect.size.y - bar_inset * 2.0).max(2.0),
    );
    primitives.push(surface(bar_rect, 1.5, accent, z));

    // 3. 测量各行真实 CJK 安全行高。
    let primary_h = hud_measured_line_height(
        text_ctx.as_deref_mut(),
        &layout.primary_label,
        DRAG_HUD_PRIMARY_FONT_SIZE,
        500,
    );
    let has_secondary = !secondary_glyphs.is_empty() || layout.secondary_label.is_some();
    let secondary_h = has_secondary.then(|| {
        hud_measured_line_height(
            text_ctx.as_deref_mut(),
            layout.secondary_label.as_deref().unwrap_or(""),
            DRAG_HUD_SECONDARY_FONT_SIZE,
            400,
        )
    });
    let has_hints = layout.key_hints_label.is_some();
    let hints_h = has_hints.then(|| {
        hud_measured_line_height(
            text_ctx.as_deref_mut(),
            layout.key_hints_label.as_deref().unwrap_or(""),
            DRAG_HUD_HINTS_FONT_SIZE,
            400,
        )
    });

    // 4. 可选底部 `HoldGate` 进度条（仅当剩余高度仍足以完整容纳主行时发射，避免挤压裁切主行）。
    let mut progress_reserved_h = 0.0_f32;
    if let Some(progress) = layout.hold_progress {
        let track_w = (rect.size.x - DRAG_HUD_PAD_X * 2.0).max(0.0);
        let needed_progress_h = DRAG_HUD_PROGRESS_HEIGHT + 5.0;
        if track_w > 4.0 && rect.size.y >= primary_h + needed_progress_h + DRAG_HUD_MIN_PAD_Y * 2.0
        {
            let track_rect = Rect::new(
                rect.origin.x + DRAG_HUD_PAD_X,
                rect.max().y - DRAG_HUD_PROGRESS_HEIGHT - 3.0,
                track_w,
                DRAG_HUD_PROGRESS_HEIGHT,
            );
            primitives.push(surface(track_rect, 1.5, tokens.progress_track, z));
            let fill_w = (track_w * progress.clamp(0.0, 1.0)).max(0.0);
            if fill_w > 0.5 {
                let fill_rect = Rect::new(
                    track_rect.origin.x,
                    track_rect.origin.y,
                    fill_w,
                    DRAG_HUD_PROGRESS_HEIGHT,
                );
                primitives.push(surface(fill_rect, 1.5, tokens.progress_fill, z));
            }
            progress_reserved_h = needed_progress_h;
        }
    }

    // 5. 按信息优先级（主行 > 次级说明 > 按键提示）动态决定显示行集，容器受限时逐级折叠次要行。
    let avail_h = (rect.size.y - progress_reserved_h).max(0.0);
    let min_pad_2 = DRAG_HUD_MIN_PAD_Y * 2.0;
    let (primary_slot, secondary_slot, hints_slot) =
        if let (Some(sh), Some(hh)) = (secondary_h, hints_h) {
            let block_3 = primary_h + DRAG_HUD_ROW_GAP + sh + DRAG_HUD_HINTS_SEP_GAP + hh;
            let block_2 = primary_h + DRAG_HUD_ROW_GAP + sh;
            if avail_h >= block_3 + min_pad_2 {
                let p_y = rect.origin.y + (avail_h - block_3) * 0.5;
                let s_y = p_y + primary_h + DRAG_HUD_ROW_GAP;
                let sep_y = s_y + sh + (DRAG_HUD_HINTS_SEP_GAP - 1.0) * 0.5;
                let h_y = s_y + sh + DRAG_HUD_HINTS_SEP_GAP;
                (
                    Some((p_y, primary_h)),
                    Some((s_y, sh)),
                    Some((sep_y, h_y, hh)),
                )
            } else if avail_h >= block_2 + min_pad_2 {
                let p_y = rect.origin.y + (avail_h - block_2) * 0.5;
                let s_y = p_y + primary_h + DRAG_HUD_ROW_GAP;
                (Some((p_y, primary_h)), Some((s_y, sh)), None)
            } else if avail_h >= primary_h {
                let p_y = rect.origin.y + (avail_h - primary_h) * 0.5;
                (Some((p_y, primary_h)), None, None)
            } else {
                (None, None, None)
            }
        } else if let Some(sh) = secondary_h {
            let block_2 = primary_h + DRAG_HUD_ROW_GAP + sh;
            if avail_h >= block_2 + min_pad_2 {
                let p_y = rect.origin.y + (avail_h - block_2) * 0.5;
                let s_y = p_y + primary_h + DRAG_HUD_ROW_GAP;
                (Some((p_y, primary_h)), Some((s_y, sh)), None)
            } else if avail_h >= primary_h {
                let p_y = rect.origin.y + (avail_h - primary_h) * 0.5;
                (Some((p_y, primary_h)), None, None)
            } else {
                (None, None, None)
            }
        } else if let Some(hh) = hints_h {
            let block_2 = primary_h + DRAG_HUD_HINTS_SEP_GAP + hh;
            if avail_h >= block_2 + min_pad_2 {
                let p_y = rect.origin.y + (avail_h - block_2) * 0.5;
                let sep_y = p_y + primary_h + (DRAG_HUD_HINTS_SEP_GAP - 1.0) * 0.5;
                let h_y = p_y + primary_h + DRAG_HUD_HINTS_SEP_GAP;
                (Some((p_y, primary_h)), None, Some((sep_y, h_y, hh)))
            } else if avail_h >= primary_h {
                let p_y = rect.origin.y + (avail_h - primary_h) * 0.5;
                (Some((p_y, primary_h)), None, None)
            } else {
                (None, None, None)
            }
        } else if avail_h >= primary_h {
            let p_y = rect.origin.y + (avail_h - primary_h) * 0.5;
            (Some((p_y, primary_h)), None, None)
        } else {
            (None, None, None)
        };

    // 6. 可选 `+ Copy` 角标（与主行垂直对齐，且不越出胶囊边界）。
    let mut badge_reserved_w = 0.0_f32;
    if let (Some(badge), Some((p_y, p_h))) = (&layout.badge_label, primary_slot) {
        let badge_w = (estimate_text_width(badge, 6.8, 11.0) + 12.0).clamp(44.0, 96.0);
        let badge_h = 18.0_f32.min(p_h).min((rect.size.y - 4.0).max(12.0));
        if rect.size.x > badge_w + DRAG_HUD_PAD_X * 2.0 + 24.0 {
            let badge_y = (p_y + (p_h - badge_h) * 0.5).clamp(
                rect.origin.y + 2.0,
                (rect.max().y - badge_h - 2.0).max(rect.origin.y),
            );
            let badge_rect = Rect::new(
                rect.max().x - DRAG_HUD_PAD_X - badge_w,
                badge_y,
                badge_w,
                badge_h,
            );
            primitives.push(surface(
                badge_rect,
                DRAG_COUNT_BADGE_CORNER_RADIUS.min(badge_h * 0.5),
                tokens.badge_bg,
                z,
            ));
            if let Some(ctx) = text_ctx.as_mut() {
                let shaped = ctx.shape_line_ellipsized(
                    badge,
                    badge_rect,
                    DRAG_HUD_SECONDARY_FONT_SIZE,
                    600,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(
                    &shaped,
                    tokens.badge_text,
                    z,
                    &mut primitives,
                    &mut payloads,
                );
            }
            badge_reserved_w = badge_w + 8.0;
        }
    }

    // 7. 发射前置 Fluent 语义图标、主文案、次级说明与底部按键提示行字形（折叠掉的行不发射分隔线与字形）。
    let text_x = rect.origin.x + DRAG_HUD_PAD_X + 2.0;
    let mut icon_reserved_w = 0.0_f32;
    if let (Some(fluent_icon), Some((p_y, p_h))) = (layout.icon, primary_slot) {
        let icon_span = DRAG_HUD_ICON_SIZE + DRAG_HUD_ICON_GAP;
        if rect.size.x > DRAG_HUD_PAD_X * 2.0 + icon_span + badge_reserved_w + 16.0 {
            let icon_rect = Rect::new(text_x, p_y, DRAG_HUD_ICON_SIZE, p_h);
            let icon_color = if layout.tone == DragHudTone::Neutral {
                tokens.primary_text
            } else {
                accent
            };
            icons.push(IconDrawCommand::centered(
                IconSource::fluent(fluent_icon),
                icon_rect,
                DRAG_HUD_ICON_SIZE,
                IconRenderOptions::new(icon_color).with_z(z),
            ));
            icon_reserved_w = icon_span;
        }
    }
    let primary_text_x = text_x + icon_reserved_w;
    let primary_w =
        (rect.size.x - DRAG_HUD_PAD_X * 2.0 - 2.0 - icon_reserved_w - badge_reserved_w).max(0.0);
    let secondary_w = (rect.size.x - DRAG_HUD_PAD_X * 2.0 - 2.0).max(0.0);

    if !primary_glyphs.is_empty() {
        glyphs(
            primary_glyphs,
            tokens.primary_text,
            z,
            &mut primitives,
            &mut payloads,
        );
    } else if let (Some((p_y, p_h)), Some(ctx)) = (primary_slot, text_ctx.as_mut()) {
        if primary_w > 4.0 {
            let primary_rect = Rect::new(primary_text_x, p_y, primary_w, p_h);
            let shaped = ctx.shape_line_ellipsized(
                &layout.primary_label,
                primary_rect,
                DRAG_HUD_PRIMARY_FONT_SIZE,
                500,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &shaped,
                tokens.primary_text,
                z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    if !secondary_glyphs.is_empty() {
        if secondary_slot.is_some() {
            glyphs(
                secondary_glyphs,
                tokens.secondary_text,
                z,
                &mut primitives,
                &mut payloads,
            );
        }
    } else if let (Some((s_y, s_h)), Some(secondary), Some(ctx)) = (
        secondary_slot,
        layout.secondary_label.as_deref(),
        text_ctx.as_mut(),
    ) {
        if secondary_w > 4.0 {
            let secondary_rect = Rect::new(text_x, s_y, secondary_w, s_h);
            let shaped = ctx.shape_line_ellipsized(
                secondary,
                secondary_rect,
                DRAG_HUD_SECONDARY_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &shaped,
                tokens.secondary_text,
                z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    if let (Some((sep_y, h_y, h_h)), Some(hints_text)) =
        (hints_slot, layout.key_hints_label.as_deref())
    {
        if secondary_w > 4.0 {
            let sep_rect = Rect::new(text_x, sep_y, secondary_w, 1.0);
            primitives.push(surface(sep_rect, 0.0, Token::DIVIDER, z));
            if let Some(ctx) = text_ctx.as_mut() {
                let hints_rect = Rect::new(text_x, h_y, secondary_w, h_h);
                let shaped = ctx.shape_line_ellipsized(
                    hints_text,
                    hints_rect,
                    DRAG_HUD_HINTS_FONT_SIZE,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                );
                glyphs(
                    &shaped,
                    tokens.secondary_text,
                    z,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
    .with_surface(chrome)
}

/// Default cursor avoidance offset for [`DragCompositeLayout`] in logical dp.
pub const DRAG_COMPOSITE_CURSOR_OFFSET: Vec2 = Vec2::new(14.0, 14.0);

/// Default vertical gap between the drag preview body and the HUD capsule (`6.0..=8.0` dp).
pub const DRAG_COMPOSITE_HUD_GAP_DP: f32 = 8.0;

/// Minimum allowed vertical gap between the drag preview body and the HUD capsule.
pub const DRAG_COMPOSITE_HUD_MIN_GAP_DP: f32 = 6.0;

/// Maximum allowed vertical gap between the drag preview body and the HUD capsule.
pub const DRAG_COMPOSITE_HUD_MAX_GAP_DP: f32 = 8.0;

/// Horizontal gap between the preview body's top-right outer edge and the count badge.
pub const DRAG_COUNT_BADGE_GAP_DP: f32 = 4.0;

/// Logical height of the multi-selection count badge pill.
pub const DRAG_COUNT_BADGE_HEIGHT_DP: f32 = 20.0;

/// 多选计数微标签的最小逻辑宽度。
pub const DRAG_COUNT_BADGE_MIN_WIDTH_DP: f32 = 22.0;
/// 多选计数微标签圆角半径（严格收口为 `4.0dp` 圆角微标签，禁止全圆药丸）。
pub const DRAG_COUNT_BADGE_CORNER_RADIUS: f32 = 4.0;

/// Maximum exact count displayed before switching to `"9999+"`.
pub const DRAG_COUNT_BADGE_MAX_DISPLAY: usize = 9999;

/// Default outer shadow padding around the composite envelope for ghost window bounds.
pub const DRAG_COMPOSITE_SHADOW_PAD_DP: f32 = 12.0;

/// Placement side of the `DragFeedbackHud` capsule relative to the drag preview body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragHudPlacement {
    /// Default placement directly below the drag preview body.
    BelowPreview,
    /// Flipped placement directly above the drag preview body near the bottom of `work_area`.
    AbovePreview,
    /// Fallback side placement beside the drag preview body when vertical work area is constrained.
    BesidePreview,
}

/// Active screen quadrant of [`DragCompositeLayout`] relative to the cursor hotspot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragCompositeQuadrant {
    /// Default quadrant: right of and below the cursor.
    BottomRight,
    /// Flipped horizontally: left of and below the cursor.
    BottomLeft,
    /// Flipped vertically: right of and above the cursor.
    TopRight,
    /// Flipped both horizontally and vertically: left of and above the cursor.
    TopLeft,
}

/// Layout geometry and label for the multi-selection count badge (`total_count >= 2`).
#[derive(Clone, Debug, PartialEq)]
pub struct DragCountBadgeLayout {
    /// Exact non-overlapping rectangle attached to the top-right outer edge of the preview body.
    pub rect: Rect,
    /// Formatted badge text (`"2"`..=`"9999"`, or `"9999+"` when exceeding 4 digits).
    pub label: String,
    /// Original total selection count.
    pub count: usize,
}

/// Configuration parameters for [`DragCompositeLayout::solve`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragCompositeLayoutConfig {
    /// Avoidance offset from the cursor hotspot in logical dp.
    pub cursor_offset: Vec2,
    /// Vertical gap between the preview body and the HUD capsule (clamped to `6.0..=8.0` dp).
    pub hud_gap_dp: f32,
    /// Horizontal gap between the preview body's right edge and the count badge.
    pub badge_gap_dp: f32,
    /// Logical height of the count badge pill.
    pub badge_height_dp: f32,
    /// Outer shadow margin added to `envelope_rect` to form `window_bounds`.
    pub shadow_pad_dp: f32,
}

impl Default for DragCompositeLayoutConfig {
    fn default() -> Self {
        Self {
            cursor_offset: DRAG_COMPOSITE_CURSOR_OFFSET,
            hud_gap_dp: DRAG_COMPOSITE_HUD_GAP_DP,
            badge_gap_dp: DRAG_COUNT_BADGE_GAP_DP,
            badge_height_dp: DRAG_COUNT_BADGE_HEIGHT_DP,
            shadow_pad_dp: DRAG_COMPOSITE_SHADOW_PAD_DP,
        }
    }
}

/// Unified non-overlapping layout for a drag preview body, optional multi-selection count badge,
/// and `DragFeedbackHud` capsule inside a monitor `work_area`.
#[derive(Clone, Debug, PartialEq)]
pub struct DragCompositeLayout {
    /// Geometry of the drag preview body.
    pub preview_rect: Rect,
    /// Optional multi-selection count badge (`Some` when `total_count >= 2`).
    pub count_badge: Option<DragCountBadgeLayout>,
    /// Geometry of the `DragFeedbackHud` capsule.
    pub hud_rect: Rect,
    /// Compiled HUD layout metadata.
    pub hud_layout: DragFeedbackHudLayout,
    /// Whether the HUD sits below or above the preview body.
    pub hud_placement: DragHudPlacement,
    /// Resolved quadrant relative to the cursor.
    pub quadrant: DragCompositeQuadrant,
    /// Tight union of `preview_rect`, `count_badge.rect` (if any), and `hud_rect`.
    pub envelope_rect: Rect,
    /// Recommended ghost window bounds (`envelope_rect` inflated by shadow padding, clamped to `work_area`).
    pub window_bounds: Rect,
    /// Base Z-order for the drag preview body.
    pub preview_z: u16,
    /// Z-order for the count badge (strictly above `preview_z`).
    pub badge_z: u16,
    /// Z-order for the `DragFeedbackHud` capsule (strictly above both preview and badge).
    pub hud_z: u16,
}

/// Visual source for the drag preview body emitted by [`emit_drag_composite`].
#[derive(Clone, Copy, Debug)]
pub enum DragPreviewSource<'a> {
    /// External GPU texture slot (e.g. a [`SharedSnapshotTexture`](unbound_gpu::SharedSnapshotTexture)
    /// registered via `Renderer::register_external_texture`).
    ///
    /// # Color-Space Contract
    /// Only hardware sRGB (`B8G8R8A8_SRGB`) textures are accepted here: `emit_drag_composite`
    /// unconditionally sets `IMAGE_FLAG_LINEAR_SOURCE` so the fragment shader skips a second
    /// `srgb_to_linear` decode. Passing a non-sRGB texture would brighten the drag preview.
    Texture {
        /// External texture bindless slot returned by `register_external_texture`.
        tex_slot: u32,
        /// Normalized UV rectangle `[u0, v0, u1, v1]`.
        uv_rect: [f32; 4],
        /// Corner radius in logical dp.
        corner_radius: f32,
        /// Preview opacity multiplier in `0.0..=1.0`.
        opacity: f32,
    },
    /// Direct inline replay of a composed [`DragSnapshotComposite`] for single-window paths.
    Snapshot(&'a DragSnapshotComposite),
}

/// Formats the multi-selection count badge string (`None` for `<= 1`, exact up to `9999`, `"9999+"` above).
#[must_use]
pub fn format_drag_count_badge(total_count: usize) -> Option<String> {
    if total_count <= 1 {
        None
    } else if total_count <= DRAG_COUNT_BADGE_MAX_DISPLAY {
        Some(total_count.to_string())
    } else {
        Some("9999+".to_owned())
    }
}

fn shift_gpu_clip(mut clip: GpuClipNode, offset: Vec2) -> GpuClipNode {
    clip.aabb_clip[0] += offset.x;
    clip.aabb_clip[2] += offset.x;
    clip.aabb_clip[1] += offset.y;
    clip.aabb_clip[3] += offset.y;
    if unbound_gpu::is_finite_rounded_clip(clip.rounded_clip_0) {
        clip.rounded_clip_0[0] += offset.x;
        clip.rounded_clip_0[1] += offset.y;
    }
    if unbound_gpu::is_finite_rounded_clip(clip.rounded_clip_1) {
        clip.rounded_clip_1[0] += offset.x;
        clip.rounded_clip_1[1] += offset.y;
    }
    clip
}

impl DragCompositeLayout {
    /// Solves a non-overlapping four-quadrant layout for the drag preview body, optional
    /// multi-selection count badge (`total_count >= 2`), and `DragFeedbackHud` capsule within `work_area`.
    #[must_use]
    pub fn solve(
        cursor: Vec2,
        work_area: Rect,
        preview_size: Vec2,
        total_count: usize,
        hud_spec: &DragFeedbackHudSpec,
        config: &DragCompositeLayoutConfig,
        z_base: u16,
    ) -> Self {
        let ox = config.cursor_offset.x.abs().max(4.0);
        let oy = config.cursor_offset.y.abs().max(4.0);
        let hud_gap = config
            .hud_gap_dp
            .clamp(DRAG_COMPOSITE_HUD_MIN_GAP_DP, DRAG_COMPOSITE_HUD_MAX_GAP_DP);
        let badge_gap = config.badge_gap_dp.max(2.0);
        let badge_h = config.badge_height_dp.max(16.0);

        let has_work_area = work_area.size.x > 0.0 && work_area.size.y > 0.0;
        let max_area_w = if has_work_area {
            work_area.size.x.max(1.0)
        } else {
            f32::INFINITY
        };
        let max_area_h = if has_work_area {
            work_area.size.y.max(1.0)
        } else {
            f32::INFINITY
        };

        let preview_w = preview_size.x.max(1.0).min(max_area_w);
        let preview_h = preview_size.y.max(1.0).min(max_area_h);

        let badge_label = format_drag_count_badge(total_count);
        let badge_dims = badge_label.as_ref().map(|label| {
            let w = (label.chars().count() as f32 * 7.2 + 12.0)
                .max(DRAG_COUNT_BADGE_MIN_WIDTH_DP)
                .min(max_area_w);
            (w, badge_h.min(max_area_h))
        });

        let hud_layout = build_drag_hud_layout(hud_spec);
        let hud_w = hud_layout.preferred_size.x.max(1.0).min(max_area_w);
        let hud_h = hud_layout.preferred_size.y.max(1.0).min(max_area_h);

        // Horizontal envelope relative to `preview_x` so centered HUD and right-edge badge stay inside `work_area`.
        let hud_half_overhang = ((hud_w - preview_w) * 0.5).max(0.0);
        let badge_ext = badge_dims.map_or(0.0, |(bw, _)| badge_gap + bw);
        let left_ext = hud_half_overhang;
        let right_ext = preview_w + hud_half_overhang.max(badge_ext);

        let (preview_x, flipped_x) = if !has_work_area {
            (cursor.x + ox + left_ext, false)
        } else {
            let right_candidate = cursor.x + ox + left_ext;
            if right_candidate + right_ext <= work_area.max().x {
                (right_candidate, false)
            } else {
                let left_candidate = cursor.x - ox - right_ext;
                let min_px = work_area.origin.x + left_ext;
                let max_px = (work_area.max().x - right_ext).max(min_px);
                (left_candidate.clamp(min_px, max_px), true)
            }
        };

        // 确保垂直净空同时越过 `preview_h` 与 `badge_h`。
        let body_span_h = preview_h.max(badge_dims.map_or(0.0, |(_, bh)| bh));
        let total_v_span = body_span_h + hud_gap + hud_h;

        let mut vertical_constrained = false;
        let (preview_y, mut hud_y, mut hud_placement, flipped_y) = if !has_work_area {
            let py = cursor.y + oy;
            (
                py,
                py + body_span_h + hud_gap,
                DragHudPlacement::BelowPreview,
                false,
            )
        } else {
            let bottom_candidate_py = cursor.y + oy;
            let bottom_candidate_hy = bottom_candidate_py + body_span_h + hud_gap;
            if bottom_candidate_hy + hud_h <= work_area.max().y {
                (
                    bottom_candidate_py,
                    bottom_candidate_hy,
                    DragHudPlacement::BelowPreview,
                    false,
                )
            } else {
                // 底部空间不足时翻转至光标上方，HUD 同步翻转到预览卡片上方。
                let top_candidate_py = cursor.y - oy - body_span_h;
                let top_candidate_hy = top_candidate_py - hud_gap - hud_h;
                if top_candidate_hy >= work_area.origin.y {
                    (
                        top_candidate_py,
                        top_candidate_hy,
                        DragHudPlacement::AbovePreview,
                        true,
                    )
                } else {
                    // 工作区高度足以容纳垂直组合但上下常规候选均越界：夹紧在工作区内并保持上方零重叠。
                    let min_py = work_area.origin.y + hud_h + hud_gap;
                    let max_py = work_area.max().y - body_span_h;
                    if min_py <= max_py {
                        let py = top_candidate_py.clamp(min_py, max_py);
                        let hy = py - hud_gap - hud_h;
                        (py, hy, DragHudPlacement::AbovePreview, true)
                    } else {
                        // 垂直视口极端受限（`work_area.size.y < total_v_span`）：
                        // 严禁把 `hud_y` 反推回 `preview_rect` 内部，后续优先尝试水平侧方放置，
                        // 若水平亦不足则保持上下安全间距绝不重叠。
                        vertical_constrained = true;
                        let clamped_py = (cursor.y - body_span_h * 0.5).clamp(
                            work_area.origin.y,
                            (work_area.max().y - body_span_h).max(work_area.origin.y),
                        );
                        (
                            clamped_py,
                            clamped_py + body_span_h + hud_gap,
                            DragHudPlacement::BelowPreview,
                            total_v_span > work_area.size.y,
                        )
                    }
                }
            }
        };

        let mut preview_rect = Rect::new(preview_x, preview_y, preview_w, preview_h);

        let mut count_badge = badge_label.zip(badge_dims).map(|(label, (bw, bh))| {
            let mut bx = preview_rect.max().x + badge_gap;
            if has_work_area && bx + bw > work_area.max().x {
                // 优先将预览主体左移，使多选角标严格位于 `preview_rect` 外侧且留在 `work_area` 内。
                let max_bx = (work_area.max().x - bw).max(work_area.origin.x);
                let shift_left = (bx - max_bx).max(0.0);
                if preview_rect.origin.x - shift_left >= work_area.origin.x {
                    preview_rect.origin.x -= shift_left;
                    bx = preview_rect.max().x + badge_gap;
                } else if preview_rect.origin.x - badge_gap - bw >= work_area.origin.x {
                    // 右侧无法容纳时翻转至预览左侧安全间距处，绝不压入 `preview_rect` 内部。
                    bx = preview_rect.origin.x - badge_gap - bw;
                } else {
                    // 极窄视口也保持 `badge_gap` 分离，禁止几何重叠。
                    bx = preview_rect.max().x + badge_gap;
                }
            }
            let by = if has_work_area {
                preview_rect.origin.y.clamp(
                    work_area.origin.y,
                    (work_area.max().y - bh).max(work_area.origin.y),
                )
            } else {
                preview_rect.origin.y
            };
            DragCountBadgeLayout {
                rect: Rect::new(bx, by, bw, bh),
                label,
                count: total_count,
            }
        });

        let hud_x = if vertical_constrained && has_work_area {
            let body_min_x = count_badge.as_ref().map_or(preview_rect.origin.x, |b| {
                preview_rect.origin.x.min(b.rect.origin.x)
            });
            let body_max_x = count_badge.as_ref().map_or(preview_rect.max().x, |b| {
                preview_rect.max().x.max(b.rect.max().x)
            });
            let body_span_w = body_max_x - body_min_x;
            let side_hud_y = (preview_rect.origin.y + (body_span_h - hud_h) * 0.5).clamp(
                work_area.origin.y,
                (work_area.max().y - hud_h).max(work_area.origin.y),
            );

            if body_max_x + hud_gap + hud_w <= work_area.max().x {
                // 优先放置在预览/角标右侧安全间距处。
                hud_y = side_hud_y;
                hud_placement = DragHudPlacement::BesidePreview;
                body_max_x + hud_gap
            } else if body_min_x - hud_gap - hud_w >= work_area.origin.x {
                // 右侧空间不足时翻转至预览/角标左侧安全间距处。
                hud_y = side_hud_y;
                hud_placement = DragHudPlacement::BesidePreview;
                body_min_x - hud_gap - hud_w
            } else if body_span_w + hud_gap + hud_w <= work_area.size.x {
                // 整体左移至 `work_area` 左边界，为右侧 HUD 腾出完整水平空间。
                let shift = body_min_x - work_area.origin.x;
                preview_rect.origin.x -= shift;
                if let Some(badge) = count_badge.as_mut() {
                    badge.rect.origin.x -= shift;
                }
                let shifted_body_max_x = body_max_x - shift;
                hud_y = side_hud_y;
                hud_placement = DragHudPlacement::BesidePreview;
                shifted_body_max_x + hud_gap
            } else {
                // 极窄且极矮视口：保持与预览主体垂直分离（选择可用余量更大的一侧），绝不反推重叠。
                let space_above = preview_rect.origin.y - work_area.origin.y;
                let space_below = work_area.max().y - (preview_rect.origin.y + body_span_h);
                if space_above > space_below {
                    hud_y = preview_rect.origin.y - hud_gap - hud_h;
                    hud_placement = DragHudPlacement::AbovePreview;
                } else {
                    hud_y = preview_rect.origin.y + body_span_h + hud_gap;
                    hud_placement = DragHudPlacement::BelowPreview;
                }
                let ideal_hud_x = preview_rect.origin.x + (preview_rect.size.x - hud_w) * 0.5;
                let max_hx = (work_area.max().x - hud_w).max(work_area.origin.x);
                ideal_hud_x.clamp(work_area.origin.x, max_hx)
            }
        } else {
            // 水平居中对齐 `preview_rect`，再夹紧于 `work_area` 内。
            let ideal_hud_x = preview_rect.origin.x + (preview_rect.size.x - hud_w) * 0.5;
            if has_work_area {
                let max_hx = (work_area.max().x - hud_w).max(work_area.origin.x);
                ideal_hud_x.clamp(work_area.origin.x, max_hx)
            } else {
                ideal_hud_x
            }
        };
        let hud_rect = Rect::new(hud_x, hud_y, hud_w, hud_h);

        let quadrant = match (flipped_x, flipped_y) {
            (false, false) => DragCompositeQuadrant::BottomRight,
            (true, false) => DragCompositeQuadrant::BottomLeft,
            (false, true) => DragCompositeQuadrant::TopRight,
            (true, true) => DragCompositeQuadrant::TopLeft,
        };

        let mut envelope_rect = preview_rect.union(&hud_rect);
        if let Some(badge) = &count_badge {
            envelope_rect = envelope_rect.union(&badge.rect);
        }

        let shadow_pad = config.shadow_pad_dp.max(0.0);
        let inflated = envelope_rect.inflate(shadow_pad);
        let window_bounds = if has_work_area {
            let clamped = inflated.intersect(&work_area);
            if clamped.is_empty() {
                envelope_rect
            } else {
                clamped
            }
        } else {
            inflated
        };

        // Reserve z_base..=z_base+1 for preview, z_base+2 for badge, and z_base+4 for HUD.
        let preview_z = z_base;
        let badge_z = z_base.saturating_add(2);
        let hud_z = z_base.saturating_add(4);

        Self {
            preview_rect,
            count_badge,
            hud_rect,
            hud_layout,
            hud_placement,
            quadrant,
            envelope_rect,
            window_bounds,
            preview_z,
            badge_z,
            hud_z,
        }
    }

    /// Convenience solver taking a [`DragSnapshotComposite`] directly.
    #[must_use]
    pub fn from_snapshot(
        cursor: Vec2,
        work_area: Rect,
        snapshot: &DragSnapshotComposite,
        total_count: usize,
        hud_spec: &DragFeedbackHudSpec,
        config: &DragCompositeLayoutConfig,
        z_base: u16,
    ) -> Self {
        Self::solve(
            cursor,
            work_area,
            snapshot.envelope_size,
            total_count,
            hud_spec,
            config,
            z_base,
        )
    }

    /// Multi-monitor solver selecting the active `work_area` containing or nearest to `cursor`.
    #[must_use]
    pub fn solve_multi_monitor(
        cursor: Vec2,
        monitor_bounds: &[Rect],
        preview_size: Vec2,
        total_count: usize,
        hud_spec: &DragFeedbackHudSpec,
        config: &DragCompositeLayoutConfig,
        z_base: u16,
    ) -> Self {
        let work_area = select_monitor_bounds(cursor, monitor_bounds)
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 0.0, 0.0));
        Self::solve(
            cursor,
            work_area,
            preview_size,
            total_count,
            hud_spec,
            config,
            z_base,
        )
    }
}

/// Emits non-interactive GPU primitives for the entire drag composite
/// (preview texture or inline snapshot + optional multi-selection count badge + `DragFeedbackHud`).
#[must_use]
pub fn emit_drag_composite(
    source: DragPreviewSource<'_>,
    hud_spec: &DragFeedbackHudSpec,
    layout: &DragCompositeLayout,
    tokens: DragHudTokens,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    emit_drag_composite_with_surface_override(source, hud_spec, layout, tokens, text_ctx, None)
}

/// 发射拖拽复合体（预览 + 角标 + HUD），并支持对胶囊底板施加 [`SurfaceOverride`]。
#[must_use]
pub fn emit_drag_composite_with_surface_override(
    source: DragPreviewSource<'_>,
    hud_spec: &DragFeedbackHudSpec,
    layout: &DragCompositeLayout,
    tokens: DragHudTokens,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    surface_override: Option<SurfaceOverride>,
) -> WidgetOutput {
    let mut primitives = Vec::new();
    let mut payloads = Vec::new();
    let mut clips = Vec::new();
    let mut transforms = Vec::new();

    // 1. Emit preview body at `layout.preview_z` (or `preview_z..=preview_z+1` for snapshots).
    match source {
        DragPreviewSource::Texture {
            tex_slot,
            uv_rect,
            corner_radius,
            opacity,
        } => {
            let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
            // `DragProxy` 外部快照纹理为硬件 sRGB（`B8G8R8A8_SRGB`），须置位
            // `IMAGE_FLAG_LINEAR_SOURCE` 避免 `uber.frag` 二次 `srgb_to_linear` 压暗。
            payloads.push(
                GpuPayload::image_sampled(
                    [uv_rect[0], uv_rect[1]],
                    [uv_rect[2], uv_rect[3]],
                    ImageChannelMask::Rgba,
                    true,
                    ExternalTextureFilter::Linear,
                    false,
                )
                .with_image_linear_source(true),
            );
            let mut prim = instance(
                layout.preview_rect,
                [corner_radius.max(0.0); 4],
                Token::NONE,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Image,
                SubElement::Content,
                layout.preview_z,
            );
            prim.border_token_or_tex = tex_slot;
            prim.extra_payload_idx = payload_idx;
            let alpha = if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                1.0
            };
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(layout.preview_z, alpha);
            primitives.push(prim);
        }
        DragPreviewSource::Snapshot(composite) => {
            let offset = layout.preview_rect.origin;
            let payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
            payloads.extend_from_slice(&composite.payloads);

            let clip_base = u32::try_from(clips.len()).unwrap_or(CLIP_NONE - 1);
            for &clip in &composite.clips {
                clips.push(shift_gpu_clip(clip, offset));
            }

            // `DragSnapshotComposite::transforms[0]` is IDENTITY; `WidgetOutput::transforms` is 1-based.
            let tf_base = u32::try_from(transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK);
            for tf in composite.transforms.iter().skip(1) {
                let mut shifted = *tf;
                shifted.translation[0] += offset.x;
                shifted.translation[1] += offset.y;
                transforms.push(shifted);
            }

            let z_lo = u32::from(layout.preview_z);
            let z_hi = u32::from(layout.preview_z.saturating_add(1));
            for src_prim in &composite.primitives {
                let mut prim = *src_prim;
                let raw_tf = prim.transform_index();
                if raw_tf == 0 {
                    prim.local_pos[0] += offset.x;
                    prim.local_pos[1] += offset.y;
                } else {
                    let anim_bit = prim.transform_idx & TRANSFORM_ANIMATED_BIT;
                    let mapped = tf_base.saturating_add(raw_tf) & TRANSFORM_INDEX_MASK;
                    prim.transform_idx = anim_bit | mapped;
                }

                if prim.clip_idx != CLIP_NONE {
                    prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
                }
                if WidgetOutput::primitive_uses_payload(&prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }

                let src_z = u32::from((prim.z_and_opacity >> 16) as u16);
                let mapped_z = z_lo + ((src_z * (z_hi - z_lo)) / 65535);
                let src_alpha = f32::from((prim.z_and_opacity & 0xFFFF) as u16) / 65535.0;
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                    u16::try_from(mapped_z.min(65535)).unwrap_or(layout.preview_z),
                    src_alpha,
                );
                primitives.push(prim);
            }
        }
    }

    // 2. 在多选（`total_count >= 2`）时于右上外缘绘制 `4.0dp` 圆角高对比计数微标签。
    if let Some(badge) = &layout.count_badge {
        let radius = DRAG_COUNT_BADGE_CORNER_RADIUS.min(badge.rect.size.y * 0.5);
        primitives.push(outlined(
            badge.rect,
            radius,
            tokens.badge_bg,
            tokens.bg,
            1.5,
            4.0,
            layout.badge_z,
        ));
        if let Some(ctx) = text_ctx.as_deref_mut() {
            let shaped = ctx.shape_line_ellipsized(
                &badge.label,
                badge.rect,
                11.0,
                600,
                AlignX::Center,
                AlignY::Middle,
            );
            glyphs(
                &shaped,
                tokens.badge_text,
                layout.badge_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 3. Emit `DragFeedbackHud` capsule at `layout.hud_z` (strictly higher than preview and badge).
    let hud_out = emit_drag_feedback_hud_with_surface_override(
        hud_spec,
        layout.hud_rect,
        tokens,
        &[],
        &[],
        text_ctx,
        layout.hud_z,
        surface_override,
    );
    let hud_payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
    payloads.extend_from_slice(&hud_out.payloads);
    for mut prim in hud_out.primitives {
        if WidgetOutput::primitive_uses_payload(&prim) {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(hud_payload_base);
        }
        primitives.push(prim);
    }

    WidgetOutput {
        primitives,
        payloads,
        icons: hud_out.icons,
        clips,
        transforms,
        surfaces: hud_out.surfaces,
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

/// Owned visual source for [`DragCompositeWidget`] so transparent `DragProxy` windows and
/// in-window overlays can render through standard [`UiWidget`] with full [`TextCtx`] shaping.
#[derive(Clone, Debug)]
pub enum DragCompositePreview {
    /// No preview body (renders optional multi-selection count badge + `DragFeedbackHud` only).
    None,
    /// External GPU texture slot registered on the active renderer.
    Texture {
        /// External texture bindless slot returned by `register_external_texture`.
        tex_slot: u32,
        /// Normalized UV rectangle `[u0, v0, u1, v1]`.
        uv_rect: [f32; 4],
        /// Corner radius in logical dp.
        corner_radius: f32,
        /// Preview opacity multiplier in `0.0..=1.0`.
        opacity: f32,
    },
    /// Shared inline primitive snapshot replayed verbatim in the drag proxy surface.
    Snapshot(Arc<DragSnapshotComposite>),
}

/// Standard [`UiWidget`] carrier for a standalone `DragFeedbackHud` capsule with full [`TextCtx`] shaping.
#[derive(Clone, Debug)]
pub struct DragFeedbackHudWidget {
    /// Unified drag feedback specification.
    pub spec: DragFeedbackHudSpec,
    /// Theme tokens used to color the capsule.
    pub tokens: DragHudTokens,
    /// Base Z-order for emitted primitives.
    pub z: u16,
    /// 可选局部表面材质覆写（跨窗幽灵窗场景设为 `SurfaceOverride::Style(SurfaceStyle::Translucent)`）。
    pub surface_override: Option<SurfaceOverride>,
}

impl DragFeedbackHudWidget {
    /// Creates a `DragFeedbackHudWidget` with standard tokens.
    #[must_use]
    pub fn new(spec: DragFeedbackHudSpec, z: u16) -> Self {
        Self {
            spec,
            tokens: DragHudTokens::standard(),
            z,
            surface_override: None,
        }
    }

    /// 附加局部表面材质覆写逃生舱。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 附加可选局部表面材质覆写逃生舱。
    #[must_use]
    pub const fn with_surface_override_opt(
        mut self,
        surface_override: Option<SurfaceOverride>,
    ) -> Self {
        self.surface_override = surface_override;
        self
    }
}

impl UiWidget for DragFeedbackHudWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let layout = build_drag_hud_layout(&self.spec);
        let p_h = hud_measured_line_height(
            Some(text_ctx),
            &layout.primary_label,
            DRAG_HUD_PRIMARY_FONT_SIZE,
            500,
        );
        let s_h = layout.secondary_label.as_deref().map(|s| {
            hud_measured_line_height(Some(text_ctx), s, DRAG_HUD_SECONDARY_FONT_SIZE, 400)
        });
        let h_h = layout
            .key_hints_label
            .as_deref()
            .map(|k| hud_measured_line_height(Some(text_ctx), k, DRAG_HUD_HINTS_FONT_SIZE, 400));
        let progress_h = if layout.hold_progress.is_some() {
            DRAG_HUD_PROGRESS_HEIGHT + 5.0
        } else {
            0.0
        };
        let mut measured_h = DRAG_HUD_PAD_Y * 2.0 + p_h + progress_h;
        if let Some(sh) = s_h {
            measured_h += DRAG_HUD_ROW_GAP + sh;
        }
        if let Some(hh) = h_h {
            measured_h += DRAG_HUD_HINTS_SEP_GAP + hh;
        }
        Vec2::new(
            layout.preferred_size.x,
            layout.preferred_size.y.max(measured_h.ceil()),
        )
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_drag_feedback_hud_with_surface_override(
            &self.spec,
            rect,
            self.tokens,
            &[],
            &[],
            Some(text_ctx),
            self.z,
            self.surface_override,
        )
    }
}

/// Standard [`UiWidget`] carrier for the full drag composite (preview + count badge + `DragFeedbackHud`).
///
/// 通过标准 [`UiWidget::emit_laid_out`] 注入真实 [`TextCtx`]，确保透明代理窗（`DragProxy`）内的
/// 主/副文案、按键提示与多选角标数字均完整塑形，杜绝空白反馈胶囊。
#[derive(Clone, Debug)]
pub struct DragCompositeWidget {
    /// Owned preview source (texture slot, inline primitive snapshot, or `None`).
    pub preview: DragCompositePreview,
    /// Unified `DragFeedbackHud` specification.
    pub hud_spec: DragFeedbackHudSpec,
    /// Pre-solved non-overlapping composite layout.
    pub layout: DragCompositeLayout,
    /// Theme tokens for badge and HUD rendering.
    pub tokens: DragHudTokens,
    /// 可选局部表面材质覆写（跨窗幽灵窗场景设为 `SurfaceOverride::Style(SurfaceStyle::Translucent)`）。
    pub surface_override: Option<SurfaceOverride>,
}

impl DragCompositeWidget {
    /// Creates a composite widget using [`DragHudTokens::standard`].
    #[must_use]
    pub fn new(
        preview: DragCompositePreview,
        hud_spec: DragFeedbackHudSpec,
        layout: DragCompositeLayout,
    ) -> Self {
        Self {
            preview,
            hud_spec,
            layout,
            tokens: DragHudTokens::standard(),
            surface_override: None,
        }
    }

    /// 附加局部表面材质覆写逃生舱。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 附加可选局部表面材质覆写逃生舱。
    #[must_use]
    pub const fn with_surface_override_opt(
        mut self,
        surface_override: Option<SurfaceOverride>,
    ) -> Self {
        self.surface_override = surface_override;
        self
    }

    /// 将布局整体平移至当前控件的局部渲染坐标系，保证透明代理窗内零裁切。
    fn shifted_layout(&self, rect: Rect) -> DragCompositeLayout {
        let delta = rect.origin - self.layout.window_bounds.origin;
        let shift_rect = |r: Rect| {
            Rect::new(
                r.origin.x + delta.x,
                r.origin.y + delta.y,
                r.size.x,
                r.size.y,
            )
        };
        let mut shifted = self.layout.clone();
        shifted.preview_rect = shift_rect(self.layout.preview_rect);
        shifted.hud_rect = shift_rect(self.layout.hud_rect);
        shifted.envelope_rect = shift_rect(self.layout.envelope_rect);
        shifted.window_bounds = shift_rect(self.layout.window_bounds);
        if let Some(badge) = shifted.count_badge.as_mut() {
            badge.rect = shift_rect(badge.rect);
        }
        shifted
    }
}

impl UiWidget for DragCompositeWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.layout.window_bounds.size
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let local_layout = self.shifted_layout(rect);
        match &self.preview {
            DragCompositePreview::Texture {
                tex_slot,
                uv_rect,
                corner_radius,
                opacity,
            } => emit_drag_composite_with_surface_override(
                DragPreviewSource::Texture {
                    tex_slot: *tex_slot,
                    uv_rect: *uv_rect,
                    corner_radius: *corner_radius,
                    opacity: *opacity,
                },
                &self.hud_spec,
                &local_layout,
                self.tokens,
                Some(text_ctx),
                self.surface_override,
            ),
            DragCompositePreview::Snapshot(composite) => emit_drag_composite_with_surface_override(
                DragPreviewSource::Snapshot(composite.as_ref()),
                &self.hud_spec,
                &local_layout,
                self.tokens,
                Some(text_ctx),
                self.surface_override,
            ),
            DragCompositePreview::None => {
                let mut primitives = Vec::new();
                let mut payloads = Vec::new();
                if let Some(badge) = &local_layout.count_badge {
                    let radius = DRAG_COUNT_BADGE_CORNER_RADIUS.min(badge.rect.size.y * 0.5);
                    primitives.push(outlined(
                        badge.rect,
                        radius,
                        self.tokens.badge_bg,
                        self.tokens.bg,
                        1.5,
                        4.0,
                        local_layout.badge_z,
                    ));
                    let shaped = text_ctx.shape_line_ellipsized(
                        &badge.label,
                        badge.rect,
                        11.0,
                        600,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    glyphs(
                        &shaped,
                        self.tokens.badge_text,
                        local_layout.badge_z,
                        &mut primitives,
                        &mut payloads,
                    );
                }
                let hud_out = emit_drag_feedback_hud_with_surface_override(
                    &self.hud_spec,
                    local_layout.hud_rect,
                    self.tokens,
                    &[],
                    &[],
                    Some(text_ctx),
                    local_layout.hud_z,
                    self.surface_override,
                );
                let hud_payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
                payloads.extend_from_slice(&hud_out.payloads);
                for mut prim in hud_out.primitives {
                    if WidgetOutput::primitive_uses_payload(&prim) {
                        prim.extra_payload_idx =
                            prim.extra_payload_idx.saturating_add(hud_payload_base);
                    }
                    primitives.push(prim);
                }
                WidgetOutput {
                    primitives,
                    payloads,
                    icons: hud_out.icons,
                    surfaces: hud_out.surfaces,
                    hit: None,
                    a11y: None,
                    focusable: false,
                    ..Default::default()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::GpuTransform;

    #[test]
    fn build_layout_covers_all_four_drag_hud_dimensions() {
        // 1. 进程内文件拖拽（含 HoldGate 进度与禁止态）。
        let in_app_hold = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 3,
            target_label: Some("Archive".to_owned()),
            hold_progress: Some(0.45),
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        });
        assert_eq!(in_app_hold.primary_label, "Move 3 items to Archive");
        assert_eq!(
            in_app_hold.secondary_label.as_deref(),
            Some("Hold to confirm")
        );
        assert_eq!(in_app_hold.hold_progress, Some(0.45));
        assert_eq!(in_app_hold.tone, DragHudTone::Accent);

        let in_app_blocked = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: Some("System".to_owned()),
            hold_progress: Some(0.2),
            reject_reason: Some("Read-only directory".to_owned()),
            guard_state: DragGuardVisualState::Armed,
        });
        assert_eq!(in_app_blocked.primary_label, "Drop Blocked");
        assert_eq!(
            in_app_blocked.secondary_label.as_deref(),
            Some("Read-only directory")
        );
        assert_eq!(in_app_blocked.tone, DragHudTone::Blocked);

        // 2. 外拖外部程序（目标进程名 + 禁止态）。
        let outbound_ok = build_drag_hud_layout(&DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::Copy,
            item_count: 2,
            target_process: Some("explorer.exe".to_owned()),
            blocked: false,
            reject_reason: None,
        });
        assert_eq!(outbound_ok.primary_label, "Copy 2 items -> explorer.exe");
        assert_eq!(outbound_ok.tone, DragHudTone::Copy);

        let outbound_blocked = build_drag_hud_layout(&DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::None,
            item_count: 2,
            target_process: Some("notepad.exe".to_owned()),
            blocked: true,
            reject_reason: Some("Target does not accept files".to_owned()),
        });
        assert_eq!(outbound_blocked.primary_label, "Blocked by notepad.exe");
        assert_eq!(outbound_blocked.tone, DragHudTone::Blocked);

        // 3. 外部拖入（非管理员精确计数 & 管理员 WM_DROPFILES 通用导入提示）。
        let inbound_exact = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ExactCount {
                item_count: 4,
                primary_name: None,
            },
            effect: DropEffect::Copy,
            target_label: Some("Inbox".to_owned()),
            reject_reason: None,
        });
        assert_eq!(inbound_exact.primary_label, "Import 4 files");
        assert_eq!(inbound_exact.secondary_label.as_deref(), Some("Inbox"));
        assert_eq!(inbound_exact.tone, DragHudTone::Copy);

        let inbound_elevated = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        });
        assert_eq!(inbound_elevated.primary_label, "Drop files to import");
        assert_eq!(
            inbound_elevated.secondary_label.as_deref(),
            Some("Elevated mode (WM_DROPFILES)")
        );

        // 4. Tab 拖拽（意图 + 层级面包屑 + `+ Copy` 角标）。
        let tab_copy = build_drag_hud_layout(&DragFeedbackHudSpec::TabDrag {
            intent_label: "Split Right".to_owned(),
            hierarchy_breadcrumb: vec![
                "Workspace".to_owned(),
                "Editor".to_owned(),
                "Pane 2".to_owned(),
            ],
            duplicate_copy: true,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: Vec::new(),
        });
        assert_eq!(tab_copy.primary_label, "Split Right");
        assert_eq!(
            tab_copy.secondary_label.as_deref(),
            Some("Workspace > Editor > Pane 2")
        );
        assert_eq!(tab_copy.badge_label.as_deref(), Some("+ Copy"));
        assert_eq!(tab_copy.tone, DragHudTone::Copy);
    }

    #[test]
    fn position_drag_hud_rect_avoids_cursor_and_flips_inside_multi_monitor_bounds() {
        let monitors = [
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
            Rect::new(1920.0, 0.0, 2560.0, 1440.0),
        ];
        let hud_size = Vec2::new(200.0, 48.0);

        // 主屏中间：默认置于光标右下方，不遮挡光标点。
        let cursor_mid = Vec2::new(500.0, 400.0);
        let r_mid = position_drag_hud_rect(cursor_mid, hud_size, &monitors, DRAG_HUD_CURSOR_OFFSET);
        assert_eq!(r_mid.origin.x, cursor_mid.x + DRAG_HUD_CURSOR_OFFSET.x);
        assert_eq!(r_mid.origin.y, cursor_mid.y + DRAG_HUD_CURSOR_OFFSET.y);

        // 主屏右下角：必须自动翻转到光标左上方并严格留在主屏边界内。
        let cursor_corner = Vec2::new(1910.0, 1070.0);
        let r_corner =
            position_drag_hud_rect(cursor_corner, hud_size, &monitors, DRAG_HUD_CURSOR_OFFSET);
        assert!(r_corner.origin.x >= 0.0);
        assert!(r_corner.max().x <= 1920.0);
        assert!(r_corner.origin.y >= 0.0);
        assert!(r_corner.max().y <= 1080.0);
        assert!(r_corner.max().x <= cursor_corner.x);
        assert!(r_corner.max().y <= cursor_corner.y);

        // 副屏右下角：应选择副屏边界并安全翻转，不会跨屏截断。
        let cursor_secondary = Vec2::new(4470.0, 1430.0);
        let r_sec = position_drag_hud_rect(
            cursor_secondary,
            hud_size,
            &monitors,
            DRAG_HUD_CURSOR_OFFSET,
        );
        assert!(r_sec.origin.x >= 1920.0);
        assert!(r_sec.max().x <= 4480.0);
        assert!(r_sec.origin.y >= 0.0);
        assert!(r_sec.max().y <= 1440.0);
        assert!(r_sec.max().x <= cursor_secondary.x);
        assert!(r_sec.max().y <= cursor_secondary.y);
    }

    #[test]
    fn emit_drag_feedback_hud_is_non_interactive_and_emits_progress_and_badge() {
        let spec = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 2,
            target_label: Some("Docs".to_owned()),
            hold_progress: Some(0.6),
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        };
        let rect = Rect::new(40.0, 40.0, 220.0, 48.0);
        let out = emit_drag_feedback_hud(&spec, rect, DragHudTokens::standard(), &[], &[], 900);
        assert!(out.hit.is_none());
        assert!(out.a11y.is_none());
        assert!(!out.focusable);
        // 左侧色条 + 进度条底槽 + 进度条填充 = 至少 3 个图元（底板与顶边高光由 SurfaceChrome::overlay 承载）。
        assert_eq!(out.surfaces.len(), 1);
        assert!(out.primitives.len() >= 3);

        let tab_spec = DragFeedbackHudSpec::TabDrag {
            intent_label: "Merge Tab".to_owned(),
            hierarchy_breadcrumb: vec!["Root".to_owned(), "Pane A".to_owned()],
            duplicate_copy: true,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: Vec::new(),
        };
        let tab_out =
            emit_drag_feedback_hud(&tab_spec, rect, DragHudTokens::standard(), &[], &[], 900);
        // 左侧色条 + `+ Copy` 角标底板 = 至少 2 个图元（底板与顶边高光由 SurfaceChrome::overlay 承载）。
        assert_eq!(tab_out.surfaces.len(), 1);
        assert!(tab_out.primitives.len() >= 2);
    }

    #[test]
    fn tab_drag_key_hints_builder_and_layout_expand_without_modifiers() {
        let base_hints =
            DragFeedbackHudSpec::build_tab_drag_key_hints(true, true, false, false, false);
        assert_eq!(base_hints, vec!["Alt Nest", "Ctrl Copy", "Esc Cancel"]);

        let nested_hints =
            DragFeedbackHudSpec::build_tab_drag_key_hints(true, true, true, false, false);
        assert_eq!(
            nested_hints,
            vec!["Alt Nest", "Ctrl Copy", "Wheel/Arrows Level", "Esc Cancel"]
        );

        let notice_hints =
            DragFeedbackHudSpec::build_tab_drag_key_hints(true, true, false, true, true);
        assert_eq!(
            notice_hints,
            vec![
                "Unpinned",
                "Singleton cannot copy; moving instead",
                "Alt Nest",
                "Esc Cancel",
            ]
        );

        // 未按 Alt/Ctrl 时，仅携带 key_hints 即自动撑高为双行胶囊。
        let two_line_spec = DragFeedbackHudSpec::tab_drag("Move Tab").with_key_hints(base_hints);
        let two_line = build_drag_hud_layout(&two_line_spec);
        assert_eq!(
            two_line.key_hints_label.as_deref(),
            Some("Alt Nest · Ctrl Copy · Esc Cancel")
        );
        assert_eq!(two_line.preferred_size.y, DRAG_HUD_TWO_LINE_HEIGHT);
        assert!(two_line.preferred_size.x > DRAG_HUD_MIN_WIDTH);

        // 同时存在面包屑与 key_hints 时自动撑高为三行胶囊，并输出分隔线图元。
        let three_line_spec = DragFeedbackHudSpec::TabDrag {
            intent_label: "Split Right".to_owned(),
            hierarchy_breadcrumb: vec!["Root".to_owned(), "Workbench".to_owned()],
            duplicate_copy: false,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: nested_hints,
        };
        let three_line = build_drag_hud_layout(&three_line_spec);
        assert_eq!(three_line.preferred_size.y, DRAG_HUD_THREE_LINE_HEIGHT);
        let out = emit_drag_feedback_hud(
            &three_line_spec,
            Rect::new(
                0.0,
                0.0,
                three_line.preferred_size.x,
                three_line.preferred_size.y,
            ),
            DragHudTokens::standard(),
            &[],
            &[],
            900,
        );
        // 左侧色条 + 底部按键提示分隔线 = 至少 2 个图元（底板与顶边高光由 SurfaceChrome::overlay 承载）。
        assert_eq!(out.surfaces.len(), 1);
        assert!(out.primitives.len() >= 2);
        assert!(out.hit.is_none());
        assert!(!out.focusable);
    }
    #[test]
    fn drag_composite_count_badge_formats_and_clamps_above_four_digits() {
        assert_eq!(format_drag_count_badge(0), None);
        assert_eq!(format_drag_count_badge(1), None);
        assert_eq!(format_drag_count_badge(2).as_deref(), Some("2"));
        assert_eq!(format_drag_count_badge(42).as_deref(), Some("42"));
        assert_eq!(format_drag_count_badge(9999).as_deref(), Some("9999"));
        assert_eq!(format_drag_count_badge(10_000).as_deref(), Some("9999+"));
        assert_eq!(format_drag_count_badge(250_000).as_deref(), Some("9999+"));
    }

    #[test]
    fn drag_composite_layout_default_bottom_right_and_zero_overlap() {
        let work_area = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let cursor = Vec2::new(400.0, 300.0);
        let preview_size = Vec2::new(180.0, 200.0);
        let hud_spec = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 3,
            target_label: Some("Archive".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        };
        let cfg = DragCompositeLayoutConfig::default();

        // Single-item drag: no count badge.
        let single =
            DragCompositeLayout::solve(cursor, work_area, preview_size, 1, &hud_spec, &cfg, 800);
        assert!(single.count_badge.is_none());
        assert_eq!(single.quadrant, DragCompositeQuadrant::BottomRight);
        assert_eq!(single.hud_placement, DragHudPlacement::BelowPreview);
        assert!(!single.preview_rect.touches(&single.hud_rect));
        assert!(!single.preview_rect.contains_point(cursor));
        assert!(!single.hud_rect.contains_point(cursor));
        assert!(work_area.contains_rect(&single.envelope_rect));
        assert!(single.hud_z > single.preview_z);

        // Multi-item drag (total_count = 3): badge sits on top-right outer edge with zero overlap.
        let multi =
            DragCompositeLayout::solve(cursor, work_area, preview_size, 3, &hud_spec, &cfg, 800);
        let badge = multi.count_badge.as_ref().expect("badge for count 3");
        assert_eq!(badge.label, "3");
        assert_eq!(badge.count, 3);
        assert!(!multi.preview_rect.touches(&badge.rect));
        assert!(!multi.preview_rect.touches(&multi.hud_rect));
        assert!(!badge.rect.touches(&multi.hud_rect));
        assert!(badge.rect.origin.x > multi.preview_rect.max().x);
        assert!((multi.hud_rect.origin.y - multi.preview_rect.max().y - 8.0).abs() < 1.0e-3);
        let preview_cx = multi.preview_rect.center().x;
        let hud_cx = multi.hud_rect.center().x;
        assert!((preview_cx - hud_cx).abs() < 1.0e-3);
        assert!(multi.hud_z > multi.badge_z);
        assert!(multi.badge_z > multi.preview_z);
        assert!(work_area.contains_rect(&multi.envelope_rect));
    }

    #[test]
    fn drag_composite_layout_four_quadrant_flips_and_work_area_containment() {
        let monitors = [
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
            Rect::new(1920.0, 0.0, 2560.0, 1440.0),
        ];
        let preview_size = Vec2::new(200.0, 180.0);
        let hud_spec = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Copy,
            item_count: 12,
            target_label: Some("Projects".to_owned()),
            hold_progress: Some(0.5),
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        };
        let cfg = DragCompositeLayoutConfig::default();

        let cases = [
            (
                Vec2::new(300.0, 300.0),
                monitors[0],
                DragCompositeQuadrant::BottomRight,
                DragHudPlacement::BelowPreview,
            ),
            (
                Vec2::new(1880.0, 300.0),
                monitors[0],
                DragCompositeQuadrant::BottomLeft,
                DragHudPlacement::BelowPreview,
            ),
            (
                Vec2::new(300.0, 1020.0),
                monitors[0],
                DragCompositeQuadrant::TopRight,
                DragHudPlacement::AbovePreview,
            ),
            (
                Vec2::new(1880.0, 1040.0),
                monitors[0],
                DragCompositeQuadrant::TopLeft,
                DragHudPlacement::AbovePreview,
            ),
            (
                Vec2::new(4450.0, 1410.0),
                monitors[1],
                DragCompositeQuadrant::TopLeft,
                DragHudPlacement::AbovePreview,
            ),
        ];

        for (cursor, expected_area, expected_quad, expected_hud_place) in cases {
            let layout = DragCompositeLayout::solve_multi_monitor(
                cursor,
                &monitors,
                preview_size,
                12,
                &hud_spec,
                &cfg,
                900,
            );
            assert_eq!(layout.quadrant, expected_quad);
            assert_eq!(layout.hud_placement, expected_hud_place);
            assert!(expected_area.contains_rect(&layout.envelope_rect));
            assert!(expected_area.contains_rect(&layout.window_bounds));

            let badge = layout.count_badge.as_ref().expect("badge");
            assert_eq!(badge.label, "12");
            assert!(!layout.preview_rect.touches(&badge.rect));
            assert!(!layout.preview_rect.touches(&layout.hud_rect));
            assert!(!badge.rect.touches(&layout.hud_rect));
            assert!(!layout.preview_rect.contains_point(cursor));
            assert!(!badge.rect.contains_point(cursor));
            assert!(!layout.hud_rect.contains_point(cursor));
        }
    }

    #[test]
    fn drag_composite_layout_handles_wide_hud_and_short_preview_without_overlap() {
        let work_area = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let cursor = Vec2::new(600.0, 690.0);
        // Short tree row (18dp < 20dp badge height) + wide 3-line HUD.
        let preview_size = Vec2::new(80.0, 18.0);
        let hud_spec = DragFeedbackHudSpec::TabDrag {
            intent_label: "Split Right".to_owned(),
            hierarchy_breadcrumb: vec!["Workspace".to_owned(), "Pane 2".to_owned()],
            duplicate_copy: true,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: vec![
                "Alt Nest".to_owned(),
                "Ctrl Copy".to_owned(),
                "Esc Cancel".to_owned(),
            ],
        };
        let layout = DragCompositeLayout::solve(
            cursor,
            work_area,
            preview_size,
            10_500,
            &hud_spec,
            &DragCompositeLayoutConfig::default(),
            700,
        );
        let badge = layout.count_badge.as_ref().expect("badge");
        assert_eq!(badge.label, "9999+");
        assert!(!layout.preview_rect.touches(&badge.rect));
        assert!(!layout.preview_rect.touches(&layout.hud_rect));
        assert!(!badge.rect.touches(&layout.hud_rect));
        assert!(work_area.contains_rect(&layout.envelope_rect));
    }

    #[test]
    fn emit_drag_composite_emits_texture_and_snapshot_with_badge_and_hud_z_order() {
        let work_area = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let cursor = Vec2::new(250.0, 250.0);
        let hud_spec = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 5,
            target_label: Some("Inbox".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        };
        let cfg = DragCompositeLayoutConfig::default();
        let tokens = DragHudTokens::standard();

        // 1. External texture source (DragProxy / cross-window path).
        let tex_layout = DragCompositeLayout::solve(
            cursor,
            work_area,
            Vec2::new(160.0, 120.0),
            5,
            &hud_spec,
            &cfg,
            850,
        );
        let tex_out = emit_drag_composite(
            DragPreviewSource::Texture {
                tex_slot: 52,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                corner_radius: 8.0,
                opacity: 0.92,
            },
            &hud_spec,
            &tex_layout,
            tokens,
            None,
        );
        assert!(tex_out.hit.is_none());
        assert!(tex_out.a11y.is_none());
        assert!(!tex_out.focusable);

        let img_prim = tex_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Image)
            .expect("preview image primitive");
        assert_eq!(img_prim.border_token_or_tex, 52);
        let img_payload = tex_out
            .payloads
            .get(img_prim.extra_payload_idx as usize)
            .expect("preview image payload");
        assert!(
            img_payload.image_linear_source(),
            "DragPreviewSource::Texture must set IMAGE_FLAG_LINEAR_SOURCE for hardware sRGB SharedSnapshotTexture"
        );
        assert_eq!(img_prim.depth_u16(), tex_layout.preview_z);
        assert_eq!(
            img_prim.local_pos,
            [
                tex_layout.preview_rect.origin.x,
                tex_layout.preview_rect.origin.y
            ]
        );

        let badge = tex_layout.count_badge.as_ref().expect("badge");
        assert!(tex_out.primitives.iter().any(|p| {
            p.depth_u16() == tex_layout.badge_z
                && p.local_pos == [badge.rect.origin.x, badge.rect.origin.y]
                && p.fill_token_or_uv == u32::from(tokens.badge_bg.raw())
        }));

        let hud_min_z = tex_out
            .primitives
            .iter()
            .filter(|p| p.depth_u16() == tex_layout.hud_z)
            .map(GpuPrimitiveInstance::depth_u16)
            .min()
            .expect("hud primitives");
        assert!(hud_min_z > tex_layout.preview_z);
        assert!(hud_min_z > tex_layout.badge_z);

        // 2. Inline snapshot replay source (single-window path).
        let primary_snap = crate::snapshot::ElementPrimitiveSnapshot {
            primitives: vec![surface(
                Rect::new(0.0, 0.0, 140.0, 90.0),
                8.0,
                Token::SURFACE_RAISED,
                100,
            )],
            transforms: vec![GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            size: Vec2::new(140.0, 90.0),
            source_bounds: Rect::new(10.0, 20.0, 140.0, 90.0),
            root_key: 42,
        };
        let composite = crate::snapshot::compose_drag_snapshot(
            &primary_snap,
            &[],
            5,
            &crate::snapshot::DragSnapshotCompositeConfig::default(),
        );
        let snap_layout = DragCompositeLayout::from_snapshot(
            cursor, work_area, &composite, 5, &hud_spec, &cfg, 850,
        );
        let snap_out = emit_drag_composite(
            DragPreviewSource::Snapshot(&composite),
            &hud_spec,
            &snap_layout,
            tokens,
            None,
        );
        assert!(snap_out.hit.is_none());
        assert!(snap_out.a11y.is_none());
        assert!(!snap_out.focusable);
        assert!(snap_out.primitives.len() > composite.primitives.len());
        let max_preview_z = snap_out
            .primitives
            .iter()
            .filter(|p| p.depth_u16() < snap_layout.badge_z)
            .map(GpuPrimitiveInstance::depth_u16)
            .max()
            .expect("replayed snapshot primitives");
        assert!(snap_layout.hud_z > max_preview_z);
    }

    #[test]
    fn drag_composite_layout_constrained_height_never_overlaps_preview_or_badge() {
        let cfg = DragCompositeLayoutConfig::default();
        let hud_spec = DragFeedbackHudSpec::TabDrag {
            intent_label: "Move to Folder".to_owned(),
            hierarchy_breadcrumb: vec!["Library".to_owned(), "Projects".to_owned()],
            duplicate_copy: false,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: vec!["Ctrl Copy".to_owned(), "Esc Cancel".to_owned()],
        };
        let preview_size = Vec2::new(160.0, 120.0);

        // 1. 矮视口（高度 150dp < preview 120 + gap 8 + hud 66）但宽度充裕：HUD 必须翻转至侧方安全间距处。
        let short_wide_area = Rect::new(0.0, 0.0, 900.0, 150.0);
        let layout_side = DragCompositeLayout::solve(
            Vec2::new(200.0, 130.0),
            short_wide_area,
            preview_size,
            7,
            &hud_spec,
            &cfg,
            800,
        );
        assert_eq!(layout_side.hud_placement, DragHudPlacement::BesidePreview);
        assert!(
            !layout_side.preview_rect.touches(&layout_side.hud_rect),
            "HUD must never overlap preview in constrained height viewport"
        );
        let badge_side = layout_side.count_badge.as_ref().expect("count badge");
        assert!(
            !layout_side.preview_rect.touches(&badge_side.rect),
            "badge must not overlap preview"
        );
        assert!(
            !badge_side.rect.touches(&layout_side.hud_rect),
            "HUD must not overlap count badge"
        );
        assert!(short_wide_area.contains_rect(&layout_side.envelope_rect));

        // 2. 极窄极矮视口（宽高均无法并排）：严禁将 hud_y 反推回 preview_rect 内部，必须保持严格不重叠。
        let tiny_area = Rect::new(0.0, 0.0, 200.0, 140.0);
        let layout_tiny = DragCompositeLayout::solve(
            Vec2::new(100.0, 120.0),
            tiny_area,
            preview_size,
            3,
            &hud_spec,
            &cfg,
            800,
        );
        assert!(
            !layout_tiny.preview_rect.touches(&layout_tiny.hud_rect),
            "HUD must never be pushed back into preview_rect in tiny viewport"
        );
        let badge_tiny = layout_tiny.count_badge.as_ref().expect("count badge");
        assert!(!layout_tiny.preview_rect.touches(&badge_tiny.rect));
        assert!(!badge_tiny.rect.touches(&layout_tiny.hud_rect));
    }

    #[test]
    fn drag_composite_widget_shapes_hud_and_badge_text_via_text_ctx() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let hud_spec = DragFeedbackHudSpec::TabDrag {
            intent_label: "Copy 4 items".to_owned(),
            hierarchy_breadcrumb: vec!["Assets".to_owned(), "Textures".to_owned()],
            duplicate_copy: true,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: vec!["Ctrl Copy".to_owned(), "Esc Cancel".to_owned()],
        };
        let layout = DragCompositeLayout::solve(
            Vec2::new(120.0, 120.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            Vec2::new(140.0, 96.0),
            4,
            &hud_spec,
            &DragCompositeLayoutConfig::default(),
            850,
        );
        let widget = DragCompositeWidget::new(
            DragCompositePreview::Texture {
                tex_slot: 19,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                corner_radius: 8.0,
                opacity: 0.92,
            },
            hud_spec,
            layout.clone(),
        );
        let out = widget.emit_laid_out(
            1,
            Rect::new(
                0.0,
                0.0,
                layout.window_bounds.size.x,
                layout.window_bounds.size.y,
            ),
            ControlState::default(),
            &(),
            &mut text_ctx,
        );
        assert!(out.hit.is_none());
        assert!(out.a11y.is_none());
        assert!(!out.focusable);
        assert!(
            out.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 19),
            "composite widget must emit preview texture primitive"
        );
        let badge_glyphs = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph && p.depth_u16() == layout.badge_z)
            .count();
        let hud_glyphs = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph && p.depth_u16() >= layout.hud_z)
            .count();
        assert!(
            badge_glyphs > 0,
            "multi-select count badge digits must be shaped into glyph primitives"
        );
        assert!(
            hud_glyphs > 0,
            "HUD primary/secondary/key-hint text must be shaped into glyph primitives"
        );
    }

    #[test]
    fn drag_hud_labels_default_preserves_english_and_custom_labels_override_all_dimensions() {
        let custom = DragHudLabels {
            drop_blocked: "Depot bloque".to_owned(),
            external_drop_blocked: "Depot externe bloque".to_owned(),
            blocked_by_process: "Bloque par {process}".to_owned(),
            import_blocked: "Importation bloquee".to_owned(),
            effect_drag: "Glisser".to_owned(),
            effect_copy: "Copier".to_owned(),
            effect_move: "Deplacer".to_owned(),
            effect_link: "Lier".to_owned(),
            single_item: "1 element".to_owned(),
            multiple_items: "{count} elements".to_owned(),
            to_target: "vers {target}".to_owned(),
            to_process: "=> {process}".to_owned(),
            hold_to_confirm: "Maintenir pour confirmer".to_owned(),
            ready_to_drop: "Pret a deposer".to_owned(),
            import_named: "Importer {name}".to_owned(),
            import_single_file: "Importer 1 fichier".to_owned(),
            import_multiple_files: "Importer {count} fichiers".to_owned(),
            elevated_generic_primary: "Deposer des fichiers".to_owned(),
            elevated_generic_secondary: "Mode eleve".to_owned(),
            default_tab_intent: "Deplacer onglet".to_owned(),
            blocked_tab_intent: "Bloque : {intent}".to_owned(),
            copy_badge: "+ Copier".to_owned(),
            hint_unpinned: "Detache".to_owned(),
            hint_singleton_copy_blocked: "Unique non copiable".to_owned(),
            hint_alt_nest: "Alt Imbriquer".to_owned(),
            hint_ctrl_copy: "Ctrl Copier".to_owned(),
            hint_level_step: "Molette Niveau".to_owned(),
            hint_esc_cancel: "Echap Annuler".to_owned(),
            ..DragHudLabels::default()
        };

        // 1. 进程内拖拽（单条 / 多条 / 确认中 / 就绪 / 阻断）
        let in_app_single = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Copy,
            item_count: 1,
            target_label: Some("Docs".to_owned()),
            hold_progress: Some(0.5),
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        }
        .with_labels(custom.clone());
        assert_eq!(in_app_single.labels(), Some(&custom));
        let layout_single = build_drag_hud_layout(&in_app_single);
        assert_eq!(layout_single.primary_label, "Copier 1 element vers Docs");
        assert_eq!(
            layout_single.secondary_label.as_deref(),
            Some("Maintenir pour confirmer")
        );

        let in_app_ready = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Link,
            item_count: 3,
            target_label: Some("Assets".to_owned()),
            hold_progress: Some(1.0),
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        }
        .with_labels(custom.clone());
        let layout_ready = build_drag_hud_layout(&in_app_ready);
        assert_eq!(layout_ready.primary_label, "Lier 3 elements vers Assets");
        assert_eq!(
            layout_ready.secondary_label.as_deref(),
            Some("Pret a deposer")
        );

        let in_app_blocked = DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 2,
            target_label: Some("Root".to_owned()),
            hold_progress: None,
            reject_reason: Some("Lecture seule".to_owned()),
            guard_state: DragGuardVisualState::Armed,
        }
        .with_labels(custom.clone());
        let layout_blocked = build_drag_hud_layout(&in_app_blocked);
        assert_eq!(layout_blocked.primary_label, "Depot bloque");
        assert_eq!(
            layout_blocked.secondary_label.as_deref(),
            Some("Lecture seule")
        );
        assert_eq!(layout_blocked.tone, DragHudTone::Blocked);

        // 2. 外拖外部程序（允许 / 进程阻断 / 匿名阻断）
        let outbound_ok = DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::Move,
            item_count: 2,
            target_process: Some("explorer.exe".to_owned()),
            blocked: false,
            reject_reason: None,
        }
        .with_labels(custom.clone());
        assert_eq!(
            build_drag_hud_layout(&outbound_ok).primary_label,
            "Deplacer 2 elements => explorer.exe"
        );

        let outbound_blocked_proc = DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::None,
            item_count: 1,
            target_process: Some("notepad.exe".to_owned()),
            blocked: true,
            reject_reason: None,
        }
        .with_labels(custom.clone());
        assert_eq!(
            build_drag_hud_layout(&outbound_blocked_proc).primary_label,
            "Bloque par notepad.exe"
        );

        let outbound_blocked_anon = DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::None,
            item_count: 1,
            target_process: None,
            blocked: true,
            reject_reason: None,
        }
        .with_labels(custom.clone());
        assert_eq!(
            build_drag_hud_layout(&outbound_blocked_anon).primary_label,
            "Depot externe bloque"
        );

        // 3. 外部拖入（阻断 / 单具名 / 单匿名 / 多文件 / 提权降级）
        let inbound_blocked = DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: Some("Format non pris en charge".to_owned()),
        }
        .with_labels(custom.clone());
        assert_eq!(
            build_drag_hud_layout(&inbound_blocked).primary_label,
            "Importation bloquee"
        );

        let inbound_named = DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ExactCount {
                item_count: 1,
                primary_name: Some("song.wav".to_owned()),
            },
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        }
        .with_labels(custom.clone());
        assert_eq!(
            build_drag_hud_layout(&inbound_named).primary_label,
            "Importer song.wav"
        );

        let inbound_multi = DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ExactCount {
                item_count: 5,
                primary_name: None,
            },
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        }
        .with_labels(custom.clone());
        assert_eq!(
            build_drag_hud_layout(&inbound_multi).primary_label,
            "Importer 5 fichiers"
        );

        let inbound_elev = DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        }
        .with_labels(custom.clone());
        let elev_layout = build_drag_hud_layout(&inbound_elev);
        assert_eq!(elev_layout.primary_label, "Deposer des fichiers");
        assert_eq!(elev_layout.secondary_label.as_deref(), Some("Mode eleve"));

        // 4. 标签页拖拽（空意图兜底 / 阻断前缀 / 复制角标 / 本地化按键提示）
        let localized_hints = DragFeedbackHudSpec::build_tab_drag_key_hints_with_labels(
            true, true, true, false, true, &custom,
        );
        assert_eq!(
            localized_hints,
            vec![
                "Detache",
                "Alt Imbriquer",
                "Ctrl Copier",
                "Molette Niveau",
                "Echap Annuler",
            ]
        );
        let tab_spec = DragFeedbackHudSpec::TabDrag {
            intent_label: String::new(),
            hierarchy_breadcrumb: Vec::new(),
            duplicate_copy: true,
            nest_mode: false,
            blocked: true,
            reject_reason: None,
            key_hints: Vec::new(),
        }
        .with_labels(custom.clone())
        .with_key_hints(localized_hints);
        let tab_layout = build_drag_hud_layout(&tab_spec);
        assert_eq!(tab_layout.primary_label, "Bloque : Deplacer onglet");
        assert_eq!(tab_layout.badge_label.as_deref(), Some("+ Copier"));
        assert_eq!(
            tab_layout.key_hints_label.as_deref(),
            Some("Detache · Alt Imbriquer · Ctrl Copier · Molette Niveau · Echap Annuler")
        );

        // 5. 重复调用 with_labels 直接覆盖而不嵌套装箱，且显式 build_drag_hud_layout_with_labels 优先。
        let overridden = in_app_blocked.with_labels(DragHudLabels::default());
        assert_eq!(
            build_drag_hud_layout(&overridden).primary_label,
            "Drop Blocked"
        );
        assert_eq!(
            build_drag_hud_layout_with_labels(&overridden, &custom).primary_label,
            "Depot bloque"
        );
    }

    #[test]
    fn drag_hud_cjk_zero_vertical_clipping_and_progressive_row_folding() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let spec = DragFeedbackHudSpec::TabDrag {
            intent_label: "移动到目标文件夹".to_owned(), // lang-ok: CJK layout test fixture
            hierarchy_breadcrumb: vec!["主工作区".to_owned(), "纹理素材库".to_owned()], // lang-ok: CJK layout test fixture
            duplicate_copy: true,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: vec!["Ctrl 复制".to_owned(), "Esc 取消".to_owned()], // lang-ok: CJK layout test fixture
        };

        let layout = build_drag_hud_layout(&spec);
        assert!(layout.preferred_size.y >= DRAG_HUD_THREE_LINE_HEIGHT);

        let check_no_clip = |out: &WidgetOutput, rect: Rect, label: &str| -> usize {
            let glyphs: Vec<&GpuPrimitiveInstance> = out
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Glyph)
                .collect();
            for g in &glyphs {
                assert!(
                    g.local_pos[1] >= rect.origin.y - 0.5
                        && g.local_pos[1] + g.size[1] <= rect.max().y + 0.5,
                    "{label}: glyph [{}, {}] clipped outside [{}, {}]",
                    g.local_pos[1],
                    g.local_pos[1] + g.size[1],
                    rect.origin.y,
                    rect.max().y
                );
            }
            glyphs.len()
        };

        // 1. 首选高度（76dp）：完整展示三行 CJK + 分隔线且零裁切。
        let rect_full = Rect::new(0.0, 0.0, layout.preferred_size.x, layout.preferred_size.y);
        let out_full = emit_drag_feedback_hud_with_text(
            &spec,
            rect_full,
            DragHudTokens::standard(),
            &[],
            &[],
            Some(&mut text_ctx),
            900,
        );
        let full_glyphs = check_no_clip(&out_full, rect_full, "full 3-line");
        assert!(full_glyphs > 0);
        assert!(
            out_full
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::DIVIDER.raw()))
        );

        // 2. 受限 56dp：自动折叠最低优先级的按键提示行与分隔线，完整保留主行与次级说明且零裁切。
        let rect_56 = Rect::new(0.0, 0.0, layout.preferred_size.x, 56.0);
        let out_56 = emit_drag_feedback_hud_with_text(
            &spec,
            rect_56,
            DragHudTokens::standard(),
            &[],
            &[],
            Some(&mut text_ctx),
            900,
        );
        let glyphs_56 = check_no_clip(&out_56, rect_56, "56dp 2-line folded");
        assert!(glyphs_56 > 0 && glyphs_56 < full_glyphs);
        assert!(
            !out_56
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::DIVIDER.raw()))
        );

        // 3. 受限 44dp：进一步折叠次级说明行，仅保留主行完整可读且零裁切。
        let rect_44 = Rect::new(0.0, 0.0, layout.preferred_size.x, 44.0);
        let out_44 = emit_drag_feedback_hud_with_text(
            &spec,
            rect_44,
            DragHudTokens::standard(),
            &[],
            &[],
            Some(&mut text_ctx),
            900,
        );
        let glyphs_44 = check_no_clip(&out_44, rect_44, "44dp 1-line folded");
        assert!(glyphs_44 > 0 && glyphs_44 < glyphs_56);

        // 4. 极端紧凑视口 28dp：主行仍完整落在容器内，严禁半截裁切。
        let rect_28 = Rect::new(0.0, 0.0, layout.preferred_size.x, 28.0);
        let out_28 = emit_drag_feedback_hud_with_text(
            &spec,
            rect_28,
            DragHudTokens::standard(),
            &[],
            &[],
            Some(&mut text_ctx),
            900,
        );
        let glyphs_28 = check_no_clip(&out_28, rect_28, "28dp compact");
        assert!(glyphs_28 > 0);
    }

    #[test]
    fn classified_entries_with_unknown_items_never_optimistically_label_folders_or_files() {
        let labels = DragHudLabels::default();

        // 80 项中前 64 项为文件夹、后 16 项因上限未探测：不得误报为 "80 folders"。
        let partial_dirs = format_classified_entries(80, Some("Docs"), 64, 0, 16, &labels);
        assert_eq!(partial_dirs, "Docs (+79 more)");

        // 部分文件 + 部分未知：不得误报为 "10 files"。
        let partial_files = format_classified_entries(10, Some("note.txt"), 0, 4, 6, &labels);
        assert_eq!(partial_files, "note.txt (+9 more)");

        // 文件夹 + 文件 + 未知：不得丢失未知条目数。
        let mixed_unknown = format_classified_entries(80, None, 30, 34, 16, &labels);
        assert_eq!(mixed_unknown, "80 unknown items");
    }

    #[test]
    fn external_drop_hint_covers_all_ten_categories_with_fluent_icons_and_utf8_truncation() {
        let cases: Vec<(ExternalDropHint, FluentIcon, &str)> = vec![
            (
                ExternalDropHint::LocalFiles {
                    item_count: 1,
                    primary_name: Some("Docs".to_owned()),
                    directory_count: 1,
                    file_count: 0,
                    unknown_count: 0,
                    probing: false,
                },
                FluentIcon::Folder,
                "Folder: Docs",
            ),
            (
                ExternalDropHint::LocalFiles {
                    item_count: 1,
                    primary_name: Some("report.pdf".to_owned()),
                    directory_count: 0,
                    file_count: 1,
                    unknown_count: 0,
                    probing: false,
                },
                FluentIcon::File,
                "File: report.pdf",
            ),
            (
                ExternalDropHint::LocalFiles {
                    item_count: 3,
                    primary_name: Some("DirA".to_owned()),
                    directory_count: 3,
                    file_count: 0,
                    unknown_count: 0,
                    probing: false,
                },
                FluentIcon::Folder,
                "3 folders",
            ),
            (
                ExternalDropHint::LocalFiles {
                    item_count: 4,
                    primary_name: Some("a.png".to_owned()),
                    directory_count: 0,
                    file_count: 4,
                    unknown_count: 0,
                    probing: false,
                },
                FluentIcon::File,
                "Import 4 files",
            ),
            (
                ExternalDropHint::LocalFiles {
                    item_count: 5,
                    primary_name: Some("src".to_owned()),
                    directory_count: 2,
                    file_count: 3,
                    unknown_count: 0,
                    probing: false,
                },
                FluentIcon::Documents,
                "2 folders, 3 files",
            ),
            (
                ExternalDropHint::VirtualFiles {
                    item_count: 2,
                    primary_name: Some("RemoteDir".to_owned()),
                    directory_count: 1,
                    file_count: 1,
                },
                FluentIcon::Documents,
                "1 folders, 1 files",
            ),
            (
                ExternalDropHint::Text {
                    preview: "a".repeat(60),
                },
                FluentIcon::FileText,
                "Text: ",
            ),
            (
                ExternalDropHint::Url {
                    summary: "https://example.com/path".to_owned(),
                },
                FluentIcon::Link,
                "Link: https://example.com/path",
            ),
            (
                ExternalDropHint::Image {
                    width: Some(1920),
                    height: Some(1080),
                    label: Some("image/png".to_owned()),
                },
                FluentIcon::Image,
                "Image (1920x1080)",
            ),
            (
                ExternalDropHint::ElevatedGenericImport,
                FluentIcon::Download,
                "Drop files to import",
            ),
        ];

        for (hint, expected_icon, expected_prefix) in cases {
            let spec = DragFeedbackHudSpec::InboundExternalDrag {
                hint,
                effect: DropEffect::Copy,
                target_label: None,
                reject_reason: None,
            };
            let layout = build_drag_hud_layout(&spec);
            assert_eq!(layout.icon, Some(expected_icon));
            assert!(
                layout.primary_label.starts_with(expected_prefix),
                "expected primary_label `{}` to start with `{expected_prefix}`",
                layout.primary_label
            );

            let rect = Rect::new(0.0, 0.0, layout.preferred_size.x, layout.preferred_size.y);
            let out = emit_drag_feedback_hud(&spec, rect, DragHudTokens::standard(), &[], &[], 900);
            assert_eq!(
                out.icons.len(),
                1,
                "each external drop hint must emit 1 Fluent icon"
            );
            assert_eq!(out.icons[0].source, IconSource::fluent(expected_icon));
            assert!(
                out.hit.is_none(),
                "drag HUD must remain strictly pointer-through"
            );
            assert_eq!(out.surfaces.len(), 1);
            assert_eq!(out.surfaces[0].corner_radii, [8.0; 4]);
        }
    }

    #[test]
    fn drag_hud_translucent_override_suppresses_acrylic_backdrop_for_ghost_fallback() {
        use crate::surface_chrome::{SurfaceContext, SurfaceStyle};
        use unbound_theme::ThemeKind;

        let spec = DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::Url {
                summary: "example.com".to_owned(),
            },
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        };
        let rect = Rect::new(0.0, 0.0, 220.0, 36.0);
        let ctx = SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        };

        // 窗内模式（无覆写）：通过 SurfaceChrome::overlay 产出应用内亚克力 BackdropRequest。
        let in_window_out = emit_drag_feedback_hud_with_surface_override(
            &spec,
            rect,
            DragHudTokens::standard(),
            &[],
            &[],
            None,
            60_100,
            None,
        );
        let resolved_in = in_window_out.surfaces[0].resolve(ctx);
        assert!(resolved_in.backdrop.is_some());

        // 窗外幽灵窗降级模式（SurfaceStyle::Translucent）：0 BackdropRequest，保留柔和半透明底板。
        let ghost_out = emit_drag_feedback_hud_with_surface_override(
            &spec,
            rect,
            DragHudTokens::standard(),
            &[],
            &[],
            None,
            900,
            Some(SurfaceOverride::Style(SurfaceStyle::Translucent)),
        );
        let resolved_ghost = ghost_out.surfaces[0].resolve(ctx);
        assert!(resolved_ghost.backdrop.is_none());
        assert!(!resolved_ghost.primitives.is_empty());

        // 顶部高光完全交由 SurfaceChrome::overlay 按 4×4×3 材质矩阵处理，不得残留手写 CARD_BORDER_HOVER_TOP 条带。
        assert!(
            in_window_out
                .primitives
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::CARD_BORDER_HOVER_TOP.raw())),
            "drag HUD must not emit handwritten top highlight strip outside SurfaceChrome::overlay"
        );
        assert!(
            ghost_out
                .primitives
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::CARD_BORDER_HOVER_TOP.raw())),
            "ghost drag HUD must not emit handwritten top highlight strip outside SurfaceChrome::overlay"
        );
    }

    #[test]
    fn drag_hud_uses_island_elevation_and_4dp_count_badge_micro_tag() {
        let spec = DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: Some("Assets".to_owned()),
            reject_reason: None,
        };
        let work_area = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let layout = DragCompositeLayout::solve(
            Vec2::new(240.0, 200.0),
            work_area,
            Vec2::new(96.0, 72.0),
            5,
            &spec,
            &DragCompositeLayoutConfig::default(),
            900,
        );
        let badge = layout
            .count_badge
            .as_ref()
            .expect("multi-select count badge");
        let out = emit_drag_composite(
            DragPreviewSource::Texture {
                tex_slot: 1,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                corner_radius: 8.0,
                opacity: 1.0,
            },
            &spec,
            &layout,
            DragHudTokens::standard(),
            None,
        );

        // HUD 底板阴影严格对齐 `OverlayElevationTier::Island` (`20.0dp`)，外框 `8.0dp`。
        let hud_chrome = out
            .surfaces
            .iter()
            .find(|s| (s.rect.width() - layout.hud_rect.width()).abs() < 0.01)
            .expect("DragFeedbackHud SurfaceChrome");
        assert_eq!(hud_chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            hud_chrome.elevation_shadow,
            OverlayElevationTier::Island.shadow_radius()
        );

        // 多选计数徽章圆角收口为 `4.0dp` 微标签，禁止 `height * 0.5` 全圆药丸。
        let badge_prim = out
            .primitives
            .iter()
            .find(|p| {
                (p.size[0] - badge.rect.width()).abs() < 0.01
                    && (p.size[1] - badge.rect.height()).abs() < 0.01
            })
            .expect("multi-select count badge primitive");
        assert_eq!(
            unbound_math::f16::unpack_radii(badge_prim.corner_radii),
            [4.0; 4]
        );
    }

    #[test]
    fn in_app_file_drag_projects_all_drag_guard_visual_states() {
        let arming = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 2,
            target_label: Some("Archive".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: DragGuardVisualState::Arming { progress: 0.45 },
        });
        assert_eq!(
            arming.secondary_label.as_deref(),
            Some("Keep dragging to activate")
        );
        assert_eq!(arming.hold_progress, Some(0.45));
        assert_eq!(arming.tone, DragHudTone::Neutral);

        let dwell_mutating = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: Some("Docs".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: DragGuardVisualState::DwellConfirming {
                progress: 0.5,
                destructive: false,
            },
        });
        assert_eq!(
            dwell_mutating.secondary_label.as_deref(),
            Some("Hold to confirm")
        );
        assert_eq!(dwell_mutating.hold_progress, Some(0.5));
        assert_eq!(dwell_mutating.tone, DragHudTone::Accent);

        let dwell_destructive = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: Some("Trash".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: DragGuardVisualState::DwellConfirming {
                progress: 0.6,
                destructive: true,
            },
        });
        assert_eq!(
            dwell_destructive.secondary_label.as_deref(),
            Some("Hold to confirm destructive action")
        );
        assert_eq!(dwell_destructive.hold_progress, Some(0.6));
        assert_eq!(dwell_destructive.tone, DragHudTone::Blocked);
        assert_eq!(dwell_destructive.icon, Some(FluentIcon::Warning));

        let origin_cancel = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: None,
            hold_progress: None,
            reject_reason: None,
            guard_state: DragGuardVisualState::OriginCancel,
        });
        assert_eq!(
            origin_cancel.secondary_label.as_deref(),
            Some("Release to cancel")
        );
        assert_eq!(origin_cancel.hold_progress, None);
        assert_eq!(origin_cancel.tone, DragHudTone::Neutral);
        assert_eq!(origin_cancel.icon, Some(FluentIcon::Undo));

        let armed = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: Some("Inbox".to_owned()),
            hold_progress: Some(1.0),
            reject_reason: None,
            guard_state: DragGuardVisualState::Armed,
        });
        assert_eq!(armed.secondary_label.as_deref(), Some("Ready to drop"));
        assert_eq!(armed.tone, DragHudTone::Accent);
    }
}
