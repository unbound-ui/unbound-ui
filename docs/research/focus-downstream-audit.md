# 下游仓库焦点用法与痛点模式分类盘点

- **调研日期**：2026-12-11
- **关联地图**：`unbound-ui/unbound-ui#1116`（`unbound-ui` 焦点架构寻路）
- **关联工单**：`unbound-ui/unbound-ui#1118`（`wayfinder:research`）
- **方法约束**：纯只读源码静态盘点与人工语义归类，统计口径严格区分**生产代码（排除测试）**与**测试代码（含 `#[cfg(test)]`、`外壳/测试/` 及 `tests/` 目录）**，且已排除视觉模糊（`shadow_blur` / `backdrop_blur` / `texture_blur` / `blur_radius`）与非 `unbound-ui` 依赖（如 CEF C API、CSS `:focus`、3D 相机 `focus_bounds`）。

---

## 1. 核心结论与四仓总览

在四个已扫描的下游仓库中，焦点复杂度呈现极度集中的双层结构：

1. **`DuntingProject/dunting` 是一级重度下游**：外壳层 `src/外壳/` 共有 **742 行**（全 `src/` **972 行**，含测试共 **4,183 行**）非注释焦点相关代码，其中生产代码直接**写入 `ctx.focused` 达 70 处**、**读取 `ctx.focused` 达 50 处**，而官方异步通道 `ctx.request_focus` / `ctx.request_blur` 仅分别为 **8 处 / 14 处**，`ctx.is_focused_text_editable()` 仅 **1 处**（且被迫加前置特判绕过），`unbound_input::FocusGroup` / `register_focus_group` 为 **0 处**。
2. **`ChahuProject/chahu-render-debugger` 是唯一次级焦点使用者**：生产代码共 **58 处**（含测试 **81 处**）`unbound-ui` 焦点 API 调用，**零直接写 `ctx.focused`**，完全遵守 `request_focus` / `request_blur` 契约，但仍被迫手写 `壳层焦点栈`、文本输入态白名单、IME 光标区同步和 `sub_focus_order` 键重写。
3. **`pengj-env` 与 `unbound-installer` 几乎零焦点 API 依赖**：分别为 **1 处**（静态 `ControlState { focused: false }`）与 **0 处**，Breaking Change 迁移成本均为极低/零。

### 1.1 四仓库焦点依赖面与迁移成本总表

| 仓库 | 扫描基线 Commit | 广义焦点代码行（生产 / 测试） | `unbound-ui` 焦点 API 命中（生产 / 测试） | `ctx.focused` 直接写入（生产） | `unbound_input::FocusGroup` 用量 | 复杂度 | Breaking Change 迁移成本 |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :--- |
| `DuntingProject/dunting` | `943f474b` | `972`（外壳 `742`） / `3,211` | `176` / `144` | **70** | `0` | **极高** | **高**（需消除 70 处直写并迁移壳层仲裁/弹窗栈） |
| `ChahuProject/chahu-render-debugger` | `4c44fc4` | `29` / `13`（中文） | `58` / `23` | `0` | `0` | **中** | **低–中**（集中在 `焦点与热键.rs`、`mod.rs`、2 处 `sub_focus_order`） |
| `pengj-env` | `ae43873` | `1` / `0` | `1` / `0` | `0` | `0` | **极低** | **近乎零**（仅 `scene.rs:1008` 一行 `focused: false`） |
| `unbound-installer` | `7ddd42f` | `0` / `0` | `0` / `0` | `0` | `0` | **零** | **零**（未触及任何焦点 API） |

---

## 2. `DuntingProject/dunting` 深度盘点

### 2.1 `unbound-ui` 焦点 API 调用点量化统计（`dunting/src/`）

> 说明：`dunting/tests/` 下 3 个集成测试文件焦点命中为 `0`；所有测试命中均位于 `dunting/src/外壳/测试/` 及各模块内 `#[cfg(test)]`。

