# 0095：统一响应式路径选择器与托管异步文件对话框编排（承接 ADR-0062 / ADR-0071 / ADR-0079 / ADR-0086）

- **Status**: accepted

桌面应用在路径选择与系统文件/目录对话框接入中，长期存在四类框架级结构缺口：

1. **缺少容器宽度自适应与纵向零抖动契约**：既有 `PathPicker` 始终渲染无文案紧凑图标按钮且 `browse_tooltip` 未实际挂载 Tooltip，宽容器下缺乏带文字的展开浏览按钮；同时校验错误时动态挂载/卸载底部文本行，导致合法态与错误态切换时下方控件整体跳动。
2. **非根 `KeyScope` 派生键失配**：既有 `PathPicker` 采用根键异或（XOR）派生输入框、浏览按钮与辅助文本键，但 `KeyScope` 使用不可与 XOR 交换的混洗函数，导致非根作用域下声明式构建与 `AppContext::path_picker_value` / 动作比对的键值不一致，迫使调用方手写 `unscoped` 绕行。
3. **底层文本交互、提交钩子与跨层本地化缺失**：`TextInputDesc` 在运行时层缺少通用剪贴板分发与 `Enter` / 失焦（Blur）提交通道，粘贴带首尾引号的系统路径时无法自动规范化；同时 `PathPicker` 缺少 `SaveFile` 模式、空值放行策略与可注入的跨层 i18n 文案。
4. **缺少开箱即用的异步原生对话框编排**：组件此前仅提供零 I/O 事件壳，应用层需要重复编写防连点重入、初始目录解析、工作线程异步调用、取消解锁、子目录补全与表单回填样板，且难以与平台无头模拟桩统一接入。

## 关键架构裁决

1. **单一统一响应式 `PathPicker`、同帧有界滞回收敛与纵向 `0×0px` 零抖动契约（承接 ADR-0071 / ADR-0086）**：
   - **单一组件形态**：保持 `PathPicker` 单一统一组件，不暴露手动 `Compact` / `Expanded` 布局变体枚举，也不拆分为两套独立路径选择组件。
   - **同帧有界二趟收敛与滞回缓存**：在 `unbound-app` 复用 `AppRuntime::frame` 既有 `convergence_pass == 0` 同帧有界收敛通道（ADR-0071），首趟布局后按容器实测 `world_rect.width()` 判定形态，并在 `WidgetStateStore` 按作用域解析后的 `effective_root` 缓存已收敛形态，确保首帧挂载与容器跳变 0 帧滞后、稳态 0 额外重排开销。
   - **宽度断点与 `20px` 滞回区间**：宽形态 `>= 360px`（输入框 `flex_grow: 1` + 带文件夹图标与本地化「浏览 / Browse…」文案的展开按钮）；窄形态 `< 340px`（输入框 + `32×32px` 图标按钮，并真正绑定 `browse_tooltip` 托管 Tooltip，修复历史未接线字段）；`340px..360px` 为 `20px` 滞回区间，维持当前已收敛态以杜绝临界宽度乒乓震荡。
   - **纵向 `0×0px` 零布局偏移**：默认无常驻 `helper_text` 且未显式开启 `reserve_helper_height` 时，绝不动态挂载或卸载底部 `helper_key` 文本行；校验错误态仅切换输入框错误边框色并挂载托管 Tooltip/浮层呈现错误文案，确保状态切换 `0×0px` 零布局偏移（对齐 ADR-0086）。仅在存在常驻 `helper_text` 或显式开启 `reserve_helper_height` 时恒定占位单行。

2. **`KeyScope` 派生键根治、`unbound-widgets` 模型扩展与跨层 i18n 零 I/O 静态校验**：
   - **`KeyScope` 派生键根治**：在 `ViewBuilder::path_picker*` 入口先解析 `effective_root = self.resolve_scoped_key(key)`，随后以 `unscoped` 方式基于 `effective_root` 派生 `input_key` / `browse_key` / `helper_key` 注册子节点与表单/动作绑定，保证任意嵌套 `KeyScope` 下 `AppContext::path_picker_value(scope.key(k))` 与 `PathPickerDesc::browse_key(scope.key(k))` 严格一致。
   - **模式、空值策略与零 I/O 静态校验**：在 `unbound-widgets` 增设 `PathPickerMode::SaveFile` 与 `allow_empty: bool`（默认 `false`）；静态路径校验（非法字符、控制字符、末尾点/空格、保留设备名与空值规则）严格维持纯字符串零磁盘 I/O（遵循 ADR-0062），绝不在输入或渲染阶段同步探测文件系统存在性。
   - **无环跨层 i18n 注入**：严守 `unbound-widgets` 不依赖 `unbound-app` 的单向依赖边界；在 `unbound-widgets` 定义 `PathPickerLabels`（英文 `Default`，涵盖默认占位符、浏览按钮文案/提示与 5 类 `PathValidationError` 本地化格式化模板），在 `unbound-app` 提供 `path_picker_labels(locale)`，当调用方未显式覆写 labels 时由 `ViewBuilder::path_picker` 按当前运行时语言自动注入。

