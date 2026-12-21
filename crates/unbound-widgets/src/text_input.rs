//! 单行文本输入框：描述符、编辑状态、归约器与输出器。
//!
//! 该组件按其余控件相同的边界拆分：
//!
//! * [`TextInputDesc`] 为纯数据——仅含几何与策略，不含任何可变状态。
//! * [`TextEditState`] 持有 UTF-8 缓冲区、光标、选区与撤销/重做栈。完全不依赖字体或 GPU。
//!
//! * [`reduce_text_input`] 是针对 [`TextInputEvent`] 的纯状态演化函数。
//!   所有 UTF-8 边界规则均驻留于此：光标只能落在 `char` 边界上，
//!   因此退格删除中日韩汉字或 Emoji 时会移除整个标量值，而不会因拆分码点而 panic。
//!
//! * [`emit_text_input`] 将 `(描述符, 状态, 编辑状态, 已测量文本布局)` 转换为图元、命中区域与语义节点。
//!
//!
//! 无论是否存在选区或焦点，输出器始终写入相同的图元槽位——背景、边框、选区、光标、焦点环。
//! 缺席时选区与光标使用 `0.0` 不透明度，因此输入单个字符只需重绘一个槽位而无需重建整个图元池。
//!
//!
//!
//! 已测量的光标/选区矩形由调用方提供：文本引擎了解塑形步进宽度，而本 crate 故意不耦合这些细节。
//!

use core::sync::atomic::{AtomicU32, Ordering};

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuClipNode, GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2, f16};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::AlignX;
use crate::primitive::{instance, outlined, surface};
use crate::{ControlState, WidgetDesc, WidgetOutput};

/// 文本输入框命中区域所在的界面层。
pub const TEXT_INPUT_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;
/// 默认字号。对齐 WinUI `ControlContentThemeFontSize = 14`。
pub const TEXT_INPUT_FONT_SIZE: f32 = 14.0;
/// 默认圆角半径。对齐 WinUI `ControlCornerRadius = 4`。
pub const TEXT_INPUT_RADIUS: f32 = 4.0;
/// 边框与文本之间的水平内边距。
///
/// 对齐 WinUI `TextControlThemePadding = 10,5,6,6`：左边 10，右边 6
/// （右侧 6 为滚动条与内嵌按钮预留），顶部 5、底部 6 让文字基线略偏上。
pub const TEXT_INPUT_PADDING: f32 = 10.0;
/// 窄输入框自适应收缩水平内边距的宽度阈值（逻辑像素）。
pub const TEXT_INPUT_NARROW_WIDTH_THRESHOLD: f32 = 96.0;
/// 窄输入框（宽度 `< 96.0`）的水平内边距（逻辑像素）。
pub const TEXT_INPUT_NARROW_PADDING: f32 = 6.0;
/// 默认输入框光标闪烁半周期（毫秒），对齐常见桌面平台的 530ms 标准节拍。
pub const DEFAULT_CARET_BLINK_MS: u64 = 530;
/// 未指定显式宽度时文本输入框的稳定默认宽度（`200px`，ADR-0142 Zero Layout Shift 契约）。
pub const TEXT_INPUT_DEFAULT_WIDTH: f32 = 200.0;

/// 计算指定时刻的光标闪烁可见性。
///
/// 当 `period_ms == 0` 时表示禁用闪烁（常亮返回 `true`）；
/// 否则按 `((now_ms.saturating_sub(epoch_ms)) / period_ms) % 2 == 0` 计算，
/// 确保 `now_ms == epoch_ms` 时必然返回 `true`。
#[must_use]
pub const fn caret_blink_visible(now_ms: u64, epoch_ms: u64, period_ms: u64) -> bool {
    if period_ms == 0 {
        return true;
    }
    ((now_ms.saturating_sub(epoch_ms)) / period_ms) % 2 == 0
}

/// 根据输入框实际绘制宽度计算水平内边距：
/// 常规宽度保持 WinUI 的 `11.0px` 左内边距，窄宽度（`< 96.0`）收缩至 `6.0px` 以避免文字与圆角边框裁切。
#[must_use]
pub const fn text_input_horizontal_padding(width: f32) -> f32 {
    if width < TEXT_INPUT_NARROW_WIDTH_THRESHOLD {
        TEXT_INPUT_NARROW_PADDING
    } else {
        11.0
    }
}
/// 聚焦态底部强调条的厚度。对齐 WinUI `TextControlBorderThemeThicknessFocused = 1,1,1,2`。
const FOCUS_BAR_HEIGHT: f32 = 2.0;
/// 内嵌按钮（清除/复制）的宽度。对齐 WinUI TextBox 模板的 `Width = 30`。
const INNER_BUTTON_WIDTH: f32 = 30.0;
/// 内嵌按钮的外边距。对齐 WinUI `TextBoxInnerButtonMargin = 0,4,4,4`。
const INNER_BUTTON_MARGIN: f32 = 4.0;
/// 局部裁剪表中文本内容区裁剪节点的固定索引（`0` 为外轮廓圆角裁剪，`1` 为文本内容区 AABB 裁剪）。
pub const TEXT_INPUT_CLIP_IDX: u32 = 1;
/// 水平滚动时为 1.5px 光标预留的右侧余量，防止光标贴边时被文本裁剪区切半。
const CARET_SCROLL_MARGIN: f32 = 2.0;
/// 尾部单色校验状态图标的光学尺寸（逻辑像素）。
const VALIDATION_ICON_SIZE: f32 = 16.0;
/// 尾部单色校验状态图标距输入框右缘的内边距（逻辑像素）。
const VALIDATION_ICON_RIGHT_PADDING: f32 = 8.0;
/// 尾部单色校验状态图标与左侧文本裁剪区之间的水平间隔（逻辑像素）。
const VALIDATION_ICON_TEXT_GAP: f32 = 6.0;

/// 文本输入框可识别的用户操作。
///
/// 复制与剪切不由控件直接执行：它们在 [`TextInputOutcome`] 中返回待复制文本，
/// 由应用程序与平台剪贴板交互。粘贴则相反：由应用程序读取剪贴板后发送 [`TextInputEvent::Paste`]。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    /// 在光标处插入文本（键入字符、输入法提交、粘贴）。
    Insert(String),
    /// 删除选区，或光标前的一个码点。
    Backspace,
    /// 删除选区，或光标后的一个码点。
    Delete,
    /// 向左移动一个码点。
    MoveLeft { extend: bool },
    /// 向右移动一个码点。
    MoveRight { extend: bool },
    /// 向左移动一个单词（`Ctrl+Left`）。
    MoveWordLeft { extend: bool },
    /// 向右移动一个单词（`Ctrl+Right`）。
    MoveWordRight { extend: bool },
    /// 删除光标前的单词（`Ctrl+Backspace`）。
    DeleteWordBack,
    /// 删除光标后的单词（`Ctrl+Delete`）。
    DeleteWordForward,
    /// 移动到文本开头。
    Home { extend: bool },
    /// 移动到文本末尾。
    End { extend: bool },
    /// `Ctrl+A` 全选。
    SelectAll,
    /// `Ctrl+C` 复制。
    Copy,
    /// `Ctrl+X` 剪切。
    Cut,
    /// `Ctrl+V` 粘贴（应用程序读取剪贴板后发送）。
    Paste(String),
    /// `Ctrl+Z` 撤销。
    Undo,
    /// `Ctrl+Shift+Z` / `Ctrl+Y` 重做。
    Redo,
    /// 指针在某字节偏移处按下。
    PointerDown { offset: usize },
    /// 按住指针移动，扩展选区。
    PointerDrag { offset: usize },
    /// 指针释放。
    PointerUp,
    /// 双击选中字节偏移周围的单词。
    DoubleClick { offset: usize },
    /// 三击选中整行（此处为整个缓冲区）。
    TripleClick,
    /// 输入法预编辑更新：用 `text` 替换当前组合区间。
    ///
    /// `cursor` 是组合文本内部的字节偏移（缺省为末尾），用于放置组合光标。
    /// 组合文本是缓冲区中的真实内容，连续更新只保留最新一份。
    ImePreedit {
        /// 本次组合文本。
        text: String,
        /// 组合文本内的光标字节偏移。
        cursor: Option<usize>,
    },
    /// 输入法提交；`text` 替换组合区间，无组合区间时在光标处插入。
    ImeCommit {
        /// 最终提交文本。
        text: String,
    },
    /// 取消输入法组合并丢弃组合区间。
    ImeCancel,
    /// 按下 `Enter` 键提交当前单行输入内容。
    Submit,
}

impl TextInputEvent {
    /// 将统一命令目录的文本命令映射为组件内部事件（保留原有手动事件兼容）。
    #[must_use]
    pub fn from_command(id: &unbound_input::CommandId, clipboard: Option<&str>) -> Option<Self> {
        match id.as_str() {
            unbound_input::commands::builtin_commands::TEXT_COPY => Some(Self::Copy),
            unbound_input::commands::builtin_commands::TEXT_CUT => Some(Self::Cut),
            unbound_input::commands::builtin_commands::TEXT_PASTE => {
                Some(Self::Paste(clipboard.unwrap_or_default().to_owned()))
            }
            unbound_input::commands::builtin_commands::TEXT_SELECT_ALL => Some(Self::SelectAll),
            unbound_input::commands::builtin_commands::TEXT_UNDO => Some(Self::Undo),
            unbound_input::commands::builtin_commands::TEXT_REDO => Some(Self::Redo),
            _ => None,
        }
    }
}

/// 单次归约的输出结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInputOutcome {
    /// 编辑缓冲区或选区是否发生变化。
    pub changed: bool,
    /// 应用程序必须写入剪贴板的文本（`Ctrl+C`）。
    pub copied: Option<String>,
    /// 应用程序必须写入剪贴板并从缓冲区移除的文本（`Ctrl+X`）。
    pub cut: Option<String>,
    /// 应用程序应读取剪贴板并发送 [`TextInputEvent::Paste`]。
    pub paste_requested: bool,
    /// 用户按下 `Enter` 键请求提交当前文本。
    pub submitted: bool,
}

impl TextInputOutcome {
    fn changed() -> Self {
        Self {
            changed: true,
            ..Self::default()
        }
    }
}

/// 输入框内容的校验状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValidationState {
    /// 无校验消息。
    #[default]
    None,
    /// 内容无效。
    Error,
    /// 内容需警告但仍可接受。
    Warning,
}