| API / 符号类别 | 生产代码（全 `src/`） | 其中生产代码（`src/外壳/`） | 测试代码（`src/`） | 合计 | 备注 |
| :--- | :---: | :---: | :---: | :---: | :--- |
| `ctx.focused` **写入** (`=`) | **70** | 70 | 15 | 85 | 绕过或双写 `request_focus`/`request_blur` |
| `ctx.focused` **读取** (`==`/`!=`/表达式) | **50** | 50 | 22 | 72 | 含 16 处设置控件聚焦态防回写守卫 |
| `ctx.request_focus` | **8** | 8 | 1 | 9 | 全部与 `ctx.focused = Some(...)` 成对双写 |
| `ctx.request_blur` | **14** | 14 | 7 | 21 | 全部与 `ctx.focused = None` 成对双写 |
| `ctx.is_focused_text_editable()` | **1** | 1 | 2 | 3 | 仅 `热键与按键.rs:966` 1 处且需地址栏特判 |
| `ctx.focus_visible` | **2** | 2 | 2 | 4 | 即时过滤框唤起时手动强制置 `true` |
| `ctx.window_focused` | **1** | 1 | 4 | 5 | 标题栏聚焦视觉传递（`外壳/视图构建.rs:1285`） |
| `FocusCause` | **8** | 8 | 2 | 10 | `Pointer` / `Keyboard` / `Programmatic` / `TextEntry` |
| `unbound_input::FocusGroup` / `register_focus_group` | **0** | 0 | 0 | 0 | **完全未被使用** |
| `Workspace::LayoutMutation::FocusGroup` | **5** | 5 | 4 | 9 | 工作区标签组焦点（非 roving tabindex） |
| `ModalDesc::focus_scope` | **4** | 0 | 0 | 4 | `通用弹窗视图.rs`（3）+ `文件权限门禁视图.rs`（1） |
| `address_bar_state.handle_blur()` | **2** | 2 | 0 | 2 | 地址栏跨窗格/点击外部失焦 |
| `address_bar_state.search_focused` | **9** | 9 | 18 | 27 | 地址栏内联搜索框独立焦点布尔位 |
| `runtime.focus()` / `focus_node()` | **0** | 0 | 10 | 10 | 仅测试驱动使用 |
| 非 `ctx` 控件/状态 `.focused` | **7** | 5 | 67 | 74 | `ControlState::focused` 等 |
| **合计（`unbound-ui` 焦点 API 命中）** | **176** | **170** | **144** | **320** | （注：不含 `Workspace::FocusGroup` 5/4 为 171/140） |
| **广义焦点相关代码行（含中文 `焦点`/`聚焦`/`失焦`）** | **972** | **742** | **3,211** | **4,183** | 含工作区窗格焦点路由、胶片焦点、隐私失焦宽限等 |

### 2.2 按真实业务痛点模式分类统计（生产代码）

将 `dunting/src/` 生产代码中的核心焦点 API 调用（`ctx.focused` 写 70 / 读 50、`request_focus` 8、`request_blur` 14、`is_focused_text_editable` 1、`focus_visible` 2、`focus_scope` 4、`handle_blur` 2、`search_focused` 9、`Workspace::FocusGroup` 5）按真实业务痛点归为 **6 大模式**：

