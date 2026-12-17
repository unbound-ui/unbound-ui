//! WinUI 3 排版标度与几何阶梯。
//!
//! Windows 11 的界面之所以「一眼可辨」，靠的不是某一个具体控件，而是
//! **一整套稳定的尺寸约定**：正文 14px、说明 12px、大标题 28px 半粗、
//! 卡片圆角 4px、导航项 34px 高、图标 16px……这些数字在系统设置、文件
//! 资源管理器、终端里全都一样。
//!
//! 本模块把这套约定收敛成常量，供 `unbound-app`（页面骨架）、
//! `unbound-widgets`（控件几何）与上层页面排版共同消费：
//! 尺寸只在这里定义一次，任何一处偏离都会立刻在视觉上露馅。
//!
//! 全部数值均为 **100% 缩放下的逻辑像素**，由 `ui_scale` 统一缩放。

/// 字重阶梯。
///
/// WinUI 几乎不使用 700 粗体：强调靠 **半粗（600）** 表达，
/// 700 属于旧式 Win32 观感，是「不像 Win11」的典型来源。
pub mod weight {
    /// 常规字重（正文、说明文字）。
    pub const REGULAR: u16 = 400;
    /// 半粗字重（标题、选中项、强调文本）。
    pub const SEMIBOLD: u16 = 600;
}

/// 字号阶梯。
pub mod font_size {
    /// 展示级大号标题（WinUI 3 Type Ramp `Display` = 68px）。
    pub const DISPLAY: f32 = 68.0;
    /// 页面主标题（WinUI 3 Type Ramp `Title` = 28px，与 [`PAGE_TITLE`] 对齐）。
    pub const TITLE: f32 = 28.0;
    /// 页面大标题：Win11 内容页顶部的 28px 半粗标题。
    pub const PAGE_TITLE: f32 = 28.0;
    /// 弹窗 / 抽屉标题。
    pub const TITLE_LARGE: f32 = 20.0;
    /// 次级标题（卡片内的小节标题、抽屉内的分组标题）。
    pub const SUBTITLE: f32 = 16.0;
    /// 强调正文与统一分节标题（WinUI 3 Type Ramp `Body Strong` = 14px，配合 `weight::SEMIBOLD` 使用）。
    pub const BODY_STRONG: f32 = 14.0;
    /// 正文与卡片行标题：Win11 界面最常见的字号。
    pub const BODY: f32 = 14.0;
    /// 次级说明文字（卡片行副标题、路径、提示）。
    pub const CAPTION: f32 = 12.0;
    /// 微型标签（徽标、状态栏、表格脚注）。
    pub const MICRO: f32 = 11.0;
}

/// 几何阶梯。
pub mod geometry {
    /// 卡片圆角半径（Win11 24H2 设置实测 `4px`）。
    ///
    /// Win11 的分组卡片是 **近乎方角** 的 4px 圆角 + 极细描边，
    /// 靠「同一层云母上叠一层薄纱」制造层次，而不是靠大圆角加阴影——
    /// 后者是 Material / Fluent 旧版观感。
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const CARD_RADIUS: f32 = crate::corner::CornerRole::Card.base_radius();
    /// 控件圆角半径（按钮、输入框、下拉框）。
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const CONTROL_RADIUS: f32 = crate::corner::CornerRole::Control.base_radius();
    /// 导航项圆角半径（Win11 选中态的圆角矩形）。
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const NAV_RADIUS: f32 = crate::corner::CornerRole::Nav.base_radius();
    /// 胶囊 / 徽标圆角半径（高度的一半即胶囊）。
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const CAPSULE_RADIUS: f32 = crate::corner::CornerRole::Capsule.base_radius();

