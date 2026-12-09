//! lang-allow: built-in DevTools i18n strings
//! DevTools 面板内置双语（`en-US` / `zh-CN`）本地化文案表。
//!
//! 由于 `unbound-widgets` 不反向依赖 `unbound-app`，本模块以零分配静态常量表提供
//! 工具栏、搜索框、页签、属性分组、覆写开关、性能渲染叠层、事件过滤、复制反馈及
//! 右键菜单的完整双语文案，由运行时将 `AppContext::locale()` 同步至 `DevToolsState::locale`
//! 实现热切换。

/// DevTools 面板界面语言。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsLocale {
    /// 英文（美国，默认）。
    #[default]
    EnUs,
    /// 简体中文（中国大陆）。
    ZhCn,
}

impl DevToolsLocale {
    /// 从 BCP-47 语言标签（如 `"zh-CN"`、`"zh_CN"`、`"zh-Hans"`、`"en-US"`）解析面板语言。
    #[must_use]
    pub fn from_locale_tag(tag: &str) -> Self {
        let lower = tag.trim().to_ascii_lowercase();
        if lower == "zh" || lower.starts_with("zh-") || lower.starts_with("zh_") {
            Self::ZhCn
        } else {
            Self::EnUs
        }
    }

    /// 返回对应的标准 BCP-47 语言标签。
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::ZhCn => "zh-CN",
        }
    }
}