| 痛点模式 | `ctx.focused` 写 | `ctx.focused` 读 | `request_focus` | `request_blur` | 其他关键焦点 API | 代表性源码位置 |
| :--- | :---: | :---: | :---: | :---: | :--- | :--- |
| **A. 模态弹窗 / 覆盖层 / 命令面板焦点拦截、锁定与恢复** | **44** | 6 | 3 | 0 | `focus_scope`(4) | `外壳/工作区/弹窗与关窗.rs:775-1408,1767-2369`、`外壳/文件浏览/动作路由.rs:767-769,2419-2656`、`外壳/工作区/热键与按键.rs:1194-1259`、`外壳/事件归约/查看器与画布交互辅助.rs:1178,1208`、`通用弹窗视图.rs:633-707`、`文件权限门禁视图.rs:115` |
| **B. 地址栏容器聚焦 vs 编辑态二次仲裁** | **11** | 8 | 3 | 8 | `handle_blur`(2)、`search_focused`(9) | `外壳/工作区/热键与按键.rs:955-977,1284-1344,4213-4215`、`外壳/事件归约/指针与点击.rs:956-1034,1617-1727`、`外壳/文件浏览/动作路由.rs:1112-1138,1240-1260,1380-1387`、`外壳/文件浏览/导航与地址栏.rs:482`、`外壳/工作区/标签与右键命中.rs:1183-1188` |
| **C. 瞬态控件折叠 / 隐藏 / 切页 / 框选互斥后的失焦兜底** | **11** | 10 | 2 | 6 | `focus_visible`(2) | `外壳/文件浏览/命令栏与详情动作.rs:115-118,1882-1908,2306-2309`、`外壳/文件浏览/动作路由.rs:678-680,2832-2848`、`外壳/文件浏览/增强交互动作.rs:1684-1686,2420-2513`、`外壳/事件归约/拖拽与拖放.rs:2331-2333`、`外壳/事件归约/指针与点击.rs:1795-1798`、`外壳/扩展与运维/设置中心动作.rs:289-291`、`外壳/扩展与运维/扩展中心动作.rs:79-80` |
| **D. 全局热键、右键与 IME 的文本输入态仲裁** | **0** | 8 | 0 | 0 | `is_focused_text_editable`(1) | `外壳/工作区/热键与按键.rs:950-1029,1371,1635-1649,1778,2003`、`外壳/事件归约/键盘与右键菜单.rs:90-135` |
| **E. 受控设置控件 / 异步数据面聚焦防回写守卫** | **0** | 17 | 0 | 0 | — | `外壳/工作区/热键与按键.rs:281-282,670-858`、`外壳/扩展与运维/数据面与多窗控制面.rs:1276` |
| **F. 跨区 / 多窗格工作区焦点同步（与控件焦点割裂）** | **4**（切页清焦） | 1 | 0 | 0 | `Workspace::FocusGroup`(5) + `聚焦内容所在标签组`(25) | `外壳/工作区/动作路由.rs:270-285`、`外壳/工作区/弹窗与关窗.rs:2521-2643`、`外壳/隐私与后台小岛.rs:778`、`外壳/扩展与运维/数据面与多窗控制面.rs:682`、`外壳/事件归约/指针与点击.rs:445-2721` |
| **生产代码合计** | **70** | **50** | **8** | **14** | — | — |

---

### 2.3 六大痛点模式深度解剖

#### 模式 A：模态弹窗 / 覆盖层 / 命令面板的焦点拦截、锁定与恢复（占 `ctx.focused` 写入的 62.9%）

- **典型位置**：
  - `外壳/工作区/弹窗与关窗.rs:1405-1408`（`锁定弹窗焦点`）：
    ```rust
    pub(crate) fn 锁定弹窗焦点(ctx: &mut AppContext, node: u64) {
        ctx.focused = Some(node);
        ctx.request_focus = Some((node, unbound_input::FocusCause::Keyboard));
    }
    ```
  - `外壳/工作区/弹窗与关窗.rs:1190-1279`：手写 `Tab` / `Shift+Tab` / `Left` / `Right` 在删除弹窗按钮列表之间取模循环，再调用 `锁定弹窗焦点`。
  - `外壳/工作区/弹窗与关窗.rs:775-954, 1547-1810, 2239-2369`：弹窗任意按钮点击或关闭路径中出现 **20+ 处重复的 `ctx.focused = None;`**，只为防止关闭后残留旧焦点。
  - `外壳/工作区/热键与按键.rs:1192-1196, 1258-1259`：命令面板关闭时手动 `if ctx.focused == Some(ui_key!("command_palette_search")) { ctx.focused = None; }`。
  - `外壳/事件归约/查看器与画布交互辅助.rs:1177-1209`：空格沉浸覆盖层内悬浮信息面板的标签输入框，点击时手动 `ctx.focused = Some(node)`，提交后手动 `ctx.focused = None`。
- **核心痛点**：
  1. `ModalDesc::focus_scope` 仅在 2 个视图文件（`通用弹窗视图.rs:645,707`、`文件权限门禁视图.rs:115`）配置了极少数弹窗，且**没有自动初始焦点策略（如高危动作强制落取消按钮）、没有内置焦点保存/恢复栈、也没有模态按键循环**，导致业务层在 `弹窗与关窗.rs` 里写了上千行手动焦点管理代码。
  2. **双写反模式**：由于事件归约阶段若仅写 `ctx.request_focus`，当前帧后续逻辑（如同一帧内的 `是否处于文本输入态` 或按键分派）看到的 `ctx.focused` 仍是旧值；而若仅写 `ctx.focused`，下一帧 `FocusManager` 又可能因未收到请求而不同步/丢失 `focus_visible`。因此 `dunting` 被迫在 **8 处**同时双写 `ctx.focused = Some(k)` + `ctx.request_focus = Some((k, ...))`（以及 **14 处**同时双写 `ctx.focused = None` + `ctx.request_blur = true`）。