    /// 导航项高度。
    pub const NAV_ITEM_HEIGHT: f32 = 34.0;
    /// 导航项矢量图标边长（WinUI 3 `NavigationView` 单色图标基准，严守 `16px` Parity）。
    pub const NAV_ICON_SIZE: f32 = 16.0;
    /// 设置页侧边导航栏 L1 彩色分类图标边长（`20px`）。
    ///
    /// 独立于通用 [`NAV_ICON_SIZE`]（`16px`），仅用于设置侧栏导航项，避免破坏
    /// `NavigationView` 基准对齐门禁。
    pub const SETTINGS_NAV_ICON_SIZE: f32 = 20.0;
    /// 导航项图标与文本之间的留白。
    pub const NAV_ICON_GAP: f32 = 12.0;
    /// 导航窗格左内边距。
    pub const NAV_PADDING_X: f32 = 8.0;
    /// 设置页侧边栏左右对称水平内边距单一真相源（`12px`，使顶部标题、搜索框与导航选中胶囊左缘齐平）。
    pub const SETTINGS_SIDEBAR_PADDING_X: f32 = 12.0;
    /// 设置页侧边栏分区 `1px` 分隔线独占行高（`9.0px`：上下对称留白 + 居中 `1px` 无抗锯齿直线）。
    pub const SETTINGS_SIDEBAR_SEPARATOR_HEIGHT: f32 = 9.0;
    /// 设置页侧边栏 `App` 区命名分组头行高（`24.0px`：`11px` 次级常规字体，上留白略大于下留白）。
    pub const SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT: f32 = 24.0;
    /// 导航选中指示条宽度。
    pub const NAV_INDICATOR_WIDTH: f32 = 3.0;

    /// Win11 Pivot（页签条）高度。
    ///
    /// Pivot 是二级导航，不是文档标签：纯文字标签 + 选中项下方 2px 强调色下划线，
    /// 高度与 Win11 设置页的页签条一致。
    pub const PIVOT_HEIGHT: f32 = 40.0;
    /// Pivot 标签之间的水平间距。
    pub const PIVOT_GAP: f32 = 24.0;
    /// Pivot 选中指示器厚度。
    pub const PIVOT_INDICATOR_HEIGHT: f32 = 2.0;
    /// Pivot 标签自动测宽时左右各留出的内边距。
    pub const PIVOT_LABEL_PADDING: f32 = 12.0;

    /// 卡片内边距（Win11 设置卡片的标准内边距，不含 1px 描边）。
    pub const CARD_PADDING: f32 = 16.0;
    /// 卡片内行间距。
    pub const CARD_GAP: f32 = 12.0;
    /// 页面内容区外边距。
    pub const PAGE_PADDING: f32 = 32.0;
    /// 内容区与页面外边距之间的间距。
    pub const PAGE_GAP: f32 = 24.0;
    /// 可读表单与设置页主内容列的最大宽度（Win11 设置页实测 `1000px` 限宽）。
    ///
    /// 在宽视口（如 1440p / 4K / 超宽屏）下将单列卡片与设置行钳制在该宽度内，
    /// 避免左侧标签与右侧控件被过度拉扯；在窄视口下配合 `width: 100%` 自动收缩。
    pub const READABLE_FORM_MAX_WIDTH: f32 = 1000.0;

    /// 开关轨道宽度（Win11 ToggleSwitch 为 40 × 20）。
    pub const TOGGLE_TRACK_W: f32 = 40.0;
    /// 开关轨道高度。
    pub const TOGGLE_TRACK_H: f32 = 20.0;
    /// 开关滑块直径。
    pub const TOGGLE_THUMB: f32 = 12.0;

    /// 按钮高度（标准尺寸）。
    pub const BUTTON_HEIGHT: f32 = 32.0;
    /// 按钮高度（小尺寸）。
    pub const BUTTON_HEIGHT_SM: f32 = 28.0;
    /// 按钮左右内边距。
    pub const BUTTON_PADDING_X: f32 = 12.0;
    /// 输入框高度。
    pub const INPUT_HEIGHT: f32 = 32.0;