/// DevTools 面板全量静态本地化文案表。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DevToolsStrings {
    /// 工具栏：元素拾取按钮。
    pub pick: &'static str,
    /// 工具栏：右侧停靠标签。
    pub dock_right: &'static str,
    /// 工具栏：底部停靠标签。
    pub dock_bottom: &'static str,
    /// 工具栏：左侧停靠标签。
    pub dock_left: &'static str,
    /// 工具栏：独立窗口标签。
    pub dock_undocked: &'static str,
    /// 停靠菜单：独立窗口模式选项。
    pub dock_menu_undock: &'static str,
    /// 停靠菜单：停靠至左侧选项。
    pub dock_menu_left: &'static str,
    /// 停靠菜单：停靠至底部选项。
    pub dock_menu_bottom: &'static str,
    /// 停靠菜单：停靠至右侧选项。
    pub dock_menu_right: &'static str,
    /// 多窗口目标选择器默认标题。
    pub target_window: &'static str,
    /// 多窗口目标列表：当前活跃窗口标记。
    pub target_active_tag: &'static str,
    /// 多窗口目标列表：幽灵窗口标记。
    pub target_ghost_tag: &'static str,
    /// 工具栏：盒模型高亮开关。
    pub box_model: &'static str,
    /// 工具栏：几何体检开关。
    pub health: &'static str,
    /// 工具栏：关闭面板按钮。
    pub close: &'static str,
    /// 搜索框占位文本。
    pub search_placeholder: &'static str,
    /// 页签：样式与布局。
    pub tab_styles: &'static str,
    /// 页签：无障碍。
    pub tab_a11y: &'static str,
    /// 页签：事件与体检。
    pub tab_events: &'static str,
    /// 页签：性能。
    pub tab_perf: &'static str,
    /// 未选中节点提示。
    pub select_node_hint: &'static str,
    /// 无源码位置占位。
    pub no_source_location: &'static str,
    /// 复制按钮。
    pub copy: &'static str,
    /// 已复制反馈。
    pub copied: &'static str,
    /// 诊断摘要复制按钮。
    pub summary: &'static str,
    /// Styles 页签：样式过滤输入框占位文案。
    pub style_filter_placeholder: &'static str,
    /// Styles 页签：强制伪状态面板切换按钮。
    pub force_state_btn: &'static str,
    /// Styles 页签：强制伪状态面板标题。
    pub force_state_title: &'static str,
    /// Styles 页签：一键清除全部实时覆写按钮。
    pub clear_overrides: &'static str,
    /// Elements 树：节点实时隐藏覆写标记。
    pub hidden_badge: &'static str,
    /// Styles 页签：语义标识区块标题。
    pub identity_section: &'static str,
    /// Identity 字段：显示名称。
    pub display_name: &'static str,
    /// Identity 字段：语义 ID。
    pub semantic_id: &'static str,
    /// Identity 字段：i18n 键。
    pub i18n_key: &'static str,
    /// Identity 字段：树路径。
    pub tree_path: &'static str,
    /// A11y 页签：无节点提示。
    pub no_a11y_node: &'static str,
    /// A11y 页签：区块标题。
    pub a11y_section: &'static str,
    /// A11y 字段：角色。
    pub a11y_role: &'static str,
    /// A11y 字段：标签。
    pub a11y_label: &'static str,
    /// A11y 字段：当前值。
    pub a11y_value: &'static str,
    /// A11y 字段：描述。
    pub a11y_description: &'static str,
    /// A11y 字段：包围盒。
    pub a11y_bounds: &'static str,
    /// A11y 字段：状态列表。
    pub a11y_states: &'static str,
    /// A11y 字段：动作列表。
    pub a11y_actions: &'static str,
    /// A11y 字段：语义路径。
    pub a11y_semantic_path: &'static str,
    /// Events 页签：事件轨迹标题前缀。
    pub event_trace: &'static str,
    /// Events 页签：空事件提示。
    pub no_recent_events: &'static str,
    /// Events 页签：暂停录制按钮。
    pub events_pause: &'static str,
    /// Events 页签：恢复录制按钮。
    pub events_resume: &'static str,
    /// Events 页签：清空事件按钮。
    pub events_clear: &'static str,
    /// Events 过滤：全部。
    pub filter_all: &'static str,
    /// Events 过滤：指针。
    pub filter_pointer: &'static str,
    /// Events 过滤：键盘。
    pub filter_key: &'static str,
    /// Events 过滤：焦点。
    pub filter_focus: &'static str,
    /// Events 过滤：滚动。
    pub filter_scroll: &'static str,
    /// Events 过滤：动作。
    pub filter_action: &'static str,
    /// Events 展开详情：跳转选中目标节点按钮。
    pub inspect_target: &'static str,
    /// Events 展开详情：冒泡停止节点标签。
    pub stopped_at: &'static str,
    /// Events 页签：违规列表标题前缀。
    pub violations: &'static str,
    /// Events 页签：无违规提示。
    pub no_layout_violations: &'static str,
    /// Perf 页签：标题。
    pub perf_summary: &'static str,
    /// Perf 字段：帧率。
    pub perf_fps: &'static str,
    /// Perf 字段：帧耗时。
    pub perf_frame_time: &'static str,
    /// Perf 字段：P95 / 最大帧耗时。
    pub perf_p95_max: &'static str,
    /// Perf 字段：布局耗时。
    pub perf_layout_time: &'static str,
    /// Perf 字段：渲染耗时。
    pub perf_render_time: &'static str,
    /// Perf 字段：节点总数。
    pub perf_nodes: &'static str,
    /// Perf 字段：图元总数。
    pub perf_primitives: &'static str,
    /// Perf 字段：命中热区总数。
    pub perf_hit_regions: &'static str,
    /// Perf 字段：字形总数。
    pub perf_glyphs: &'static str,
    /// Perf 页签：实时帧耗时曲线标题。
    pub perf_frame_chart: &'static str,
    /// Perf 页签：渲染诊断叠层区块标题。
    pub rendering_overlays: &'static str,
    /// Rendering 叠层开关：布局边界线框。
    pub overlay_layout_bounds: &'static str,
    /// Rendering 叠层开关：命中热区线框。
    pub overlay_hit_regions: &'static str,
    /// Rendering 叠层开关：几何体检违规红框。
    pub overlay_health_violations: &'static str,
    /// 右键菜单：复制节点名称。
    pub menu_copy_label: &'static str,
    /// 右键菜单：复制节点键。
    pub menu_copy_key: &'static str,
    /// 右键菜单：复制语义 ID。
    pub menu_copy_semantic_id: &'static str,
    /// 右键菜单：复制树路径。
    pub menu_copy_tree_path: &'static str,
    /// 右键菜单：复制源码位置。
    pub menu_copy_source_loc: &'static str,
    /// 右键菜单：复制诊断摘要。
    pub menu_copy_summary: &'static str,
    /// 右键菜单：递归展开子树。
    pub menu_expand_recursively: &'static str,
    /// 右键菜单：折叠子节点。
    pub menu_collapse_children: &'static str,
    /// 右键菜单：滚动到视图中。
    pub menu_scroll_into_view: &'static str,
    /// 右键菜单：在画布中高亮定位。
    pub menu_reveal_in_canvas: &'static str,
    /// 右键菜单：隐藏元素。
    pub menu_hide_element: &'static str,
    /// 右键菜单：显示元素。
    pub menu_show_element: &'static str,
    /// 右键菜单：复制属性值。
    pub menu_copy_value: &'static str,
    /// 右键菜单：复制属性键值对。
    pub menu_copy_property: &'static str,
    /// 右键菜单：复制全部属性。
    pub menu_copy_all_properties: &'static str,
    /// 右键菜单：复制显示名称。
    pub menu_copy_display_name: &'static str,
    /// 右键菜单：选中父节点。
    pub menu_select_parent: &'static str,
    /// 右键菜单：切换盒模型高亮。
    pub menu_toggle_box_model: &'static str,
    /// 右键菜单：按标签过滤。
    pub menu_filter_by_tag: &'static str,
    /// 右键菜单：复制选中文本。
    pub menu_copy_selection: &'static str,
    /// 右键菜单：复制当前页签摘要。
    pub menu_copy_tab_summary: &'static str,
    /// 顶层面板：Elements。
    pub panel_elements: &'static str,
    /// 顶层面板：Performance。
    pub panel_performance: &'static str,
    /// 顶层面板：Console。
    pub panel_console: &'static str,
    /// Console 工具条：清空日志按钮。
    pub console_clear: &'static str,
    /// Console 工具条：跟随底部自动滚动开关。
    pub console_follow_tail: &'static str,
    /// Console 工具条：自动折行开关。
    pub console_wrap: &'static str,
    /// Console 工具条：显示时间戳开关。
    pub console_timestamps: &'static str,
    /// Console 工具条：复制全部过滤后日志按钮。
    pub console_copy_all: &'static str,
    /// Console 搜索过滤框占位文案。
    pub console_search_placeholder: &'static str,
    /// Console 列表为空提示。
    pub console_empty: &'static str,
    /// Console 捕获尚未安装提示。
    pub console_capture_inactive: &'static str,
    /// Console 级别过滤：错误。
    pub console_level_error: &'static str,
    /// Console 级别过滤：警告。
    pub console_level_warn: &'static str,
    /// Console 级别过滤：信息。
    pub console_level_info: &'static str,
    /// Console 级别过滤：调试。
    pub console_level_debug: &'static str,
    /// Console 级别过滤：追踪。
    pub console_level_trace: &'static str,
    /// Console 来源过滤：全部。
    pub console_source_all: &'static str,
    /// Console 来源过滤：stdout。
    pub console_source_stdout: &'static str,
    /// Console 来源过滤：stderr。
    pub console_source_stderr: &'static str,
    /// Console 来源过滤：log。
    pub console_source_log: &'static str,
    /// Console 来源过滤：tracing。
    pub console_source_tracing: &'static str,
    /// Console 悬浮提示：清空控制台。
    pub tooltip_console_clear: &'static str,
    /// Console 悬浮提示：自动滚动到底部。
    pub tooltip_console_follow: &'static str,
    /// Console 悬浮提示：切换自动折行。
    pub tooltip_console_wrap: &'static str,
    /// Console 悬浮提示：切换时间戳列。
    pub tooltip_console_timestamps: &'static str,
    /// Console 悬浮提示：复制全部过滤后日志。
    pub tooltip_console_copy_all: &'static str,
    /// Elements Perf 摘要底部跳转按钮。
    pub open_performance_panel: &'static str,
    /// Performance 子视图：Timeline。
    pub perf_subview_timeline: &'static str,
    /// Performance 子视图：Memory & VRAM。
    pub perf_subview_memory_vram: &'static str,
    /// Performance 子视图：Frame Capture。
    pub perf_subview_frame_capture: &'static str,
    /// Performance 工具条：开始录制按钮。
    pub perf_record: &'static str,
    /// Performance 工具条：停止录制按钮。
    pub perf_stop: &'static str,
    /// Performance 工具条：单帧捕获按钮。
    pub perf_capture_frame: &'static str,
    /// Performance 工具条：刷新显存拓扑按钮。
    pub perf_refresh_vram: &'static str,
    /// 遥测模式徽章：Off。
    pub perf_mode_off: &'static str,
    /// 遥测模式徽章：Live。
    pub perf_mode_live: &'static str,
    /// 遥测模式徽章：Recording。
    pub perf_mode_recording: &'static str,
    /// Timeline 指标：1% Low FPS。
    pub perf_fps_1_low: &'static str,
    /// Timeline 指标：平均工作耗时。
    pub perf_avg_work: &'static str,
    /// Timeline 指标：P95 工作耗时。
    pub perf_p95_work: &'static str,
    /// Timeline 指标：GPU 总耗时。
    pub perf_gpu_total: &'static str,
    /// Timeline 区块：CPU 5 阶段堆叠条。
    pub perf_cpu_stages: &'static str,
    /// Timeline 区块：GPU 5 阶段堆叠条。
    pub perf_gpu_stages: &'static str,
    /// Timeline 区块：最近一次录制摘要。
    pub perf_last_recording: &'static str,
    /// Timeline 提示：无 GPU 时间戳。
    pub perf_no_gpu_timing: &'static str,
    /// Memory & VRAM 区块：进程 RAM。
    pub perf_process_ram: &'static str,
    /// RAM 字段：Working Set。
    pub perf_working_set: &'static str,
    /// RAM 字段：Private。
    pub perf_private_bytes: &'static str,
    /// RAM 字段：Peak。
    pub perf_peak_bytes: &'static str,
    /// RAM 区块：框架可控子系统账本。
    pub perf_framework_ledger: &'static str,
    /// RAM 区块：宿主分配器。
    pub perf_allocator: &'static str,
    /// Memory & VRAM 区块：GPU VRAM 与分类账。
    pub perf_gpu_vram: &'static str,
    /// VRAM 字段：驱动预算。
    pub perf_driver_budget: &'static str,
    /// VRAM 提示：软光栅渲染器。
    pub perf_software_rasterizer: &'static str,
    /// Memory & VRAM 区块：TLSF 显存池块级拓扑。
    pub perf_tlsf_map: &'static str,
    /// TLSF 空态引导。
    pub perf_tlsf_empty: &'static str,
    /// TLSF 图例：已分配。
    pub perf_allocated: &'static str,
    /// TLSF 图例：隔离待回收。
    pub perf_quarantined: &'static str,
    /// TLSF 图例：空闲。
    pub perf_free: &'static str,
    /// TLSF 指标：最大连续空闲块。
    pub perf_largest_free: &'static str,
    /// TLSF 指标：碎片率。
    pub perf_fragmentation: &'static str,
    /// 通用不可用标签。
    pub perf_unavailable: &'static str,
    /// Frame Capture 空态引导。
    pub perf_capture_empty: &'static str,
    /// Frame Capture 区块：帧摘要。
    pub perf_capture_summary: &'static str,
    /// Frame Capture 指标：过度绘制。
    pub perf_overdraw: &'static str,
    /// Frame Capture 区块：Pass 列表。
    pub perf_passes: &'static str,
    /// Frame Capture 区块：图元明细列表。
    pub perf_primitives_list: &'static str,
    /// Frame Capture 区块：中间与池化显存资源。
    pub perf_resources: &'static str,
    /// Frame Capture 标记：已剔除。
    pub perf_culled: &'static str,
    /// Frame Capture 按钮：跳转至 Elements。
    pub perf_jump_element: &'static str,
    /// 工具提示：拾取页面元素。
    pub tooltip_pick: &'static str,
    /// 工具提示：切换盒模型叠层。
    pub tooltip_box_model: &'static str,
    /// 工具提示：切换几何体检。
    pub tooltip_health: &'static str,
    /// 工具提示：切换停靠位置。
    pub tooltip_dock: &'static str,
    /// 工具提示：选择目标窗口。
    pub tooltip_target_window: &'static str,
    /// 工具提示：关闭 DevTools。
    pub tooltip_close: &'static str,
    /// 工具提示：上一个搜索匹配。
    pub tooltip_search_prev: &'static str,
    /// 工具提示：下一个搜索匹配。
    pub tooltip_search_next: &'static str,
    /// 工具提示：清除搜索过滤。
    pub tooltip_search_clear: &'static str,
}

