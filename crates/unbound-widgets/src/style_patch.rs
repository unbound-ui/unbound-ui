//! 稀疏控件样式覆写（[`StylePatch`]）与应用级全局默认表（[`WidgetStyleDefaults`]）。
//!
//! 本模块提供纯数据、零堆分配、可 `Copy` 的 4 级确定性样式覆盖机制：
//! 1. 局部控件级 `StylePatch`（最高优先级）
//! 2. 存量兼容覆写（如 `ButtonDesc::tokens_override`，同字段冲突时以 `StylePatch` 为准）
//! 3. 应用级全局默认表 `Arc<WidgetStyleDefaults>`（对应控件扁平槽位）
//! 4. Fluent 内置标准常量（最低优先级，零开销回退）

use unbound_theme::Token;

/// 控件级稀疏样式覆写描述符（纯数据、`Copy`、零堆分配）。
///
/// 仅包含 `Option<Token>` 语义颜色槽位与 `Option<f32>` 几何度量覆写；
/// 未指定的字段（`None`）在合并时严格回退到下一优先级。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StylePatch {
    /// 静息背景 / 填充色。
    pub bg: Option<Token>,
    /// 悬停背景 / 填充色。
    pub bg_hover: Option<Token>,
    /// 按压背景 / 填充色。
    pub bg_pressed: Option<Token>,
    /// 禁用背景 / 填充色。
    pub bg_disabled: Option<Token>,
    /// 选中 / 开启 / 已勾选状态背景色。
    pub bg_checked: Option<Token>,
    /// 前景 / 主文本 / 图标色。
    pub fg: Option<Token>,
    /// 悬停前景 / 文本色。
    pub fg_hover: Option<Token>,
    /// 禁用前景 / 文本色。
    pub fg_disabled: Option<Token>,
    /// 默认边框色。
    pub border: Option<Token>,
    /// 悬停边框色。
    pub border_hover: Option<Token>,
    /// 禁用边框色。
    pub border_disabled: Option<Token>,
    /// 选中态边框色。
    pub border_selected: Option<Token>,
    /// 强调色（进度填充、选中指示条、聚焦底线等）。
    pub accent: Option<Token>,
    /// 轨道背景色（开关轨道、进度条轨道等）。
    pub track: Option<Token>,
    /// 滑块 / 圆点 / 勾选标记色。
    pub thumb: Option<Token>,
    /// 开启态滑块色。
    pub thumb_on: Option<Token>,
    /// 禁用态滑块 / 标记色。
    pub thumb_disabled: Option<Token>,
    /// 键盘焦点环色。
    pub focus_ring: Option<Token>,
    /// 圆角半径覆写（逻辑像素）。
    pub radius: Option<f32>,
    /// 边框线宽覆写（逻辑像素）。
    pub border_width: Option<f32>,
    /// 水平内边距覆写（逻辑像素）。
    pub padding_x: Option<f32>,
    /// 垂直内边距覆写（逻辑像素）。
    pub padding_y: Option<f32>,
    /// 高度覆写（逻辑像素）。
    pub height: Option<f32>,
    /// 关键几何尺寸覆写（如复选框方框边长、单选圆圈直径、进度条粗细等）。
    pub size: Option<f32>,
}

const fn or_token(primary: Option<Token>, fallback: Option<Token>) -> Option<Token> {
    match primary {
        Some(v) => Some(v),
        None => fallback,
    }
}

/// 清洗非负有限几何度量：拦截 `NaN`、`±Inf` 与负值，并将 `-0.0` 规范化为 `+0.0`。
const fn sanitize_non_negative_f32(value: f32) -> Option<f32> {
    if value.is_finite() && value >= 0.0 {
        Some(if value == 0.0 { 0.0 } else { value })
    } else {
        None
    }
}

const fn or_f32(primary: Option<f32>, fallback: Option<f32>) -> Option<f32> {
    if let Some(v) = primary
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return Some(clean);
    }
    if let Some(v) = fallback {
        sanitize_non_negative_f32(v)
    } else {
        None
    }
}

impl StylePatch {
    /// 空覆写补丁（全部字段为 `None`）。
    pub const EMPTY: Self = Self::new();