#### 模式 B：地址栏容器聚焦 vs 编辑态二次仲裁

- **典型位置**：
  - `外壳/工作区/热键与按键.rs:955-977`：
    > 注释原文：`地址栏由壳层受控的 视图.address_bar_state 驱动，其内部非受控 widget_state 可能在 AddressBarDesc::handle_key(Ctrl+L) 预置 editing = true；若直接信任 ctx.is_focused_text_editable() 会误判为已处于文本输入态并截断壳层 1b. Ctrl+L / Alt+D。`
  - `外壳/事件归约/指针与点击.rs:953-992, 1009-1034, 1610-1669, 1720-1732`：每次点击/指针按下都必须遍历所有分屏窗格的 `browser_views`，逐一调用 `address_bar_state.handle_blur()` 或 `outside_dismiss()`，再手工比对 `ctx.focused` 是否等于地址栏主键、键盘下拉节点或快捷键气泡节点，然后双写 `ctx.focused = None; ctx.request_blur = true;`。
  - `外壳/工作区/标签与右键命中.rs:1183-1188`：打开地址栏右键菜单时，还要靠 `文本菜单保活ID`（`指针与点击.rs:1001-1015`）显式豁免本次失焦，防止弹出菜单把地址栏选区清空。
- **核心痛点**：
  1. **单一 `u64` 节点键无法表达“复合控件的容器聚焦态 vs 子编辑态”**：`AddressBar` 面包屑态可获焦，但此时不应拦截全局热键；只有进入 `editing` 或 `search_focused` 才是真正的文本输入态。
  2. **控件内部受控状态与 `FocusManager` 脱节**：`address_bar_state` 维护了 `editing` / `search_focused` / `dropdown_open` 三个内部状态，`FocusManager` 感知不到，导致外部点击、ESC、路径提交、右键菜单保活全部要在壳层手写“四重同步”。

#### 模式 C：瞬态控件折叠 / 隐藏 / 切页 / 框选互斥后的失焦兜底

- **典型位置**：
  - `外壳/文件浏览/动作路由.rs:2830-2848`（`清除文件浏览残留文本焦点`）：点击文件列表条目时，必须手写排除模态弹窗和 5 个重命名输入框，再强制 `ctx.focused = None`，防止此前留在检查器、过滤框、地址栏或扁平控制栏的焦点吞掉后续 `Enter` 打开动作。
  - `外壳/文件浏览/命令栏与详情动作.rs:115-118, 1882-1908, 2306-2309`：即时过滤浮层打开时三写 `request_focus` + `focused` + `focus_visible = true`；清空/关闭/启动框选（`拖拽与拖放.rs:2331-2333`）/执行工作台指令（`增强交互动作.rs:1684-1686`）时，四处重复 `if ctx.focused == Some(即时过滤输入框键(cid)) { ctx.request_blur = true; ctx.focused = None; }`。
  - `外壳/文件浏览/增强交互动作.rs:2420-2513`：扁平模式控制栏 3 个数字输入框需手动记录上一帧焦点以模拟 `on_blur` 自动提交。
  - `外壳/扩展与运维/设置中心动作.rs:289-291`、`外壳/扩展与运维/扩展中心动作.rs:79-80`、`外壳/事件归约/指针与点击.rs:1795-1798`：关闭搜索下拉或清空搜索时手动清焦。
- **核心痛点**：
  1. 当非输入类区域（文件卡片、画布、空白处）被点击，或瞬态浮层（即时过滤、下拉菜单）卸载/折叠时，框架没有统一的“点击非焦点保持区自动 blur 文本焦点”与“节点卸载同帧失焦并派发 `on_blur` 回调”语义，导致每个业务动作都要重复写失焦兜底。

#### 模式 D：全局热键、右键与 IME 的文本输入态仲裁