/// 单行文本输入框的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TextInputDesc {
    /// 输入框矩形。
    pub rect: Rect,
    /// 历史无障碍标签字段（兼容旧调用点；永不写入或覆盖文本缓冲区）。
    pub label: String,
    /// 显式无障碍名称（优先级高于 `label` 与 `placeholder`；永不写入文本缓冲区）。
    pub accessible_name: Option<String>,
    /// 显式受控文本值（仅在 `Some(...)` 时初始化并每帧同步到 `TextEditState`）。
    pub controlled_value: Option<String>,
    /// 缓冲区为空时显示的占位文本。
    pub placeholder: String,
    /// 禁用交互与聚焦。
    pub disabled: bool,
    /// 文本可选中与复制，但不可编辑。
    pub read_only: bool,
    /// 掩码隐藏字符，且拒绝复制/剪切。
    pub password: bool,
    /// 校验状态，驱动边框颜色。
    pub validation: ValidationState,
    /// 非空时显示清除按钮。
    pub clearable: bool,
    /// 显示尾部一键复制按钮（常用于只读地址/哈希/路径框）。
    pub copyable: bool,
    /// 一键复制按钮是否处于“已复制”确认态。
    pub copied: bool,
    /// 缓冲区最大字节长度。
    pub max_bytes: usize,
    /// 绘制顺序键。
    pub z: u16,
    /// 圆角半径。
    pub radius: f32,
    /// 字号（供调用方塑形时使用）。
    pub font_size: f32,
    /// 文本水平对齐方式（默认左对齐；窄输入框如页码输入可设为居中）。
    pub text_align: AlignX,
    /// 无边框内嵌模式：隐藏自身背景、描边、底边强调条与外扩焦点环，便于嵌入自定义圆角容器。
    pub borderless: bool,
    /// 是否在存在校验错误或警告时于输入框尾部内嵌单色状态图标（严守 ADR-0078，零布局偏移）。
    pub show_validation_icon: bool,
    /// 控件级稀疏样式覆写补丁（最高优先级）。
    pub style_patch: crate::style_patch::StylePatch,
}

impl TextInputDesc {
    /// 使用默认尺寸创建的输入框。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            accessible_name: None,
            controlled_value: None,
            placeholder: String::new(),
            disabled: false,
            read_only: false,
            password: false,
            validation: ValidationState::None,
            clearable: false,
            copyable: false,
            copied: false,
            max_bytes: 1 << 20,
            z: 720,
            radius: TEXT_INPUT_RADIUS,
            font_size: TEXT_INPUT_FONT_SIZE,
            text_align: AlignX::Left,
            borderless: false,
            show_validation_icon: false,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    /// 设置控件级稀疏样式覆写补丁。
    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    /// 设置文本水平对齐方式。
    #[must_use]
    pub const fn with_text_align(mut self, text_align: AlignX) -> Self {
        self.text_align = text_align;
        self
    }

    /// 启用或关闭无边框内嵌模式（隐藏控件自身背景、边框、强调底线与焦点环）。
    #[must_use]
    pub const fn borderless(mut self, borderless: bool) -> Self {
        self.borderless = borderless;
        self
    }

    /// 启用或关闭尾部单色校验状态图标（`Error` / `Warning` 时自动内嵌显示并避让文本裁剪区）。
    #[must_use]
    pub const fn with_validation_icon(mut self, show: bool) -> Self {
        self.show_validation_icon = show;
        self
    }

    /// 设置占位文本。
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// 设置无障碍名称（仅用于无障碍树与语义标识，永不写入或覆盖输入缓冲区）。
    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.accessible_name = (!name.is_empty()).then_some(name);
        self
    }

    /// 设置显式受控文本值（每帧同步到 `TextEditState` 文本缓冲区）。
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.controlled_value = Some(value.into());
        self
    }

    /// 返回当前生效的无障碍名称（优先 `accessible_name`，次选 `label`，最后回退到 `placeholder`）。
    #[must_use]
    pub fn effective_accessible_name(&self) -> &str {
        if let Some(name) = self.accessible_name.as_deref()
            && !name.is_empty()
        {
            return name;
        }
        if !self.label.is_empty() {
            return &self.label;
        }
        &self.placeholder
    }

    /// 设置无障碍标签（仅用于无障碍语义，永不写入文本缓冲区）。
    #[deprecated(
        note = "use with_accessible_name() for accessibility labels or with_value() / TextInputDesc::text() for controlled text"
    )]
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置为只读状态。
    #[must_use]
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// 设置为密码掩码模式。
    #[must_use]
    pub fn password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    /// 设置校验状态。
    #[must_use]
    pub fn with_validation(mut self, validation: ValidationState) -> Self {
        self.validation = validation;
        self
    }

    /// 启用清除按钮。
    #[must_use]
    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    /// 启用尾部一键复制按钮（常用于只读地址、哈希或路径框）。
    #[must_use]
    pub fn copyable(mut self, copyable: bool) -> Self {
        self.copyable = copyable;
        self
    }

    /// 设置“已复制”确认高亮状态。
    #[must_use]
    pub fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// 位于尾部的一键复制按钮矩形。
    ///
    /// 与 WinUI 内嵌按钮一致：宽 30、上下右各留 4px（`TextBoxInnerButtonMargin = 0,4,4,4`）。
    #[must_use]
    pub fn copy_rect(&self) -> Rect {
        let height = (self.rect.size.y - INNER_BUTTON_MARGIN * 2.0).max(16.0);
        Rect::new(
            self.rect.max().x - INNER_BUTTON_MARGIN - INNER_BUTTON_WIDTH,
            self.rect.origin.y + INNER_BUTTON_MARGIN,
            INNER_BUTTON_WIDTH,
            height,
        )
    }

    /// 设置最大字节预算。
    #[must_use]
    pub fn max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// 待塑形与绘制的文本。
    ///
    /// 密码框会将每个标量值替换为 `•`；调用方应塑形此返回值而非 [`TextEditState::text`]。
    #[must_use]
    pub fn display_text(&self, text: &str) -> String {
        if self.password {
            "\u{2022}".repeat(text.chars().count())
        } else {
            text.to_owned()
        }
    }

    /// 尾部清除按钮矩形。
    ///
    /// WinUI 的 `DeleteButton` 是一枚 30px 宽的内嵌按钮，四周留 4px
    /// （`TextBoxInnerButtonMargin = 0,4,4,4`），而不是贴着文字的 16px 小圆点。
    #[must_use]
    pub fn clear_rect(&self) -> Rect {
        let height = (self.rect.size.y - INNER_BUTTON_MARGIN * 2.0).max(16.0);
        Rect::new(
            self.rect.max().x - INNER_BUTTON_MARGIN - INNER_BUTTON_WIDTH,
            self.rect.origin.y + INNER_BUTTON_MARGIN,
            INNER_BUTTON_WIDTH,
            height,
        )
    }

    /// 计算文本内容区的可见裁剪与布局矩形（用于局部文本裁剪、水平滚动视口与指针命中）。
    ///
    /// 常规宽度左右各留 `11px` 内边距（窄宽度 `< 96px` 收缩至 `6px`），上下各留 `2px`；
    /// 开启 `copyable` 时右侧自动扣除内嵌复制按钮宽及其左右边距，避免长文本覆盖复制按钮。
    #[must_use]
    pub fn text_content_rect(&self) -> Rect {
        self.text_content_rect_for(false, self.disabled)
    }

    /// 计算尾部单色校验状态图标的布局矩形；无校验状态或未开启时返回 `None`。
    #[must_use]
    pub fn validation_icon_rect(&self) -> Option<Rect> {
        self.validation_icon_rect_for(false, self.disabled)
    }

    /// 结合当前文本非空态与禁用态计算尾部单色校验状态图标矩形。
    #[must_use]
    pub fn validation_icon_rect_for(&self, has_text: bool, disabled: bool) -> Option<Rect> {
        if !self.show_validation_icon || self.validation == ValidationState::None || self.borderless
        {
            return None;
        }
        let has_trailing_button =
            self.copyable || (self.clearable && has_text && !disabled && !self.read_only);
        let right_edge = if has_trailing_button {
            self.rect.max().x
                - INNER_BUTTON_MARGIN * 2.0
                - INNER_BUTTON_WIDTH
                - VALIDATION_ICON_TEXT_GAP
        } else {
            self.rect.max().x - VALIDATION_ICON_RIGHT_PADDING
        };
        let x = (right_edge - VALIDATION_ICON_SIZE).max(self.rect.origin.x);
        let y = self.rect.origin.y + (self.rect.height() - VALIDATION_ICON_SIZE) * 0.5;
        Some(Rect::new(x, y, VALIDATION_ICON_SIZE, VALIDATION_ICON_SIZE))
    }

    /// 结合当前文本非空态与禁用态计算文本内容区矩形。
    ///
    /// 当开启 `copyable`，或开启 `clearable` 且当前存在可清除文本时，右侧统一扣除内嵌按钮占位宽；
    /// 当开启 `show_validation_icon` 且存在校验错误/警告时，同步为尾部单色状态图标预留空间。
    #[must_use]
    pub fn text_content_rect_for(&self, has_text: bool, disabled: bool) -> Rect {
        let pad_x = text_input_horizontal_padding(self.rect.width());
        let has_trailing_button =
            self.copyable || (self.clearable && has_text && !disabled && !self.read_only);
        let has_validation_icon = self.show_validation_icon
            && self.validation != ValidationState::None
            && !self.borderless;
        let right_inset = match (has_trailing_button, has_validation_icon) {
            (true, true) => {
                INNER_BUTTON_WIDTH
                    + INNER_BUTTON_MARGIN * 2.0
                    + VALIDATION_ICON_SIZE
                    + VALIDATION_ICON_TEXT_GAP * 2.0
            }
            (true, false) => INNER_BUTTON_WIDTH + INNER_BUTTON_MARGIN * 2.0,
            (false, true) => {
                VALIDATION_ICON_RIGHT_PADDING + VALIDATION_ICON_SIZE + VALIDATION_ICON_TEXT_GAP
            }
            (false, false) => pad_x,
        };
        Rect::new(
            self.rect.origin.x + pad_x,
            self.rect.origin.y + 2.0,
            (self.rect.width() - pad_x - right_inset).max(0.0),
            (self.rect.height() - 4.0).max(0.0),
        )
    }

    fn editable(&self) -> bool {
        !self.disabled && !self.read_only
    }

    fn accessible_label(&self) -> String {
        self.effective_accessible_name().to_owned()
    }
}

/// 单个撤销检查点。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    text: String,
    cursor: usize,
    anchor: usize,
}