    /// 创建全部字段为 `None` 的空覆写补丁。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bg: None,
            bg_hover: None,
            bg_pressed: None,
            bg_disabled: None,
            bg_checked: None,
            fg: None,
            fg_hover: None,
            fg_disabled: None,
            border: None,
            border_hover: None,
            border_disabled: None,
            border_selected: None,
            accent: None,
            track: None,
            thumb: None,
            thumb_on: None,
            thumb_disabled: None,
            focus_ring: None,
            radius: None,
            border_width: None,
            padding_x: None,
            padding_y: None,
            height: None,
            size: None,
        }
    }

    /// 合并两份补丁：`self` 优先，仅在 `self` 为 `None` 时回退到 `fallback`。
    #[must_use]
    pub const fn merge(self, fallback: Self) -> Self {
        Self {
            bg: or_token(self.bg, fallback.bg),
            bg_hover: or_token(self.bg_hover, fallback.bg_hover),
            bg_pressed: or_token(self.bg_pressed, fallback.bg_pressed),
            bg_disabled: or_token(self.bg_disabled, fallback.bg_disabled),
            bg_checked: or_token(self.bg_checked, fallback.bg_checked),
            fg: or_token(self.fg, fallback.fg),
            fg_hover: or_token(self.fg_hover, fallback.fg_hover),
            fg_disabled: or_token(self.fg_disabled, fallback.fg_disabled),
            border: or_token(self.border, fallback.border),
            border_hover: or_token(self.border_hover, fallback.border_hover),
            border_disabled: or_token(self.border_disabled, fallback.border_disabled),
            border_selected: or_token(self.border_selected, fallback.border_selected),
            accent: or_token(self.accent, fallback.accent),
            track: or_token(self.track, fallback.track),
            thumb: or_token(self.thumb, fallback.thumb),
            thumb_on: or_token(self.thumb_on, fallback.thumb_on),
            thumb_disabled: or_token(self.thumb_disabled, fallback.thumb_disabled),
            focus_ring: or_token(self.focus_ring, fallback.focus_ring),
            radius: or_f32(self.radius, fallback.radius),
            border_width: or_f32(self.border_width, fallback.border_width),
            padding_x: or_f32(self.padding_x, fallback.padding_x),
            padding_y: or_f32(self.padding_y, fallback.padding_y),
            height: or_f32(self.height, fallback.height),
            size: or_f32(self.size, fallback.size),
        }
    }

    /// 判断是否所有字段均为 `None`。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.bg.is_none()
            && self.bg_hover.is_none()
            && self.bg_pressed.is_none()
            && self.bg_disabled.is_none()
            && self.bg_checked.is_none()
            && self.fg.is_none()
            && self.fg_hover.is_none()
            && self.fg_disabled.is_none()
            && self.border.is_none()
            && self.border_hover.is_none()
            && self.border_disabled.is_none()
            && self.border_selected.is_none()
            && self.accent.is_none()
            && self.track.is_none()
            && self.thumb.is_none()
            && self.thumb_on.is_none()
            && self.thumb_disabled.is_none()
            && self.focus_ring.is_none()
            && self.radius.is_none()
            && self.border_width.is_none()
            && self.padding_x.is_none()
            && self.padding_y.is_none()
            && self.height.is_none()
            && self.size.is_none()
    }

    /// 覆写静息背景 / 填充色。
    #[must_use]
    pub const fn with_bg(mut self, token: Token) -> Self {
        self.bg = Some(token);
        self
    }

    /// 覆写悬停背景 / 填充色。
    #[must_use]
    pub const fn with_bg_hover(mut self, token: Token) -> Self {
        self.bg_hover = Some(token);
        self
    }

    /// 覆写按压背景 / 填充色。
    #[must_use]
    pub const fn with_bg_pressed(mut self, token: Token) -> Self {
        self.bg_pressed = Some(token);
        self
    }

    /// 覆写禁用背景 / 填充色。
    #[must_use]
    pub const fn with_bg_disabled(mut self, token: Token) -> Self {
        self.bg_disabled = Some(token);
        self
    }

    /// 覆写选中 / 开启 / 已勾选状态背景色。
    #[must_use]
    pub const fn with_bg_checked(mut self, token: Token) -> Self {
        self.bg_checked = Some(token);
        self
    }

    /// 覆写前景 / 文本色。
    #[must_use]
    pub const fn with_fg(mut self, token: Token) -> Self {
        self.fg = Some(token);
        self
    }

    /// 覆写悬停前景 / 文本色。
    #[must_use]
    pub const fn with_fg_hover(mut self, token: Token) -> Self {
        self.fg_hover = Some(token);
        self
    }

    /// 覆写禁用前景 / 文本色。
    #[must_use]
    pub const fn with_fg_disabled(mut self, token: Token) -> Self {
        self.fg_disabled = Some(token);
        self
    }

    /// 覆写默认边框色。
    #[must_use]
    pub const fn with_border(mut self, token: Token) -> Self {
        self.border = Some(token);
        self
    }

    /// 覆写悬停边框色。
    #[must_use]
    pub const fn with_border_hover(mut self, token: Token) -> Self {
        self.border_hover = Some(token);
        self
    }

    /// 覆写禁用边框色。
    #[must_use]
    pub const fn with_border_disabled(mut self, token: Token) -> Self {
        self.border_disabled = Some(token);
        self
    }

    /// 覆写选中态边框色。
    #[must_use]
    pub const fn with_border_selected(mut self, token: Token) -> Self {
        self.border_selected = Some(token);
        self
    }

    /// 覆写强调色。
    #[must_use]
    pub const fn with_accent(mut self, token: Token) -> Self {
        self.accent = Some(token);
        self
    }

    /// 覆写轨道背景色。
    #[must_use]
    pub const fn with_track(mut self, token: Token) -> Self {
        self.track = Some(token);
        self
    }

    /// 覆写滑块 / 圆点 / 勾选标记色。
    #[must_use]
    pub const fn with_thumb(mut self, token: Token) -> Self {
        self.thumb = Some(token);
        self
    }

    /// 覆写开启态滑块色。
    #[must_use]
    pub const fn with_thumb_on(mut self, token: Token) -> Self {
        self.thumb_on = Some(token);
        self
    }

    /// 覆写禁用态滑块 / 标记色。
    #[must_use]
    pub const fn with_thumb_disabled(mut self, token: Token) -> Self {
        self.thumb_disabled = Some(token);
        self
    }

    /// 覆写键盘焦点环色。
    #[must_use]
    pub const fn with_focus_ring(mut self, token: Token) -> Self {
        self.focus_ring = Some(token);
        self
    }

    /// 覆写圆角半径。
    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    /// 覆写边框宽度。
    #[must_use]
    pub const fn with_border_width(mut self, border_width: f32) -> Self {
        self.border_width = Some(border_width);
        self
    }

    /// 覆写水平内边距。
    #[must_use]
    pub const fn with_padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = Some(padding_x);
        self
    }

    /// 覆写垂直内边距。
    #[must_use]
    pub const fn with_padding_y(mut self, padding_y: f32) -> Self {
        self.padding_y = Some(padding_y);
        self
    }

    /// 覆写高度。
    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// 覆写关键几何尺寸。
    #[must_use]
    pub const fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// 返回清洗掉所有非有限或负值几何度量后的规范化补丁（保留全部合法令牌与几何覆写）。
    #[must_use]
    pub const fn sanitized(self) -> Self {
        self.merge(Self::EMPTY)
    }
}

