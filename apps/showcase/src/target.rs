//! 展厅外壳的稳定控件标识。
//!
//! 渲染器从不按帧分配：每个交互控件都有一个由其角色和页面位置派生的确定性 `u64` 键。
//! 同一个键贯穿 `unbound-input`（命中区域）、`unbound-a11y`（语义）和事件 reducer，
//! 从而使整个外壳拥有唯一统一的标识命名空间。
//!
//!

/// 展厅可激活的所有目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// 折叠 / 展开导航栏。
    NavToggle,
    /// 切换为浅色（`0`）或深色（`1`）主题。
    Theme(u8),
    /// 展开 / 收起标题栏窗口与缩放下拉选择菜单。
    ZoomMenu,
    /// 选择 UI 缩放档位（`0` = 100%，`3` = 200%）。
    Zoom(u8),
    /// 展开 / 收起标题栏语言下拉选择菜单。
    LangMenu,
    /// 选择界面语言（`0` = English，`1` = 简体中文）。
    Lang(u8),
    /// 切换静态像素对齐。
    Snap,
    /// 切换性能 HUD。
    Hud,
    /// 切换内置 UI DevTools 检查面板。
    DevTools,
    /// 悬浮性能监测器卡片本体（与顶栏开关按钮隔离，避免点击卡片本体误关 HUD）。
    HudOverlay,
    /// 聚焦全局搜索框。
    Search,
    /// 跳转到搜索结果页面。
    SearchResult(u8),
    /// 跳转到搜索结果组件卡片。
    SearchComponent(u8),
    /// 导航到指定页面。
    NavPage(u8),
    /// 从侧边栏直接导航并滚动定位到指定的标准组件卡片（`0..WidgetCatalogId::COUNT`）。
    NavComponent(u8),
    /// 展开 / 折叠示例卡片的代码面板。
    Code(u8, u8),
    /// 激活旋钮（开关 / 复选框行）。
    Knob(u8, u8, u8),
    /// 选择分段控件选项。
    KnobOption(u8, u8, u8, u8),
    /// 激活示例实时舞台中的某个部件。
    Demo(u8, u8, u16),
    /// 页脚快捷方式：`0` 遥测，`1` 设置。
    Footer(u8),
    /// 最小化原生窗口。
    WindowMinimize,
    /// 切换原生窗口的最大化状态。
    WindowMaximize,
    /// 关闭原生窗口。
    WindowClose,
    /// 拖拽页面的垂直滚动条。
    ContentScrollbar,
    /// 拖拽 Parity 检视台左侧用例列表的垂直滚动条。
    ParityListScrollbar,
    /// 选择 FPS 上限预设（`0` = 60，`1` = 120，`2` = 144，`3` = 240，
    /// `4` = 无限制）。
    FpsPreset(u8),
    /// 聚焦自定义 FPS 上限输入框。
    FpsInput,
    /// 文本编辑器上下文菜单项（`0` 剪切、`1` 复制、`2` 粘贴、`3` 全选）。
    EditorMenuItem(u8),
    /// 导航到控件功能分类索引页（`0..ControlCategory::COUNT`）。
    NavCategory(u8),
    /// 切换分类索引页的来源过滤（`0` = All、`1` = WinUI 3、`2` = Toolkit、`3` = Unbound）。
    ControlFilter(u8),
    /// 切换指定目录控件的收藏状态（`0..WidgetCatalogId::COUNT`）。
    FavoriteToggle(u8),
    /// 切换首页快捷访问标签（`0` = Recent、`1` = Favorites）。
    HomeQuickTab(u8),
    /// 页面内容区（面包屑/卡片）导航到指定页面，与侧边栏 `NavPage` 隔离 `NodeId`。
    ContentNavPage(u8),
    /// 页面内容区（面包屑/快捷胶囊）导航到控件分类索引页，与侧边栏 `NavCategory` 隔离 `NodeId`。
    ContentNavCategory(u8),
    /// 页面内容区（首页快捷区/分类卡片）导航到指定目录控件，与侧边栏 `NavComponent` 隔离 `NodeId`。
    ContentNavComponent(u8),
    /// 切换侧边栏组件树视图模式（`0` = 按功能分类，`1` = 按组件来历）。
    NavTreeModeToggle(u8),
    /// 导航到指定具体出处项目索引页（`0..ControlOrigin::COUNT`）。
    NavOrigin(u8),
    /// 切换列表页具体出处项目筛选（`0` = All Origins，`1..=ControlOrigin::COUNT`）。
    ControlOriginFilter(u8),
    /// 切换“仅看已实现 / 含规划中”筛选状态（`0` = 仅看已实现，`1` = 含规划中）。
    RoadmapFilterToggle(u8),
    /// 侧边栏导航到指定未实现规划控件详情页（`0..ControlRoadmap::COUNT`）。
    NavRoadmap(u8),
    /// 内容区卡片导航到指定未实现规划控件详情页（`0..ControlRoadmap::COUNT`）。
    ContentNavRoadmap(u8),
    /// 侧边栏独立视图切换器中的轻量 Planned 显隐开关（`0` = 仅看已实现，`1` = 含规划中）。
    ControlPlannedToggle(u8),
    /// 主壳层全局真实自更新提示横幅根标识。
    ShellUpdateBanner,
    /// 主壳层侧边栏/顶栏真实自更新状态徽标。
    ShellUpdateBadge,
    /// 左侧主导航中默认折叠的专题分组（`0` = 设计指南，`1` = 专题实验室）。
    NavLabGroup(u8),
}