/// 内部可变水平滚动偏移（以 `f32::to_bits()` 存储在 `AtomicU32` 中）。
///
/// 允许声明式 `emit_laid_out` 在只读 `&TextEditState` 视图下依据真实字体塑形结果
/// 同步回写 `scroll_x`（聚焦态光标跟随、失焦态归零），从而与下一次 `reduce` 指针命中坐标保持一致。
struct ScrollOffset(AtomicU32);

impl ScrollOffset {
    fn new(value: f32) -> Self {
        let clamped = if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        };
        Self(AtomicU32::new(clamped.to_bits()))
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    fn set(&self, value: f32) {
        let clamped = if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        };
        self.0.store(clamped.to_bits(), Ordering::Relaxed);
    }
}

impl Default for ScrollOffset {
    fn default() -> Self {
        Self(AtomicU32::new(0))
    }
}

impl Clone for ScrollOffset {
    fn clone(&self) -> Self {
        Self::new(self.get())
    }
}

impl core::fmt::Debug for ScrollOffset {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ScrollOffset").field(&self.get()).finish()
    }
}

impl PartialEq for ScrollOffset {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

/// 单个文本输入框的可编辑状态。
///
/// 光标与锚点均是进入 [`Self::text`] 的**字节偏移**，且始终位于 UTF-8 边界上。
/// 二元组 `(anchor, cursor)` 表示选区：两者相等表示“无选区”。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextEditState {
    text: String,
    cursor: usize,
    anchor: usize,
    scroll_x: ScrollOffset,
    preedit: Option<(usize, usize)>,
    /// 组合开始前的缓冲区快照，用于取消或提交时形成单个撤销步骤。
    preedit_origin: Option<Snapshot>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// 连续键入合并为单次撤销步骤。
    coalescing: bool,
    /// 指针拖拽扩展选区所基于的锚点。
    drag_anchor: Option<usize>,
    /// 经由 `Enter` 键产生的待消费提交标记。
    pending_submit: bool,
}

impl TextEditState {
    /// 创建空输入框状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建预填文本的输入框状态，光标位于末尾。
    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.len();
        Self {
            text,
            cursor,
            anchor: cursor,
            ..Self::default()
        }
    }

    /// 文本缓冲区引用（含活跃 IME 预编辑组合串，供渲染层绘制下划线组合态）。
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 返回已提交文本快照（IME 预编辑期间返回组合前文本，避免未提交内容污染实时过滤）。
    #[must_use]
    pub fn committed_text(&self) -> &str {
        self.preedit_origin
            .as_ref()
            .map_or(self.text.as_str(), |origin| origin.text.as_str())
    }

    /// 光标字节偏移量。
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// 选区锚点字节偏移量。
    #[must_use]
    pub const fn anchor(&self) -> usize {
        self.anchor
    }

    /// 是否存在尚未被上层消费的 `Enter` 提交请求。
    #[must_use]
    pub const fn has_pending_submit(&self) -> bool {
        self.pending_submit
    }

    /// 读取并清除待消费的 `Enter` 提交标记。
    pub fn take_pending_submit(&mut self) -> bool {
        core::mem::replace(&mut self.pending_submit, false)
    }

    /// 水平滚动偏移量（逻辑像素）。
    #[must_use]
    pub fn scroll_x(&self) -> f32 {
        self.scroll_x.get()
    }

    /// 若输入法组合输入激活，返回预编辑字节区间。
    #[must_use]
    pub const fn preedit(&self) -> Option<(usize, usize)> {
        self.preedit
    }

    /// 输入框是否存在非空选区。
    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.cursor != self.anchor
    }

    /// 排序后的 `(start, end)` 选区字节区间。
    #[must_use]
    pub fn selection(&self) -> Option<(usize, usize)> {
        if !self.has_selection() {
            return None;
        }
        Some((self.cursor.min(self.anchor), self.cursor.max(self.anchor)))
    }

    /// 当前选中的文本。
    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection()?;
        self.text.get(start..end)
    }

    /// 替换整个缓冲区并将光标置于末尾。
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.normalize();
    }

    /// 替换整个缓冲区，同时尽可能保留当前光标和选区位置（夹紧至新文本字符边界）。
    pub fn set_text_preserving_cursor(&mut self, text: impl Into<String>) {
        let new_text = text.into();
        if self.text == new_text {
            return;
        }
        self.text = new_text;
        self.preedit = None;
        self.preedit_origin = None;
        self.normalize();
    }

    /// 设置水平滚动偏移量，夹紧至非负值。
    pub fn set_scroll_x(&mut self, scroll_x: f32) {
        self.scroll_x.set(scroll_x);
    }

    /// 滚动最小距离使光标落入可见窗口内。
    ///
    /// `caret_x` 为光标在文本自身（未滚动）坐标空间中的位置；
    /// 光标将被保持在 `[scroll_x, scroll_x + viewport_width]` 范围内。
    pub fn ensure_caret_visible(&mut self, caret_x: f32, viewport_width: f32) {
        let viewport_width = viewport_width.max(0.0);
        let mut next = self.scroll_x.get();
        if caret_x < next {
            next = caret_x.max(0.0);
        } else if caret_x > next + viewport_width {
            next = (caret_x - viewport_width).max(0.0);
        }
        self.scroll_x.set(next);
    }

    /// 依据聚焦态、光标未滚动横坐标、可见视口宽度与文本总宽度同步 `scroll_x` 并返回最新值。
    ///
    /// - 失焦态（`!focused`）直接复位为 `0.0`，左对齐展示文本开头（对齐 WinUI `TextBox`）；
    /// - 聚焦态（`focused`）先将滚动偏移钳制在内容可滚范围内，再按最小距离滚动以保证光标及右侧余量完整可见。
    #[must_use]
    pub fn sync_scroll_for_viewport(
        &self,
        focused: bool,
        caret_x: f32,
        viewport_width: f32,
        content_width: f32,
    ) -> f32 {
        if !focused {
            self.scroll_x.set(0.0);
            return 0.0;
        }
        let viewport_width = if viewport_width.is_finite() {
            viewport_width.max(0.0)
        } else {
            0.0
        };
        let content_width = if content_width.is_finite() {
            content_width.max(0.0)
        } else {
            0.0
        };
        let max_scroll = (content_width + CARET_SCROLL_MARGIN - viewport_width).max(0.0);
        let mut next = self.scroll_x.get().clamp(0.0, max_scroll);
        if caret_x.is_finite() {
            let caret_x = caret_x.max(0.0);
            if caret_x < next {
                next = caret_x;
            } else if caret_x + CARET_SCROLL_MARGIN > next + viewport_width {
                next = (caret_x + CARET_SCROLL_MARGIN - viewport_width).max(0.0);
            }
        }
        self.scroll_x.set(next);
        next
    }

    /// 在归约阶段使用估算宽度同步聚焦态水平滚动偏移。
    pub fn sync_scroll_estimate(&mut self, caret_x: f32, viewport_width: f32, content_width: f32) {
        let _ = self.sync_scroll_for_viewport(true, caret_x, viewport_width, content_width);
    }

    /// 将光标移动到指定字节偏移并夹紧到字符边界。
    ///
    /// `extend` 为 true 时保留锚点以扩展或收缩选区。
    pub fn set_cursor(&mut self, offset: usize, extend: bool) {
        let cursor = floor_boundary(&self.text, offset);
        self.cursor = cursor;
        if !extend {
            self.anchor = cursor;
        }
    }

    /// 全选文本。
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
        self.coalescing = false;
    }

    /// 使用 `shaped` 通过点击 `local_x`（相对于文本原点）定位光标。
    pub fn pointer_down_at(
        &mut self,
        shaped: &unbound_text::ShapedText,
        local_x: f32,
        extend: bool,
    ) {
        let x = local_x + self.scroll_x.get();
        let offset = shaped.hit_byte_index(&self.text, Vec2::new(x, 0.0));
        self.set_cursor(offset, extend);
    }

    /// 拖拽到 `local_x`（相对于文本原点）时扩展选区。
    pub fn drag_to(&mut self, shaped: &unbound_text::ShapedText, local_x: f32) {
        let x = local_x + self.scroll_x.get();
        let offset = shaped.hit_byte_index(&self.text, Vec2::new(x, 0.0));
        self.set_cursor(offset, true);
    }

    /// 选中 `local_x` 处的单词（双击）。
    pub fn double_click_at(&mut self, shaped: &unbound_text::ShapedText, local_x: f32) {
        let x = local_x + self.scroll_x.get();
        let offset = shaped.hit_byte_index(&self.text, Vec2::new(x, 0.0));
        if let Some((start, end)) = word_range(&self.text, offset) {
            self.anchor = start;
            self.cursor = end;
            self.coalescing = false;
        }
    }

    /// 选中全部文本（三击）。
    pub fn triple_click(&mut self) {
        self.select_all();
    }

    /// 在光标处插入文本并替换当前选区。
    ///
    /// 缓冲区会夹紧至 `max_bytes`，且不会拆分码点。
    pub fn insert(&mut self, text: &str, max_bytes: usize) {
        self.insert_with(text, max_bytes, true);
    }

    #[expect(
        clippy::string_slice,
        reason = "selection start/end and accepted byte length are normalized via floor_boundary"
    )]
    fn insert_with(&mut self, text: &str, max_bytes: usize, coalesce: bool) {
        if text.is_empty() {
            return;
        }
        self.push_undo(coalesce);
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        let mut next = String::with_capacity(self.text.len() + text.len());
        next.push_str(&self.text[..start]);
        next.push_str(text);
        next.push_str(&self.text[end..]);
        let mut inserted_len = text.len();
        if next.len() > max_bytes {
            // 尽量取最多能放下的完整码点。
            let room = max_bytes.saturating_sub(self.text.len() - (end - start));
            let mut accepted = 0usize;
            for (index, character) in text.char_indices() {
                let after = index + character.len_utf8();
                if after > room {
                    break;
                }
                accepted = after;
            }
            inserted_len = accepted;
            next.clear();
            next.push_str(&self.text[..start]);
            next.push_str(&text[..accepted]);
            next.push_str(&self.text[end..]);
        }
        self.text = next;
        self.cursor = floor_boundary(&self.text, start + inserted_len);
        self.anchor = self.cursor;
        self.normalize();
    }

    /// 删除选区，或光标前的一个码点。
    pub fn backspace(&mut self) {
        let (start, end) = self.selection().unwrap_or_else(|| {
            let start = prev_boundary(&self.text, self.cursor);
            (start, self.cursor)
        });
        if start == end {
            return;
        }
        self.push_undo(false);
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = start;
        self.normalize();
    }

    /// 删除选区，或光标后的一个码点。
    pub fn delete_forward(&mut self) {
        let (start, end) = self.selection().unwrap_or_else(|| {
            let end = next_boundary(&self.text, self.cursor);
            (self.cursor, end)
        });
        if start == end {
            return;
        }
        self.push_undo(false);
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = start;
        self.normalize();
    }

    /// 删除选区，或光标前的单词。
    pub fn delete_word_backward(&mut self) {
        let (start, end) = self
            .selection()
            .unwrap_or_else(|| (prev_word_boundary(&self.text, self.cursor), self.cursor));
        if start == end {
            return;
        }
        self.push_undo(false);
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = start;
        self.normalize();
    }

    /// 删除选区，或光标后的单词。
    pub fn delete_word_forward(&mut self) {
        let (start, end) = self
            .selection()
            .unwrap_or_else(|| (self.cursor, next_word_boundary(&self.text, self.cursor)));
        if start == end {
            return;
        }
        self.push_undo(false);
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = start;
        self.normalize();
    }

    /// 撤销一步，返回是否实际执行了撤销。
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.snapshot());
        self.restore(snapshot);
        self.coalescing = false;
        true
    }

    /// 重做一步，返回是否实际执行了重做。
    pub fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.snapshot());
        self.restore(snapshot);
        self.coalescing = false;
        true
    }

    /// 丢弃撤销历史（例如加载了其他文档之后）。
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.coalescing = false;
    }

    /// 用新的组合文本替换当前组合区间。
    ///
    /// 组合文本真实写入缓冲区；连续调用只保留最新一份，不会累积。
    /// 组合开始时会记录缓冲区快照，使取消或提交各自形成一个撤销步骤。
    #[expect(
        clippy::string_slice,
        reason = "accepted byte length is normalized via floor_boundary"
    )]
    fn set_preedit(&mut self, text: &str, cursor: Option<usize>, max_bytes: usize) {
        if self.preedit.is_none() {
            self.preedit_origin = Some(self.snapshot());
        }
        let (start, end) = self
            .preedit
            .unwrap_or_else(|| self.selection().unwrap_or((self.cursor, self.cursor)));
        let start = floor_boundary(&self.text, start);
        let end = floor_boundary(&self.text, end).max(start);
        let accepted = self.replace_range(start, end, text, max_bytes);
        self.preedit = Some((start, start + accepted));
        let offset = floor_boundary(&text[..accepted], cursor.unwrap_or(accepted));
        self.cursor = start + offset;
        self.anchor = self.cursor;
        self.coalescing = false;
    }

    /// 取消组合输入并恢复组合前的缓冲区状态。
    ///
    /// 无组合区间时不做任何事；返回是否清理了组合。
    pub fn cancel_composition(&mut self) -> bool {
        if self.preedit.is_none() {
            return false;
        }
        self.cancel_preedit();
        true
    }

    /// 取消组合输入并恢复组合前的缓冲区状态。
    fn cancel_preedit(&mut self) {
        let Some(origin) = self.preedit_origin.take() else {
            self.preedit = None;
            return;
        };
        self.preedit = None;
        self.restore(origin);
        self.coalescing = false;
    }

    /// 用提交文本替换组合区间；无组合区间时在光标处插入。
    ///
    /// 提交是整段组合的终点：撤销栈只记录一次“组合前”的快照。
    fn commit_preedit(&mut self, text: &str, max_bytes: usize) {
        let Some((start, end)) = self.preedit.take() else {
            self.insert_with(text, max_bytes, false);
            return;
        };
        if let Some(origin) = self.preedit_origin.take() {
            self.undo.push(origin);
            if self.undo.len() > 256 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        let start = floor_boundary(&self.text, start);
        let end = floor_boundary(&self.text, end).max(start);
        let accepted = self.replace_range(start, end, text, max_bytes);
        self.cursor = start + accepted;
        self.anchor = self.cursor;
        self.coalescing = false;
    }

    /// 在 `start..end` 内写入 `text`（受 `max_bytes` 限制），不写撤销栈。
    ///
    /// 返回实际写入的字节数。
    #[expect(
        clippy::string_slice,
        reason = "start, end, and accepted byte offsets are normalized via floor_boundary"
    )]
    fn replace_range(&mut self, start: usize, end: usize, text: &str, max_bytes: usize) -> usize {
        let room = max_bytes.saturating_sub(self.text.len() - (end - start));
        let mut accepted = 0usize;
        for (index, character) in text.char_indices() {
            let after = index + character.len_utf8();
            if after > room {
                break;
            }
            accepted = after;
        }
        let mut next = String::with_capacity(self.text.len() + accepted);
        next.push_str(&self.text[..start]);
        next.push_str(&text[..accepted]);
        next.push_str(&self.text[end..]);
        self.text = next;
        accepted
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.text = snapshot.text;
        self.cursor = snapshot.cursor;
        self.anchor = snapshot.anchor;
        self.normalize();
    }

    /// 将连续键入合并为单个撤销步骤。
    fn push_undo(&mut self, coalesce: bool) {
        if !(coalesce && self.coalescing) {
            let snapshot = self.snapshot();
            self.undo.push(snapshot);
            // 长时间编辑会话的历史记录不得无限制增长。
            if self.undo.len() > 256 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.coalescing = coalesce;
    }

    /// 确保光标保持在字符边界及缓冲区范围内。
    fn normalize(&mut self) {
        self.cursor = floor_boundary(&self.text, self.cursor);
        self.anchor = floor_boundary(&self.text, self.anchor);
    }
}

