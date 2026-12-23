//! 窗口化的 Unbound UI 展厅（Gallery）。
//!
//! 库部分暴露应用外壳、页面目录与场景绘制器，以便在测试中无头驱动展厅；
//! 二进制部分负责打开窗口并显示。
//!

/// 原生与自绘后景的屏幕捕获并排对照。
pub mod backdrop_compare;
/// 首个交互式控件：扁平的纯函数按钮。
pub mod button;
/// 画布：图元、裁剪、命中区域与语义。
pub mod canvas;
/// 命令行动词：展厅、差分、离屏截图与后景对照。
pub mod cli;
/// 展厅自带的领域无关轻量 Vulkan `CustomViewportPass` 演示实现。
pub mod custom_viewport_pass;
/// 展厅私有双语演示文案选择辅助（不对外导出）。
pub(crate) mod demo_i18n;
/// 单行文本编辑器共用的测量辅助。
pub mod editor;
/// 帧计划：呈现尺寸与上传计划。
pub mod frame_plan;
/// 底层场景绘制器与调色板。
pub mod gallery;
/// 窗口与无头测试共用的键盘动作。
pub mod keys;
/// 外壳的布局树：`LayoutEngine` 求解的节点树。
pub mod layout_tree;
/// 展厅过滤网格（组件目录 Hub、图标目录）的统一 FLIP 布局过渡控制器。
pub mod list_transitions;
/// 页面目录与实时示例渲染器。
pub mod pages;
/// 像素一致性基准：按参考截图边界渲染单个试点控件。
pub mod parity;
/// 基准差分器容器标准插桩通用辅助。
pub mod parity_fixtures;
/// 像素一致性差分：ΔE2000 指标、热力图与 HTML 报告。
pub mod png_diff;
/// 适配到通用应用运行时的外壳。
pub mod runtime_app;
/// 自举（dogfooded）的应用外壳及其状态机。
pub mod shell;
/// PNG 读写（展厅截图与差分器共用）。
pub mod shot;
/// 独立多窗口旗舰演示体系（Multi-Window / Workbench / Docking / Window Chrome）。
pub mod standalone_demo;
/// 导航、旋钮（knob）与演示状态。
pub mod state;
/// Non-invasive demo integration for `unbound_ui::surfaces`.
pub mod surfaces_demo;
/// 稳定的控件标识。
pub mod target;
/// 按钮的无头测试装置（test harness）。
pub mod testing;
/// showcase 的品牌调色板，打包进引擎的颜色查找表（LUT）。
pub mod theme;
/// 托管系统托盘图标生成、声明式菜单树与命令常量。
pub mod tray;
/// 应用级真实自更新闭环集成（`unbound-updater` 桥接与主壳层横幅/徽标投影）。
pub mod updater;
/// 可复用的展厅控件（按钮、开关、滑块、胶囊标签）。
pub mod widgets;