    /// Win11 设置行前置图标槽左起偏移（`1px` 外描边 + `16px` 左内边距 = `17px`）。
    pub const SETTINGS_ROW_ICON_INSET: f32 = 17.0;
    /// Win11 设置行前置图标槽宽度（Phase 1 实测 `24×20px` 字体图标槽 / `24×24px` 位图槽）。
    pub const SETTINGS_ROW_ICON_SLOT_WIDTH: f32 = 24.0;
    /// Win11 设置行前置图标槽高度（Phase 1 实测 `24×20px`）。
    pub const SETTINGS_ROW_ICON_SLOT_HEIGHT: f32 = 20.0;
    /// Win11 设置行前置图标光学边长（`20px`）。
    pub const SETTINGS_ROW_ICON_SIZE: f32 = 20.0;
    /// 前置图标槽右缘到文案左缘的水平间距（Phase 1 实测 `18px`）。
    pub const SETTINGS_ROW_ICON_GAP: f32 = 18.0;
    /// Win11 带图标设置行与展开子行文案相对**卡片外框左边缘**的缩进
    /// （`dx = 17px` + `24×20px` 图标槽 + `18px` 间距 = **`59px`**）。
    pub const SETTINGS_ROW_TEXT_INSET: f32 =
        SETTINGS_ROW_ICON_INSET + SETTINGS_ROW_ICON_SLOT_WIDTH + SETTINGS_ROW_ICON_GAP;
    /// Win11 显式无图标（纯文本）设置行文案左缩进（Phase 1 实测 **`17px`**，绝不留空缩进）。
    pub const SETTINGS_ICONLESS_TEXT_INSET: f32 = 17.0;
    /// Win11 标准设置卡片最小高度（Phase 1 实测 **`69px`**；含 1px 上下描边，内填充 67px）。
    pub const SETTINGS_CARD_MIN_HEIGHT: f32 = 69.0;
    /// Win11 含 `ToggleSwitch` 设置卡片最小高度（Phase 1 实测 **`70px`**）。
    pub const SETTINGS_CARD_TOGGLE_MIN_HEIGHT: f32 = 70.0;
    /// Win11 折叠展开体头卡高度（Phase 1 实测 **`68px`**）。
    pub const SETTINGS_EXPANDER_HEADER_HEIGHT: f32 = 68.0;
    /// Win11 折叠展开体内部分隔线厚度（全宽 `1px` 无缩进）。
    pub const SETTINGS_EXPANDER_DIVIDER_THICKNESS: f32 = 1.0;
    /// Win11 折叠展开体标准子行高度（Phase 1 实测 **`50px`**，节距 `51px`）。
    pub const SETTINGS_EXPANDER_ITEM_HEIGHT: f32 = 50.0;
    /// Win11 设置卡独立控件右缘距卡外框右缘距离（Phase 1 实测 **`17px`**）。
    pub const SETTINGS_TRAILING_INSET: f32 = 17.0;
    /// Win11 带尾随箭头复合卡 / 展开子行右侧控件相对独立基线的左移偏移（Phase 1 实测 **`28px`**）。
    pub const SETTINGS_TRAILING_CHEVRON_OFFSET: f32 = 28.0;
    /// Win11 带尾随箭头复合卡 / 展开子行右侧控件距卡外框右缘距离（`17 + 28` = **`45px`**）。
    pub const SETTINGS_TRAILING_EXPANDER_INSET: f32 =
        SETTINGS_TRAILING_INSET + SETTINGS_TRAILING_CHEVRON_OFFSET;
    /// Win11 复合卡内联控件与 `32×32px` 尾随箭头热区之间的安全间隙（Phase 1 实测 **`4px`**，无竖线）。
    pub const SETTINGS_TRAILING_CHEVRON_GAP: f32 = 4.0;
    /// Win11 尾随展开/导航箭头热区尺寸（Phase 1 实测 **`32×32px`**）。
    pub const SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE: f32 = 32.0;
    /// Win11 设置卡片右侧槽位下拉选择框 / 组合框默认标准宽度（`200px`，ADR-0142）。
    pub const SETTINGS_SELECT_WIDTH: f32 = 200.0;
    /// Win11 设置卡片右侧槽位滑块默认标准宽度（`180px`，ADR-0142）。
    pub const SETTINGS_SLIDER_WIDTH: f32 = 180.0;
    /// Win11 设置卡片右侧槽位文本输入框默认标准宽度（`200px`，ADR-0142）。
    pub const SETTINGS_INPUT_WIDTH: f32 = 200.0;
    /// Win11 设置卡片右侧槽位动作按钮默认最小宽度（`90px`，ADR-0142）。
    pub const SETTINGS_BUTTON_MIN_WIDTH: f32 = 90.0;
    /// Win11 设置分节之间的垂直间距（上节末卡底 → 下节标题顶，Phase 1 实测 **`32px`**）。
    pub const SETTINGS_SECTION_GAP: f32 = 32.0;
    /// Win11 设置分节标题与首张卡片之间的垂直间距（Phase 1 实测 **`8px`**）。
    pub const SETTINGS_SECTION_HEADER_GAP: f32 = 8.0;
    /// Win11 设置页侧边导航栏自动折叠为汉堡抽屉的默认视口宽度断点（`900px`）。
    pub const SETTINGS_NAV_COLLAPSE_BREAKPOINT: f32 = 900.0;
    /// Win11 设置页宽屏水平页边距（`36px`）。
    pub const SETTINGS_PAGE_PADDING_WIDE: f32 = 36.0;
    /// Win11 设置页窄屏水平页边距（`16px`）。
    pub const SETTINGS_PAGE_PADDING_NARROW: f32 = 16.0;
    /// Win11 设置颜色色块边长（实测 48–50px 见方）。
    pub const COLOR_SWATCH_SIZE: f32 = 48.0;
    /// 相邻色块之间的间距。
    pub const COLOR_SWATCH_GAP: f32 = 4.0;