/// 首批支持 [`WidgetStyleDefaults`] 的 8 个核心基础控件槽位枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetStyleKind {
    /// 按钮（`ButtonDesc`）。
    Button,
    /// 复选框（`CheckboxDesc`）。
    Checkbox,
    /// 开关（`SwitchDesc`）。
    Switch,
    /// 单选框（`RadioDesc`）。
    Radio,
    /// 分段控件（`SegmentedDesc`）。
    Segmented,
    /// 进度条 / 进度环（`ProgressDesc`）。
    Progress,
    /// 卡片容器（`CardDesc`）。
    Card,
    /// 单行文本输入框（`TextInputDesc`）。
    TextInput,
}

/// 应用级不可变扁平全局样式默认表（供 `Arc<WidgetStyleDefaults>` 共享持有，稳态帧零分配）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WidgetStyleDefaults {
    /// 按钮默认覆写补丁。
    pub button: StylePatch,
    /// 复选框默认覆写补丁。
    pub checkbox: StylePatch,
    /// 开关默认覆写补丁。
    pub switch: StylePatch,
    /// 单选框默认覆写补丁。
    pub radio: StylePatch,
    /// 分段控件默认覆写补丁。
    pub segmented: StylePatch,
    /// 进度条 / 进度环默认覆写补丁。
    pub progress: StylePatch,
    /// 卡片容器默认覆写补丁。
    pub card: StylePatch,
    /// 单行文本输入框默认覆写补丁。
    pub text_input: StylePatch,
}