/// 响应单个事件推进文本输入框状态。
pub fn reduce_text_input(
    desc: &TextInputDesc,
    edit: &mut TextEditState,
    event: &TextInputEvent,
) -> TextInputOutcome {
    if desc.disabled {
        return TextInputOutcome::default();
    }
    // 组合期间收到非 IME 事件时，先丢弃组合文本，避免它被当作已提交内容。
    // 复制只读取当前缓冲区，不会改变编辑状态，因此不触发取消。
    let cancel_composition = !matches!(
        event,
        TextInputEvent::ImePreedit { .. }
            | TextInputEvent::ImeCommit { .. }
            | TextInputEvent::ImeCancel
            | TextInputEvent::Copy
    );
    if cancel_composition && edit.preedit().is_some() {
        edit.cancel_preedit();
    }
    match event {
        TextInputEvent::Insert(text) => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.insert(text, desc.max_bytes);
            TextInputOutcome::changed()
        }
        TextInputEvent::Backspace => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.backspace();
            TextInputOutcome::changed()
        }
        TextInputEvent::Delete => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.delete_forward();
            TextInputOutcome::changed()
        }
        TextInputEvent::DeleteWordBack => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.delete_word_backward();
            TextInputOutcome::changed()
        }
        TextInputEvent::DeleteWordForward => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.delete_word_forward();
            TextInputOutcome::changed()
        }
        TextInputEvent::MoveLeft { extend } => {
            let cursor = prev_boundary(edit.text(), edit.cursor());
            edit.set_cursor(cursor, *extend);
            TextInputOutcome::changed()
        }
        TextInputEvent::MoveRight { extend } => {
            let cursor = next_boundary(edit.text(), edit.cursor());
            edit.set_cursor(cursor, *extend);
            TextInputOutcome::changed()
        }
        TextInputEvent::MoveWordLeft { extend } => {
            let cursor = prev_word_boundary(edit.text(), edit.cursor());
            edit.set_cursor(cursor, *extend);
            TextInputOutcome::changed()
        }
        TextInputEvent::MoveWordRight { extend } => {
            let cursor = next_word_boundary(edit.text(), edit.cursor());
            edit.set_cursor(cursor, *extend);
            TextInputOutcome::changed()
        }
        TextInputEvent::Home { extend } => {
            edit.set_cursor(0, *extend);
            TextInputOutcome::changed()
        }
        TextInputEvent::End { extend } => {
            let end = edit.text().len();
            edit.set_cursor(end, *extend);
            TextInputOutcome::changed()
        }
        TextInputEvent::SelectAll => {
            edit.select_all();
            TextInputOutcome::changed()
        }
        TextInputEvent::Copy => {
            if desc.password {
                return TextInputOutcome::default();
            }
            TextInputOutcome {
                copied: edit.selected_text().map(str::to_owned),
                ..TextInputOutcome::default()
            }
        }
        TextInputEvent::Cut => {
            if !desc.editable() || desc.password {
                return TextInputOutcome::default();
            }
            let Some(text) = edit.selected_text().map(str::to_owned) else {
                return TextInputOutcome::default();
            };
            edit.backspace();
            TextInputOutcome {
                changed: true,
                cut: Some(text),
                ..TextInputOutcome::default()
            }
        }
        TextInputEvent::Paste(text) => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.insert_with(text, desc.max_bytes, false);
            TextInputOutcome::changed()
        }
        TextInputEvent::Undo => TextInputOutcome {
            changed: edit.undo(),
            ..TextInputOutcome::default()
        },
        TextInputEvent::Redo => TextInputOutcome {
            changed: edit.redo(),
            ..TextInputOutcome::default()
        },
        TextInputEvent::PointerDown { offset } => {
            edit.drag_anchor = Some(*offset);
            edit.set_cursor(*offset, false);
            TextInputOutcome::changed()
        }
        TextInputEvent::PointerDrag { offset } => {
            let anchor = edit.drag_anchor.unwrap_or(edit.anchor());
            edit.anchor = floor_boundary(edit.text(), anchor);
            edit.set_cursor(*offset, true);
            TextInputOutcome::changed()
        }
        TextInputEvent::PointerUp => {
            edit.drag_anchor = None;
            TextInputOutcome::default()
        }
        TextInputEvent::DoubleClick { offset } => {
            if let Some((start, end)) = word_range(edit.text(), *offset) {
                edit.anchor = start;
                edit.cursor = end;
            } else {
                edit.set_cursor(*offset, false);
            }
            TextInputOutcome::changed()
        }
        TextInputEvent::TripleClick => {
            edit.select_all();
            TextInputOutcome::changed()
        }
        TextInputEvent::ImePreedit { text, cursor } => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.set_preedit(text, *cursor, desc.max_bytes);
            TextInputOutcome::changed()
        }
        TextInputEvent::ImeCommit { text } => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            let had_composition = edit.preedit().is_some();
            edit.commit_preedit(text, desc.max_bytes);
            TextInputOutcome {
                changed: had_composition || !text.is_empty(),
                ..TextInputOutcome::default()
            }
        }
        TextInputEvent::ImeCancel => {
            if edit.preedit().is_some() {
                edit.cancel_preedit();
                TextInputOutcome::changed()
            } else {
                TextInputOutcome::default()
            }
        }
        TextInputEvent::Submit => {
            if !desc.editable() {
                return TextInputOutcome::default();
            }
            edit.pending_submit = true;
            TextInputOutcome {
                submitted: true,
                ..TextInputOutcome::default()
            }
        }
    }
}