    /// Win11 融合标题栏与标签条高度（`48px`）。
    pub const TAB_STRIP_HEIGHT: f32 = 48.0;
    /// Win11 壳层融合标签卡片高度（`38px`，落在原生 `36–38px` 区间）。
    pub const TAB_SHELL_ITEM_HEIGHT: f32 = 38.0;
    /// Win11 地址栏胶囊高度（`36px`，落在原生 `34–36px` 区间）。
    pub const ADDRESS_BAR_HEIGHT: f32 = 36.0;
    /// 导航树图标与文本标签之间的水平间距（`10px`）。
    pub const TREE_ICON_GAP: f32 = 10.0;
    /// 导航树分区分隔线独占行高（`14px`，上下各留呼吸空白）。
    pub const TREE_DIVIDER_HEIGHT: f32 = 14.0;
    /// 列表/网格项选中圆角半径（`4px`）。
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const ITEM_SELECTED_RADIUS: f32 = crate::corner::CornerRole::ItemSelected.base_radius();
    /// 设置页同节相邻独立卡片外框间距（Phase 1 实测 **`3px`**，叠上下各 `1px` 描边形成 `5px` 视觉缝隙）。
    pub const SETTINGS_CARD_STACK_GAP: f32 = 3.0;
    /// 设置页同节相邻独立卡片视觉填充缝隙（`1px` 上卡底边 + `3px` 画布背景 + `1px` 下卡顶边 = **`5px`**）。
    pub const SETTINGS_CARD_VISUAL_GAP: f32 = SETTINGS_CARD_STACK_GAP + 2.0;
    /// Win11 更新页无框 Hero 状态大图标槽边长（Phase 1 实测 **`96×96px`**）。
    pub const SETTINGS_UPDATE_HERO_ICON_SIZE: f32 = 96.0;
    /// Win11 更新页 Hero 大图标右缘到主状态文案左缘的水平间距（Phase 1 实测 **`18px`**）。
    pub const SETTINGS_UPDATE_HERO_ICON_GAP: f32 = 18.0;
    /// Win11 更新页 Hero 主状态标题字号（Phase 1 实测 **`18px` Semibold**）。
    pub const SETTINGS_UPDATE_HERO_TITLE_SIZE: f32 = 18.0;
    /// Win11 更新页 Hero 副状态文案字号（Phase 1 实测 **`14px` Regular**）。
    pub const SETTINGS_UPDATE_HERO_SUBTITLE_SIZE: f32 = 14.0;
    /// Win11 更新页 Hero 右侧强调色主按钮宽度（Phase 1 实测 **`136px`**，右缘与下方 1000px 卡片 0px 齐平）。
    pub const SETTINGS_UPDATE_HERO_BUTTON_WIDTH: f32 = 136.0;
    /// Win11 更新页 Hero 右侧强调色主按钮高度（Phase 1 实测 **`32px`**）。
    pub const SETTINGS_UPDATE_HERO_BUTTON_HEIGHT: f32 = 32.0;
    /// Win11 更新页 Hero 检查中态强调色进度条宽度（Phase 1 实测 **`293px`**）。
    pub const SETTINGS_UPDATE_HERO_PROGRESS_WIDTH: f32 = 293.0;
    /// Win11 更新页 Hero 检查中态强调色进度条高度（Phase 1 实测 **`3px`**）。
    pub const SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT: f32 = 3.0;
    /// Win11 更新页 Hero 容器底到下方分节标题的垂直间距（Phase 1 实测 **`14px`**）。
    pub const SETTINGS_UPDATE_HERO_BOTTOM_GAP: f32 = 14.0;
    /// Win11 系统/概览页顶部 Hero 缩略图/媒体槽默认宽度（Phase 1 实测 **`112px`**）。
    pub const SETTINGS_HERO_MEDIA_WIDTH: f32 = 112.0;
    /// Win11 系统/概览页顶部 Hero 缩略图/媒体槽默认高度（Phase 1 实测 **`82px`**）。
    pub const SETTINGS_HERO_MEDIA_HEIGHT: f32 = 82.0;
    /// Win11 可管理列表页工具栏搜索输入框宽度（Phase 1 实测 **`367px`**）。
    pub const SETTINGS_LIST_SEARCH_WIDTH: f32 = 367.0;
    /// Win11 可管理列表页工具栏搜索输入框高度（Phase 1 实测 **`32px`**）。
    pub const SETTINGS_LIST_SEARCH_HEIGHT: f32 = 32.0;
    /// Win11 可管理列表页双行工具栏行间距（Row 1 到 Row 2，Phase 1 实测 **`26px`**）。
    pub const SETTINGS_LIST_TOOLBAR_ROW_GAP: f32 = 26.0;
    /// Win11 可管理列表页工具栏到首张列表卡片的垂直间距（Phase 1 实测 **`10px`**）。
    pub const SETTINGS_LIST_TOOLBAR_BOTTOM_GAP: f32 = 10.0;
    /// Win11 可管理列表项卡片前置图标槽边长（Phase 1 实测 **`24×24px`**）。
    pub const SETTINGS_LIST_ITEM_ICON_SIZE: f32 = 24.0;
    /// Win11 可管理列表项图标槽右缘到文案左缘间距（`17 + 24 + 16 = 57px`）。
    pub const SETTINGS_LIST_ITEM_ICON_GAP: f32 = 16.0;
    /// Win11 可管理列表项文案相对卡片外框左缘缩进（Phase 1 实测 **`57px`**）。
    pub const SETTINGS_LIST_ITEM_TEXT_INSET: f32 =
        SETTINGS_ROW_ICON_INSET + SETTINGS_LIST_ITEM_ICON_SIZE + SETTINGS_LIST_ITEM_ICON_GAP;
    /// Win11 可管理列表项右侧三点更多菜单触发器尺寸（Phase 1 实测 **`40×40px`**）。
    pub const SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE: f32 = 40.0;
    /// 浮层容器圆角半径（菜单、气泡、弹窗等，对齐 WinUI 3 `OverlayCornerRadius = 8`）。
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const OVERLAY_RADIUS: f32 = crate::corner::CornerRole::Overlay.base_radius();