impl WidgetStyleDefaults {
    /// 创建全部槽位为空的应用级默认表。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            button: StylePatch::EMPTY,
            checkbox: StylePatch::EMPTY,
            switch: StylePatch::EMPTY,
            radio: StylePatch::EMPTY,
            segmented: StylePatch::EMPTY,
            progress: StylePatch::EMPTY,
            card: StylePatch::EMPTY,
            text_input: StylePatch::EMPTY,
        }
    }

    /// 按控件类型直接读取对应扁平槽位。
    #[must_use]
    pub const fn get(&self, kind: WidgetStyleKind) -> StylePatch {
        match kind {
            WidgetStyleKind::Button => self.button,
            WidgetStyleKind::Checkbox => self.checkbox,
            WidgetStyleKind::Switch => self.switch,
            WidgetStyleKind::Radio => self.radio,
            WidgetStyleKind::Segmented => self.segmented,
            WidgetStyleKind::Progress => self.progress,
            WidgetStyleKind::Card => self.card,
            WidgetStyleKind::TextInput => self.text_input,
        }
    }

    /// 按控件类型写入对应扁平槽位。
    #[must_use]
    pub const fn with_kind(mut self, kind: WidgetStyleKind, patch: StylePatch) -> Self {
        match kind {
            WidgetStyleKind::Button => self.button = patch,
            WidgetStyleKind::Checkbox => self.checkbox = patch,
            WidgetStyleKind::Switch => self.switch = patch,
            WidgetStyleKind::Radio => self.radio = patch,
            WidgetStyleKind::Segmented => self.segmented = patch,
            WidgetStyleKind::Progress => self.progress = patch,
            WidgetStyleKind::Card => self.card = patch,
            WidgetStyleKind::TextInput => self.text_input = patch,
        }
        self
    }

    /// 读取按钮槽位。
    #[must_use]
    pub const fn button(&self) -> StylePatch {
        self.button
    }

    /// 读取复选框槽位。
    #[must_use]
    pub const fn checkbox(&self) -> StylePatch {
        self.checkbox
    }

    /// 读取开关槽位。
    #[must_use]
    pub const fn switch(&self) -> StylePatch {
        self.switch
    }

    /// 读取单选框槽位。
    #[must_use]
    pub const fn radio(&self) -> StylePatch {
        self.radio
    }

    /// 读取分段控件槽位。
    #[must_use]
    pub const fn segmented(&self) -> StylePatch {
        self.segmented
    }

    /// 读取进度条 / 进度环槽位。
    #[must_use]
    pub const fn progress(&self) -> StylePatch {
        self.progress
    }

    /// 读取卡片槽位。
    #[must_use]
    pub const fn card(&self) -> StylePatch {
        self.card
    }

    /// 读取单行文本输入框槽位。
    #[must_use]
    pub const fn text_input(&self) -> StylePatch {
        self.text_input
    }

    /// 设置按钮默认补丁。
    #[must_use]
    pub const fn with_button(mut self, patch: StylePatch) -> Self {
        self.button = patch;
        self
    }

    /// 设置复选框默认补丁。
    #[must_use]
    pub const fn with_checkbox(mut self, patch: StylePatch) -> Self {
        self.checkbox = patch;
        self
    }

    /// 设置开关默认补丁。
    #[must_use]
    pub const fn with_switch(mut self, patch: StylePatch) -> Self {
        self.switch = patch;
        self
    }

    /// 设置单选框默认补丁。
    #[must_use]
    pub const fn with_radio(mut self, patch: StylePatch) -> Self {
        self.radio = patch;
        self
    }

    /// 设置分段控件默认补丁。
    #[must_use]
    pub const fn with_segmented(mut self, patch: StylePatch) -> Self {
        self.segmented = patch;
        self
    }

    /// 设置进度条 / 进度环默认补丁。
    #[must_use]
    pub const fn with_progress(mut self, patch: StylePatch) -> Self {
        self.progress = patch;
        self
    }

    /// 设置卡片默认补丁。
    #[must_use]
    pub const fn with_card(mut self, patch: StylePatch) -> Self {
        self.card = patch;
        self
    }

    /// 设置单行文本输入框默认补丁。
    #[must_use]
    pub const fn with_text_input(mut self, patch: StylePatch) -> Self {
        self.text_input = patch;
        self
    }
}

/// 4 级确定性颜色槽位解析辅助函数：
/// 1. `local`（控件级 `StylePatch`）
/// 2. `legacy`（存量兼容覆写，如 `ButtonDesc::tokens_override`）
/// 3. `default_slot`（应用级 `WidgetStyleDefaults` 对应槽位）
/// 4. `fluent`（Fluent 内置标准常量）
#[must_use]
pub const fn resolve_four_level_token(
    local: Option<Token>,
    legacy: Option<Token>,
    default_slot: Option<Token>,
    fluent: Token,
) -> Token {
    if let Some(v) = local {
        v
    } else if let Some(v) = legacy {
        v
    } else if let Some(v) = default_slot {
        v
    } else {
        fluent
    }
}