impl DevToolsStrings {
    /// 英文默认文案表。
    pub const EN_US: Self = Self {
        pick: "Pick",
        dock_right: "Right",
        dock_bottom: "Bottom",
        dock_left: "Left",
        dock_undocked: "Window",
        dock_menu_undock: "Undock into separate window",
        dock_menu_left: "Dock to left",
        dock_menu_bottom: "Dock to bottom",
        dock_menu_right: "Dock to right",
        target_window: "Target Window",
        target_active_tag: "active",
        target_ghost_tag: "ghost",
        box_model: "Box",
        health: "Health",
        close: "Close",
        search_placeholder: "Filter nodes...",
        tab_styles: "Styles",
        tab_a11y: "A11y",
        tab_events: "Events",
        tab_perf: "Perf",
        select_node_hint: "Select a node to inspect",
        no_source_location: "No source location",
        copy: "Copy",
        copied: "Copied",
        summary: "Summary",
        style_filter_placeholder: "Filter styles...",
        force_state_btn: ":hov",
        force_state_title: "Force element state",
        clear_overrides: "Reset",
        hidden_badge: "[hidden]",
        identity_section: "Identity",
        display_name: "Display Name",
        semantic_id: "Semantic ID",
        i18n_key: "i18n Key",
        tree_path: "Tree Path",
        no_a11y_node: "No accessibility node",
        a11y_section: "Accessibility Node",
        a11y_role: "Role",
        a11y_label: "Label",
        a11y_value: "Value",
        a11y_description: "Description",
        a11y_bounds: "Bounds",
        a11y_states: "States",
        a11y_actions: "Actions",
        a11y_semantic_path: "Semantic Path",
        event_trace: "Event Trace",
        no_recent_events: "No recent events",
        events_pause: "Pause",
        events_resume: "Resume",
        events_clear: "Clear",
        filter_all: "All",
        filter_pointer: "Pointer",
        filter_key: "Key",
        filter_focus: "Focus",
        filter_scroll: "Scroll",
        filter_action: "Action",
        inspect_target: "Inspect Target",
        stopped_at: "Stopped at",
        violations: "Violations",
        no_layout_violations: "No layout violations",
        perf_summary: "Frame Performance Summary",
        perf_fps: "FPS",
        perf_frame_time: "Frame Time",
        perf_p95_max: "P95 / Max",
        perf_layout_time: "Layout Time",
        perf_render_time: "Render Time",
        perf_nodes: "Nodes",
        perf_primitives: "Primitives",
        perf_hit_regions: "Hit Regions",
        perf_glyphs: "Glyphs",
        perf_frame_chart: "Frame Time History (120f)",
        rendering_overlays: "Rendering Overlays",
        overlay_layout_bounds: "Layout Bounds",
        overlay_hit_regions: "Hit Regions",
        overlay_health_violations: "Health Violations",
        menu_copy_label: "Copy Node Label",
        menu_copy_key: "Copy Node Key",
        menu_copy_semantic_id: "Copy Semantic ID",
        menu_copy_tree_path: "Copy Tree Path",
        menu_copy_source_loc: "Copy Source Location",
        menu_copy_summary: "Copy Diagnostic Summary",
        menu_expand_recursively: "Expand Recursively",
        menu_collapse_children: "Collapse Children",
        menu_scroll_into_view: "Scroll into View",
        menu_reveal_in_canvas: "Reveal in Canvas",
        menu_hide_element: "Hide element (H)",
        menu_show_element: "Show element (H)",
        menu_copy_value: "Copy Value",
        menu_copy_property: "Copy Property",
        menu_copy_all_properties: "Copy All Properties",
        menu_copy_display_name: "Copy Display Name",
        menu_select_parent: "Select Parent",
        menu_toggle_box_model: "Toggle Box Model",
        menu_filter_by_tag: "Filter by Tag",
        menu_copy_selection: "Copy Selection",
        menu_copy_tab_summary: "Copy Tab Summary",
        panel_elements: "Elements",
        panel_performance: "Performance",
        panel_console: "Console",
        console_clear: "Clear",
        console_follow_tail: "Follow",
        console_wrap: "Wrap",
        console_timestamps: "Time",
        console_copy_all: "Copy All",
        console_search_placeholder: "Filter logs...",
        console_empty: "No console output yet",
        console_capture_inactive: "Console capture not installed (call install_console_capture)",
        console_level_error: "Errors",
        console_level_warn: "Warnings",
        console_level_info: "Info",
        console_level_debug: "Debug",
        console_level_trace: "Trace",
        console_source_all: "All",
        console_source_stdout: "stdout",
        console_source_stderr: "stderr",
        console_source_log: "log",
        console_source_tracing: "tracing",
        tooltip_console_clear: "Clear console (Ctrl+L)",
        tooltip_console_follow: "Auto-scroll to latest output",
        tooltip_console_wrap: "Toggle line wrapping",
        tooltip_console_timestamps: "Show/hide timestamps",
        tooltip_console_copy_all: "Copy all filtered logs",
        open_performance_panel: "Open Performance Panel ->",
        perf_subview_timeline: "Timeline",
        perf_subview_memory_vram: "Memory & VRAM",
        perf_subview_frame_capture: "Frame Capture",
        perf_record: "Record",
        perf_stop: "Stop",
        perf_capture_frame: "Capture Frame",
        perf_refresh_vram: "Refresh VRAM",
        perf_mode_off: "Off",
        perf_mode_live: "Live",
        perf_mode_recording: "Recording",
        perf_fps_1_low: "1% Low",
        perf_avg_work: "Avg Work",
        perf_p95_work: "P95 Work",
        perf_gpu_total: "GPU Total",
        perf_cpu_stages: "CPU Pipeline Stages",
        perf_gpu_stages: "GPU Pipeline Stages",
        perf_last_recording: "Last Recording Summary",
        perf_no_gpu_timing: "GPU timestamps inactive or unsupported",
        perf_process_ram: "Process RAM",
        perf_working_set: "Working Set",
        perf_private_bytes: "Private",
        perf_peak_bytes: "Peak",
        perf_framework_ledger: "Framework Subsystems",
        perf_allocator: "Host Allocator",
        perf_gpu_vram: "GPU VRAM & Ledger",
        perf_driver_budget: "Driver Budget",
        perf_software_rasterizer: "Software rasterizer (driver VRAM budget unavailable)",
        perf_tlsf_map: "TLSF VRAM Pool Map",
        perf_tlsf_empty: "No TLSF topology yet - click Refresh VRAM",
        perf_allocated: "Allocated",
        perf_quarantined: "Quarantined",
        perf_free: "Free",
        perf_largest_free: "Largest Free",
        perf_fragmentation: "Fragmentation",
        perf_unavailable: "Unavailable",
        perf_capture_empty: "No frame captured yet - click Capture Frame",
        perf_capture_summary: "Frame Capture Summary",
        perf_overdraw: "Overdraw",
        perf_passes: "Render Passes",
        perf_primitives_list: "Captured Primitives",
        perf_resources: "Intermediate Resources",
        perf_culled: "Culled",
        perf_jump_element: "Inspect",
        tooltip_pick: "Pick element (Ctrl+Shift+C)",
        tooltip_box_model: "Toggle box model overlay",
        tooltip_health: "Toggle layout health audit",
        tooltip_dock: "Dock side",
        tooltip_target_window: "Select target window",
        tooltip_close: "Close (F12)",
        tooltip_search_prev: "Previous match (Shift+Enter)",
        tooltip_search_next: "Next match (Enter)",
        tooltip_search_clear: "Clear filter",
    };