    /// 跨场景分节间距密度档位契约（单源真值）。
    ///
    /// 通过编译期 `const` 断言强制锁定全部四档满足格式塔接近律（`section_gap >= 2.0 * header_gap`），
    /// 彻底杜绝分节标题贴上卡（上距小于或等于下距）的视觉回归。
    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
    pub enum SectionDensity {
        /// 紧凑面板 / 侧栏检查器（跨节 `12px` / 标题下 `4px` / 项间 `4px`）。
        Compact,
        /// 常规表单 / 弹窗 / 任务列表（跨节 `16px` / 标题下 `6px` / 项间 `4px`）。
        Balanced,
        /// 向导 / 宽敞页面 / 发布说明（跨节 `24px` / 标题下 `8px` / 项间 `8px`）。
        Spacious,
        /// Win11 24H2 实测设置页（跨节 `32px` / 标题下 `8px` / 项间 `3px`）。
        Settings,
    }

    impl SectionDensity {
        /// 相邻分节之间的垂直间距（上节末元素底 → 下节标题顶）。
        #[must_use]
        pub const fn section_gap(self) -> f32 {
            match self {
                Self::Compact => 12.0,
                Self::Balanced => 16.0,
                Self::Spacious => 24.0,
                Self::Settings => SETTINGS_SECTION_GAP,
            }
        }

