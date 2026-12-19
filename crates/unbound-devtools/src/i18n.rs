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
    /// A11y 页签：可交互/可聚焦节点缺失语义告警标题。
    pub a11y_missing_warning_title: &'static str,
    /// A11y 页签：可交互节点缺失语义提示。
    pub a11y_missing_interactive_hint: &'static str,
    /// A11y 页签：可聚焦节点缺失语义提示。
    pub a11y_missing_focusable_hint: &'static str,
    /// A11y 页签：可交互且可聚焦节点缺失语义提示。
    pub a11y_missing_both_hint: &'static str,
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
    /// Performance 面板字段：帧率。
    pub perf_fps: &'static str,
    /// Performance 面板：实时帧耗时曲线标题。
    pub perf_frame_chart: &'static str,
    /// Events & Health 页签：渲染诊断叠层区块标题。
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
    /// 通用树右键菜单：展开当前节点。
    pub menu_tree_expand_node: &'static str,
    /// 通用树右键菜单：折叠当前节点。
    pub menu_tree_collapse_node: &'static str,
    /// 通用树右键菜单：展开同级节点。
    pub menu_tree_expand_siblings: &'static str,
    /// 通用树右键菜单：折叠同级节点。
    pub menu_tree_collapse_siblings: &'static str,
    /// 通用树右键菜单：展开子树。
    pub menu_tree_expand_subtree: &'static str,
    /// 通用树右键菜单：折叠子树。
    pub menu_tree_collapse_subtree: &'static str,
    /// 通用树右键菜单：全部展开。
    pub menu_tree_expand_all: &'static str,
    /// 通用树右键菜单：全部折叠。
    pub menu_tree_collapse_all: &'static str,
    /// 通用树右键菜单：展开到指定深度（二级子菜单父项）。
    pub menu_tree_expand_to_depth: &'static str,
    /// 通用树右键菜单：深度级别前缀。
    pub menu_tree_depth_level_prefix: &'static str,
    /// 通用树右键菜单：最深层溢出后缀。
    pub menu_tree_depth_deepest_suffix: &'static str,
    /// Frame 事件树右键菜单：复制事件名称。
    pub menu_frame_copy_event_name: &'static str,
    /// Frame 事件树右键菜单：复制事件摘要。
    pub menu_frame_copy_event_summary: &'static str,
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
    /// Elements 右键菜单：定位当前节点到 Frame 面板。
    pub menu_locate_in_frame: &'static str,
    /// VRAM 右键菜单：复制资源名称。
    pub menu_vram_copy_name: &'static str,
    /// VRAM 右键菜单：复制属性摘要。
    pub menu_vram_copy_props: &'static str,
    /// VRAM 右键菜单：复制显存摘要 (Markdown)。
    pub menu_vram_copy_md: &'static str,
    /// VRAM 右键菜单：复制显存摘要 (JSON)。
    pub menu_vram_copy_json: &'static str,
    /// VRAM 右键菜单：展开 / 折叠。
    pub menu_vram_toggle_expand: &'static str,
    /// VRAM 右键菜单：按该分类筛选。
    pub menu_vram_filter_category: &'static str,
    /// VRAM 右键菜单：导出 PNG。
    pub menu_vram_export_png: &'static str,
    /// VRAM 右键菜单：适配画布。
    pub menu_vram_preview_fit: &'static str,
    /// VRAM 右键菜单：原始像素 1:1。
    pub menu_vram_preview_1_1: &'static str,
    /// VRAM 右键菜单：冻结 / 恢复快照。
    pub menu_vram_toggle_freeze: &'static str,
    /// VRAM 右键菜单：切换透明棋盘格。
    pub menu_vram_toggle_checkerboard: &'static str,
    /// VRAM 右键菜单：切换子项叠加框。
    pub menu_vram_toggle_overlay_bounds: &'static str,
    /// VRAM 右键菜单：刷新显存快照。
    pub menu_vram_refresh: &'static str,
    /// 右键菜单：选中父节点。
    pub menu_select_parent: &'static str,
    /// 右键菜单：切换盒模型高亮。
    pub menu_toggle_box_model: &'static str,
    /// 右键菜单：切换 3D 爆炸视图。
    pub menu_toggle_exploded_view: &'static str,
    /// 右键菜单：按标签过滤。
    pub menu_filter_by_tag: &'static str,
    /// 右键菜单：复制选中文本。
    pub menu_copy_selection: &'static str,
    /// Performance 右键菜单：开始录制。
    pub menu_perf_start_recording: &'static str,
    /// Performance 右键菜单：停止录制。
    pub menu_perf_stop_recording: &'static str,
    /// Performance 右键菜单：抓取当前帧。
    pub menu_perf_capture_frame: &'static str,
    /// Performance 右键菜单：刷新内存与显存拓扑。
    pub menu_perf_refresh_vram: &'static str,
    /// Performance 右键菜单：在 VRAM 面板中打开。
    pub menu_perf_open_vram: &'static str,
    /// Performance 右键菜单：跳转至对应 UI 元素。
    pub menu_perf_jump_to_element: &'static str,
    /// Console 右键菜单：复制选中日志行。
    pub menu_console_copy_selected: &'static str,
    /// Console 右键菜单：复制全部可见日志。
    pub menu_console_copy_all: &'static str,
    /// Console 右键菜单：清空日志。
    pub menu_console_clear: &'static str,
    /// Console 右键菜单：切换自动跟随底部。
    pub menu_console_toggle_follow: &'static str,
    /// Console 右键菜单：切换自动折行。
    pub menu_console_toggle_wrap: &'static str,
    /// Console 右键菜单：切换时间戳显示。
    pub menu_console_toggle_timestamps: &'static str,
    /// DevTools 外壳：快捷键速查浮层标题。
    pub shortcuts_overlay_title: &'static str,
    /// DevTools 外壳：快捷键速查浮层关闭提示。
    pub shortcuts_overlay_hint: &'static str,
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
    /// Performance 子视图：Timeline。
    pub perf_subview_timeline: &'static str,
    /// Performance 子视图：Memory & VRAM。
    pub perf_subview_memory_vram: &'static str,
    /// Performance 子视图：Frame Capture。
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
    /// 工具提示：切换 3D 爆炸视图。
    pub tooltip_exploded_view: &'static str,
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
    /// 工具提示：顶栏 `+` 面板勾选菜单按钮。
    pub tooltip_panel_add: &'static str,
    /// 工具提示：关闭单个顶层面板标签页。
    pub tooltip_panel_close: &'static str,
    /// 工具提示：上一个搜索匹配。
    pub tooltip_search_prev: &'static str,
    /// 工具提示：下一个搜索匹配。
    pub tooltip_search_next: &'static str,
    /// 工具提示：清除搜索过滤。
    pub tooltip_search_clear: &'static str,
    /// 顶层面板：VRAM 显存检查器。
    /// 顶层 `Frame` 帧调试面板标签。
    pub panel_frame: &'static str,
    pub panel_vram: &'static str,
    /// `Frame` 面板完整抓帧按钮。
    pub frame_capture_inspect: &'static str,
    /// `Frame` 面板仅计时抓帧按钮。
    pub frame_capture_timing: &'static str,
    /// `Frame` 面板历史下拉默认标题。
    pub frame_history_label: &'static str,
    /// `Frame` 面板像素拾取按钮。
    pub frame_pick_pixel: &'static str,
    /// `Frame` 面板视口尺寸漂移告警徽标。
    pub frame_warn_resized: &'static str,
    /// `Frame` 面板外部资源代次漂移告警徽标。
    pub frame_warn_stale: &'static str,
    /// `Frame` 面板时间戳槽位截断告警徽标。
    pub frame_warn_timestamps: &'static str,
    /// `Frame` 面板 RT 预算截断告警徽标。
    pub frame_warn_rt_budget: &'static str,
    /// `Frame` 面板事件搜索框占位符。
    pub frame_events_search_placeholder: &'static str,
    /// `Frame` 面板空态提示。
    pub frame_empty_hint: &'static str,
    /// `Frame` 面板无 GPU 计时占位符。
    pub frame_timing_unavailable: &'static str,
    /// `Frame` 面板事件步进上一条按钮提示。
    pub frame_step_prev: &'static str,
    /// `Frame` 面板事件步进下一条按钮提示。
    pub frame_step_next: &'static str,
    /// `Frame` 面板右栏 Tab：Pipeline。
    pub frame_tab_pipeline: &'static str,
    /// `Frame` 面板右栏 Tab：Resources。
    pub frame_tab_resources: &'static str,
    /// `Frame` 面板右栏 Tab：Pixel History。
    pub frame_tab_pixel: &'static str,
    /// `Frame` 面板窄屏底栏 Tab：Events。
    pub frame_tab_events: &'static str,
    /// `Frame` 面板跳转 Elements 按钮。
    pub frame_jump_elements: &'static str,
    /// `Frame` 面板跳转 VRAM 按钮。
    pub frame_jump_vram: &'static str,
    /// `Frame` 面板仅计时模式无 RT 提示。
    pub frame_timing_only_hint: &'static str,
    /// `Frame` 面板无像素历史提示。
    pub frame_pixel_empty_hint: &'static str,
    /// 共享纹理检视器：深度重映射开关。
    pub tex_depth_remap: &'static str,
    /// 共享纹理检视器：HDR 色调映射按钮。
    pub tex_hdr_tonemap: &'static str,
    /// 共享纹理检视器：卷帘对比开关。
    pub tex_compare_wipe: &'static str,
    /// 共享纹理检视器：双槽卷帘对比异分辨率角标前缀。
    pub tex_compare_res_mismatch_prefix: &'static str,
    /// 共享纹理检视器：双槽卷帘对比 A 槽短标签。
    pub tex_compare_slot_a: &'static str,
    /// 共享纹理检视器：双槽卷帘对比 B 槽短标签。
    pub tex_compare_slot_b: &'static str,
    /// 共享纹理检视器：诊断视图标签。
    pub tex_diag_normal: &'static str,
    pub tex_diag_overdraw: &'static str,
    pub tex_diag_wireframe: &'static str,
    pub tex_diag_clip_bounds: &'static str,
    pub tex_diag_opaque_core: &'static str,
    pub tex_diag_pass_isolation: &'static str,
    /// 共享纹理检视器：诊断作用面（冻结 vs 实时）。
    pub tex_diag_surface_frozen: &'static str,
    pub tex_diag_surface_live: &'static str,
    /// 共享纹理检视器：像素十字准星开关。
    pub tex_crosshair: &'static str,
    /// 共享纹理检视器：纹理不可用/断链提示。
    pub tex_unavailable_hint: &'static str,
    /// Performance VRAM 卡片：在显存检查器中查看按钮（完整文案）。
    pub perf_open_vram_inspector: &'static str,
    /// Performance VRAM 卡片：在显存检查器中查看按钮（窄宽紧凑文案）。
    pub perf_open_vram_short: &'static str,
    /// Elements 树空态：无 UI 节点。
    pub tree_empty_no_nodes: &'static str,
    /// Elements 树空态：无匹配节点。
    pub tree_empty_no_matches: &'static str,
    /// 面包屑底栏空态：未选中节点。
    pub breadcrumb_no_selection: &'static str,
    /// 通用不可用缩写。
    pub perf_na: &'static str,
    /// Timeline 预算线前缀。
    pub perf_budget_prefix: &'static str,
    /// 录制摘要：时长。
    pub perf_rec_duration: &'static str,
    /// 录制摘要：帧数。
    pub perf_rec_frames: &'static str,
    /// 录制摘要：活跃帧单位。
    pub perf_rec_active_word: &'static str,
    /// 录制摘要：总帧数单位。
    pub perf_rec_total_word: &'static str,
    /// 录制摘要：丢帧。
    pub perf_rec_dropped: &'static str,
    /// 录制摘要：尖峰词。
    pub perf_rec_spikes_word: &'static str,
    /// 录制摘要：FPS / 1% Low。
    pub perf_rec_fps_1_low: &'static str,
    /// 录制摘要：平均 / P95 / 峰值。
    pub perf_rec_avg_p95_max: &'static str,
    /// 录制摘要：平均 GPU。
    pub perf_rec_avg_gpu: &'static str,
    /// 录制摘要：峰值图元 / 绘制。
    pub perf_rec_peak_prims_draws: &'static str,
    /// 录制摘要：总上传量。
    pub perf_rec_total_upload: &'static str,
    /// 录制摘要空态引导。
    pub perf_rec_empty_hint: &'static str,
    /// RAM 账本：UiWorld。
    pub perf_ram_ui_world: &'static str,
    /// RAM 账本：布局缓存。
    pub perf_ram_layout_cache: &'static str,
    /// RAM 账本：字形缓存。
    pub perf_ram_glyph_cache: &'static str,
    /// RAM 账本：场景缓冲。
    pub perf_ram_scene_buffer: &'static str,
    /// RAM 账本：资源缓存。
    pub perf_ram_resource_cache: &'static str,
    /// RAM 账本：自定义分配器默认名。
    pub perf_ram_custom_alloc: &'static str,
    /// RAM 账本：峰值词。
    pub perf_ram_peak_word: &'static str,
    /// VRAM 账本：设备本地显存。
    pub perf_vram_device_local: &'static str,
    /// VRAM 账本：持久显存池。
    pub perf_vram_persistent_pool: &'static str,
    /// VRAM 账本：瞬态环形缓冲。
    pub perf_vram_transient_ring: &'static str,
    /// VRAM 账本：暂存缓冲。
    pub perf_vram_staging: &'static str,
    /// VRAM 账本：图集汇总。
    pub perf_vram_atlases: &'static str,
    /// VRAM 账本：表面汇总。
    pub perf_vram_surfaces: &'static str,
    /// VRAM 账本：已追踪总计。
    pub perf_vram_tracked_total: &'static str,
    /// TLSF：容量 / 已用。
    pub perf_tlsf_capacity_used: &'static str,
    /// TLSF：空闲词。
    pub perf_tlsf_free_word: &'static str,
    /// TLSF：块数词。
    pub perf_tlsf_blocks_word: &'static str,
    /// 单帧捕获：帧号 / 视口。
    pub perf_cap_frame_viewport: &'static str,
    /// 单帧捕获：图元可见/剔除。
    pub perf_cap_prims_vis_cull: &'static str,
    /// 单帧捕获：绘制调用/间接绘制。
    pub perf_cap_draws_indirect: &'static str,
    /// 单帧捕获：CPU / GPU 耗时。
    pub perf_cap_cpu_gpu_time: &'static str,
    /// 单帧捕获：均值词。
    pub perf_cap_avg_word: &'static str,
    /// 单帧捕获：峰值词。
    pub perf_cap_max_word: &'static str,
    /// 单帧捕获：图元单位。
    pub perf_cap_prims_unit: &'static str,
    /// 单帧捕获：绘制单位。
    pub perf_cap_draws_unit: &'static str,
    /// VRAM 12 类：GlyphAtlas。
    pub vram_cat_glyph_atlas: &'static str,
    /// VRAM 12 类：ImageAtlas。
    pub vram_cat_image_atlas: &'static str,
    /// VRAM 12 类：TileAtlas。
    pub vram_cat_tile_atlas: &'static str,
    /// VRAM 12 类：Bc7Atlas。
    pub vram_cat_bc7_atlas: &'static str,
    /// VRAM 12 类：ExternalTexture。
    pub vram_cat_external_texture: &'static str,
    /// VRAM 12 类：VideoSurface。
    pub vram_cat_video_surface: &'static str,
    /// VRAM 12 类：CustomViewport。
    pub vram_cat_custom_viewport: &'static str,
    /// VRAM 12 类：BackdropBlur。
    pub vram_cat_backdrop_blur: &'static str,
    /// VRAM 12 类：Swapchain。
    pub vram_cat_swapchain: &'static str,
    /// VRAM 12 类：PersistentPool。
    pub vram_cat_persistent_pool: &'static str,
    /// VRAM 12 类：TransientRing。
    pub vram_cat_transient_ring: &'static str,
    /// VRAM 12 类：Staging。
    pub vram_cat_staging: &'static str,
    /// VRAM 总览：已追踪总显存标签。
    pub vram_tracked_total: &'static str,
    /// VRAM 总览：驱动预算标签。
    pub vram_driver_label: &'static str,
    /// VRAM 总览：未分类差值标签。
    pub vram_uncategorized_label: &'static str,
    /// VRAM 总览：未分类差值说明 Tooltip。
    pub vram_uncategorized_tooltip: &'static str,
    /// VRAM 总览：软光栅徽章。
    pub vram_sw_rasterizer_badge: &'static str,
    /// VRAM 总览：资源项单位。
    pub vram_items_unit: &'static str,
    /// VRAM 总览：点击筛选提示。
    pub vram_click_to_filter: &'static str,
    /// VRAM 空态：尚未采集快照。
    pub vram_no_snapshot: &'static str,
    /// VRAM 工具栏：树形视图。
    pub vram_view_tree: &'static str,
    /// VRAM 工具栏：列表视图。
    pub vram_view_list: &'static str,
    /// VRAM 工具栏：搜索占位。
    pub vram_search_placeholder: &'static str,
    /// VRAM 工具栏：全部分类。
    pub vram_category_all: &'static str,
    /// VRAM 工具栏：排序前缀。
    pub vram_sort_prefix: &'static str,
    /// VRAM 排序：字节数。
    pub vram_sort_bytes: &'static str,
    /// VRAM 排序：名称。
    pub vram_sort_name: &'static str,
    /// VRAM 排序：格式。
    pub vram_sort_format: &'static str,
    /// VRAM 排序：分类。
    pub vram_sort_category: &'static str,
    /// VRAM 工具栏：实时刷新态。
    pub vram_live: &'static str,
    /// VRAM 工具栏：冻结态。
    pub vram_frozen: &'static str,
    /// VRAM 工具栏：复制 Markdown。
    pub vram_copy_md: &'static str,
    /// VRAM 工具栏：复制 JSON。
    pub vram_copy_json: &'static str,
    /// VRAM 工具栏：刷新按钮提示。
    pub vram_refresh_tooltip: &'static str,
    /// VRAM 工具栏：冻结开关提示。
    pub vram_freeze_tooltip: &'static str,
    /// VRAM 树空类说明。
    pub vram_no_allocated_resources: &'static str,
    /// VRAM 过滤空态说明。
    pub vram_no_matching_resources: &'static str,
    /// VRAM 软上限放开按钮。
    pub vram_show_all: &'static str,
    /// VRAM 子项范围提示模板前缀。
    pub vram_showing_word: &'static str,
    /// VRAM 子项匹配计数前缀。
    pub vram_matched_word: &'static str,
    /// VRAM 列表表头：名称。
    pub vram_col_name: &'static str,
    /// VRAM 列表表头：分类。
    pub vram_col_category: &'static str,
    /// VRAM 列表表头：格式/尺寸。
    pub vram_col_format: &'static str,
    /// VRAM 列表表头：字节。
    pub vram_col_bytes: &'static str,
    /// VRAM 列表表头：占比。
    pub vram_col_percent: &'static str,
    /// VRAM 列表表头：预览。
    pub vram_col_preview: &'static str,
    /// VRAM 预览控制条：适配画布。
    pub vram_preview_fit: &'static str,
    /// VRAM 预览控制条：1:1 像素。
    pub vram_preview_one_to_one: &'static str,
    /// VRAM 预览控制条：子项框线开关。
    pub vram_preview_bounds: &'static str,
    /// VRAM 预览控制条：导出 PNG。
    pub vram_preview_export_png: &'static str,
    /// VRAM 预览控制条：导出中状态。
    pub vram_preview_exporting: &'static str,
    /// VRAM 预览空态提示。
    pub vram_preview_select_hint: &'static str,
    /// VRAM 冻结态底层释放降级提示。
    pub vram_preview_frozen_fallback: &'static str,
    /// VRAM 3D 视口快捷按钮：预览 Resolve 目标。
    pub vram_preview_resolve_btn: &'static str,
    /// VRAM 预览棋盘格按钮提示。
    pub vram_preview_checkerboard_tooltip: &'static str,
    /// 不可采样原因：深度或 MSAA 无采样用途。
    pub vram_reason_depth_msaa: &'static str,
    /// 不可采样原因：交换链仅用于呈现。
    pub vram_reason_swapchain: &'static str,
    /// 不可采样原因：BackdropScratch 活跃颜色附件。
    pub vram_reason_backdrop_scratch: &'static str,
    /// 不可采样原因：BlurTargets 常驻 GENERAL 布局。
    pub vram_reason_blur_general: &'static str,
    /// 不可采样原因：视频 YUV 多平面源。
    pub vram_reason_video_yuv: &'static str,
    /// 不可采样原因：非纹理线性缓冲。
    pub vram_reason_non_texture: &'static str,
    /// 降级视图：理论估算徽章。
    pub vram_estimated_badge: &'static str,
    /// 降级视图：TransientRing 槽位前缀。
    pub vram_transient_slot: &'static str,
    /// 降级视图：TransientRing 历史高水位。
    pub vram_transient_high_water: &'static str,
    /// 降级视图：TransientRing 溢出计数。
    pub vram_transient_overflows: &'static str,
    /// 降级视图：Staging 核心渲染器。
    pub vram_staging_core: &'static str,
    /// 降级视图：Staging TileAtlas。
    pub vram_staging_tile: &'static str,
    /// 降级视图：Staging BC7。
    pub vram_staging_bc7: &'static str,
    /// 降级视图：Staging Video。
    pub vram_staging_video: &'static str,
    /// 降级视图：Staging AtlasSet。
    pub vram_staging_atlas: &'static str,
    /// 降级视图：Staging 延迟回收汇总。
    pub vram_staging_deferred: &'static str,
    /// 属性卡：一键复制摘要。
    pub vram_props_copy_summary: &'static str,
    /// 属性卡：显示名称。
    pub vram_props_display_name: &'static str,
    /// 属性卡：调试标签。
    pub vram_props_debug_label: &'static str,
    /// 属性卡：默认回退占位。
    pub vram_props_default_fallback: &'static str,
    /// 属性卡：资源 ID。
    pub vram_props_resource_id: &'static str,
    /// 属性卡：Bindless 槽位。
    pub vram_props_bindless_slot: &'static str,
    /// 属性卡：像素/缓冲格式。
    pub vram_props_format: &'static str,
    /// 属性卡：尺寸/容量。
    pub vram_props_dimensions: &'static str,
    /// 属性卡：显存字节。
    pub vram_props_bytes: &'static str,
    /// 属性卡：驱动分配单位。
    pub vram_props_driver_unit: &'static str,
    /// 属性卡：理论估算单位。
    pub vram_props_est_unit: &'static str,
    /// 属性卡：仅估算标注。
    pub vram_props_estimated_only: &'static str,
    /// 属性卡：用途与可预览状态。
    pub vram_props_usage_preview: &'static str,
    /// 属性卡：支持预览。
    pub vram_props_preview_yes: &'static str,
    /// 属性卡：不支持预览。
    pub vram_props_preview_no: &'static str,
    /// 属性卡：装箱占用率。
    pub vram_props_occupancy: &'static str,
    /// 预览区：子项框线绘制上限徽标。
    pub vram_preview_bounds_capped: &'static str,
    /// 属性卡：子项编号前缀。
    pub vram_props_sub_item_prefix: &'static str,
    /// 属性卡：顶部标题栏标题。
    pub vram_props_title: &'static str,
    /// Markdown 导出：文档主标题。
    pub vram_md_title: &'static str,
    /// Markdown 导出：字节单位词。
    pub vram_md_bytes_unit: &'static str,
    /// Markdown 导出：管线内部开销标签。
    pub vram_md_pipeline_internal: &'static str,
    /// Markdown 导出：驱动占用 / 预算标签。
    pub vram_md_driver_usage_budget: &'static str,
    /// Markdown 导出：未分类差值标签。
    pub vram_md_uncategorized_delta: &'static str,
    /// Markdown 导出：分类汇总章节标题。
    pub vram_md_section_categories: &'static str,
    /// Markdown 导出：占比列标题。
    pub vram_md_col_share: &'static str,
    /// Markdown 导出：资源明细章节标题。
    pub vram_md_section_resources: &'static str,
    /// Markdown 导出：尺寸列标题。
    pub vram_md_col_size: &'static str,
    /// Markdown 导出：可预览列标题。
    pub vram_md_col_previewable: &'static str,
    /// `Frame` 事件树空态提示（无录制事件）。
    pub frame_events_empty_hint: &'static str,
    /// `Frame` 事件树降级提示（不支持 GPU 时间戳）。
    pub frame_events_timing_unavailable_hint: &'static str,
    /// `Frame` 事件树搜索无匹配提示。
    pub frame_events_no_match_hint: &'static str,
    /// `Frame` 单步重放阶段：After（事件后）。
    pub frame_replay_after: &'static str,
    /// `Frame` 单步重放阶段：Before（事件前）。
    pub frame_replay_before: &'static str,
    /// `Frame` 历史抓帧固定徽标。
    pub frame_pin_badge: &'static str,
    /// `Frame` 资源页签：预览 RT 快照。
    pub frame_preview_rt: &'static str,
    /// `Frame` 资源页签：取消钉选 RT 并跟随事件重放。
    pub frame_unpin_rt: &'static str,
    /// `Frame` Pipeline 页签字段标签。
    pub frame_pipe_event: &'static str,
    pub frame_pipe_event_id: &'static str,
    pub frame_pipe_gpu_time: &'static str,
    pub frame_pipe_primitives: &'static str,
    pub frame_pipe_indirect: &'static str,
    pub frame_pipe_kind: &'static str,
    pub frame_pipe_shader: &'static str,
    pub frame_pipe_blend: &'static str,
    pub frame_pipe_depth: &'static str,
    pub frame_pipe_scissor_clip: &'static str,
    pub frame_pipe_draws_vis: &'static str,
    pub frame_pipe_indirect_details: &'static str,
    /// `Frame` Resources 页签字段标签。
    pub frame_res_rt_snapshots: &'static str,
    pub frame_res_external: &'static str,
    pub frame_res_stale_badge: &'static str,
    pub frame_res_gen: &'static str,
    pub frame_res_slot: &'static str,
    pub frame_res_following_event: &'static str,
    /// `Frame` Pixel 页签字段标签与拒绝原因。
    pub frame_pixel_coord: &'static str,
    pub frame_pixel_passed: &'static str,
    pub frame_pixel_rejected: &'static str,
    pub frame_pixel_prim: &'static str,
    pub frame_pixel_backdrop: &'static str,
    pub frame_pixel_viewport: &'static str,
    pub frame_reject_early_z: &'static str,
    pub frame_reject_clipped: &'static str,
    pub frame_reject_culled: &'static str,
    pub frame_reject_zero_alpha: &'static str,
    pub frame_reject_scissor: &'static str,
    /// `TextureInspector` 工具栏溢出菜单与参数条。
    pub tex_more_menu: &'static str,
    pub tex_export_png: &'static str,
    pub tex_export_failed: &'static str,
    pub tex_compare_b_prefix: &'static str,
    pub tex_compare_auto: &'static str,
    pub tex_compare_final_color: &'static str,
    pub tex_compare_prev_event: &'static str,
    pub tex_depth_min: &'static str,
    pub tex_depth_max: &'static str,
    pub tex_hdr_ev: &'static str,
    pub tex_hdr_gamma: &'static str,
    pub tex_reset: &'static str,
    /// 右键菜单框架项：复制文字。
    pub copy_text: &'static str,
    /// 右键菜单框架项：全选。
    pub select_all: &'static str,
    /// 右键菜单框架项：复制截图。
    pub copy_screenshot: &'static str,
    /// 右键菜单框架项：检查元素。
    pub inspect_element: &'static str,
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
        a11y_missing_warning_title: "Missing accessibility semantics",
        a11y_missing_interactive_hint: "Interactive node has no A11yNode. Use container_semantic() or declare_semantics().",
        a11y_missing_focusable_hint: "Focusable node has no A11yNode. Use container_semantic() or declare_semantics().",
        a11y_missing_both_hint: "Interactive & focusable node has no A11yNode. Use container_semantic() or declare_semantics().",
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
        perf_fps: "FPS",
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
        menu_tree_expand_node: "Expand",
        menu_tree_collapse_node: "Collapse",
        menu_tree_expand_siblings: "Expand Siblings",
        menu_tree_collapse_siblings: "Collapse Siblings",
        menu_tree_expand_subtree: "Expand Subtree",
        menu_tree_collapse_subtree: "Collapse Subtree",
        menu_tree_expand_all: "Expand All",
        menu_tree_collapse_all: "Collapse All",
        menu_tree_expand_to_depth: "Expand to Depth",
        menu_tree_depth_level_prefix: "Depth ",
        menu_tree_depth_deepest_suffix: " (Deepest)",
        menu_frame_copy_event_name: "Copy Event Name",
        menu_frame_copy_event_summary: "Copy Event Summary",
        menu_scroll_into_view: "Scroll into View",
        menu_reveal_in_canvas: "Reveal in Canvas",
        menu_hide_element: "Hide element (H)",
        menu_show_element: "Show element (H)",
        menu_copy_value: "Copy Value",
        menu_copy_property: "Copy Property",
        menu_copy_all_properties: "Copy All Properties",
        menu_copy_display_name: "Copy Display Name",
        menu_locate_in_frame: "Locate in Frame",
        menu_vram_copy_name: "Copy Resource Name",
        menu_vram_copy_props: "Copy Properties Summary",
        menu_vram_copy_md: "Copy Summary (Markdown)",
        menu_vram_copy_json: "Copy Summary (JSON)",
        menu_vram_toggle_expand: "Expand / Collapse",
        menu_vram_filter_category: "Filter by Category",
        menu_vram_export_png: "Export PNG",
        menu_vram_preview_fit: "Fit to Canvas (0)",
        menu_vram_preview_1_1: "Actual Size 1:1 (Alt+1)",
        menu_vram_toggle_freeze: "Freeze / Resume (Space)",
        menu_vram_toggle_checkerboard: "Toggle Checkerboard (B)",
        menu_vram_toggle_overlay_bounds: "Toggle Sub-item Bounds (O)",
        menu_vram_refresh: "Refresh Snapshot (Ctrl+R)",
        menu_select_parent: "Select Parent",
        menu_toggle_box_model: "Toggle Box Model",
        menu_toggle_exploded_view: "Toggle 3D Exploded View (Ctrl+Shift+E)",
        menu_filter_by_tag: "Filter by Tag",
        menu_copy_selection: "Copy Selection",
        menu_perf_start_recording: "Start Recording (Ctrl+E)",
        menu_perf_stop_recording: "Stop Recording (Ctrl+E)",
        menu_perf_capture_frame: "Capture Frame (Ctrl+Shift+F)",
        menu_perf_refresh_vram: "Refresh Memory & VRAM (Ctrl+R)",
        menu_perf_open_vram: "Open in VRAM Inspector",
        menu_perf_jump_to_element: "Jump to Element (Enter)",
        menu_console_copy_selected: "Copy Selected Lines (Ctrl+C)",
        menu_console_copy_all: "Copy All Visible",
        menu_console_clear: "Clear Console (Ctrl+L)",
        menu_console_toggle_follow: "Toggle Auto-Scroll",
        menu_console_toggle_wrap: "Toggle Word Wrap",
        menu_console_toggle_timestamps: "Toggle Timestamps",
        shortcuts_overlay_title: "DevTools Keyboard Shortcuts",
        shortcuts_overlay_hint: "Press Esc or ? to close",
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
        perf_subview_timeline: "Timeline",
        perf_subview_memory_vram: "Memory & VRAM",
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
        tooltip_exploded_view: "Toggle 3D exploded view (Ctrl+Shift+E)",
        tooltip_box_model: "Toggle box model overlay",
        tooltip_health: "Toggle layout health audit",
        tooltip_dock: "Dock side",
        tooltip_target_window: "Select target window",
        tooltip_close: "Close (F12)",
        tooltip_panel_add: "Show or hide panels",
        tooltip_panel_close: "Close panel",
        tooltip_search_prev: "Previous match (Shift+Enter)",
        tooltip_search_next: "Next match (Enter)",
        tooltip_search_clear: "Clear filter",
        panel_frame: "Frame",
        panel_vram: "VRAM",
        frame_capture_inspect: "Capture (Inspect)",
        frame_capture_timing: "Timing Only",
        frame_history_label: "History",
        frame_pick_pixel: "Pick Pixel",
        frame_warn_resized: "Viewport Resized",
        frame_warn_stale: "Stale Resources",
        frame_warn_timestamps: "Timestamps Truncated",
        frame_warn_rt_budget: "RT Budget Truncated",
        frame_events_search_placeholder: "Filter events...",
        frame_empty_hint: "No frame captured yet. Click Capture (Inspect) to begin.",
        frame_timing_unavailable: "N/A",
        frame_step_prev: "Previous Event",
        frame_step_next: "Next Event",
        frame_tab_pipeline: "Pipeline",
        frame_tab_resources: "Resources",
        frame_tab_pixel: "Pixel",
        frame_tab_events: "Events",
        frame_jump_elements: "Jump to Element",
        frame_jump_vram: "Open in VRAM",
        frame_timing_only_hint: "Timing-only capture has no frozen RT snapshots.",
        frame_pixel_empty_hint: "Pick a pixel on the canvas to inspect its draw history.",
        tex_depth_remap: "Depth",
        tex_hdr_tonemap: "HDR",
        tex_compare_wipe: "Compare",
        tex_compare_res_mismatch_prefix: "Res diff",
        tex_compare_slot_a: "A",
        tex_compare_slot_b: "B",
        tex_diag_normal: "Normal",
        tex_diag_overdraw: "Overdraw",
        tex_diag_wireframe: "Wireframe",
        tex_diag_clip_bounds: "Clip Bounds",
        tex_diag_opaque_core: "Opaque Core",
        tex_diag_pass_isolation: "Pass Iso",
        tex_diag_surface_frozen: "Target: Canvas",
        tex_diag_surface_live: "Target: Live",
        tex_crosshair: "Crosshair",
        tex_unavailable_hint: "No preview texture bound",
        perf_open_vram_inspector: "Open in VRAM Inspector",
        perf_open_vram_short: "Inspect VRAM",
        tree_empty_no_nodes: "No UI nodes",
        tree_empty_no_matches: "No matching nodes",
        breadcrumb_no_selection: "No node selected",
        perf_na: "N/A",
        perf_budget_prefix: "Budget",
        perf_rec_duration: "Duration",
        perf_rec_frames: "Frames",
        perf_rec_active_word: "active",
        perf_rec_total_word: "total",
        perf_rec_dropped: "Dropped",
        perf_rec_spikes_word: "spikes",
        perf_rec_fps_1_low: "FPS / 1% Low",
        perf_rec_avg_p95_max: "Avg / P95 / Max",
        perf_rec_avg_gpu: "Avg GPU",
        perf_rec_peak_prims_draws: "Peak Prims / Draws",
        perf_rec_total_upload: "Total Upload",
        perf_rec_empty_hint: "Click Record to capture a session summary",
        perf_ram_ui_world: "UiWorld",
        perf_ram_layout_cache: "Layout Cache",
        perf_ram_glyph_cache: "Glyph Cache",
        perf_ram_scene_buffer: "Scene Buffer",
        perf_ram_resource_cache: "Resource Cache",
        perf_ram_custom_alloc: "Custom",
        perf_ram_peak_word: "peak",
        perf_vram_device_local: "Device Local",
        perf_vram_persistent_pool: "Persistent Pool",
        perf_vram_transient_ring: "Transient Ring",
        perf_vram_staging: "Staging",
        perf_vram_atlases: "Atlases (Glyph/Img/Tile/BC7)",
        perf_vram_surfaces: "Surfaces (3D/Blur/Vid/Swap)",
        perf_vram_tracked_total: "Tracked Total",
        perf_tlsf_capacity_used: "Capacity / Used",
        perf_tlsf_free_word: "free",
        perf_tlsf_blocks_word: "blocks",
        perf_cap_frame_viewport: "Frame / Viewport",
        perf_cap_prims_vis_cull: "Primitives (Vis / Cull)",
        perf_cap_draws_indirect: "Draw Calls / Indirect",
        perf_cap_cpu_gpu_time: "CPU / GPU Time",
        perf_cap_avg_word: "avg",
        perf_cap_max_word: "max",
        perf_cap_prims_unit: "prims",
        perf_cap_draws_unit: "draws",
        vram_cat_glyph_atlas: "Glyph Atlas",
        vram_cat_image_atlas: "Image Atlas",
        vram_cat_tile_atlas: "Tile Atlas",
        vram_cat_bc7_atlas: "BC7 Atlas",
        vram_cat_external_texture: "External Texture",
        vram_cat_video_surface: "Video Surface",
        vram_cat_custom_viewport: "Custom Viewport",
        vram_cat_backdrop_blur: "Backdrop Blur",
        vram_cat_swapchain: "Swapchain",
        vram_cat_persistent_pool: "Persistent Pool",
        vram_cat_transient_ring: "Transient Ring",
        vram_cat_staging: "Staging",
        vram_tracked_total: "Tracked Total",
        vram_driver_label: "Driver",
        vram_uncategorized_label: "Uncategorized",
        vram_uncategorized_tooltip: "Includes driver internal allocations, pipeline scratch buffers, and DevTools window surface overhead",
        vram_sw_rasterizer_badge: "SW Rasterizer",
        vram_items_unit: "items",
        vram_click_to_filter: "Click to filter",
        vram_no_snapshot: "No VRAM inventory snapshot yet - click Refresh",
        vram_view_tree: "Tree",
        vram_view_list: "List",
        vram_search_placeholder: "Search name, label, ID, format...",
        vram_category_all: "All",
        vram_sort_prefix: "Sort",
        vram_sort_bytes: "Size",
        vram_sort_name: "Name",
        vram_sort_format: "Format",
        vram_sort_category: "Category",
        vram_live: "Live",
        vram_frozen: "Frozen",
        vram_copy_md: "Copy MD",
        vram_copy_json: "JSON",
        vram_refresh_tooltip: "Refresh VRAM inventory snapshot",
        vram_freeze_tooltip: "Toggle Live / Frozen snapshot mode",
        vram_no_allocated_resources: "No allocated resources",
        vram_no_matching_resources: "No matching resources",
        vram_show_all: "Show all",
        vram_showing_word: "Showing",
        vram_matched_word: "Matched",
        vram_col_name: "Name",
        vram_col_category: "Category",
        vram_col_format: "Format & Size",
        vram_col_bytes: "VRAM Size",
        vram_col_percent: "% Total",
        vram_col_preview: "Preview",
        vram_preview_fit: "Fit",
        vram_preview_one_to_one: "1:1",
        vram_preview_bounds: "Bounds",
        vram_preview_export_png: "Export PNG",
        vram_preview_exporting: "Exporting...",
        vram_preview_select_hint: "Select a VRAM resource or atlas item to inspect",
        vram_preview_frozen_fallback: "Underlying GPU texture was released or reallocated while frozen; preview unavailable",
        vram_preview_resolve_btn: "Preview Resolve Target",
        vram_preview_checkerboard_tooltip: "Toggle transparency checkerboard",
        vram_reason_depth_msaa: "Depth or MSAA attachment lacks SAMPLED usage flag",
        vram_reason_swapchain: "Swapchain backbuffer is present-only without guaranteed SAMPLED usage",
        vram_reason_backdrop_scratch: "BackdropScratch is an active color attachment this frame (sampling skipped to avoid read/write hazard)",
        vram_reason_blur_general: "BlurTargets reside in GENERAL layout and are not bound to read-only Bindless slots",
        vram_reason_video_yuv: "Video planar YUV source is multi-planar; preview the resolved RGBA target instead",
        vram_reason_non_texture: "Linear device or host-visible buffer is not a sampleable texture image",
        vram_estimated_badge: "Estimated",
        vram_transient_slot: "Slot",
        vram_transient_high_water: "High Water",
        vram_transient_overflows: "Overflows",
        vram_staging_core: "Core Staging",
        vram_staging_tile: "TileAtlas Staging",
        vram_staging_bc7: "BC7 Atlas Staging",
        vram_staging_video: "Video Staging",
        vram_staging_atlas: "Glyph/Image Atlas Staging",
        vram_staging_deferred: "Deferred Retirement",
        vram_props_copy_summary: "Copy Summary",
        vram_props_display_name: "Display Name",
        vram_props_debug_label: "Debug Label",
        vram_props_default_fallback: "- (default fallback)",
        vram_props_resource_id: "Resource ID",
        vram_props_bindless_slot: "Bindless Slot",
        vram_props_format: "Format",
        vram_props_dimensions: "Dimensions",
        vram_props_bytes: "Bytes",
        vram_props_driver_unit: "driver",
        vram_props_est_unit: "est.",
        vram_props_estimated_only: "estimated",
        vram_props_usage_preview: "Usage / Previewable",
        vram_props_preview_yes: "Yes",
        vram_props_preview_no: "No",
        vram_props_occupancy: "Packing Occupancy",
        vram_preview_bounds_capped: "512+ bounds",
        vram_props_sub_item_prefix: "SubItem #",
        vram_props_title: "Properties",
        vram_md_title: "VRAM Inventory Summary",
        vram_md_bytes_unit: "bytes",
        vram_md_pipeline_internal: "Pipeline Internal",
        vram_md_driver_usage_budget: "Driver Usage / Budget",
        vram_md_uncategorized_delta: "Uncategorized Delta",
        vram_md_section_categories: "Categories",
        vram_md_col_share: "Share",
        vram_md_section_resources: "Resources",
        vram_md_col_size: "Size",
        vram_md_col_previewable: "Previewable",
        frame_events_empty_hint: "No pass or draw events recorded in this capture.",
        frame_events_timing_unavailable_hint: "No events recorded (GPU timestamps unavailable on this device).",
        frame_events_no_match_hint: "No events match the current filter.",
        frame_replay_after: "After",
        frame_replay_before: "Before",
        frame_pin_badge: "Pinned",
        frame_preview_rt: "Preview",
        frame_unpin_rt: "Follow Event",
        frame_pipe_event: "Event",
        frame_pipe_event_id: "Event ID",
        frame_pipe_gpu_time: "GPU Time",
        frame_pipe_primitives: "Primitives",
        frame_pipe_indirect: "Indirect",
        frame_pipe_kind: "Kind",
        frame_pipe_shader: "Shader",
        frame_pipe_blend: "Blend",
        frame_pipe_depth: "Depth",
        frame_pipe_scissor_clip: "Scissor / Clip",
        frame_pipe_draws_vis: "draws / vis",
        frame_pipe_indirect_details: "Indirect Draw Commands",
        frame_res_rt_snapshots: "Render Target Snapshots",
        frame_res_external: "External Resources",
        frame_res_stale_badge: "Stale",
        frame_res_gen: "Gen",
        frame_res_slot: "Slot",
        frame_res_following_event: "Following selected event replay",
        frame_pixel_coord: "Pixel",
        frame_pixel_passed: "PASS",
        frame_pixel_rejected: "REJECT",
        frame_pixel_prim: "Prim",
        frame_pixel_backdrop: "Backdrop",
        frame_pixel_viewport: "3D Viewport",
        frame_reject_early_z: "Early-Z",
        frame_reject_clipped: "Clipped",
        frame_reject_culled: "Culled",
        frame_reject_zero_alpha: "Zero Alpha",
        frame_reject_scissor: "Scissor",
        tex_more_menu: "More",
        tex_export_png: "Export PNG",
        tex_export_failed: "Export PNG failed",
        tex_compare_b_prefix: "B",
        tex_compare_auto: "Auto",
        tex_compare_final_color: "Final Color",
        tex_compare_prev_event: "Before Event",
        tex_depth_min: "Min",
        tex_depth_max: "Max",
        tex_hdr_ev: "EV",
        tex_hdr_gamma: "Gamma",
        tex_reset: "Reset",
        copy_text: "Copy",
        select_all: "Select All",
        copy_screenshot: "Copy Screenshot",
        inspect_element: "Inspect Element",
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
        a11y_missing_warning_title: "缺失无障碍语义节点",
        a11y_missing_interactive_hint: "可交互节点缺少语义节点，请使用 container_semantic() 或 declare_semantics() 标注。",
        a11y_missing_focusable_hint: "可聚焦节点缺少语义节点，请使用 container_semantic() 或 declare_semantics() 标注。",
        a11y_missing_both_hint: "可交互且可聚焦节点缺少语义节点，请使用 container_semantic() 或 declare_semantics() 标注。",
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
        perf_fps: "帧率",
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
        menu_tree_expand_node: "展开",
        menu_tree_collapse_node: "折叠",
        menu_tree_expand_siblings: "展开同级",
        menu_tree_collapse_siblings: "折叠同级",
        menu_tree_expand_subtree: "展开子树",
        menu_tree_collapse_subtree: "折叠子树",
        menu_tree_expand_all: "全部展开",
        menu_tree_collapse_all: "全部折叠",
        menu_tree_expand_to_depth: "展开到指定深度",
        menu_tree_depth_level_prefix: "深度 ",
        menu_tree_depth_deepest_suffix: "（最深）",
        menu_frame_copy_event_name: "复制事件名称",
        menu_frame_copy_event_summary: "复制事件摘要",
        menu_scroll_into_view: "滚动到视图中",
        menu_reveal_in_canvas: "在画布中高亮",
        menu_hide_element: "隐藏元素 (H)",
        menu_show_element: "显示元素 (H)",
        menu_copy_value: "复制值",
        menu_copy_property: "复制属性",
        menu_copy_all_properties: "复制全部属性",
        menu_copy_display_name: "复制显示名称",
        menu_locate_in_frame: "在帧调试中定位",
        menu_vram_copy_name: "复制资源名称",
        menu_vram_copy_props: "复制属性摘要",
        menu_vram_copy_md: "复制显存摘要 (Markdown)",
        menu_vram_copy_json: "复制显存摘要 (JSON)",
        menu_vram_toggle_expand: "展开 / 折叠",
        menu_vram_filter_category: "按该分类筛选",
        menu_vram_export_png: "导出 PNG",
        menu_vram_preview_fit: "适配画布 (0)",
        menu_vram_preview_1_1: "原始像素 1:1 (Alt+1)",
        menu_vram_toggle_freeze: "冻结 / 恢复 (Space)",
        menu_vram_toggle_checkerboard: "切换透明棋盘格 (B)",
        menu_vram_toggle_overlay_bounds: "切换子项叠加框 (O)",
        menu_vram_refresh: "刷新显存快照 (Ctrl+R)",
        menu_select_parent: "选中父节点",
        menu_toggle_box_model: "切换盒模型高亮",
        menu_toggle_exploded_view: "切换 3D 爆炸视图 (Ctrl+Shift+E)",
        menu_filter_by_tag: "按标签过滤",
        menu_copy_selection: "复制选中文本",
        menu_perf_start_recording: "开始录制 (Ctrl+E)",
        menu_perf_stop_recording: "停止录制 (Ctrl+E)",
        menu_perf_capture_frame: "抓取当前帧 (Ctrl+Shift+F)",
        menu_perf_refresh_vram: "刷新内存与显存 (Ctrl+R)",
        menu_perf_open_vram: "在显存检查器中打开",
        menu_perf_jump_to_element: "跳转至对应元素 (Enter)",
        menu_console_copy_selected: "复制选中日志行 (Ctrl+C)",
        menu_console_copy_all: "复制全部可见日志",
        menu_console_clear: "清空控制台 (Ctrl+L)",
        menu_console_toggle_follow: "切换跟随底部",
        menu_console_toggle_wrap: "切换自动折行",
        menu_console_toggle_timestamps: "切换时间戳",
        shortcuts_overlay_title: "DevTools 快捷键速查",
        shortcuts_overlay_hint: "按 Esc 或 ? 关闭",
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
        perf_subview_timeline: "时间线",
        perf_subview_memory_vram: "内存与显存",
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
        tooltip_exploded_view: "切换 3D 爆炸视图 (Ctrl+Shift+E)",
        tooltip_box_model: "切换盒模型叠层",
        tooltip_health: "切换几何体检",
        tooltip_dock: "停靠位置",
        tooltip_target_window: "选择目标窗口",
        tooltip_close: "关闭 (F12)",
        tooltip_panel_add: "显示或隐藏面板",
        tooltip_panel_close: "关闭面板",
        tooltip_search_prev: "上一个匹配 (Shift+Enter)",
        tooltip_search_next: "下一个匹配 (Enter)",
        tooltip_search_clear: "清除过滤",
        panel_frame: "帧调试",
        panel_vram: "显存",
        frame_capture_inspect: "完整抓帧",
        frame_capture_timing: "仅计时",
        frame_history_label: "抓帧历史",
        frame_pick_pixel: "像素拾取",
        frame_warn_resized: "视口已缩放",
        frame_warn_stale: "资源已过期",
        frame_warn_timestamps: "时间戳已截断",
        frame_warn_rt_budget: "RT 预算截断",
        frame_events_search_placeholder: "筛选 Pass / 绘制事件...",
        frame_empty_hint: "尚未抓帧，点击「完整抓帧」开始单帧调试。",
        frame_timing_unavailable: "不可用",
        frame_step_prev: "上一事件",
        frame_step_next: "下一事件",
        frame_tab_pipeline: "管线",
        frame_tab_resources: "资源",
        frame_tab_pixel: "像素",
        frame_tab_events: "事件",
        frame_jump_elements: "跳转元素",
        frame_jump_vram: "在显存中查看",
        frame_timing_only_hint: "仅计时抓帧不含冻结渲染目标快照。",
        frame_pixel_empty_hint: "点击画布像素即可查看绘制回溯历史。",
        tex_depth_remap: "深度重映射",
        tex_hdr_tonemap: "HDR 色调",
        tex_compare_wipe: "卷帘对比",
        tex_compare_res_mismatch_prefix: "分辨率差异",
        tex_compare_slot_a: "A",
        tex_compare_slot_b: "B",
        tex_diag_normal: "正常",
        tex_diag_overdraw: "重绘热力",
        tex_diag_wireframe: "线框",
        tex_diag_clip_bounds: "裁剪边界",
        tex_diag_opaque_core: "不透明核",
        tex_diag_pass_isolation: "单 Pass 隔离",
        tex_diag_surface_frozen: "诊断: 画布",
        tex_diag_surface_live: "诊断: 主视口",
        tex_crosshair: "十字准星",
        tex_unavailable_hint: "当前无绑定预览纹理",
        perf_open_vram_inspector: "在显存检查器中查看",
        perf_open_vram_short: "查看显存",
        tree_empty_no_nodes: "暂无 UI 节点",
        tree_empty_no_matches: "无匹配节点",
        breadcrumb_no_selection: "未选中节点",
        perf_na: "不适用",
        perf_budget_prefix: "预算",
        perf_rec_duration: "录制时长",
        perf_rec_frames: "帧数",
        perf_rec_active_word: "活跃",
        perf_rec_total_word: "总计",
        perf_rec_dropped: "丢帧",
        perf_rec_spikes_word: "尖峰",
        perf_rec_fps_1_low: "平均帧率 / 1% Low",
        perf_rec_avg_p95_max: "平均 / P95 / 峰值",
        perf_rec_avg_gpu: "平均 GPU",
        perf_rec_peak_prims_draws: "峰值图元 / 绘制",
        perf_rec_total_upload: "总上传量",
        perf_rec_empty_hint: "点击录制以捕获性能会话摘要",
        perf_ram_ui_world: "UI 世界树",
        perf_ram_layout_cache: "布局缓存",
        perf_ram_glyph_cache: "字形缓存",
        perf_ram_scene_buffer: "场景缓冲",
        perf_ram_resource_cache: "资源缓存",
        perf_ram_custom_alloc: "自定义",
        perf_ram_peak_word: "峰值",
        perf_vram_device_local: "设备本地显存",
        perf_vram_persistent_pool: "持久显存池",
        perf_vram_transient_ring: "瞬态环形缓冲",
        perf_vram_staging: "暂存缓冲",
        perf_vram_atlases: "图集 (字形/图片/瓦片/BC7)",
        perf_vram_surfaces: "表面 (3D/模糊/视频/交换链)",
        perf_vram_tracked_total: "已追踪总计",
        perf_tlsf_capacity_used: "容量 / 已用",
        perf_tlsf_free_word: "空闲",
        perf_tlsf_blocks_word: "块",
        perf_cap_frame_viewport: "帧号 / 视口",
        perf_cap_prims_vis_cull: "图元 (可见 / 剔除)",
        perf_cap_draws_indirect: "绘制调用 / 间接绘制",
        perf_cap_cpu_gpu_time: "CPU / GPU 耗时",
        perf_cap_avg_word: "均值",
        perf_cap_max_word: "峰值",
        perf_cap_prims_unit: "图元",
        perf_cap_draws_unit: "绘制",
        vram_cat_glyph_atlas: "字形图集",
        vram_cat_image_atlas: "图像图集",
        vram_cat_tile_atlas: "瓦片图集",
        vram_cat_bc7_atlas: "BC7 图集",
        vram_cat_external_texture: "外部纹理",
        vram_cat_video_surface: "视频表面",
        vram_cat_custom_viewport: "自定义 GPU 视口",
        vram_cat_backdrop_blur: "背景模糊",
        vram_cat_swapchain: "交换链",
        vram_cat_persistent_pool: "持久显存池",
        vram_cat_transient_ring: "瞬态环形缓冲",
        vram_cat_staging: "暂存缓冲",
        vram_tracked_total: "已追踪总显存",
        vram_driver_label: "驱动",
        vram_uncategorized_label: "未分类差值",
        vram_uncategorized_tooltip: "含驱动内部分配、管线辅助缓冲及独立窗口模式下 DevTools 自身开销",
        vram_sw_rasterizer_badge: "软件光栅化",
        vram_items_unit: "项",
        vram_click_to_filter: "点击筛选",
        vram_no_snapshot: "尚无显存盘点快照 — 请点击刷新",
        vram_view_tree: "树视图",
        vram_view_list: "列表",
        vram_search_placeholder: "搜索名称、标签、ID、格式...",
        vram_category_all: "全部",
        vram_sort_prefix: "排序",
        vram_sort_bytes: "大小",
        vram_sort_name: "名称",
        vram_sort_format: "格式",
        vram_sort_category: "分类",
        vram_live: "实时",
        vram_frozen: "已冻结",
        vram_copy_md: "复制 MD",
        vram_copy_json: "JSON",
        vram_refresh_tooltip: "刷新显存盘点快照",
        vram_freeze_tooltip: "切换实时 / 冻结快照模式",
        vram_no_allocated_resources: "无已分配资源",
        vram_no_matching_resources: "无匹配资源",
        vram_show_all: "显示全部",
        vram_showing_word: "显示",
        vram_matched_word: "匹配",
        vram_col_name: "名称",
        vram_col_category: "分类",
        vram_col_format: "格式与尺寸",
        vram_col_bytes: "显存占用",
        vram_col_percent: "占比",
        vram_col_preview: "预览",
        vram_preview_fit: "适配",
        vram_preview_one_to_one: "1:1",
        vram_preview_bounds: "框线",
        vram_preview_export_png: "导出 PNG",
        vram_preview_exporting: "导出中...",
        vram_preview_select_hint: "请选择显存资源或图集子项进行检视",
        vram_preview_frozen_fallback: "冻结期间底层 GPU 纹理已释放或重分配，预览不可用",
        vram_preview_resolve_btn: "预览 Resolve 目标",
        vram_preview_checkerboard_tooltip: "切换透明棋盘格背景",
        vram_reason_depth_msaa: "深度缓冲或 MSAA 附件未启用 SAMPLED 用途位",
        vram_reason_swapchain: "交换链后备缓冲仅用于呈现，不保证具备 SAMPLED 用途",
        vram_reason_backdrop_scratch: "BackdropScratch 为本帧活跃颜色附件，跳过主通道采样以避免读写冒险",
        vram_reason_blur_general: "BlurTargets 常驻 GENERAL 布局，未绑定到只读 Bindless 槽位",
        vram_reason_video_yuv: "视频原始 YUV 为多平面源，请预览已转换的 RGBA 目标",
        vram_reason_non_texture: "线性存储或宿主可见缓冲，非可采样纹理图像",
        vram_estimated_badge: "理论估算",
        vram_transient_slot: "槽位",
        vram_transient_high_water: "高水位",
        vram_transient_overflows: "溢出次数",
        vram_staging_core: "核心 Staging",
        vram_staging_tile: "TileAtlas Staging",
        vram_staging_bc7: "BC7 图集 Staging",
        vram_staging_video: "视频 Staging",
        vram_staging_atlas: "字形/图像图集 Staging",
        vram_staging_deferred: "延迟退役队列",
        vram_props_copy_summary: "复制摘要",
        vram_props_display_name: "显示名称",
        vram_props_debug_label: "调试标签",
        vram_props_default_fallback: "- (默认回退)",
        vram_props_resource_id: "资源 ID",
        vram_props_bindless_slot: "Bindless 槽位",
        vram_props_format: "格式",
        vram_props_dimensions: "尺寸 / 容量",
        vram_props_bytes: "字节",
        vram_props_driver_unit: "驱动",
        vram_props_est_unit: "估算",
        vram_props_estimated_only: "理论估算",
        vram_props_usage_preview: "用途 / 可预览",
        vram_props_preview_yes: "是",
        vram_props_preview_no: "否",
        vram_props_occupancy: "装箱占用率",
        vram_preview_bounds_capped: "512+ 框线",
        vram_props_sub_item_prefix: "子项 #",
        vram_props_title: "资源属性",
        vram_md_title: "显存盘点摘要",
        vram_md_bytes_unit: "字节",
        vram_md_pipeline_internal: "管线内部开销",
        vram_md_driver_usage_budget: "驱动占用 / 预算",
        vram_md_uncategorized_delta: "未分类差值",
        vram_md_section_categories: "显存分类汇总",
        vram_md_col_share: "占比",
        vram_md_section_resources: "资源明细",
        vram_md_col_size: "尺寸",
        vram_md_col_previewable: "可预览",
        frame_events_empty_hint: "本次抓帧未录制到 Pass 或 Draw 事件。",
        frame_events_timing_unavailable_hint: "未录制到事件（当前设备不支持 GPU 时间戳）。",
        frame_events_no_match_hint: "没有匹配筛选条件的事件。",
        frame_replay_after: "事件后",
        frame_replay_before: "事件前",
        frame_pin_badge: "已钉选",
        frame_preview_rt: "预览",
        frame_unpin_rt: "跟随事件",
        frame_pipe_event: "事件",
        frame_pipe_event_id: "事件 ID",
        frame_pipe_gpu_time: "GPU 耗时",
        frame_pipe_primitives: "图元区间",
        frame_pipe_indirect: "间接绘制",
        frame_pipe_kind: "类型",
        frame_pipe_shader: "着色器",
        frame_pipe_blend: "混合状态",
        frame_pipe_depth: "深度测试",
        frame_pipe_scissor_clip: "裁剪 / 剪刀",
        frame_pipe_draws_vis: "绘制 / 可见",
        frame_pipe_indirect_details: "间接绘制命令明细",
        frame_res_rt_snapshots: "渲染目标快照",
        frame_res_external: "外部纹理资源",
        frame_res_stale_badge: "已过期",
        frame_res_gen: "代次",
        frame_res_slot: "槽位",
        frame_res_following_event: "当前跟随选中事件重放",
        frame_pixel_coord: "像素坐标",
        frame_pixel_passed: "通过",
        frame_pixel_rejected: "剔除",
        frame_pixel_prim: "图元",
        frame_pixel_backdrop: "背景合成",
        frame_pixel_viewport: "3D 视口",
        frame_reject_early_z: "深度剔除 (Early-Z)",
        frame_reject_clipped: "裁剪丢弃 (Clipped)",
        frame_reject_culled: "视口剔除 (Culled)",
        frame_reject_zero_alpha: "零透明 (ZeroAlpha)",
        frame_reject_scissor: "剪刀矩形外 (Scissor)",
        tex_more_menu: "更多",
        tex_export_png: "导出 PNG",
        tex_export_failed: "导出 PNG 失败",
        tex_compare_b_prefix: "B 槽",
        tex_compare_auto: "自动",
        tex_compare_final_color: "最终合成",
        tex_compare_prev_event: "上一事件",
        tex_depth_min: "下限",
        tex_depth_max: "上限",
        tex_hdr_ev: "曝光",
        tex_hdr_gamma: "伽马",
        tex_reset: "重置",
        copy_text: "复制",
        select_all: "全选",
        copy_screenshot: "复制截图",
        inspect_element: "检查元素",
    };

    /// 将通用 [`unbound_widgets::TreeContextMenuLabel`] 映射为当前语言的菜单文案。
    #[must_use]
    pub fn tree_context_menu_label(&self, label: unbound_widgets::TreeContextMenuLabel) -> String {
        use unbound_widgets::TreeContextMenuLabel;
        match label {
            TreeContextMenuLabel::ExpandNode => self.menu_tree_expand_node.to_owned(),
            TreeContextMenuLabel::CollapseNode => self.menu_tree_collapse_node.to_owned(),
            TreeContextMenuLabel::ExpandSiblings => self.menu_tree_expand_siblings.to_owned(),
            TreeContextMenuLabel::CollapseSiblings => self.menu_tree_collapse_siblings.to_owned(),
            TreeContextMenuLabel::ExpandSubtree => self.menu_tree_expand_subtree.to_owned(),
            TreeContextMenuLabel::CollapseSubtree => self.menu_tree_collapse_subtree.to_owned(),
            TreeContextMenuLabel::ExpandAll => self.menu_tree_expand_all.to_owned(),
            TreeContextMenuLabel::CollapseAll => self.menu_tree_collapse_all.to_owned(),
            TreeContextMenuLabel::ExpandToDepthSubmenu => self.menu_tree_expand_to_depth.to_owned(),
            TreeContextMenuLabel::DepthLevel {
                depth,
                is_deepest_overflow,
            } => {
                if is_deepest_overflow {
                    format!(
                        "{}{depth}{}",
                        self.menu_tree_depth_level_prefix, self.menu_tree_depth_deepest_suffix
                    )
                } else {
                    format!("{}{depth}", self.menu_tree_depth_level_prefix)
                }
            }
        }
    }

    /// 根据面板语言返回对应的静态本地化文案表引用。
    #[must_use]
    pub const fn for_locale(locale: DevToolsLocale) -> &'static Self {
        match locale {
            DevToolsLocale::EnUs => &Self::EN_US,
            DevToolsLocale::ZhCn => &Self::ZH_CN,
        }
    }
}