3. **`TextInput` 底层交互补齐、`PathPicker` 粘贴去引号与提交/无障碍语义**：
   - **通用 `TextInput` 运行时能力补齐**：在 `unbound-app` 补齐 `TextInputDesc` 的 Copy / Cut / Paste 剪贴板分发、`Enter` 键提交与 `sync_focus_context` 失焦（Blur）跃迁派发，并在 `FormBindingStore` 增设 `on_commit` 提交通道。
   - **粘贴去引号与两阶段回调分工**：`PathPicker` 默认启用粘贴与提交路径规范化（剥离首尾 `"..."` / `'...'`、首尾空白与 `\r\n`，兼容系统「复制文件地址」），不影响普通 `TextInput` 原始文本语义。实时键入与粘贴触发 `on_change` 与零 I/O 静态校验（粘贴即刻去引号）；`Enter`、值相对上次提交有变更的 `Blur` 以及异步对话框回填成功统一规范化并触发 `on_commit`（对话框回填同时触发 `on_change` 与 `on_commit`；对话框取消不改原值、不触发任何回调）。
   - **无障碍键盘流**：`Tab` 焦点顺序固定为「路径输入框 → 浏览按钮」；浏览按钮获焦时支持 `Enter` / `Space` 唤起浏览，对话框关闭后焦点归还至触发源（浏览按钮）；窄形态图标按钮写入取自 `browse_tooltip` 的可访问名称。

4. **`unbound-app` 托管异步对话框编排、防重入生命周期与 E2E Mock 兼容（承接 ADR-0062 / ADR-0079）**：
   - **零 I/O 事件壳与托管编排并存**：保留 `ViewBuilder::path_picker` / `path_picker_bound` / `path_picker_action` 满足零 I/O 纯事件转发场景（如 `unbound-settings` 恪守 ADR-0062 / ADR-0079 零磁盘 I/O 边界，收敛离线安装包与自定义背景路径入口并移除历史 `unscoped` 与手写 `auto_validate` 绕行）；新增 `ViewBuilder::path_picker_managed` 接收 `PathPickerDialogOptions { config: FileDialogConfig, append_subdir: Option<String> }` 与 `on_change` / 可选 `on_commit`。
   - **防连点重入与工作线程隔离**：`AppRuntime` 按 `effective_root` 维护 `in_flight_path_pickers` 防重入集合，忽略同一选择器的并发连点；点击浏览时在 UI 线程仅执行零 I/O 纯字符串初始目录解析（`File` / `SaveFile` 取父目录并回退至 `config.initial_dir`，`Directory` 取当前输入值，目录存在性守卫留给工作线程），再按 `PathPickerMode` 路由至 `unbound-platform` 的 `pick_folder_async` / `open_file_async` / `save_file_async`。
   - **异步回填闭环与无头模拟兼容**：新增 `AppEvent::PathPickerDialogCompleted { key, path }` 经 `async_sender` + `SharedAppWaker` 回推 UI 线程：`poll_async` 先从 `in_flight_path_pickers` 解锁（确保取消返回 `None` 时正确恢复可点击态且不改原值），对 `Some(path)` 执行可选 `append_subdir_if_missing`、写回输入框状态、触发 `on_change` / `on_commit`、标记脏位并透传事件。底层直连平台异步对话框接口，自动兼容 `set_mock_dialog_path` / `UNBOUND_E2E_DIALOG_PATH` 无头模拟桩，并在 `unbound-app::prelude` 补齐 `FileDialogConfig`、`pick_folder*` 与 `set_mock_dialog_path*` 重导出。

## Considered Options

- **暴露手动 `Compact` / `Expanded` 枚举或拆分两套路径选择组件**：迫使业务调用方自行判断父容器宽度并重复编写断点分支，容易在设置页、侧边栏与弹窗之间产生视觉割裂与维护分叉。
- **仅读取上一帧 `widget_rect` 切换形态，或不设滞回区间**：仅依赖上一帧实测矩形会在首帧挂载与窗口单次跳变时出现 1 帧闪烁；缺少 `20px` 滞回区间则在临界容器宽度下极易引发宽窄形态乒乓震荡。
- **将 `PathPicker` 整体重写为单一 `UiWidget` 手工拆分内部输入与按钮矩形**：虽可单趟布局完成，但需在运行时额外桥接/复制内部 `TextEditState`、焦点环与无障碍节点，改动面与维护成本显著高于复用 ADR-0071 同帧有界收敛通道。
- **在静态校验中同步探测磁盘路径存在性，或强制所有场景使用托管对话框**：直接违背 ADR-0062 与 ADR-0079 的零磁盘 I/O 红线，且在网络盘或休眠卷场景下可能阻塞 UI 主线程。
- **在 `unbound-widgets` 中直接依赖 `unbound-app::i18n`**：会破坏基础控件层与运行时应用层之间的单向无环依赖边界。

## Consequences