        /// 分节标题与本节内容区之间的垂直间距（标题底 → 首项顶）。
        #[must_use]
        pub const fn header_gap(self) -> f32 {
            match self {
                Self::Compact => 4.0,
                Self::Balanced => 6.0,
                Self::Spacious => 8.0,
                Self::Settings => SETTINGS_SECTION_HEADER_GAP,
            }
        }

        /// 同节内相邻内容项之间的垂直间距。
        #[must_use]
        pub const fn item_gap(self) -> f32 {
            match self {
                Self::Compact => 4.0,
                Self::Balanced => 4.0,
                Self::Spacious => 8.0,
                Self::Settings => SETTINGS_CARD_STACK_GAP,
            }
        }
    }

    // 编译期强制锁定四档密度均满足格式塔接近律（跨节间距 >= 2 倍标题下距）。
    const _: () = {
        assert!(
            SectionDensity::Compact.section_gap() >= 2.0 * SectionDensity::Compact.header_gap()
        );
        assert!(
            SectionDensity::Balanced.section_gap() >= 2.0 * SectionDensity::Balanced.header_gap()
        );
        assert!(
            SectionDensity::Spacious.section_gap() >= 2.0 * SectionDensity::Spacious.header_gap()
        );
        assert!(
            SectionDensity::Settings.section_gap() >= 2.0 * SectionDensity::Settings.header_gap()
        );
    };
}

pub use geometry::SectionDensity;

/// 标题栏高度。
///
/// 无边框单层标题栏默认高度（`40px`）；带标签融合壳层标题栏见 [`TITLE_BAR_FUSED_HEIGHT`]（`48px`）。
pub const TITLE_BAR_HEIGHT: f32 = 40.0;

/// Win11 融合标题栏高度（`48px`，含标签卡片与顶部拖拽呼吸留白）。
pub const TITLE_BAR_FUSED_HEIGHT: f32 = 48.0;