- **典型位置**：
  - `外壳/工作区/热键与按键.rs:989-1005`：在 `ctx.is_focused_text_editable()` 之后，仍硬编码了 **13 个** 文本输入框节点键白名单（`文件筛选框键`、`即时过滤输入框键`、`检查器标签输入框键`、3 个平铺输入框、`fb_rename_single_input`、`command_palette_search`、`键_搜索_设置`、`键_热键搜索框`、`键_新建标签输入框`、`键_通用弹窗输入框`、`键_搜索_扩展中心`）。
  - `外壳/工作区/热键与按键.rs:1635-1649`：空格覆盖层响应键盘右键（`Apps` / `Shift+F10`）前，又手写了第二套文本聚焦探测，直接深入 `ctx.state_store().get::<TextEditState / TextAreaState / PasswordBoxState>(id)`。
  - `外壳/事件归约/键盘与右键菜单.rs:90-135`：为了同步 IME 候选框位置，又手写了第三套穷举表（遍历地址栏 + 7 类输入框键查 `ctx.text_input_value(聚焦键)` 计算光标矩形）。
- **核心痛点**：
  - `ctx.is_focused_text_editable()` 既对复合控件（地址栏）有**假阳性**，又对尚未首帧入 `state_store` 或受控文本控件有**假阴性**，逼迫业务层在热键仲裁、键盘右键、IME 同步三处各自维护一份极易遗漏的硬编码白名单。

#### 模式 E：受控设置控件 / 异步数据面“聚焦防回写”守卫

- **典型位置**：
  - `外壳/工作区/热键与按键.rs:281-282, 670-858`（`同步标签栏与设置控件状态`）：**16 处**重复判断 `ctx.pressed == Some(键) || ctx.focused == Some(键)`，用于决定是否将控件值回写到设置文档（涵盖 13 个滑块、HEX 输入框、拾色器）。
  - `外壳/扩展与运维/数据面与多窗控制面.rs:1276`：后台异步数据回传时检查 `if ctx.focused != Some(页码输入键)`，防止覆盖用户正在输入的页码。
- **核心痛点**：
  - 属于合理的只读焦点查询场景，说明重构焦点架构时**必须保留轻量级只读查询 API**（如 `ctx.is_focused(key)` / `ctx.focused_key()`），避免破坏这 17 处同步守卫。

#### 模式 F：跨区 / 多窗格工作区焦点同步（与控件焦点完全割裂）

- **典型位置**：
  - `外壳/工作区/动作路由.rs:270-285`（`聚焦内容所在标签组`）被调用 **25 次**（遍布 `指针与点击.rs`、`拖拽与拖放.rs`、`标签与右键命中.rs`、`文件浏览/动作路由.rs`、`视觉辅助事件.rs`、`画布.rs`、`热键与按键.rs`），内部发送 `布局变更请求::FocusGroup { group_id }`。
  - `动作与状态/视图瞬态.rs:2868-2962`：`focused_content_id()` / `focused_browser_content_id()` / `focused_viewer_content_id()` 维护一套独立于 `FocusManager` 的“逻辑聚焦窗格”语义；热键路由（`热键与按键.rs:1890-2092`）全部基于这套逻辑窗格焦点做层级分派。
  - 切页或新建标签时（`弹窗与关窗.rs:2521, 2617`），必须额外手动 `ctx.focused = None` 清掉上一个窗格残留的控件焦点。
- **核心痛点**：
  - `unbound-workspace` 的 `focused_group_id` 与 `unbound-input` 的 `FocusManager::focused` 之间**没有任何框架级绑定/Scope 映射**；且 `unbound_input::FocusGroup`（roving tabindex）在全仓使用率为 **0**，说明当前抽象与真实多窗格/跨区导航（如 F6 区域切换、窗格焦点记忆与自动失焦）存在显著错位。

---

## 3. 其余三个下游仓库扫描与迁移成本评估

### 3.1 `ChahuProject/chahu-render-debugger`（次级焦点使用者）

`chahu-render-debugger` 仅在 `launcher/` 子仓使用 `unbound-ui`（其余 `backend/renderer-cef` 的 `set_focus` / `get_focus_handler`、`实验/云母闪烁测试` 的 Tauri `WindowEvent::Focused` 及 HTML CSS `:focus` 均非 `unbound-ui` 依赖）。

#### API 使用清单与量化统计