const TAG_NAV_TOGGLE: u64 = 1;
const TAG_THEME: u64 = 2;
const TAG_ZOOM: u64 = 3;
const TAG_SNAP: u64 = 4;
const TAG_HUD: u64 = 5;
const TAG_SEARCH: u64 = 6;
const TAG_SEARCH_RESULT: u64 = 7;
const TAG_NAV_PAGE: u64 = 8;
const TAG_CODE: u64 = 9;
const TAG_KNOB: u64 = 10;
const TAG_KNOB_OPTION: u64 = 11;
const TAG_DEMO: u64 = 12;
const TAG_FOOTER: u64 = 13;
const TAG_WINDOW_MINIMIZE: u64 = 14;
const TAG_WINDOW_MAXIMIZE: u64 = 15;
const TAG_WINDOW_CLOSE: u64 = 16;
const TAG_CONTENT_SCROLLBAR: u64 = 17;
const TAG_FPS_PRESET: u64 = 18;
const TAG_FPS_INPUT: u64 = 19;
const TAG_NAV_COMPONENT: u64 = 21;
const TAG_SEARCH_COMPONENT: u64 = 22;
const TAG_ZOOM_MENU: u64 = 23;
const TAG_LANG_MENU: u64 = 24;
const TAG_LANG: u64 = 25;
const TAG_EDITOR_MENU_ITEM: u64 = 26;
const TAG_NAV_CATEGORY: u64 = 27;
const TAG_CONTROL_FILTER: u64 = 28;
const TAG_FAVORITE_TOGGLE: u64 = 29;
const TAG_HOME_QUICK_TAB: u64 = 30;
const TAG_CONTENT_NAV_PAGE: u64 = 31;
const TAG_CONTENT_NAV_CATEGORY: u64 = 32;
const TAG_CONTENT_NAV_COMPONENT: u64 = 33;
const TAG_NAV_TREE_MODE: u64 = 34;
const TAG_NAV_ORIGIN: u64 = 35;
const TAG_CONTROL_ORIGIN_FILTER: u64 = 36;
const TAG_ROADMAP_FILTER: u64 = 37;
const TAG_NAV_ROADMAP: u64 = 38;
const TAG_CONTENT_NAV_ROADMAP: u64 = 39;
const TAG_PARITY_LIST_SCROLLBAR: u64 = 40;
const TAG_CONTROL_PLANNED_TOGGLE: u64 = 41;
const TAG_HUD_OVERLAY: u64 = 42;
const TAG_DEVTOOLS: u64 = 43;
const TAG_SHELL_UPDATE_BANNER: u64 = 44;
const TAG_SHELL_UPDATE_BADGE: u64 = 45;
const TAG_NAV_LAB_GROUP: u64 = 46;

/// 展厅的语义根节点。
pub const ROOT: u64 = 1;

/// 判断某标识是否属于示例的实时舞台。
///
/// 演示属于定制绘制：与标准控件不同，它可能在悬停时显露新控件
/// （如表格行高亮、对话框阴影），因此允许改变场景的形状。
///
#[must_use]
pub const fn is_demo(node: u64) -> bool {
    node >> 56 == TAG_DEMO
}

const fn tag(value: u64) -> u64 {
    value << 56
}