/// 输出器绘制所需的已测量文本几何信息。
///
/// 调用方负责塑形文本（其持有字体、图集与缩放），
/// 并在与 [`TextInputDesc::rect`] 相同的坐标空间中传回光标与选区矩形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInputVisual {
    /// 光标矩形。
    pub caret: Rect,
    /// 选区矩形（若选中了任何文本）。
    pub selection: Option<Rect>,
    /// 已测量的输入法预编辑矩形（若组合输入激活）。
    pub preedit: Option<Rect>,
    /// 光标是否处于闪烁可见阶段。
    pub caret_visible: bool,
}

impl Default for TextInputVisual {
    fn default() -> Self {
        Self {
            caret: Rect::ZERO,
            selection: None,
            preedit: None,
            caret_visible: true,
        }
    }
}

/// 绑定了节点标识、编辑状态与已测量布局的文本输入框。
#[derive(Clone, Debug)]
pub struct TextInputWidget {
    /// 控件标识。
    pub node: u64,
    /// 描述符。
    pub desc: TextInputDesc,
    /// 编辑状态。
    pub edit: TextEditState,
    /// 已测量的光标/选区几何信息。
    pub visual: TextInputVisual,
}

impl WidgetDesc for TextInputWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn disabled(&self) -> bool {
        self.desc.disabled
    }

    fn emit(&self, state: ControlState, glyphs: &mut [GlyphQuad]) -> WidgetOutput {
        emit_text_input(
            self.node,
            &self.desc,
            state,
            &self.edit,
            &self.visual,
            glyphs,
        )
    }
}

/// 纯输出器。
///
/// 对于固定字形串，图元数量保持恒定：选区与光标槽位始终写入，
/// 仅通过不透明度指示其是否可见。
#[must_use]
pub fn emit_text_input(
    node: u64,
    desc: &TextInputDesc,
    state: ControlState,
    edit: &TextEditState,
    visual: &TextInputVisual,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_text_input_with_defaults(node, desc, state, edit, visual, glyphs, None)
}

/// 纯输出器，应用 4 级确定性样式优先级（局部 `StylePatch` > 应用级默认表 > Fluent 常量）。
#[must_use]
pub fn emit_text_input_with_defaults(
    node: u64,
    desc: &TextInputDesc,
    state: ControlState,
    edit: &TextEditState,
    visual: &TextInputVisual,
    glyphs: &mut [GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::TextInput,
    );
    let rect = desc.rect;
    let effective_radius = patch.radius.unwrap_or(desc.radius);
    let radii = [effective_radius; 4];
    let border_width = patch.border_width.unwrap_or(1.0);
    let z = desc.z;
    let mut primitives = Vec::with_capacity(5 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    // 填充槽位对齐 WinUI：静息 `ControlFillColorDefault`、悬停
    // `ControlFillColorSecondary`、禁用 `ControlFillColorDisabled`。
    let fill = if desc.borderless {
        Token::NONE
    } else if state.disabled {
        patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
    } else if state.phase == crate::PointerPhase::Hovered {
        patch.bg_hover.unwrap_or(Token::CONTROL_HOVER)
    } else {
        patch.bg.unwrap_or(Token::CONTROL_FILL)
    };
    // 描边 `ControlStrokeColorDefault` 为 1px（`TextControlBorderThemeThickness = 1`）；
    // 校验错误/警告改用语义色整圈覆盖。填充与 1px 基描边合并为单个 `SubElement::Background`
    // 图元，复用 `uber.frag` 互斥分环公式消除圆弧暗缝；无边框态（`border == Token::NONE`）由
    // `primitive::instance` 自动将有效线宽归零，无透明外环镂空。
    let border = if desc.borderless {
        Token::NONE
    } else if state.disabled {
        patch
            .border_disabled
            .unwrap_or(Token::CONTROL_DISABLED_BORDER)
    } else {
        match desc.validation {
            ValidationState::Error => Token::INPUT_BORDER_ERROR,
            ValidationState::Warning => Token::INPUT_BORDER_WARNING,
            ValidationState::None => {
                if state.phase == crate::PointerPhase::Hovered {
                    patch
                        .border_hover
                        .or(patch.border)
                        .unwrap_or(Token::CONTROL_STROKE)
                } else {
                    patch.border.unwrap_or(Token::CONTROL_STROKE)
                }
            }
        }
    };
    primitives.push(outlined(
        rect,
        effective_radius,
        fill,
        border,
        border_width,
        0.0,
        z,
    ));

    // 局部裁剪表（ADR-0042）：
    // - `clips[0]`（`corner_clip_idx`）：控件外轮廓圆角裁剪，供底边强调条与强描边底线共用；
    // - `clips[1]`（`text_clip_idx`）：文本内容区硬裁剪，自动扣除内嵌复制/清除按钮宽度，
    //   统一绑定至选区、光标、预编辑下划线与所有字形图元，杜绝长文本溢出右缘或遮挡按钮。
    let mut clips = Vec::with_capacity(2);
    let corner_clip_idx = clips.len() as u32;
    clips.push(rounded_clip_node(rect, effective_radius));
    let text_clip_rect = desc.text_content_rect_for(!edit.text().is_empty(), state.disabled);
    let text_clip_idx = clips.len() as u32;
    debug_assert_eq!(text_clip_idx, TEXT_INPUT_CLIP_IDX);
    clips.push(GpuClipNode::from_aabb(text_clip_rect.to_min_max_array()));

    // 聚焦态底部 2px 强调条（`TextControlBorderThemeThicknessFocused = 1,1,1,2`）。
    // 聚焦且处于 `ValidationState::Error` / `Warning` 时保留高对比语义色底条，不再隐藏；
    // 始终写入图元池，仅调整令牌与不透明度，避免聚焦时重建图元索引。
    let focus_bar_token = match desc.validation {
        ValidationState::None => patch.accent.unwrap_or(Token::PRIMARY),
        ValidationState::Error => Token::INPUT_BORDER_ERROR,
        ValidationState::Warning => Token::INPUT_BORDER_WARNING,
    };
    primitives.push(focus_underline_clipped(
        rect,
        z,
        focus_bar_token,
        if !desc.borderless && state.focused && !state.disabled {
            1.0
        } else {
            0.0
        },
        corner_clip_idx,
    ));

    // 选区槽位始终存在；通过不透明度控制可见性。
    let mut selection = outlined(
        visual.selection.unwrap_or(Rect::ZERO),
        2.0,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        z,
    );
    selection.fill_token_or_uv = u32::from(Token::SELECTION.raw());
    selection.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Background as u16,
    );
    selection.clip_idx = text_clip_idx;
    set_opacity(
        &mut selection,
        if visual.selection.is_some() && !state.disabled {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(selection);

    // 光标槽位：1 像素宽，未聚焦时隐藏。WinUI 的插入符跟随正文色
    // （`TextFillColorPrimary`），而不是强调色。
    let mut caret = surface(visual.caret, 0.0, Token::TEXT_PRIMARY, z);
    caret.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Content as u16,
    );
    caret.clip_idx = text_clip_idx;
    set_opacity(
        &mut caret,
        if state.focused && !state.disabled && visual.caret_visible {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(caret);

    // 输入法预编辑下划线：与光标一样始终存在于图元池中，不透明度指示组合输入是否激活。
    //
    let mut preedit = surface(
        visual.preedit.unwrap_or(Rect::ZERO),
        0.0,
        Token::PREEDIT_UNDERLINE,
        z,
    );
    preedit.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Content as u16,
    );
    preedit.clip_idx = text_clip_idx;
    set_opacity(
        &mut preedit,
        if edit.preedit().is_some() && visual.preedit.is_some() && !state.disabled {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(preedit);

    // 调用方定位好的字形。
    let ink = if state.disabled {
        Token::TEXT_DISABLED
    } else if edit.text().is_empty() && !desc.placeholder.is_empty() {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };
    for quad in glyphs.iter() {
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload {
            p0: [quad.uv[0], quad.uv[1]],
            p1: [quad.uv[2], quad.uv[3]],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
        let mut glyph = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [quad.rect.origin.x, quad.rect.origin.y],
            size: [quad.rect.size.x, quad.rect.size.y],
            corner_radii: f16::pack_radii([0.0; 4]),
            border_width: f16::f32_to_f16(0.0),
            shadow_blur: f16::f32_to_f16(0.0),
            transform_idx: 0,
            clip_idx: text_clip_idx,
            fill_token_or_uv: u32::from(ink.raw()),
            border_token_or_tex: quad.layer,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                if quad.color {
                    PrimType::GlyphColor
                } else {
                    PrimType::Glyph
                },
                Default::default(),
                SubElement::Content as u16,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: payload_idx,
        };
        if quad.msdf {
            glyph.prim_type_and_flags |= u32::from(unbound_gpu::data::PrimFlags::MSDF.bits()) << 16;
        }
        primitives.push(glyph);
    }

    if desc.copyable {
        let btn_r = desc.copy_rect();
        let btn_fill = if desc.copied {
            Token::SUCCESS_SOFT
        } else if !state.disabled && state.phase == crate::PointerPhase::Hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        };
        primitives.push(outlined(
            btn_r,
            4.0,
            btn_fill,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            z + 1,
        ));
    }

    // 底边强描边：WinUI 输入框的下沿使用 `ControlStrongStrokeColorDefault`，
    // 比其余三边明显更重（浅色 134 / 深色 154）。聚焦时由下方 2px 强调条接管，
    // 禁用/校验态沿用各自的边框颜色，因此这些状态改用透明令牌占位，
    // 保持各状态图元数量恒定（便于缓存与状态切换时零重排）。
    // 放在末尾以保证既有图元索引稳定；它属于 `Border` 子元素层，绘制顺序不受影响。
    let underline = if desc.borderless
        || state.disabled
        || state.focused
        || desc.validation != ValidationState::None
    {
        Token::NONE
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let mut bottom_stroke = instance(
        Rect::new(rect.origin.x, rect.max().y - 1.0, rect.size.x.max(0.0), 1.0),
        [0.0; 4],
        underline,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z,
    );
    // 残差 alpha 系数（0.92）抵消四边基描边（CONTROL_STROKE）与底边强描边叠画产生的深炭黑线（ADR-0128 / #1984）。
    if underline != Token::NONE {
        bottom_stroke.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 0.92);
    }
    bottom_stroke.clip_idx = corner_clip_idx;
    primitives.push(bottom_stroke);

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, TEXT_INPUT_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });
    let effective_disabled = state.disabled || desc.disabled;
    let role = if desc.password {
        Role::PasswordInput
    } else {
        Role::TextInput
    };
    let a11y_label = {
        let label = desc.accessible_label();
        if label.is_empty() {
            if desc.password {
                "Password".to_owned()
            } else {
                "Text input".to_owned()
            }
        } else {
            label
        }
    };
    let mut a11y = A11yNode::new(role, a11y_label, rect)
        .clickable()
        .disabled(effective_disabled)
        .read_only(desc.read_only)
        .with_value(desc.display_text(edit.text()));
    if !desc.placeholder.is_empty() {
        a11y = a11y.with_placeholder(desc.placeholder.clone());
    }
    a11y.actions.insert(A11yAction::Focus);
    a11y.actions.insert(A11yAction::SetTextSelection);
    if !desc.read_only {
        a11y.actions.insert(A11yAction::SetValue);
        a11y.actions.insert(A11yAction::ReplaceSelectedText);
    }
    let caret_rect = if visual.caret.size.y > 0.0 {
        visual.caret
    } else {
        rect
    };
    let text_input_mode = if !effective_disabled && !desc.read_only {
        unbound_input::TextInputMode::active_with_cursor_area(
            !desc.password,
            [
                caret_rect.origin.x,
                caret_rect.origin.y,
                caret_rect.size.x,
                caret_rect.size.y,
            ],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut icons = Vec::new();
    if let Some(icon_rect) = desc.validation_icon_rect_for(!edit.text().is_empty(), state.disabled)
    {
        let (icon, color) = match desc.validation {
            ValidationState::Error => (unbound_icons::FluentIcon::Error, Token::ERROR),
            ValidationState::Warning => (unbound_icons::FluentIcon::Warning, Token::WARNING),
            ValidationState::None => unreachable!(),
        };
        crate::shell::push_widget_icon_command(
            &crate::shell::WidgetIcon::fluent(icon),
            icon_rect,
            VALIDATION_ICON_SIZE,
            color,
            state.disabled,
            z.saturating_add(1),
            &mut icons,
        );
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        clips,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !effective_disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }
    if desc.clearable && !edit.text().is_empty() && !state.disabled && !desc.read_only {
        let clear_key = clear_button_node(node);
        let clear_rect = desc.clear_rect();
        out.with_sub_control(
            clear_key,
            HitRegion::new(clear_key, TEXT_INPUT_LAYER, u32::from(z) + 1, clear_rect)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(
                Role::Button,
                crate::BuiltinWidgetLabels::current().clear,
                clear_rect,
            )
            .clickable(),
            true,
        );
    }
    out
}

/// [`TextInputDesc`] 清除按钮的确定性子节点键。
#[must_use]
pub const fn clear_button_node(node: u64) -> u64 {
    node ^ 0x434C_4541_5200
}

fn set_opacity(primitive: &mut GpuPrimitiveInstance, opacity: f32) {
    primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), opacity);
}

/// 构造与输入框外框圆角一致的局部圆角裁剪节点。
///
/// 供聚焦态 2px 强调底线与常态 1px 强描边底线共用，使底线可铺满控件全宽并沿
/// 左下/右下圆角自然裁切，既不提前断开也不溢出圆角轮廓。
pub(crate) fn rounded_clip_node(rect: Rect, radius: f32) -> GpuClipNode {
    let mut node = GpuClipNode::from_aabb(rect.to_min_max_array());
    let packed = [f16::f32_to_f16(radius.max(0.0)); 4];
    if packed != [0; 4] {
        node.rounded_clip_0 = rect.to_center_half();
        node.radii_0 = packed;
    }
    node
}

/// 绑定控件圆角裁剪索引的 WinUI 聚焦态底部 2px 强调条。
///
/// 官方 `TextControlBorderThemeThicknessFocused = 1,1,1,2` 只把底边加粗到 2px；
/// 此函数以控件全宽发射 2px 强调色底条并绑定外框圆角裁剪，保证底线在左下与右下
/// 圆角处与边框无缝贴合。
pub(crate) fn focus_underline_clipped(
    rect: Rect,
    z: u16,
    fill_token: Token,
    opacity: f32,
    clip_idx: u32,
) -> GpuPrimitiveInstance {
    let mut bar = instance(
        Rect::new(
            rect.origin.x,
            rect.max().y - FOCUS_BAR_HEIGHT,
            rect.size.x.max(0.0),
            FOCUS_BAR_HEIGHT,
        ),
        [0.0; 4],
        fill_token,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z,
    );
    bar.clip_idx = clip_idx;
    set_opacity(&mut bar, opacity);
    bar
}

/// WinUI 聚焦态底部强调条（无外部圆角裁剪时的弦长内缩回退版本）。
///
/// 在调用方未额外压入圆角裁剪节点时，按 `y = rect.max().y - FOCUS_BAR_HEIGHT` 处
/// 圆弧弦点计算最小安全内缩并仅保留下侧圆角，最大化贴合左下与右下圆角且不溢出。
pub(crate) fn focus_underline(
    rect: Rect,
    radius: f32,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let r = radius.clamp(0.0, (rect.size.y * 0.5).min(rect.size.x * 0.5));
    let inset = if r > FOCUS_BAR_HEIGHT {
        let dy = r - FOCUS_BAR_HEIGHT;
        (r - (r * r - dy * dy).max(0.0).sqrt()).max(0.0)
    } else {
        0.0
    };
    let bottom_r = r.min(FOCUS_BAR_HEIGHT);
    let mut bar = instance(
        Rect::new(
            rect.origin.x + inset,
            rect.max().y - FOCUS_BAR_HEIGHT,
            (rect.size.x - inset * 2.0).max(0.0),
            FOCUS_BAR_HEIGHT,
        ),
        [0.0, 0.0, bottom_r, bottom_r],
        Token::PRIMARY,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z,
    );
    set_opacity(&mut bar, opacity);
    bar
}

/// `offset` 处或之前的最近字符边界。
#[must_use]
pub fn floor_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// 上一个字符边界。
#[must_use]
pub fn prev_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_boundary(text, offset);
    if offset == 0 {
        return 0;
    }
    let mut index = offset - 1;
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// 下一个字符边界。
#[must_use]
pub fn next_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_boundary(text, offset);
    if offset >= text.len() {
        return text.len();
    }
    let mut index = offset + 1;
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index.min(text.len())
}