/// 状态栏高度（对齐 Win11 原生 `32px`）。
pub const STATUS_BAR_HEIGHT: f32 = 32.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(deprecated)]
    fn win11_fluent_typography_and_geometry_scale_constants() {
        assert!((font_size::DISPLAY - 68.0).abs() < f32::EPSILON);
        assert!((font_size::TITLE - 28.0).abs() < f32::EPSILON);
        assert!((font_size::BODY_STRONG - 14.0).abs() < f32::EPSILON);
        assert!((font_size::BODY - 14.0).abs() < f32::EPSILON);
        assert!((font_size::CAPTION - 12.0).abs() < f32::EPSILON);
        // 导航与设置侧栏图标隔离不变量（NavigationView 16px vs 设置侧栏 20px）
        assert!((geometry::NAV_ICON_SIZE - 16.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_NAV_ICON_SIZE - 20.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SIDEBAR_PADDING_X - 12.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT - 9.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT - 24.0).abs() < f32::EPSILON);
        // Phase 1 实测 Win11 设置几何常量契约
        assert!((geometry::SETTINGS_CARD_STACK_GAP - 3.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_VISUAL_GAP - 5.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SECTION_GAP - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SECTION_HEADER_GAP - 8.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_MIN_HEIGHT - 69.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_TOGGLE_MIN_HEIGHT - 70.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_INSET - 17.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_SLOT_WIDTH - 24.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_SLOT_HEIGHT - 20.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_GAP - 18.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_TEXT_INSET - 59.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ICONLESS_TEXT_INSET - 17.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_EXPANDER_HEADER_HEIGHT - 68.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_EXPANDER_DIVIDER_THICKNESS - 1.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_EXPANDER_ITEM_HEIGHT - 50.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_INSET - 17.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_CHEVRON_OFFSET - 28.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_EXPANDER_INSET - 45.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_CHEVRON_GAP - 4.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE - 32.0).abs() < f32::EPSILON);
        // ADR-0142 设置卡片右侧槽位宽度令牌契约
        assert!((geometry::SETTINGS_SELECT_WIDTH - 200.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SLIDER_WIDTH - 180.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_INPUT_WIDTH - 200.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_BUTTON_MIN_WIDTH - 90.0).abs() < f32::EPSILON);
        // Phase 1 实测 Win11 页面范式几何常量（#1045 / #1047）
        assert!((geometry::SETTINGS_UPDATE_HERO_ICON_SIZE - 96.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_ICON_GAP - 18.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_BUTTON_WIDTH - 136.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_PROGRESS_WIDTH - 293.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT - 3.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_BOTTOM_GAP - 14.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_SEARCH_WIDTH - 367.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_SEARCH_HEIGHT - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_TOOLBAR_ROW_GAP - 26.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_TOOLBAR_BOTTOM_GAP - 10.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_ITEM_ICON_SIZE - 24.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_ITEM_TEXT_INSET - 57.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE - 40.0).abs() < f32::EPSILON);
        assert!((geometry::CARD_RADIUS - 4.0).abs() < f32::EPSILON);
        assert!((geometry::OVERLAY_RADIUS - 8.0).abs() < f32::EPSILON);
        assert!((TITLE_BAR_FUSED_HEIGHT - 48.0).abs() < f32::EPSILON);
        assert!((STATUS_BAR_HEIGHT - 32.0).abs() < f32::EPSILON);
        assert!((geometry::TAB_STRIP_HEIGHT - 48.0).abs() < f32::EPSILON);
        assert!((36.0..=38.0).contains(&geometry::TAB_SHELL_ITEM_HEIGHT));
        assert!((34.0..=36.0).contains(&geometry::ADDRESS_BAR_HEIGHT));
        assert!((10.0..=12.0).contains(&geometry::TREE_ICON_GAP));
        assert!((geometry::TREE_DIVIDER_HEIGHT - 14.0).abs() < f32::EPSILON);
        assert!((geometry::ITEM_SELECTED_RADIUS - 4.0).abs() < f32::EPSILON);
    }

    #[test]
    fn section_density_contract_matches_single_source_and_gestalt_ratio() {
        assert!((SectionDensity::Compact.section_gap() - 12.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Compact.header_gap() - 4.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Compact.item_gap() - 4.0).abs() < f32::EPSILON);

        assert!((SectionDensity::Balanced.section_gap() - 16.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Balanced.header_gap() - 6.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Balanced.item_gap() - 4.0).abs() < f32::EPSILON);

        assert!((SectionDensity::Spacious.section_gap() - 24.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Spacious.header_gap() - 8.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Spacious.item_gap() - 8.0).abs() < f32::EPSILON);

        assert!(
            (SectionDensity::Settings.section_gap() - geometry::SETTINGS_SECTION_GAP).abs()
                < f32::EPSILON
        );
        assert!(
            (SectionDensity::Settings.header_gap() - geometry::SETTINGS_SECTION_HEADER_GAP).abs()
                < f32::EPSILON
        );
        assert!(
            (SectionDensity::Settings.item_gap() - geometry::SETTINGS_CARD_STACK_GAP).abs()
                < f32::EPSILON
        );

        for density in [
            SectionDensity::Compact,
            SectionDensity::Balanced,
            SectionDensity::Spacious,
            SectionDensity::Settings,
        ] {
            assert!(
                density.section_gap() >= 2.0 * density.header_gap(),
                "{density:?} must satisfy section_gap >= 2.0 * header_gap"
            );
        }
    }
}