/// 将目标编码进共享标识命名空间。
#[must_use]
pub const fn id(target: Target) -> u64 {
    match target {
        Target::NavToggle => tag(TAG_NAV_TOGGLE),
        Target::Theme(bit) => tag(TAG_THEME) | bit as u64,
        Target::ZoomMenu => tag(TAG_ZOOM_MENU),
        Target::Zoom(step) => tag(TAG_ZOOM) | step as u64,
        Target::LangMenu => tag(TAG_LANG_MENU),
        Target::Lang(index) => tag(TAG_LANG) | index as u64,
        Target::Snap => tag(TAG_SNAP),
        Target::Hud => tag(TAG_HUD),
        Target::DevTools => tag(TAG_DEVTOOLS),
        Target::HudOverlay => tag(TAG_HUD_OVERLAY),
        Target::Search => tag(TAG_SEARCH),
        Target::SearchResult(page) => tag(TAG_SEARCH_RESULT) | page as u64,
        Target::SearchComponent(comp) => tag(TAG_SEARCH_COMPONENT) | comp as u64,
        Target::NavPage(page) => tag(TAG_NAV_PAGE) | page as u64,
        Target::NavComponent(comp) => tag(TAG_NAV_COMPONENT) | comp as u64,
        Target::Code(page, card) => tag(TAG_CODE) | ((page as u64) << 8) | card as u64,
        Target::Knob(page, card, knob) => {
            tag(TAG_KNOB) | ((page as u64) << 16) | ((card as u64) << 8) | knob as u64
        }
        Target::KnobOption(page, card, knob, option) => {
            tag(TAG_KNOB_OPTION)
                | ((page as u64) << 24)
                | ((card as u64) << 16)
                | ((knob as u64) << 8)
                | option as u64
        }
        Target::Demo(page, card, part) => {
            tag(TAG_DEMO) | ((page as u64) << 24) | ((card as u64) << 16) | part as u64
        }
        Target::Footer(index) => tag(TAG_FOOTER) | index as u64,
        Target::WindowMinimize => tag(TAG_WINDOW_MINIMIZE),
        Target::WindowMaximize => tag(TAG_WINDOW_MAXIMIZE),
        Target::WindowClose => tag(TAG_WINDOW_CLOSE),
        Target::ContentScrollbar => tag(TAG_CONTENT_SCROLLBAR),
        Target::ParityListScrollbar => tag(TAG_PARITY_LIST_SCROLLBAR),
        Target::FpsPreset(index) => tag(TAG_FPS_PRESET) | index as u64,
        Target::FpsInput => tag(TAG_FPS_INPUT),
        Target::EditorMenuItem(index) => tag(TAG_EDITOR_MENU_ITEM) | index as u64,
        Target::NavCategory(cat) => tag(TAG_NAV_CATEGORY) | cat as u64,
        Target::ControlFilter(filter) => tag(TAG_CONTROL_FILTER) | filter as u64,
        Target::FavoriteToggle(comp) => tag(TAG_FAVORITE_TOGGLE) | comp as u64,
        Target::HomeQuickTab(tab) => tag(TAG_HOME_QUICK_TAB) | tab as u64,
        Target::ContentNavPage(page) => tag(TAG_CONTENT_NAV_PAGE) | page as u64,
        Target::ContentNavCategory(cat) => tag(TAG_CONTENT_NAV_CATEGORY) | cat as u64,
        Target::ContentNavComponent(comp) => tag(TAG_CONTENT_NAV_COMPONENT) | comp as u64,
        Target::NavTreeModeToggle(mode) => tag(TAG_NAV_TREE_MODE) | mode as u64,
        Target::NavOrigin(origin) => tag(TAG_NAV_ORIGIN) | origin as u64,
        Target::ControlOriginFilter(filter) => tag(TAG_CONTROL_ORIGIN_FILTER) | filter as u64,
        Target::RoadmapFilterToggle(mode) => tag(TAG_ROADMAP_FILTER) | mode as u64,
        Target::NavRoadmap(idx) => tag(TAG_NAV_ROADMAP) | idx as u64,
        Target::ContentNavRoadmap(idx) => tag(TAG_CONTENT_NAV_ROADMAP) | idx as u64,
        Target::ControlPlannedToggle(mode) => tag(TAG_CONTROL_PLANNED_TOGGLE) | mode as u64,
        Target::ShellUpdateBanner => tag(TAG_SHELL_UPDATE_BANNER),
        Target::ShellUpdateBadge => tag(TAG_SHELL_UPDATE_BADGE),
        Target::NavLabGroup(group) => tag(TAG_NAV_LAB_GROUP) | group as u64,
    }
}