/// 上一个单词边界。
///
/// 本 crate 不依赖 `unicode_segmentation`，因此“单词”定义为连续的 `char::is_alphanumeric`（或 `_`）标量，
/// 其余字符（空格与标点）均被跳过。这与 [`word_range`] 用于双击选词的规则一致。
#[must_use]
#[expect(
    clippy::string_slice,
    reason = "previous and index are char_boundary offsets stepped by prev_char_boundary"
)]
pub fn prev_word_boundary(text: &str, offset: usize) -> usize {
    let mut index = floor_boundary(text, offset);
    while index > 0 {
        let previous = prev_boundary(text, index);
        let Some(character) = text[previous..index].chars().next() else {
            break;
        };
        if is_word_char(character) {
            break;
        }
        index = previous;
    }
    while index > 0 {
        let previous = prev_boundary(text, index);
        let Some(character) = text[previous..index].chars().next() else {
            break;
        };
        if !is_word_char(character) {
            break;
        }
        index = previous;
    }
    index
}

/// 下一个单词边界（先跳过分隔符）。
#[must_use]
#[expect(
    clippy::string_slice,
    reason = "index and next are char_boundary offsets stepped by next_char_boundary"
)]
pub fn next_word_boundary(text: &str, offset: usize) -> usize {
    let mut index = floor_boundary(text, offset);
    while index < text.len() {
        let next = next_boundary(text, index);
        let Some(character) = text[index..next].chars().next() else {
            break;
        };
        if is_word_char(character) {
            break;
        }
        index = next;
    }
    while index < text.len() {
        let next = next_boundary(text, index);
        let Some(character) = text[index..next].chars().next() else {
            break;
        };
        if !is_word_char(character) {
            break;
        }
        index = next;
    }
    index
}