/// 4 级确定性几何度量解析辅助函数：
/// 1. `local`（控件级 `StylePatch`）
/// 2. `legacy`（存量兼容覆写）
/// 3. `default_slot`（应用级 `WidgetStyleDefaults` 对应槽位）
/// 4. `fluent`（Fluent 内置标准常量）
#[must_use]
pub const fn resolve_four_level_f32(
    local: Option<f32>,
    legacy: Option<f32>,
    default_slot: Option<f32>,
    fluent: f32,
) -> f32 {
    if let Some(v) = local
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return clean;
    }
    if let Some(v) = legacy
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return clean;
    }
    if let Some(v) = default_slot
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return clean;
    }
    if let Some(clean) = sanitize_non_negative_f32(fluent) {
        clean
    } else {
        0.0
    }
}

/// 将局部 `StylePatch` 与可选应用级默认表对应槽位合并（局部优先）。
#[must_use]
pub const fn resolve_patch_with_defaults(
    local: StylePatch,
    defaults: Option<&WidgetStyleDefaults>,
    kind: WidgetStyleKind,
) -> StylePatch {
    match defaults {
        Some(table) => local.merge(table.get(kind)),
        None => local,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::button::{ButtonDesc, ButtonTokens, emit_button_with_defaults};
    use crate::checkbox::{CheckboxDesc, CheckboxTokens, emit_checkbox_with_defaults};
    use crate::containers::{CardDesc, CardTokens, emit_card_with_defaults};
    use crate::progress::{ProgressDesc, ProgressState, emit_progress_with_defaults};
    use crate::radio::{RadioDesc, RadioTokens, emit_radio_with_defaults};
    use crate::segmented::{SegmentedDesc, SegmentedTokens, emit_segmented_with_defaults};
    use crate::switch::{SwitchDesc, SwitchTokens, emit_switch_with_defaults};
    use crate::text_input::{
        TextEditState, TextInputDesc, TextInputVisual, emit_text_input_with_defaults,
    };
    use crate::{ControlState, PointerPhase};
    use unbound_math::Rect;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn style_patch_is_copy_and_merge_respects_priority() {
        assert_copy::<StylePatch>();
        assert_copy::<WidgetStyleDefaults>();
        assert_copy::<WidgetStyleKind>();

        assert!(StylePatch::default().is_empty());
        let fallback = StylePatch::new()
            .with_bg(Token::CARD_BG)
            .with_fg(Token::TEXT_PRIMARY)
            .with_radius(8.0);
        let local = StylePatch::new()
            .with_bg(Token::custom(1))
            .with_radius(12.0);
        assert!(!local.is_empty());

        let merged = local.merge(fallback);
        assert_eq!(merged.bg, Some(Token::custom(1)));
        assert_eq!(merged.fg, Some(Token::TEXT_PRIMARY));
        assert_eq!(merged.radius, Some(12.0));
        assert_eq!(merged.border, None);
    }

    #[test]
    fn widget_style_defaults_stores_all_eight_slots_independently() {
        let p_btn = StylePatch::new().with_bg(Token::custom(1));
        let p_chk = StylePatch::new().with_bg(Token::custom(2));
        let p_sw = StylePatch::new().with_track(Token::custom(3));
        let p_rad = StylePatch::new().with_thumb(Token::custom(4));
        let p_seg = StylePatch::new().with_bg_checked(Token::custom(5));
        let p_prg = StylePatch::new().with_accent(Token::custom(6));
        let p_crd = StylePatch::new().with_radius(14.0);
        let p_txt = StylePatch::new().with_border(Token::custom(7));

        let table = WidgetStyleDefaults::new()
            .with_button(p_btn)
            .with_checkbox(p_chk)
            .with_switch(p_sw)
            .with_radio(p_rad)
            .with_segmented(p_seg)
            .with_progress(p_prg)
            .with_card(p_crd)
            .with_text_input(p_txt);

        assert_eq!(table.button(), p_btn);
        assert_eq!(table.checkbox(), p_chk);
        assert_eq!(table.switch(), p_sw);
        assert_eq!(table.radio(), p_rad);
        assert_eq!(table.segmented(), p_seg);
        assert_eq!(table.progress(), p_prg);
        assert_eq!(table.card(), p_crd);
        assert_eq!(table.text_input(), p_txt);

        assert_eq!(table.get(WidgetStyleKind::Button), p_btn);
        assert_eq!(table.get(WidgetStyleKind::Checkbox), p_chk);
        assert_eq!(table.get(WidgetStyleKind::Switch), p_sw);
        assert_eq!(table.get(WidgetStyleKind::Radio), p_rad);
        assert_eq!(table.get(WidgetStyleKind::Segmented), p_seg);
        assert_eq!(table.get(WidgetStyleKind::Progress), p_prg);
        assert_eq!(table.get(WidgetStyleKind::Card), p_crd);
        assert_eq!(table.get(WidgetStyleKind::TextInput), p_txt);
    }

    #[test]
    fn four_level_resolution_follows_deterministic_precedence() {
        let local = Token::custom(1);
        let legacy = Token::custom(2);
        let default = Token::custom(3);
        let fluent = Token::PRIMARY;

        assert_eq!(
            resolve_four_level_token(Some(local), Some(legacy), Some(default), fluent),
            local
        );
        assert_eq!(
            resolve_four_level_token(None, Some(legacy), Some(default), fluent),
            legacy
        );
        assert_eq!(
            resolve_four_level_token(None, None, Some(default), fluent),
            default
        );
        assert_eq!(resolve_four_level_token(None, None, None, fluent), fluent);

        assert_eq!(
            resolve_four_level_f32(Some(10.0), Some(8.0), Some(6.0), 4.0),
            10.0
        );
        assert_eq!(resolve_four_level_f32(None, Some(8.0), Some(6.0), 4.0), 8.0);
        assert_eq!(resolve_four_level_f32(None, None, Some(6.0), 4.0), 6.0);
        assert_eq!(resolve_four_level_f32(None, None, None, 4.0), 4.0);

        // 非有限与负值几何覆写必须被拦截并无损回退至下层合法值
        assert_eq!(
            resolve_four_level_f32(Some(f32::NAN), Some(8.0), Some(6.0), 4.0),
            8.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(f32::INFINITY), Some(-2.0), Some(6.0), 4.0),
            6.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(f32::NEG_INFINITY), Some(f32::NAN), Some(-1.0), 4.0),
            4.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(f32::NAN), None, None, -5.0),
            0.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(-0.0), None, None, 4.0).to_bits(),
            0.0_f32.to_bits()
        );

        let dirty = StylePatch::new()
            .with_radius(f32::NAN)
            .with_border_width(-1.5)
            .with_padding_x(f32::INFINITY)
            .with_padding_y(f32::NEG_INFINITY)
            .with_height(32.0)
            .with_size(-0.0);
        let clean = dirty.sanitized();
        assert_eq!(clean.radius, None);
        assert_eq!(clean.border_width, None);
        assert_eq!(clean.padding_x, None);
        assert_eq!(clean.padding_y, None);
        assert_eq!(clean.height, Some(32.0));
        assert_eq!(clean.size.map(f32::to_bits), Some(0.0_f32.to_bits()));
    }

    #[test]
    fn button_respects_four_level_priority_and_falls_back_to_fluent() {
        let rect = Rect::new(0.0, 0.0, 120.0, 36.0);
        let base_tokens = ButtonDesc::new(rect, "OK").tokens();

        // 4. Fluent 默认
        let out_fluent = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK"),
            ControlState::default(),
            &mut [],
            None,
        );
        assert_eq!(
            out_fluent.primitives[0].fill_token_or_uv,
            base_tokens.fill.raw() as u32
        );

        // 3. 全局默认表
        let defaults = WidgetStyleDefaults::new().with_button(
            StylePatch::new()
                .with_bg(Token::custom(10))
                .with_border(Token::custom(11)),
        );
        let out_default = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK"),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            out_default.primitives[0].fill_token_or_uv,
            Token::custom(10).raw() as u32
        );
        assert_eq!(
            out_default.primitives[0].border_token_or_tex,
            Token::custom(11).raw() as u32
        );

        // 2. tokens_override 高于全局默认表
        let legacy = ButtonTokens {
            fill: Token::custom(20),
            border: Token::custom(21),
            ..base_tokens
        };
        let out_legacy = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK").with_tokens(legacy),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            out_legacy.primitives[0].fill_token_or_uv,
            Token::custom(20).raw() as u32
        );
        assert_eq!(
            out_legacy.primitives[0].border_token_or_tex,
            Token::custom(21).raw() as u32
        );

        // 1. StylePatch 高于 tokens_override，同字段冲突严格以 StylePatch 为准
        let out_local = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK")
                .with_tokens(legacy)
                .with_style_patch(StylePatch::new().with_bg(Token::custom(30))),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            out_local.primitives[0].fill_token_or_uv,
            Token::custom(30).raw() as u32
        );
        // 未被 local 覆写的 border 仍保留 tokens_override 的值
        assert_eq!(
            out_local.primitives[0].border_token_or_tex,
            Token::custom(21).raw() as u32
        );
    }

    #[test]
    fn checkbox_switch_radio_apply_style_patch_and_defaults() {
        let rect = Rect::new(0.0, 0.0, 180.0, 32.0);

        // Checkbox
        let chk_defaults = WidgetStyleDefaults::new().with_checkbox(
            StylePatch::new()
                .with_bg(Token::custom(40))
                .with_border(Token::custom(41)),
        );
        let chk_fluent = emit_checkbox_with_defaults(
            1,
            &CheckboxDesc::new(rect, "A"),
            ControlState::default(),
            &[],
            &[],
            CheckboxTokens::standard(),
            None,
        );
        assert_eq!(
            chk_fluent.primitives[0].fill_token_or_uv,
            CheckboxTokens::standard().box_empty.raw() as u32
        );
        let chk_patched = emit_checkbox_with_defaults(
            1,
            &CheckboxDesc::new(rect, "A")
                .with_style_patch(StylePatch::new().with_bg(Token::custom(42))),
            ControlState::default(),
            &[],
            &[],
            CheckboxTokens::standard(),
            Some(&chk_defaults),
        );
        assert_eq!(
            chk_patched.primitives[0].fill_token_or_uv,
            Token::custom(42).raw() as u32
        );
        assert_eq!(
            chk_patched.primitives[0].border_token_or_tex,
            Token::custom(41).raw() as u32
        );

        // Switch
        let sw_defaults = WidgetStyleDefaults::new().with_switch(
            StylePatch::new()
                .with_track(Token::custom(50))
                .with_thumb(Token::custom(51)),
        );
        let sw_fluent = emit_switch_with_defaults(
            1,
            &SwitchDesc::new(rect, "S"),
            ControlState::default(),
            &[],
            SwitchTokens::standard(),
            None,
        );
        assert_eq!(
            sw_fluent.primitives[0].fill_token_or_uv,
            SwitchTokens::standard().track.raw() as u32
        );
        let sw_patched = emit_switch_with_defaults(
            1,
            &SwitchDesc::new(rect, "S")
                .with_style_patch(StylePatch::new().with_track(Token::custom(52))),
            ControlState::default(),
            &[],
            SwitchTokens::standard(),
            Some(&sw_defaults),
        );
        assert_eq!(
            sw_patched.primitives[0].fill_token_or_uv,
            Token::custom(52).raw() as u32
        );
        assert_eq!(
            sw_patched.primitives[1].fill_token_or_uv,
            Token::custom(51).raw() as u32
        );

        // Radio
        let rad_defaults = WidgetStyleDefaults::new().with_radio(
            StylePatch::new()
                .with_bg(Token::custom(60))
                .with_thumb(Token::custom(61)),
        );
        let rad_fluent = emit_radio_with_defaults(
            1,
            &RadioDesc::new(rect, "R").with_selected(true),
            ControlState::default(),
            &[],
            RadioTokens::standard(),
            None,
        );
        assert_eq!(
            rad_fluent.primitives[0].fill_token_or_uv,
            RadioTokens::standard().circle.raw() as u32
        );
        let rad_patched = emit_radio_with_defaults(
            1,
            &RadioDesc::new(rect, "R")
                .with_selected(true)
                .with_style_patch(StylePatch::new().with_bg(Token::custom(62))),
            ControlState::default(),
            &[],
            RadioTokens::standard(),
            Some(&rad_defaults),
        );
        assert_eq!(
            rad_patched.primitives[0].fill_token_or_uv,
            Token::custom(62).raw() as u32
        );
        assert_eq!(
            rad_patched.primitives[1].fill_token_or_uv,
            Token::custom(61).raw() as u32
        );
    }

    #[test]
    fn segmented_progress_card_text_input_apply_style_patch_and_defaults() {
        let rect = Rect::new(0.0, 0.0, 240.0, 36.0);

        // Segmented
        let seg_defaults = WidgetStyleDefaults::new().with_segmented(
            StylePatch::new()
                .with_bg(Token::custom(70))
                .with_border(Token::custom(71)),
        );
        let seg_fluent = emit_segmented_with_defaults(
            1,
            &SegmentedDesc::new(rect, &["A", "B"]),
            ControlState::default(),
            None,
        );
        assert_eq!(
            seg_fluent.primitives[0].fill_token_or_uv,
            SegmentedTokens::standard().frame.raw() as u32
        );
        let seg_patched = emit_segmented_with_defaults(
            1,
            &SegmentedDesc::new(rect, &["A", "B"])
                .with_style_patch(StylePatch::new().with_bg(Token::custom(72))),
            ControlState::default(),
            Some(&seg_defaults),
        );
        assert_eq!(
            seg_patched.primitives[0].fill_token_or_uv,
            Token::custom(72).raw() as u32
        );
        assert_eq!(
            seg_patched.primitives[0].border_token_or_tex,
            Token::custom(71).raw() as u32
        );

        // Progress
        let prg_defaults = WidgetStyleDefaults::new().with_progress(
            StylePatch::new()
                .with_track(Token::custom(80))
                .with_accent(Token::custom(81)),
        );
        let mut pstate = ProgressState::new();
        pstate.jump_to(0.5);
        let prg_fluent = emit_progress_with_defaults(&ProgressDesc::new(rect), &pstate, None);
        assert_eq!(
            prg_fluent.primitives[0].fill_token_or_uv,
            Token::CONTROL_TRACK_STROKE.raw() as u32
        );
        assert_eq!(
            prg_fluent.primitives[1].fill_token_or_uv,
            Token::PRIMARY.raw() as u32
        );
        let prg_patched = emit_progress_with_defaults(
            &ProgressDesc::new(rect)
                .with_style_patch(StylePatch::new().with_accent(Token::custom(82))),
            &pstate,
            Some(&prg_defaults),
        );
        assert_eq!(
            prg_patched.primitives[0].fill_token_or_uv,
            Token::custom(80).raw() as u32
        );
        assert_eq!(
            prg_patched.primitives[1].fill_token_or_uv,
            Token::custom(82).raw() as u32
        );

        // Card
        let card_defaults = WidgetStyleDefaults::new().with_card(
            StylePatch::new()
                .with_bg(Token::custom(90))
                .with_radius(14.0),
        );
        let card_fluent =
            emit_card_with_defaults(&CardDesc::new(rect), CardTokens::standard(), None);
        assert_eq!(
            card_fluent.surfaces[0].corner_radii,
            [crate::containers::CARD_RADIUS; 4]
        );
        let card_patched = emit_card_with_defaults(
            &CardDesc::new(rect).with_style_patch(StylePatch::new().with_border(Token::custom(91))),
            CardTokens::standard(),
            Some(&card_defaults),
        );
        assert_eq!(card_patched.surfaces[0].corner_radii, [14.0; 4]);
        assert_eq!(
            card_patched.surfaces[0].fill_override,
            Some(Token::custom(90))
        );
        assert_eq!(
            card_patched.surfaces[0].border_override,
            Some(Token::custom(91))
        );

        // TextInput
        let txt_defaults = WidgetStyleDefaults::new().with_text_input(
            StylePatch::new()
                .with_bg(Token::custom(100))
                .with_border(Token::custom(101)),
        );
        let edit = TextEditState::new();
        let visual = TextInputVisual::default();
        let txt_fluent = emit_text_input_with_defaults(
            1,
            &TextInputDesc::new(rect),
            ControlState::default(),
            &edit,
            &visual,
            &mut [],
            None,
        );
        assert_eq!(
            txt_fluent.primitives[0].fill_token_or_uv,
            Token::CONTROL_FILL.raw() as u32
        );
        assert_eq!(
            txt_fluent.primitives[0].border_token_or_tex,
            Token::CONTROL_STROKE.raw() as u32
        );
        let txt_patched = emit_text_input_with_defaults(
            1,
            &TextInputDesc::new(rect)
                .with_style_patch(StylePatch::new().with_bg_hover(Token::custom(102))),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &edit,
            &visual,
            &mut [],
            Some(&txt_defaults),
        );
        assert_eq!(
            txt_patched.primitives[0].fill_token_or_uv,
            Token::custom(102).raw() as u32
        );
        assert_eq!(
            txt_patched.primitives[0].border_token_or_tex,
            Token::custom(101).raw() as u32
        );
    }
}