/// 解码由 [`id`] 生成的标识。
///
/// 严格校验各变体未使用的低位全部归零，防止宿主或子页面（如设置页侧边栏容器）
/// 通过 64 位哈希 `mix_key` 生成的节点键恰好高位碰撞 `TAG_WINDOW_MINIMIZE`（`0x0E`）
/// 等标签而被误解码为窗口控制命令。
#[must_use]
pub const fn decode(value: u64) -> Option<Target> {
    let tag = value >> 56;
    let low = value & 0x00ff_ffff_ffff_ffff;
    Some(match tag {
        TAG_NAV_TOGGLE if low == 0 => Target::NavToggle,
        TAG_THEME if low <= 0xff => Target::Theme(low as u8),
        TAG_ZOOM_MENU if low == 0 => Target::ZoomMenu,
        TAG_ZOOM if low <= 0xff => Target::Zoom(low as u8),
        TAG_LANG_MENU if low == 0 => Target::LangMenu,
        TAG_LANG if low <= 0xff => Target::Lang(low as u8),
        TAG_SNAP if low == 0 => Target::Snap,
        TAG_HUD if low == 0 => Target::Hud,
        TAG_DEVTOOLS if low == 0 => Target::DevTools,
        TAG_HUD_OVERLAY if low == 0 => Target::HudOverlay,
        TAG_SEARCH if low == 0 => Target::Search,
        TAG_SEARCH_RESULT if low <= 0xff => Target::SearchResult(low as u8),
        TAG_SEARCH_COMPONENT if low <= 0xff => Target::SearchComponent(low as u8),
        TAG_NAV_PAGE if low <= 0xff => Target::NavPage(low as u8),
        TAG_NAV_COMPONENT if low <= 0xff => Target::NavComponent(low as u8),
        TAG_CODE if low <= 0xffff => Target::Code(((low >> 8) & 0xff) as u8, (low & 0xff) as u8),
        TAG_KNOB if low <= 0x00ff_ffff => Target::Knob(
            ((low >> 16) & 0xff) as u8,
            ((low >> 8) & 0xff) as u8,
            (low & 0xff) as u8,
        ),
        TAG_KNOB_OPTION if low <= 0xffff_ffff => Target::KnobOption(
            ((low >> 24) & 0xff) as u8,
            ((low >> 16) & 0xff) as u8,
            ((low >> 8) & 0xff) as u8,
            (low & 0xff) as u8,
        ),
        TAG_DEMO if low <= 0xffff_ffff => Target::Demo(
            ((low >> 24) & 0xff) as u8,
            ((low >> 16) & 0xff) as u8,
            (low & 0xffff) as u16,
        ),
        TAG_FOOTER if low <= 0xff => Target::Footer(low as u8),
        TAG_WINDOW_MINIMIZE if low == 0 => Target::WindowMinimize,
        TAG_WINDOW_MAXIMIZE if low == 0 => Target::WindowMaximize,
        TAG_WINDOW_CLOSE if low == 0 => Target::WindowClose,
        TAG_CONTENT_SCROLLBAR if low == 0 => Target::ContentScrollbar,
        TAG_PARITY_LIST_SCROLLBAR if low == 0 => Target::ParityListScrollbar,
        TAG_FPS_PRESET if low <= 0xff => Target::FpsPreset(low as u8),
        TAG_FPS_INPUT if low == 0 => Target::FpsInput,
        TAG_EDITOR_MENU_ITEM if low <= 0xff => Target::EditorMenuItem(low as u8),
        TAG_NAV_CATEGORY if low <= 0xff => Target::NavCategory(low as u8),
        TAG_CONTROL_FILTER if low <= 0xff => Target::ControlFilter(low as u8),
        TAG_FAVORITE_TOGGLE if low <= 0xff => Target::FavoriteToggle(low as u8),
        TAG_HOME_QUICK_TAB if low <= 0xff => Target::HomeQuickTab(low as u8),
        TAG_CONTENT_NAV_PAGE if low <= 0xff => Target::ContentNavPage(low as u8),
        TAG_CONTENT_NAV_CATEGORY if low <= 0xff => Target::ContentNavCategory(low as u8),
        TAG_CONTENT_NAV_COMPONENT if low <= 0xff => Target::ContentNavComponent(low as u8),
        TAG_NAV_TREE_MODE if low <= 0xff => Target::NavTreeModeToggle(low as u8),
        TAG_NAV_ORIGIN if low <= 0xff => Target::NavOrigin(low as u8),
        TAG_CONTROL_ORIGIN_FILTER if low <= 0xff => Target::ControlOriginFilter(low as u8),
        TAG_ROADMAP_FILTER if low <= 0xff => Target::RoadmapFilterToggle(low as u8),
        TAG_NAV_ROADMAP if low <= 0xff => Target::NavRoadmap(low as u8),
        TAG_CONTENT_NAV_ROADMAP if low <= 0xff => Target::ContentNavRoadmap(low as u8),
        TAG_CONTROL_PLANNED_TOGGLE if low <= 0xff => Target::ControlPlannedToggle(low as u8),
        TAG_SHELL_UPDATE_BANNER if low == 0 => Target::ShellUpdateBanner,
        TAG_SHELL_UPDATE_BADGE if low == 0 => Target::ShellUpdateBadge,
        TAG_NAV_LAB_GROUP if low <= 0xff => Target::NavLabGroup(low as u8),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_target_round_trips_through_its_identity() {
        let targets = [
            Target::NavToggle,
            Target::Theme(1),
            Target::ZoomMenu,
            Target::Zoom(3),
            Target::LangMenu,
            Target::Lang(1),
            Target::Snap,
            Target::Hud,
            Target::DevTools,
            Target::HudOverlay,
            Target::Search,
            Target::SearchResult(7),
            Target::SearchComponent(15),
            Target::NavPage(12),
            Target::NavComponent(42),
            Target::Code(3, 2),
            Target::Knob(4, 1, 2),
            Target::KnobOption(4, 1, 2, 3),
            Target::Demo(5, 2, 500),
            Target::Footer(1),
            Target::WindowMinimize,
            Target::WindowMaximize,
            Target::WindowClose,
            Target::ContentScrollbar,
            Target::ParityListScrollbar,
            Target::FpsPreset(4),
            Target::FpsInput,
            Target::EditorMenuItem(2),
            Target::NavCategory(3),
            Target::ControlFilter(1),
            Target::FavoriteToggle(7),
            Target::HomeQuickTab(1),
            Target::ContentNavPage(12),
            Target::ContentNavCategory(3),
            Target::ContentNavComponent(42),
            Target::NavTreeModeToggle(1),
            Target::RoadmapFilterToggle(1),
            Target::ControlPlannedToggle(1),
            Target::ShellUpdateBanner,
            Target::ShellUpdateBadge,
            Target::NavLabGroup(1),
        ];
        for target in targets {
            assert_eq!(decode(id(target)), Some(target), "{target:?}");
            assert_ne!(id(target), ROOT);
        }
    }

    #[test]
    fn ids_are_unique_across_fields() {
        assert_ne!(id(Target::Code(1, 2)), id(Target::Code(2, 1)));
        assert_ne!(id(Target::NavPage(2)), id(Target::NavPage(3)));
        assert_ne!(id(Target::NavPage(2)), id(Target::NavComponent(2)));
        assert_ne!(id(Target::NavPage(2)), id(Target::ContentNavPage(2)));
        assert_ne!(
            id(Target::NavCategory(3)),
            id(Target::ContentNavCategory(3))
        );
        assert_ne!(
            id(Target::NavComponent(42)),
            id(Target::ContentNavComponent(42))
        );
        assert_ne!(
            id(Target::Knob(1, 2, 3)),
            id(Target::KnobOption(1, 2, 3, 0))
        );
        assert_ne!(
            id(Target::RoadmapFilterToggle(1)),
            id(Target::ControlPlannedToggle(1))
        );
    }

    #[test]
    fn decode_rejects_hashed_container_keys_with_colliding_top_byte() {
        // 设置页侧边栏容器 `mix_key(0x5348_5345_5454_0001, 0x51de_ba20)` 哈希高位恰好为 `0x0E`，
        // 与 `TAG_WINDOW_MINIMIZE`（14）一致，但低 56 位非零，严禁误解码为窗口最小化命令。
        let settings_sidebar_key = unbound_app::mix_key(0x5348_5345_5454_0001, 0x51de_ba20);
        assert_eq!(settings_sidebar_key >> 56, TAG_WINDOW_MINIMIZE);
        assert_eq!(decode(settings_sidebar_key), None);
        assert_eq!(decode((TAG_WINDOW_MAXIMIZE << 56) | 1), None);
        assert_eq!(decode((TAG_WINDOW_CLOSE << 56) | 0x42), None);
        assert_eq!(decode((TAG_NAV_PAGE << 56) | 0x0100), None);
    }
}