/// 字节偏移周围的单词区间。
///
/// 单词字符为 Unicode 字母数字与 `_`；标点与空白符用于分隔单词。
/// 从偏移处向外扫描（而非依赖分词器）可将连续的中日韩汉字保持在一起，符合双击选词的预期。
#[must_use]
#[expect(
    clippy::string_slice,
    reason = "start, end, previous, and next are char_boundary offsets"
)]
pub fn word_range(text: &str, offset: usize) -> Option<(usize, usize)> {
    let offset = floor_boundary(text, offset);
    let mut start = offset;
    while start > 0 {
        let previous = prev_boundary(text, start);
        let character = text[previous..start].chars().next()?;
        if !is_word_char(character) {
            break;
        }
        start = previous;
    }
    let mut end = offset;
    while end < text.len() {
        let next = next_boundary(text, end);
        let character = text[end..next].chars().next()?;
        if !is_word_char(character) {
            break;
        }
        end = next;
    }
    if start == end {
        return None;
    }
    Some((start, end))
}

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WidgetHarness;

    fn desc() -> TextInputDesc {
        TextInputDesc::new(Rect::new(20.0, 20.0, 240.0, 36.0)).with_placeholder("type here")
    }

    fn reduce(edit: &mut TextEditState, event: TextInputEvent) -> TextInputOutcome {
        reduce_text_input(&desc(), edit, &event)
    }

    #[test]
    fn typing_and_backspacing_respect_char_boundaries() {
        let mut edit = TextEditState::new();
        reduce(&mut edit, TextInputEvent::Insert("你好".into())); // lang-ok: CJK insert sample
        assert_eq!(edit.text(), "你好"); // lang-ok: CJK insert result
        assert_eq!(edit.cursor(), 6);

        // 一次退格删除一个完整汉字，而非单个字节。
        reduce(&mut edit, TextInputEvent::Backspace);
        assert_eq!(edit.text(), "你"); // lang-ok: CJK backspace sample
        assert!(edit.text().is_char_boundary(edit.cursor()));

        reduce(&mut edit, TextInputEvent::Insert("a".into()));
        assert_eq!(edit.text(), "你a"); // lang-ok: CJK mixed sample
        reduce(&mut edit, TextInputEvent::Backspace);
        assert_eq!(edit.text(), "你"); // lang-ok: CJK backspace result
    }

    #[test]
    fn an_emoji_is_deleted_as_one_scalar_value() {
        let mut edit = TextEditState::with_text("a😀b");
        edit.set_cursor(5, false);
        assert!(edit.text().is_char_boundary(5));
        reduce(&mut edit, TextInputEvent::Backspace);
        assert_eq!(edit.text(), "ab");
        assert_eq!(edit.cursor(), 1);
    }

    #[test]
    fn the_cursor_never_lands_inside_a_multibyte_character() {
        let mut edit = TextEditState::with_text("你好"); // lang-ok: CJK delete sample
        edit.set_cursor(1, false);
        assert_eq!(edit.cursor(), 0);
        edit.set_cursor(34, false);
        assert_eq!(edit.cursor(), 6);
    }

    #[test]
    fn shift_arrows_extend_the_selection_and_typing_replaces_it() {
        let mut edit = TextEditState::with_text("hello world");
        reduce(&mut edit, TextInputEvent::Home { extend: false });
        for _ in 0..5 {
            reduce(&mut edit, TextInputEvent::MoveRight { extend: true });
        }
        assert_eq!(edit.selected_text(), Some("hello"));
        reduce(&mut edit, TextInputEvent::Insert(",".into()));
        assert_eq!(edit.text(), ", world");
        assert_eq!(edit.cursor(), 1);
    }

    #[test]
    fn double_click_selects_a_word_including_cjk() {
        let mut edit = TextEditState::with_text("hello 世界 world"); // lang-ok: CJK word selection sample
        reduce(&mut edit, TextInputEvent::DoubleClick { offset: 8 });
        assert_eq!(edit.selected_text(), Some("世界")); // lang-ok: CJK selection result

        let mut edit = TextEditState::with_text("hello 世界 world"); // lang-ok: CJK double-click sample
        reduce(&mut edit, TextInputEvent::DoubleClick { offset: 1 });
        assert_eq!(edit.selected_text(), Some("hello"));
    }

    #[test]
    fn select_all_then_insert_replaces_the_whole_buffer() {
        let mut edit = TextEditState::with_text("hello world");
        reduce(&mut edit, TextInputEvent::SelectAll);
        assert_eq!(edit.selected_text(), Some("hello world"));
        reduce(&mut edit, TextInputEvent::Insert("hi".into()));
        assert_eq!(edit.text(), "hi");
        assert_eq!(edit.cursor(), 2);
    }

    #[test]
    fn word_moves_and_home_end_land_on_word_and_buffer_boundaries() {
        let mut edit = TextEditState::with_text("hello world");
        reduce(&mut edit, TextInputEvent::Home { extend: false });
        assert_eq!(edit.cursor(), 0);
        reduce(&mut edit, TextInputEvent::MoveWordRight { extend: false });
        assert_eq!(edit.cursor(), 5, "ctrl+right stops after the first word");
        reduce(&mut edit, TextInputEvent::MoveWordRight { extend: false });
        assert_eq!(edit.cursor(), 11, "ctrl+right reaches the buffer end");
        reduce(&mut edit, TextInputEvent::MoveWordLeft { extend: false });
        assert_eq!(edit.cursor(), 6, "ctrl+left stops at the second word start");
        reduce(&mut edit, TextInputEvent::End { extend: false });
        assert_eq!(edit.cursor(), 11);
    }

    #[test]
    fn triple_click_selects_the_whole_buffer() {
        let mut edit = TextEditState::with_text("hello world");
        reduce(&mut edit, TextInputEvent::TripleClick);
        assert_eq!(edit.selected_text(), Some("hello world"));
    }

    #[test]
    fn dragging_selects_between_two_offsets() {
        let mut edit = TextEditState::with_text("abcdef");
        reduce(&mut edit, TextInputEvent::PointerDown { offset: 1 });
        reduce(&mut edit, TextInputEvent::PointerDrag { offset: 4 });
        assert_eq!(edit.selected_text(), Some("bcd"));
        reduce(&mut edit, TextInputEvent::PointerUp);
        assert!(edit.drag_anchor.is_none());
    }

    #[test]
    fn copy_and_cut_report_the_clipboard_payload() {
        let mut edit = TextEditState::with_text("abcdef");
        edit.anchor = 0;
        edit.cursor = 3;

        let outcome = reduce(&mut edit, TextInputEvent::Copy);
        assert_eq!(outcome.copied.as_deref(), Some("abc"));
        assert!(!outcome.changed, "copy must not edit");

        let outcome = reduce(&mut edit, TextInputEvent::Cut);
        assert_eq!(outcome.cut.as_deref(), Some("abc"));
        assert_eq!(edit.text(), "def");
    }

    #[test]
    fn undo_merges_a_typing_run_but_not_paste() {
        let mut edit = TextEditState::new();
        for character in ["a", "b", "c"] {
            reduce(&mut edit, TextInputEvent::Insert(character.into()));
        }
        assert_eq!(edit.text(), "abc");
        assert!(edit.undo());
        assert_eq!(edit.text(), "", "the whole typing run is one step");

        reduce(&mut edit, TextInputEvent::Paste("xyz".into()));
        reduce(&mut edit, TextInputEvent::Insert("!".into()));
        assert!(edit.undo());
        assert_eq!(edit.text(), "xyz");
        assert!(edit.undo());
        assert_eq!(edit.text(), "");
    }

    #[test]
    fn redo_restores_an_undone_edit() {
        let mut edit = TextEditState::new();
        reduce(&mut edit, TextInputEvent::Insert("a".into()));
        assert!(edit.undo());
        assert_eq!(edit.text(), "");
        assert!(edit.redo());
        assert_eq!(edit.text(), "a");
    }

    #[test]
    fn ime_preedit_is_replaced_by_the_commit() {
        let mut edit = TextEditState::with_text("ab");
        reduce(
            &mut edit,
            TextInputEvent::ImePreedit {
                text: "ni".into(),
                cursor: None,
            },
        );
        assert_eq!(edit.text(), "abni");
        assert_eq!(edit.preedit(), Some((2, 4)));

        reduce(
            &mut edit,
            TextInputEvent::ImePreedit {
                text: "你".into(), // lang-ok: CJK IME preedit sample
                cursor: None,
            },
        );
        assert_eq!(edit.text(), "ab你"); // lang-ok: CJK IME preedit result

        reduce(&mut edit, TextInputEvent::ImeCommit { text: "你".into() }); // lang-ok: CJK IME commit sample
        assert_eq!(edit.text(), "ab你"); // lang-ok: CJK IME result
        assert_eq!(edit.preedit(), None);
    }

    #[test]
    fn consecutive_preedits_keep_only_the_latest_composition() {
        let mut edit = TextEditState::new();
        for text in ["n", "ni", "nih", "niha", "nihaoo"] {
            reduce(
                &mut edit,
                TextInputEvent::ImePreedit {
                    text: text.into(),
                    cursor: None,
                },
            );
        }
        assert_eq!(edit.text(), "nihaoo");
        assert_eq!(edit.preedit(), Some((0, 6)));
        assert_eq!(edit.cursor(), 6);
    }

    #[test]
    fn ime_preedit_places_the_cursor_inside_the_composition() {
        let mut edit = TextEditState::with_text("ab");
        reduce(
            &mut edit,
            TextInputEvent::ImePreedit {
                text: "nihao".into(),
                cursor: Some(2),
            },
        );
        assert_eq!(edit.text(), "abnihao");
        assert_eq!(edit.preedit(), Some((2, 7)));
        assert_eq!(edit.cursor(), 4);
    }

    #[test]
    fn ime_cancel_restores_the_buffer_from_before_the_composition() {
        let mut edit = TextEditState::with_text("ab");
        reduce(
            &mut edit,
            TextInputEvent::ImePreedit {
                text: "ni".into(),
                cursor: None,
            },
        );
        assert_eq!(edit.text(), "abni");
        reduce(&mut edit, TextInputEvent::ImeCancel);
        assert_eq!(edit.text(), "ab");
        assert_eq!(edit.preedit(), None);
        assert_eq!(edit.cursor(), 2);
    }

    #[test]
    fn a_non_ime_edit_discards_the_composition_instead_of_committing_it() {
        let mut edit = TextEditState::with_text("ab");
        reduce(
            &mut edit,
            TextInputEvent::ImePreedit {
                text: "ni".into(),
                cursor: None,
            },
        );
        reduce(&mut edit, TextInputEvent::MoveLeft { extend: false });
        assert_eq!(edit.text(), "ab");
        assert_eq!(edit.preedit(), None);

        reduce(
            &mut edit,
            TextInputEvent::ImePreedit {
                text: "ni".into(),
                cursor: None,
            },
        );
        reduce(&mut edit, TextInputEvent::Insert("x".into()));
        // 组合被丢弃后缓冲区恢复为 "ab" 且插入符回到组合起点（第 1 字节），
        // 因此新字符落在原插入符处，而不是缓冲区末尾。
        assert_eq!(edit.text(), "axb");
        assert_eq!(edit.preedit(), None);
    }

    #[test]
    fn an_ime_commit_without_a_composition_inserts_at_the_cursor() {
        let mut edit = TextEditState::with_text("ab");
        edit.set_cursor(1, false);
        reduce(&mut edit, TextInputEvent::ImeCommit { text: "X".into() });
        assert_eq!(edit.text(), "aXb");
        assert_eq!(edit.cursor(), 2);
    }

    #[test]
    fn the_byte_budget_never_splits_a_character() {
        let desc = desc().max_bytes(5);
        let mut edit = TextEditState::new();
        reduce_text_input(&desc, &mut edit, &TextInputEvent::Insert("你好".into())); // lang-ok: CJK byte-budget sample
        assert_eq!(edit.text(), "你", "only the three-byte character fits"); // lang-ok: CJK byte-budget result
    }

    #[test]
    fn a_disabled_or_read_only_field_rejects_edits_but_allows_navigation() {
        let mut edit = TextEditState::with_text("locked");
        let mut disabled = desc();
        disabled.disabled = true;
        assert!(
            !reduce_text_input(&disabled, &mut edit, &TextInputEvent::Insert("x".into())).changed
        );
        assert_eq!(edit.text(), "locked");

        let mut read_only = desc();
        read_only.read_only = true;
        assert!(!reduce_text_input(&read_only, &mut edit, &TextInputEvent::Backspace).changed);
        assert!(reduce_text_input(&read_only, &mut edit, &TextInputEvent::SelectAll).changed);
        assert_eq!(edit.selected_text(), Some("locked"));
    }

    #[test]
    fn the_emitter_reports_a_text_input_role_and_value() {
        let mut edit = TextEditState::with_text("abc");
        edit.anchor = 1;
        let widget = TextInputWidget {
            node: 5,
            desc: desc(),
            edit,
            visual: TextInputVisual::default(),
        };
        let mut harness = WidgetHarness::new(widget, Vec::new());
        harness.focus();
        let node = harness.output.a11y.as_ref().expect("a11y node");
        assert_eq!(node.role, Role::TextInput);
        assert_eq!(node.value, "abc");
        assert!(node.actions.contains(A11yAction::SetValue));
        assert_eq!(
            harness.output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Text))
        );
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let edit = TextEditState::with_text("abc");
        let glyphs: Vec<GlyphQuad> = Vec::new();
        let mut counts = Vec::new();
        for caret_visible in [false, true] {
            let visual = TextInputVisual {
                caret: Rect::new(30.0, 24.0, 1.0, 20.0),
                selection: Some(Rect::new(24.0, 24.0, 20.0, 20.0)),
                caret_visible,
                ..TextInputVisual::default()
            };
            for phase in [
                crate::PointerPhase::Idle,
                crate::PointerPhase::Hovered,
                crate::PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let state = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let output = emit_text_input(
                                9,
                                &desc(),
                                state,
                                &edit,
                                &visual,
                                &mut glyphs.clone(),
                            );
                            counts.push(output.primitives.len());
                        }
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn mid_string_insert_truncated_by_max_bytes_places_cursor_after_accepted_prefix() {
        let mut edit = TextEditState::with_text("abYZ");
        edit.cursor = 2;
        edit.anchor = 2;
        edit.insert("123456", 6);
        assert_eq!(edit.text(), "ab12YZ");
        assert_eq!(edit.cursor(), 4);
    }

    #[test]
    fn focus_underline_spans_full_width_and_clips_to_input_rounded_corners() {
        let d = desc();
        let edit = TextEditState::with_text("hello");
        let visual = TextInputVisual::default();
        let focused = ControlState {
            focused: true,
            ..Default::default()
        };
        let out = emit_text_input(1, &d, focused, &edit, &visual, &mut []);
        assert_eq!(out.clips.len(), 2);
        assert_eq!(out.clips[0].aabb_clip, d.rect.to_min_max_array());
        assert_eq!(out.clips[0].rounded_clip_0, d.rect.to_center_half());
        assert_eq!(
            out.clips[TEXT_INPUT_CLIP_IDX as usize].aabb_clip,
            d.text_content_rect().to_min_max_array()
        );

        let bar = out.primitives[1];
        assert_eq!(bar.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
        assert_eq!(
            bar.local_pos,
            [d.rect.origin.x, d.rect.max().y - FOCUS_BAR_HEIGHT]
        );
        assert_eq!(bar.size, [d.rect.size.x, FOCUS_BAR_HEIGHT]);
        assert_eq!(bar.clip_idx, 0);
        assert_eq!(bar.opacity(), 1.0);

        let unfocused = emit_text_input(1, &d, ControlState::default(), &edit, &visual, &mut []);
        assert_eq!(unfocused.primitives[1].opacity(), 0.0);
        assert_eq!(unfocused.clips.len(), out.clips.len());
    }

    #[test]
    fn selection_overlay_uses_fill_not_inner_shadow() {
        let d = desc();
        let mut edit = TextEditState::with_text("hello world");
        edit.select_all();
        let visual = TextInputVisual {
            selection: Some(Rect::new(12.0, 6.0, 64.0, 20.0)),
            ..TextInputVisual::default()
        };
        let focused = ControlState {
            focused: true,
            ..Default::default()
        };
        let out = emit_text_input(1, &d, focused, &edit, &visual, &mut []);
        let sel = out
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(Token::SELECTION.raw()))
            .expect("selection overlay primitive");
        let (_, _, flags) = GpuPrimitiveInstance::unpack_type(sel.prim_type_and_flags);
        let sub_elem = (flags & 0b111) as u8;
        assert_eq!(sub_elem, SubElement::Background as u8);
        assert_ne!(sub_elem, SubElement::InnerShadow as u8);
        assert_eq!(sel.opacity(), 1.0);
    }

    #[test]
    fn borderless_hides_chrome_and_focus_ring_while_keeping_primitive_count() {
        let regular = desc();
        let borderless = desc().borderless(true);
        let edit = TextEditState::with_text("abc");
        let visual = TextInputVisual::default();
        let focused = ControlState {
            focused: true,
            ..Default::default()
        };

        let out_regular = emit_text_input(1, &regular, focused, &edit, &visual, &mut []);
        let out_borderless = emit_text_input(1, &borderless, focused, &edit, &visual, &mut []);
        assert_eq!(
            out_borderless.primitives.len(),
            out_regular.primitives.len()
        );
        assert_eq!(
            out_borderless.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            out_borderless.primitives[0].border_token_or_tex,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(out_borderless.primitives[0].border_width(), 0.0);
        assert_eq!(out_borderless.primitives[1].opacity(), 0.0);
        assert!(out_regular.focus_visual.is_none());
        assert!(out_borderless.focus_visual.is_none());
    }

    #[test]
    fn paste_and_enter_submit_work_without_affecting_normal_input() {
        let mut edit = TextEditState::with_text("hello");
        let outcome = reduce(&mut edit, TextInputEvent::Paste(" world".to_owned()));
        assert!(outcome.changed);
        assert!(!outcome.submitted);
        assert_eq!(edit.text(), "hello world");

        let submit = reduce(&mut edit, TextInputEvent::Submit);
        assert!(submit.submitted);
        assert!(!submit.changed);
        assert!(edit.has_pending_submit());
        assert!(edit.take_pending_submit());
        assert!(!edit.has_pending_submit());
        // 既有单行文本内容不受提交事件影响。
        assert_eq!(edit.text(), "hello world");

        // 只读模式下粘贴与提交均不生效。
        let mut ro_desc = desc();
        ro_desc.read_only = true;
        let ro_paste = reduce_text_input(&ro_desc, &mut edit, &TextInputEvent::Paste("!".into()));
        assert!(!ro_paste.changed);
        let ro_submit = reduce_text_input(&ro_desc, &mut edit, &TextInputEvent::Submit);
        assert!(!ro_submit.submitted);
        assert!(!edit.has_pending_submit());
        assert_eq!(edit.text(), "hello world");
    }

    #[test]
    fn rounded_clip_node_keeps_noop_sentinel_for_zero_negative_and_f16_underflow() {
        let rect = Rect::new(10.0, 20.0, 180.0, 32.0);
        for zero_like in [0.0_f32, -4.0, 1.0e-9] {
            let clip = rounded_clip_node(rect, zero_like);
            assert_eq!(clip.radii_0, [0; 4]);
            assert_eq!(clip.rounded_clip_0, unbound_gpu::NOOP_ROUNDED_CLIP);
        }
        let rounded = rounded_clip_node(rect, 4.0);
        assert_ne!(rounded.radii_0, [0; 4]);
        assert_eq!(rounded.rounded_clip_0, rect.to_center_half());
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_without_inset() {
        let d = desc();
        let edit = TextEditState::with_text("hello");
        let out = emit_text_input(
            1,
            &d,
            ControlState::default(),
            &edit,
            &TextInputVisual::default(),
            &mut [],
        );
        // 0=bg+border, 1=focus_underline, 2=selection, 3=caret, 4=preedit, 5=bottom_stroke。
        assert_eq!(out.primitives.len(), 6);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [d.radius; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
    }

    #[test]
    fn focused_error_and_warning_keep_2px_semantic_bottom_bar() {
        let edit = TextEditState::with_text("bad");
        let focused = ControlState {
            focused: true,
            ..ControlState::default()
        };

        for (validation, expected_token) in [
            (ValidationState::Error, Token::INPUT_BORDER_ERROR),
            (ValidationState::Warning, Token::INPUT_BORDER_WARNING),
        ] {
            let d = desc().with_validation(validation);
            let out = emit_text_input(1, &d, focused, &edit, &TextInputVisual::default(), &mut []);
            // 1=focus_underline，聚焦校验态保留 2px 语义强调底条且图元总数不变。
            assert_eq!(out.primitives.len(), 6);
            let bar = &out.primitives[1];
            assert_eq!(bar.size[1], FOCUS_BAR_HEIGHT);
            assert_eq!(bar.fill_token_or_uv, u32::from(expected_token.raw()));
            assert_eq!(bar.opacity(), 1.0);

            // 失焦或禁用时隐藏 2px 强调底条。
            let unfocused_out = emit_text_input(
                1,
                &d,
                ControlState::default(),
                &edit,
                &TextInputVisual::default(),
                &mut [],
            );
            assert_eq!(unfocused_out.primitives[1].opacity(), 0.0);
        }
    }

    #[test]
    fn trailing_validation_icon_emits_monochrome_icon_and_reserves_text_clip_width() {
        let edit = TextEditState::with_text("invalid-path");
        let plain = desc().with_validation_icon(true);
        let err = desc()
            .with_validation(ValidationState::Error)
            .with_validation_icon(true);
        let warn = desc()
            .with_validation(ValidationState::Warning)
            .with_validation_icon(true);

        let plain_clip = plain.text_content_rect_for(true, false);
        let err_clip = err.text_content_rect_for(true, false);
        assert!(
            err_clip.width() < plain_clip.width(),
            "validation icon must narrow text clip rect to prevent overlap"
        );
        let icon_rect = err.validation_icon_rect().expect("error icon rect");
        assert!(
            err_clip.max().x <= icon_rect.origin.x,
            "text clip right edge ({}) must not overlap icon left edge ({})",
            err_clip.max().x,
            icon_rect.origin.x
        );

        let out_plain = emit_text_input(
            1,
            &plain,
            ControlState::default(),
            &edit,
            &TextInputVisual::default(),
            &mut [],
        );
        assert!(out_plain.icons.is_empty());

        let out_err = emit_text_input(
            1,
            &err,
            ControlState::default(),
            &edit,
            &TextInputVisual::default(),
            &mut [],
        );
        assert_eq!(out_err.primitives.len(), out_plain.primitives.len());
        assert_eq!(out_err.icons.len(), 1);
        assert_eq!(out_err.icons[0].options.color, Token::ERROR);
        assert!(matches!(
            out_err.icons[0].source,
            unbound_icons::IconSource::Fluent {
                icon: unbound_icons::FluentIcon::Error,
                ..
            }
        ));

        let out_warn = emit_text_input(
            1,
            &warn,
            ControlState::default(),
            &edit,
            &TextInputVisual::default(),
            &mut [],
        );
        assert_eq!(out_warn.icons.len(), 1);
        assert_eq!(out_warn.icons[0].options.color, Token::WARNING);
        assert!(matches!(
            out_warn.icons[0].source,
            unbound_icons::IconSource::Fluent {
                icon: unbound_icons::FluentIcon::Warning,
                ..
            }
        ));
    }
}