| `unbound-ui` 焦点 API | 生产代码 | 测试代码 | 合计 | 代表性源码位置与用途 |
| :--- | :---: | :---: | :---: | :--- |
| `ctx.focused` 读取 | 9 | 0 | 9 | `launcher/src/ui/全局壳层/焦点与热键.rs:46,62,63,87,114`、`launcher/src/ui/mod.rs:692,894`、`命令总线/mod.rs:209`、`页签条.rs:189` |
| `ctx.focused` 写入 | **0** | 0 | **0** | 严格未直接修改 `ctx.focused` |
| `ctx.request_focus` | 8 | 1 | 9 | `焦点与热键.rs:68,78,90,100,124`、`启动预设闭环.rs:321`、`组件库管理.rs:518`、`着色器包工作台.rs:750` |
| `ctx.request_blur` | 3 | 0 | 3 | `焦点与热键.rs:80,102,126`（浮层关闭且无前焦点时清焦） |
| `FocusCause` | 18 | 3 | 21 | `Pointer` / `Keyboard` / `Programmatic` |
| `out.sub_focus_order` | 2 | 0 | 2 | `主框架渲染.rs:193-195`、`页签条.rs:138-140`（重写子控件焦点键映射） |
| `out.focusable` | 3 | 0 | 3 | `非模态浮层.rs:42,66`、`快捷键控件与视图.rs:120`（显式关闭浮层可聚焦性） |
| `ControlState.focused` | 2 | 0 | 2 | `页签条.rs:122-123`、`扩展覆盖层视图.rs:85` |
| `AlertFocus` / `initial_focus` | 2 | 0 | 2 | `着色器包工作台.rs:16,557`（断言破坏性弹窗初始焦点为 `Cancel`） |
| `ContextMenu` `return_focus` | 2 | 0 | 2 | `路由与状态.rs:1776,1780`（透传右键菜单关闭后焦点恢复目标） |
| 控件内部 `focused_row` / `focused_index` | 9 | 0 | 9 | `虚拟网格适配.rs:218,257`、`跑分管理.rs:250`、`调试会话页.rs:539,727-744,1061-1064` |
| `runtime.focus().focused()` / `focus_node()` | 0 | 19 | 19 | `launcher/tests/global_shell_and_p0_commands.rs` 等 6 个集成测试文件 |
| **合计** | **58** | **23** | **81** | — |

#### 痛点共性与迁移成本评估

- **与 `dunting` 高度一致的三大框架缺口**：
  1. **手写浮层焦点保存/恢复栈**：`launcher/src/ui/全局壳层/焦点与热键.rs:60-129` 为 L6 命令面板、L4 右侧抽屉、L7 模态弹窗分别维护 `state.壳层焦点栈.{命令面板前焦点, 抽屉前焦点, 弹窗前焦点}`，并在开关时成对调用 `request_focus` / `request_blur`。
  2. **未信任 `is_focused_text_editable()`**：`焦点与热键.rs:46-57` 与 `launcher/src/ui/mod.rs:894-900` 两处手写 `text_input_value` + `autocomplete_value` + `hotkey_input_text` + 4 个硬编码节点键判断（既用于热键拦截，也用于 IME 光标区同步）。
  3. **组件子键重写**：`主框架渲染.rs:193-195` 与 `页签条.rs:138-140` 需手动遍历修改 `out.sub_focus_order` 以对齐业务路由键。
- **Breaking Change 迁移成本**：**低–中（约 0.5 人日）**。所有运行时焦点变更集中在 `焦点与热键.rs` 单个文件，且零直接写 `ctx.focused`，若框架将 `ctx.focused` 改为只读方法并内置浮层焦点栈，`chahu` 反而可净删约 60 行胶水代码。

### 3.2 `pengj-env`

- **依赖范围**：`crates/pengj-env-ui`（共 24 个 `.rs` 文件；不含其 `submodules/unbound-ui` 子模块）。
- **焦点 API 命中**：仅 **1 处**——`crates/pengj-env-ui/src/scene.rs:1008` 在构造 `ControlState` 时静态写死 `focused: false`。
- **复杂度与迁移成本**：**极低 / 近乎零**。若 `ControlState` 字段保持兼容，完全无需改动；即使调整字段，单点修改即可完成。

### 3.3 `unbound-installer`