- 桌面应用与内置设置模块共享单一统一、容器宽度自适应、纵向 `0×0px` 零抖动且支持双语 i18n 与完整键盘无障碍流的 `PathPicker`，并可根据场景在零 I/O 纯事件壳与开箱即用的 `path_picker_managed` 之间平滑选型。
- 任意嵌套 `KeyScope` 下路径选择器的声明式构建、值读写与动作匹配严格对齐，彻底消除 `unscoped` 绕行样板。
- `TextInput` 通用剪贴板分发、`Enter` / `Blur` 派发与 `FormBindingStore::on_commit` 作为运行时基础设施沉淀，可被其余表单控件直接复用。
- 托管异步对话框与 `unbound-platform` 无头模拟桩共享同一回填链路，使集成测试与端到端测试无需弹出系统模态窗口即可覆盖防重入、取消、子目录补全与回调触发全路径。
- 关联架构基线：承接 ADR-0062（状态持久化与零磁盘 I/O 红线）、ADR-0071（同帧有界二趟收敛）、ADR-0079（模块化 Win11 设置系统与零 I/O 边界）与 ADR-0086（零布局偏移不变量），不改写任何既有 ADR 正文。

### 外部拖放两级递进激活、零抖动 Fluent DropZone 与 Z 序优先消费（#1931 补充）

- **单一统一组件定位与扩展字段**：严守 `PathPicker` 单一统一组件定位（不新增 `WidgetCatalogId`），扩展 `drop_enabled` / `with_accept_drop`、`description` / `with_drop_description`、`accept_extensions`（扩展名白名单），并在 `unbound-widgets` / `unbound-app::i18n` 补齐 5+ 语言（`EnUs` / `ZhCn` / `ZhTw` / `JaJp` / `KoKr` 等）`PathPickerLabels` DropZone 引导与拒收文案，由 `ViewBuilder::path_picker` 按 `ctx.locale` 无环自动注入（`unbound-widgets` 不反向依赖 `unbound-app`）。
- **两级递进激活与 `0×0px` 零抖动 Fluent DropZone 变形**：
  - **阶段 1（温和可投放提示态）**：外部拖拽含本地文件/文件夹进入窗口、光标尚未进入具体 `PathPicker` 时，可见、非禁用、非只读且启用拖放的 `PathPicker` **保持原输入框与浏览按钮可见**，叠加 `POINTER_THROUGH` 浅主色解析虚线外框（`PathPickerStandbyOutlineDesc`，`0×0px` 零布局偏移）；
  - **阶段 2（原位 Fluent DropZone 变形）**：光标进入该 `PathPicker` 裁剪后有效矩形时，原位变形为 `PathPickerDropZoneDesc`（隐藏原输入框与浏览按钮，严格继承原外盒总高度实现 `0×0px` 零抖动）：高度 `< 48px`（如 `32px` 标准行）单行水平紧凑排布「语义图标 + 原介绍 · 松开以填入…」；高度 `>= 48px`（如含辅助文案槽 `52px`）双行垂直居中排布（上行原介绍/辅助说明，下行拖拽引导或拒收原因）；
  - **严格拒收与合规门禁**：类型不匹配（纯文本/URL/图像/虚拟文件、`Directory` 拖入文件、`File`/`SaveFile` 拖入目录、扩展名不符合 `accept_extensions` 白名单）或**多选拖入单路径 `PathPicker`** 一律切为错误拒收态（`Token::ERROR` 虚线框 + `FluentIcon::Error` 禁止图标 + 本地化拒收原因），松手时吞掉事件、不穿透底层、不改原值（绝不静默截断取首项）；全形态 100% 通过 `stable_shape` 24 态图元数恒定与 `fluent_conformance`（零硬编码 RGB、圆角字面量仅 `0`/`4`/`8`）。
- **`AppRuntime` Z 序优先命中消费、裁剪剔除与生命周期复位**：
  - 每帧布局求解后基于祖先 `SCROLL` / `CLIP` 视口与窗口视口裁剪（`runtime_widget_clipped_rect`）剔除滚出视口的 `PathPicker`，按 `Modal > Popup > WindowOverlay > Flow` 四层 Z 序优先命中活跃且未禁用的目标；
  - 在 `InboundDragEvent` 分发前命中即由框架消费：合法释放执行 `normalize_path_input` + 写回 `input_key` + 触发 `on_change` 与 `on_commit`（极速 `Drop` 在后台异步探盘未完成时主线程零阻塞挂起，待异步收口后再提交或拒收）；
  - 向宿主暴露 `last_inbound_drag_consumed_by_widget()` / `notify_inbound_drag_event_with_consumption()` 与只读 `PathPickerDropTargetSnapshot`（含 `PathPickerDropTargetsHandle::try_snapshot()` 非阻塞接口，供 OS `IDropTarget` 同步返回准确 `*pdwEffect`）；
  - `DragLeave`、窗外松手、窗口失焦（`set_window_focused(false)`）或键盘 `Esc` 取消拖拽时，经 `cancel_external_drag_session()` 立即复位为普通输入框态并清理异步探测与挂起状态。