    /// 简体中文文案表。
    pub const ZH_CN: Self = Self {
        pick: "拾取",
        dock_right: "右侧",
        dock_bottom: "底部",
        dock_left: "左侧",
        dock_undocked: "独立窗",
        dock_menu_undock: "独立窗口打开",
        dock_menu_left: "停靠到左侧",
        dock_menu_bottom: "停靠到底部",
        dock_menu_right: "停靠到右侧",
        target_window: "目标窗口",
        target_active_tag: "活跃",
        target_ghost_tag: "幽灵",
        box_model: "盒模型",
        health: "体检",
        close: "关闭",
        search_placeholder: "过滤节点...",
        tab_styles: "样式",
        tab_a11y: "无障碍",
        tab_events: "事件",
        tab_perf: "性能",
        select_node_hint: "请选择要检查的节点",
        no_source_location: "无源码位置",
        copy: "复制",
        copied: "已复制",
        summary: "摘要",
        style_filter_placeholder: "过滤样式属性...",
        force_state_btn: ":hov",
        force_state_title: "强制元素伪状态",
        clear_overrides: "清除覆写",
        hidden_badge: "[已隐藏]",
        identity_section: "语义标识",
        display_name: "显示名称",
        semantic_id: "语义 ID",
        i18n_key: "i18n 键",
        tree_path: "树路径",
        no_a11y_node: "无无障碍语义节点",
        a11y_section: "无障碍节点",
        a11y_role: "角色",
        a11y_label: "标签",
        a11y_value: "值",
        a11y_description: "描述",
        a11y_bounds: "包围盒",
        a11y_states: "状态",
        a11y_actions: "动作",
        a11y_semantic_path: "语义路径",
        event_trace: "事件轨迹",
        no_recent_events: "暂无近期事件",
        events_pause: "暂停",
        events_resume: "继续",
        events_clear: "清空",
        filter_all: "全部",
        filter_pointer: "指针",
        filter_key: "键盘",
        filter_focus: "焦点",
        filter_scroll: "滚动",
        filter_action: "动作",
        inspect_target: "定位目标节点",
        stopped_at: "拦截于",
        violations: "布局违规",
        no_layout_violations: "无布局违规",
        perf_summary: "帧性能摘要",
        perf_fps: "帧率",
        perf_frame_time: "帧耗时",
        perf_p95_max: "P95 / 峰值",
        perf_layout_time: "布局耗时",
        perf_render_time: "渲染耗时",
        perf_nodes: "节点数",
        perf_primitives: "图元数",
        perf_hit_regions: "热区数",
        perf_glyphs: "字形数",
        perf_frame_chart: "实时帧耗时历史 (120帧)",
        rendering_overlays: "渲染诊断叠层",
        overlay_layout_bounds: "布局边界线框",
        overlay_hit_regions: "命中热区线框",
        overlay_health_violations: "几何体检红框",
        menu_copy_label: "复制节点名称",
        menu_copy_key: "复制节点键",
        menu_copy_semantic_id: "复制语义 ID",
        menu_copy_tree_path: "复制树路径",
        menu_copy_source_loc: "复制源码位置",
        menu_copy_summary: "复制诊断摘要",
        menu_expand_recursively: "递归展开子树",
        menu_collapse_children: "折叠子节点",
        menu_scroll_into_view: "滚动到视图中",
        menu_reveal_in_canvas: "在画布中高亮",
        menu_hide_element: "隐藏元素 (H)",
        menu_show_element: "显示元素 (H)",
        menu_copy_value: "复制值",
        menu_copy_property: "复制属性",
        menu_copy_all_properties: "复制全部属性",
        menu_copy_display_name: "复制显示名称",
        menu_select_parent: "选中父节点",
        menu_toggle_box_model: "切换盒模型高亮",
        menu_filter_by_tag: "按标签过滤",
        menu_copy_selection: "复制选中文本",
        menu_copy_tab_summary: "复制当前页签摘要",
        panel_elements: "元素",
        panel_performance: "性能",
        panel_console: "控制台",
        console_clear: "清空",
        console_follow_tail: "跟随底部",
        console_wrap: "折行",
        console_timestamps: "时间戳",
        console_copy_all: "全部复制",
        console_search_placeholder: "过滤日志...",
        console_empty: "暂无控制台输出",
        console_capture_inactive: "未启用控制台捕获（请调用 install_console_capture）",
        console_level_error: "错误",
        console_level_warn: "警告",
        console_level_info: "信息",
        console_level_debug: "调试",
        console_level_trace: "追踪",
        console_source_all: "全部",
        console_source_stdout: "stdout",
        console_source_stderr: "stderr",
        console_source_log: "log",
        console_source_tracing: "tracing",
        tooltip_console_clear: "清空控制台 (Ctrl+L)",
        tooltip_console_follow: "自动滚动至最新输出",
        tooltip_console_wrap: "切换自动折行",
        tooltip_console_timestamps: "显示/隐藏时间戳",
        tooltip_console_copy_all: "复制全部过滤后日志",
        open_performance_panel: "打开性能剖析面板 ->",
        perf_subview_timeline: "时间线",
        perf_subview_memory_vram: "内存与显存",
        perf_subview_frame_capture: "单帧解剖",
        perf_record: "录制",
        perf_stop: "停止",
        perf_capture_frame: "捕获单帧",
        perf_refresh_vram: "刷新显存",
        perf_mode_off: "关闭",
        perf_mode_live: "实时",
        perf_mode_recording: "录制中",
        perf_fps_1_low: "1% Low",
        perf_avg_work: "平均耗时",
        perf_p95_work: "P95 耗时",
        perf_gpu_total: "GPU 总耗时",
        perf_cpu_stages: "CPU 流水线阶段",
        perf_gpu_stages: "GPU 流水线阶段",
        perf_last_recording: "最近一次录制摘要",
        perf_no_gpu_timing: "GPU 时间戳未激活或不受支持",
        perf_process_ram: "进程内存 (RAM)",
        perf_working_set: "工作集",
        perf_private_bytes: "私有内存",
        perf_peak_bytes: "峰值",
        perf_framework_ledger: "框架子系统账本",
        perf_allocator: "宿主分配器",
        perf_gpu_vram: "GPU 显存与分类账",
        perf_driver_budget: "驱动预算",
        perf_software_rasterizer: "软光栅渲染器（驱动显存预算不可用）",
        perf_tlsf_map: "TLSF 显存池块级拓扑",
        perf_tlsf_empty: "尚无 TLSF 拓扑 — 请点击刷新显存",
        perf_allocated: "已分配",
        perf_quarantined: "隔离待回收",
        perf_free: "空闲",
        perf_largest_free: "最大连续空闲",
        perf_fragmentation: "碎片率",
        perf_unavailable: "不可用",
        perf_capture_empty: "尚未捕获单帧 — 请点击捕获单帧",
        perf_capture_summary: "单帧捕获摘要",
        perf_overdraw: "过度绘制",
        perf_passes: "渲染 Pass 列表",
        perf_primitives_list: "捕获图元明细",
        perf_resources: "中间显存资源",
        perf_culled: "已剔除",
        perf_jump_element: "定位元素",
        tooltip_pick: "拾取元素 (Ctrl+Shift+C)",
        tooltip_box_model: "切换盒模型叠层",
        tooltip_health: "切换几何体检",
        tooltip_dock: "停靠位置",
        tooltip_target_window: "选择目标窗口",
        tooltip_close: "关闭 (F12)",
        tooltip_search_prev: "上一个匹配 (Shift+Enter)",
        tooltip_search_next: "下一个匹配 (Enter)",
        tooltip_search_clear: "清除过滤",
    };

    /// 根据面板语言返回对应的静态本地化文案表引用。
    #[must_use]
    pub const fn for_locale(locale: DevToolsLocale) -> &'static Self {
        match locale {
            DevToolsLocale::EnUs => &Self::EN_US,
            DevToolsLocale::ZhCn => &Self::ZH_CN,
        }
    }
}