- **依赖范围**：`crates/unbound-installer-ui`（依赖 `unbound-app`、`unbound-widgets` 等，共 34 个 `.rs` 文件）。
- **焦点 API 命中**：**0 处**（生产与测试均未调用任何 `focused`、`request_focus`、`request_blur`、`FocusCause`、`FocusGroup`、`focus_scope` 等 API）。
- **复杂度与迁移成本**：**零**。

---

## 4. 框架架构启示：哪些能力可批量消解下游补丁

结合 `dunting` 与 `chahu-render-debugger` 的共性痛点，如果 `unbound-ui` 焦点架构提供以下 **6 项原生能力**，可一次性消解 `dunting` 外壳层 **70 处 `ctx.focused` 直写中的 65+ 处（>92%）**，并同步消除 `chahu` 的手写焦点栈与文本输入探测：

| 序号 | 建议框架能力 | 可批量消解的下游痛点 | 预计消解规模 |
| :---: | :--- | :--- | :--- |
| 1 | **收口焦点写入通道 + 同帧状态可见性**（将 `ctx.focused` 变为只读查询 `ctx.focused_key()`，并让 `ctx.focus(key, cause)` / `ctx.blur()` 在同一帧内即时反映到查询与仲裁，彻底取代“双写 `focused` + `request_focus/blur`”） | 根治 `dunting` 中 70 处直写 `ctx.focused` 与 22 处双写反模式，消除事件归约同帧读脏值问题 | 消除 `dunting` **70 处直写** + **22 处双写** |
| 2 | **声明式 Overlay / Modal Focus Scope 栈（含初始焦点策略、Tab/方向键陷阱与关闭自动还原）**（支持 `InitialFocusPolicy::SafeCancel` / `FirstInput` / `Node(key)`，打开自动入栈保存前焦点，关闭自动退栈还原且按存活校验回退） | 消解 `dunting` 模式 A（弹窗/命令面板/覆盖层）与 `chahu` `壳层焦点栈`（L4 抽屉 / L6 命令面板 / L7 弹窗） | 消除 `dunting` **44 处写 + 100+ 行按键循环**、`chahu` **~60 行焦点栈** |
| 3 | **统一的“活跃文本输入语义”与自动 IME 光标区同步**（区分“控件容器聚焦”与“文本编辑子态活跃”，允许复合控件如 `AddressBar` 显式声明当前是否处于 `TextEditing`，并由框架自动驱动 `is_text_input_active()` 与 IME 光标矩形上报） | 消解 `dunting` 模式 B/D（绕过 `is_focused_text_editable`、13 键硬编码白名单、4 种 `state_store` 探测、IME 光标穷举）与 `chahu` 两处文本/IME 重复判断 | 消除 `dunting` **3 套白名单/探测** + `chahu` **2 套重复判断** |
| 4 | **点击空白/非聚焦保持区自动失焦 + 节点卸载同帧 `on_blur` 生命周期**（支持为上下文菜单声明 `keep_focus_owner` 保活锚点，避免弹出右键菜单时误清编辑区选区） | 消解 `dunting` 模式 B/C（外部点击遍历 `handle_blur`、即时过滤关闭/框选清焦、`清除文件浏览残留文本焦点`、扁平输入框手写失焦提交、右键菜单保活特判） | 消除 `dunting` **22 处手写失焦兜底** |
| 5 | **工作区 Pane / Region Focus Scope 与焦点记忆（含 F6 跨区循环）**（将 `unbound-workspace` 窗格焦点与 `FocusManager` Scope 联动，切页/切窗格自动清理失活窗格内残留文本焦点并按窗格记忆最后聚焦控件；重新审视零使用的 `unbound_input::FocusGroup`） | 消解 `dunting` 模式 F（25 处手动 `聚焦内容所在标签组` 后的控件失焦脱节、切页清焦补丁），并明确零使用的 `FocusGroup` 演进方向（合并为 Region/Roving Scope 或废弃重构） | 统一两套焦点真源，消除切页残留焦点类 Bug |
| 6 | **保留轻量只读焦点查询 API（`ctx.is_focused(key)` / `ctx.focused_key()`）** | 保障 `dunting` 模式 E（17 处设置控件/异步数据面聚焦防回写守卫）与 `chahu` 网格/表格聚焦判断平滑迁移 | 保障低迁移成本，避免过度破坏只读调用方 |
