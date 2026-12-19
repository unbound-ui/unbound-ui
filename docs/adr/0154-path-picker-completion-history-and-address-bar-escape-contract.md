# PathPicker 补全历史、异步路径补全器与 AddressBar 两段式 Esc 契约

- **Status**：accepted
- **Supersedes / Extends**：承接 `ADR-0062`（零磁盘 I/O 红线）、`ADR-0064`（`SearchBox` 两段式 `Esc` 与 MRU 历史）、`ADR-0095` / `ADR-0086`（`0×0px` 零布局偏移）、`ADR-0143`（聚焦校验错误气泡与下拉互斥）与 `ADR-0149`（`InputDropdownDensity::Compact`）。

在路径输入与导航场景中，`PathPicker` 缺少与 `AddressBar` 同源的补全及空输入历史下拉，同时 `AddressBar` 存在两处运行时缺陷：一是展开下拉时按下 `Esc` 会被 `OverlayManager` 抢先短路而未同步关闭状态机，造成受控与非受控路径失同步；二是点击右侧内联搜索框时左侧地址栏底部 `2px` 焦点强调线错误点亮。

我们决定采用分层双轨与统一退栈契约：

1. **零 I/O 控件层 + 应用托管异步补全器**：`unbound-widgets` 严守 `ADR-0062` 零磁盘 I/O，只消费纯内存补全与历史模型（复用 `SearchBoxState` 与 `InputDropdownDensity::Compact`）；`unbound-app` 提供通用后台异步文件系统路径补全器 `AsyncPathCompleter`，在独立工作线程执行目录枚举，采用 `80ms` 防抖合并、`query_seq` 防乱序、单目录 `64` 条上限，按 `PathPickerMode` 与 `accept_extensions` 过滤排序（文件模式目录置顶），自动为裸盘符补全根目录并拒绝枚举裸 UNC 主机（如 `\\server`）。`path_picker_managed` 默认开启异步补全（支持 `.with_fs_completion(false)` 关闭），零 I/O 壳 `path_picker` / `path_picker_bound` 默认关闭磁盘扫描。
2. **触发时机、智能键盘流与错误气泡互斥**：空输入聚焦、清空文本或按 `ArrowDown` 自动展开 MRU 历史下拉；已有初始路径值聚焦时默认全选但不自动弹出以免遮挡表单。`Tab` / 末尾 `ArrowRight` 接受幽灵后缀或高亮候选项（目录自动追加分隔符并继续下钻），无补全且下拉关闭时 `Tab` 按 `ADR-0095` 焦移至右侧浏览按钮。智能 `Enter` 仅在方向键显式高亮时确认该项，否则直接提交当前文本。历史支持 `Shift+Delete` 与悬停删除，持久化须显式传入 `PersistKey`。下拉展开时自动暂隐下方 `POINTER_THROUGH` 错误气泡（保留尾部单色错误图标与底部 `2px` 错误强调条），全程维持纵向 `0×0px` 零布局偏移。
3. **两段式下拉退栈与键盘调度优先级**：统一对齐 `SearchBox` 契约——第 1 下 `Esc` 仅关闭候选/历史下拉并保留编辑态与当前文本；第 2 下 `Esc` 才在 `AddressBar` 中退出编辑态回到面包屑态（在 `PathPicker` 中透传外层）。焦点位于 `AddressBar` 且顶层可退栈浮层属于该地址栏自身下拉/气泡时，`keyboard_dispatch` 优先交由组件消费并同步退栈 `OverlayManager`（不穿透强模态或外部无关浮层）；非聚焦场景下由 `finalize_escape_dismissed_overlay` 同步收起 `WidgetStateStore` 中的 `AddressBarState` 下拉态作为兜底。
4. **左侧地址栏焦点强调线门控**：显示条件收敛为 `!control.disabled && (state.editing || (control.focused && !state.search_focused))`，保持 24 态图元数恒定、仅切换透明度。

## Considered Options

- **在 `unbound-widgets` 内直接扫描目录**：被否决，违反 `ADR-0062` 零磁盘 I/O 红线并污染无 I/O 依赖方。
- **有初始路径值聚焦时自动弹出下拉**：被否决，会遮挡下方表单项，降低可读写性。
- **由 `OverlayManager` 抢占首次 `Esc` 并直接取消编辑**：被否决，破坏两段式退栈契约且导致已输入文本丢失与受控/非受控状态失同步。
- **盲目枚举裸 UNC 主机前缀**：被否决，在网络环境易触发长时间阻塞甚至卡死工作线程。

## Consequences

- `AsyncPathCompleter` 按需懒初始化，零 I/O 应用与 `unbound-settings` 不会产生任何多余后台线程或磁盘访问。
- `AddressBar` 受控（`ControlledAddressBarWidget`）与非受控路径均遵循一致的两段式 `Esc` 退栈行为，同时强模态与外部无关浮层的 `Esc` 拦截优先级保持不变。
