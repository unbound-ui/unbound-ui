# `unbound-ui` 分层避让（ADR-0063）与 `dunting` `AvoidanceLayoutDag` 现状及收编缺口调研

- **调研工单**：`unbound-ui/unbound-ui#1095`
- **调研日期**：2026-12-10
- **一手源码基线**：
  - `unbound-ui`：`docs/adr/0063-layered-avoidance-and-idle-auto-hide.md`、`crates/unbound-widgets/src/avoidance.rs`、`crates/unbound-widgets/src/overlay.rs`、`crates/unbound-app/src/overlay_manager.rs`、`crates/unbound-app/src/lib.rs`
  - `dunting`（主仓与 `dunting-main` 一致）：`src/视口公共/避让求解器.rs`、`docs/adr/0049-viewer-layered-avoidance-and-idle-auto-hide.md`、`docs/adr/0060-floating-fluent-canvas-chrome-and-draggable-avoidance.md`、`src/查看器/覆盖层宿主.rs`、`src/查看器/设置弹窗.rs`、`src/查看器/信息面板.rs`、`src/单图查看视图.rs`、`src/视口公共/画布适配器.rs`

---

## 核心结论摘要

1. **`unbound-ui` 当前避让求解器仅实现“刚性位移 + 最小重叠回退”两级能力**：`LayeredAvoidanceSolver` 严格保持输入矩形宽高不变，尚无“尺寸弹性压缩至 `min_size`”、“形态降级”与“按节点溢出挂起/自动隐藏”能力；且 `AvoidanceOffsetAnimator` 仅插值位移 `Vec2`、在两仓生产代码中的调用数为 **0**。
2. **`dunting` 的 `AvoidanceLayoutDag` `L0–L5` 降级阶梯已成空壳**：在 ADR-0049 迁移至上游 `LayeredAvoidanceSolver` 后，`L3CollapseInfoPanel` 与 `L4HideNavigatorHud` 已无可达路径，`L2Compact` 退化为 `overlap_count > 0` 的事后状态标签；同文件内同时残留 5 套绕开 `LayeredAvoidanceSolver` 的手写避让函数，而右侧 `380dp` 快捷键速查与设置弹窗被迫在 4 个文件里硬编码 `底边距 = 72.0` 来手动避让正交 `CHROME` 层的底部浮岛。
3. **浮层编排与避让求解存在系统级割裂**：`OverlayManager` / `OverlayStack` / `OverlayHub` 与 `LayeredAvoidanceSolver` 零引用、零耦合；瞬态弹层缺少互斥组（Exclusive Group）；`place_anchored_popup` 与 `place_adaptive_popup` 仅做单点局部视口钳制而不感知全局障碍；业务侧为躲避 `prune_anchors` 甚至引入了自锚定 Hack。
4. **演进为“四级渐进退让阶梯（滑移换边 → 压缩至 `min_size` → 形态降级 → 挂起/自动隐藏）”性能可控，但必须前置有状态滞回（Hysteresis）**：典型 HUD 规模（$k \le 10$）下扩展求解仍为微秒级（$< 30\,\mu\text{s}$），真正风险不在算力而在临界视口缩放或内容动态变高时的乒乓震荡，需通过双阈值滞回带、单向期望尺寸输入、换边粘性惩罚与虚拟恢复探测（probe）消除回环。

---

## 一、`unbound-ui` `avoidance.rs` 与 ADR-0063 深度剖析

### 1.1 ADR-0063 设计契约

依据 `docs/adr/0063-layered-avoidance-and-idle-auto-hide.md`（L1–36），上游框架确立了三条核心不变量：

- **正交避让层（L16–17）**：`AvoidanceLayerId` 与五段式 `ZBand` 严格正交；同层按 `priority` 降序 + `AvoidanceRole`（`Fixed` / `Movable`）避让，跨层完全零干扰。
- **最小重叠回退、绝不擅自隐藏（L18、L29）**：空间不足时依次尝试首选位 → 方向偏好滑移 → 镜像换边 → 最小重叠面积落位（`overlapped = true`），明确否决了由框架强制隐藏低优先级节点。
- **临时偏移与隐藏态占位（L19–21、L30）**：求解仅输出相对 `desired_rect` 的临时渲染偏移（配合 `AvoidanceOffsetAnimator` 平滑归位，不覆写用户持久化坐标）；空闲自动隐藏态默认 `keeps_footprint_when_hidden = true`，防止兄弟控件随鼠标静止/晃动来回跳动。

### 1.2 核心数据结构盘点

| 类型 / 符号 | 位置（`crates/unbound-widgets/src/avoidance.rs`） | 核心字段与职责 | 扩展四级退让的当前缺口 |
| :--- | :--- | :--- | :--- |
| `AvoidanceLayerId(u32)` | L28–44 | 内置 `CHROME(0)` / `POPUP(1)` / `OVERLAY(2)` 及 `custom(u32)` | 无跨层“安全保留带/排除区”语义 |
| `AvoidanceRole` | L47–54 | `Fixed`（不动，仅钳制） / `Movable`（让位） | 缺少与 `OverlayManager` 绑定的瞬态/常驻角色映射 |
| `AvoidanceItem` | L79–182 | `id`, `layer`, `priority`, `role`, `desired_rect`, `preferred_directions: [AvoidanceDirection; 4]`, `min_gap`, `hidden`, `keeps_footprint_when_hidden` | **无 `min_size`、无降级形态表（`variants`）、无溢出策略（`OverflowPolicy`）** |
| `AvoidanceLayoutConfig` | L186–223 | `safe_area: Rect`, `default_gap: f32` | 仅单矩形安全区，不支持多块外部排除区 |
| `AvoidanceSolvedItem` | L227–244 | `desired_rect`, `resolved_rect`, `offset`, `displaced`, `overlapped`, `overlap_area` | **无压缩标记、无命中形态索引、无挂起（`suspended`）状态** |
| `AvoidanceOffsetAnimator` | L371–457 | `offsets: HashMap<u64, Vec2>`, `speed: f32`（默认 `16.0`） | **仅插值位移 `Vec2`，不支持宽高插值；两仓生产代码 0 调用** |
| 辅助原语 | L828–1164 | `EdgeAnchor` / `EdgeAnchoredOffset`（8 锚点 + 8dp 磁吸）、`FloatingRailDrawerLayout`（自动判向 + 耦合 `union_rect`）、`build_draggable_avoidance_item`（拖拽态 `Fixed` + `DRAGGING_AVOIDANCE_PRIORITY = 10_000`） | 拖拽中缺少轴分离切线绕行与贴边约束原语（仍在 `dunting`） |

### 1.3 求解算法与复杂度分析

`LayeredAvoidanceSolver::solve`（`avoidance.rs:298–364`）与 `solve_movable_item`（`avoidance.rs:571–658`）的执行流程如下：

1. **分桶与排序（L302–320）**：过滤 `!item.participates()`（空/非有限矩形，或 `hidden && !keeps_footprint_when_hidden`），按 `AvoidanceLayerId` 分桶；桶内按 `(priority DESC, role_rank(Fixed=1 > Movable=0) DESC, input_idx ASC)` 稳定排序，复杂度 $O(k \log k)$（$k$ 为单层节点数）。
2. **`Fixed` 节点处理（L327–333）**：执行 `clamp_rect_to_safe_area` 并计算与已落位节点的 `total_overlap_area`。
   - **细节隐患**：`clamp_rect_to_safe_area`（L482–495）**只钳制 `origin`，绝不缩小 `w/h`**；当节点本身宽/高大于 `safe_area` 时，右边或底边仍会溢出安全区，且后续 `fits_inside_safe_area`（L497–504）会恒返回 `false`。
3. **`Movable` 节点求解（L571–658）**：设当前层已落位 $m$ 个节点（`placed: Vec<(Rect, f32)>`）：
   - **步骤 1（首选位快路径，L579–581）**：若 `base` 无冲突直接落位，耗时 $O(m)$。
   - **步骤 2（方向偏好候选生成，L588–599）**：遍历 4 个方向：
     - 1 次 `iterative_slide`（L548–569）：最多 4 步，每步线性扫描 `placed` 找首个冲突障碍并沿 `dir` 推出，单方向 $O(4m)$；
     - 遍历全部 $m$ 个已落位障碍，生成贴边候选 `direct` 与安全区钳制候选 `clamped_direct`，共 $2m$ 个候选。
   - **步骤 3（镜像与四角候选，L601–615）**：生成水平镜像、垂直镜像、对角镜像与安全区四角共 7 个候选（`dir_rank = 4`）。
   - **候选集规模**：$C(m) = 4 \times (1 + 2m) + 7 = 8m + 11$。
   - **步骤 4（无冲突最优选择，L618–641）**：遍历 $C(m)$ 个候选，逐个执行 `fits_inside_safe_area` + `has_any_conflict`（$O(m)$），按 `(distance_sq ASC, dir_rank ASC)` 选出最近无冲突解，复杂度 $O(m^2)$。
   - **步骤 5（最小重叠回退，L644–657）**：仅当步骤 4 无解时，再遍历 $C(m)$ 个候选计算 `total_overlap_area`（$O(m)$），按 `(overlap_area ASC, distance_sq ASC)` 选出最小重叠解，复杂度 $O(m^2)$。
4. **整体复杂度**：单层 $k$ 个节点最坏时间复杂度为：
   $$T(k) = O(k \log k) + \sum_{m=0}^{k-1} O\big((8m+11)\cdot m\big) = O(k^3)$$
   空间复杂度为 $O(k)$（每节点临时 `candidates` 向量长 $8m+11$）。
   - **实际开销**：在典型桌面 HUD 场景（$k \le 10$），最坏每帧约 $2{,}600$ 次轻量浮点 AABB 比较，耗时 $< 15\,\mu\text{s}$；若单层节点数异常膨胀至 $k \ge 50$，比较次数会突破 $10^6$ 量级，届时才需空间索引或候选去重。

### 1.4 `AvoidanceOffsetAnimator` 现状与局限

`AvoidanceOffsetAnimator`（`avoidance.rs:371–457`）采用帧率无关指数阻尼 `alpha = 1.0 - (-dt * speed).exp()`（`dt` 钳制至 `0.25s`，收敛阈值 `0.25dp`），支持 `reduced_motion` 瞬切。实证发现三处关键局限：

1. **仅支持平移偏移**：缓存类型为 `HashMap<u64, Vec2>`，`animated_rect_of`（L449–451）仅做 `desired_rect.translate(offset)`，**无法平滑过渡压缩或形态降级引起的宽高变化**。
2. **新节点无入场过渡**：L423 `self.offsets.entry(item.id).or_insert(target)` 会让新加入求解的节点直接瞬移到目标偏移。
3. **两仓生产代码 0 调用**：全仓检索显示，`AvoidanceOffsetAnimator` 虽经 `unbound-app::prelude`（`crates/unbound-app/src/prelude.rs:290`）与 `dunting/src/视口公共/避让求解器.rs:22` 重新导出，但除 `avoidance.rs:808` 单元测试外**无任何生产调用点**，目前避让位移全部为硬切跳变。

### 1.5 扩展四级渐进退让阶梯的改造点与性能评估

为承接“**L1 滑移换边 → L2 弹性压缩至 `min_size` → L3 形态降级 → L4 溢出策略（`OverlapFallback` vs `Suspend`/`AutoHide`）**”，建议在 `avoidance.rs` 做如下向后兼容扩展：

| 扩展能力 | 数据结构改造 | 求解算法插入点 | 复杂度与性能影响 |
| :--- | :--- | :--- | :--- |
| **尺寸弹性压缩（`min_size`）** | `AvoidanceItem` 新增 `min_size: Option<Vec2>`（默认 `None` 表示刚性）与 `shrink_axes: ShrinkAxes`（`Width` / `Height` / `Both`） | 插入 `solve_movable_item` 步骤 4 失败后、步骤 5 回退前：在首选位及镜像/滑移锚点处，用已落位障碍裁剪出可用最大宽/高（`avail_w`, `avail_h`），若均 `>= min_size` 则收缩矩形并重检无冲突；同时修复 `clamp_rect_to_safe_area` 允许 `Fixed`/超宽节点在 `min_size` 范围内按 `safe_area` 缩容 | 仅在无冲突刚性滑移失败时触发；候选槽数量 $O(m)$，单节点仍 $O(m^2)$，全层保持 $O(k^3)$，$k \le 10$ 增量 $< 10\,\mu\text{s}$ |
| **可选降级形态（`variants`）** | 新增 `AvoidanceVariant { size: Vec2, min_size: Option<Vec2> }`，`AvoidanceItem` 新增 `degraded_variants: Vec<AvoidanceVariant>`（或 `SmallVec`）；`AvoidanceSolvedItem` 输出 `variant_index: usize` | 当完整形态（含 `min_size` 压缩）无无冲突解时，按序遍历 `degraded_variants`，对每档形态复跑“首选位 → 滑移/镜像 → 弹性压缩”，命中即早停 | 设最大形态档数 $V \le 3$，最坏乘数为 $V\times$（早停使常规宽屏 0 额外开销），$k \le 10$ 仍 $< 30\,\mu\text{s}$ |
| **溢出策略（`OverflowPolicy`）** | 新增 `OverflowPolicy::{OverlapFallback, Suspend}`（默认 `OverlapFallback` 保持 ADR-0063 兼容）；`AvoidanceSolvedItem` 新增 `placement_state: AvoidancePlacementState`（`Full / Shrunk / Degraded(usize) / Overlapped / Suspended`） | 所有形态与压缩均无无冲突解时：若为 `OverlapFallback` 走原步骤 5 最小重叠回退；若为 `Suspend` 则标记 `Suspended`、**不推入 `placed`**，且不占用后续节点空间 | `Suspend` 跳过最小重叠遍历并减少 `placed.len()`，**性能为负开销（更快）**；需注意由上层区分“空间挂起”与“用户手动关闭” |

---

## 二、`dunting` `AvoidanceLayoutDag` 现状与收编边界

核查 `/home/spark/workspace/dunting/src/视口公共/避让求解器.rs` 与 `/tmp/wayfinder-worktrees/dunting-main/src/视口公共/避让求解器.rs`，两版本当前内容**完全一致**（`diff` 为空）。

### 2.1 `AvoidanceLayoutDag` 与 `L0–L5` 降级阶梯的真实状态（注释与实现漂移）

该文件顶部文档（L8–12）与枚举 `AvoidanceDegradationLevel`（L625–638）保留了早期 ADR-0034 的 6 级降级定义：`L0Full` → `L1MirrorFlip` → `L2Compact` → `L3CollapseInfoPanel` → `L4HideNavigatorHud` → `L5MinimalChrome`。但结合 `dunting/docs/adr/0049-viewer-layered-avoidance-and-idle-auto-hide.md`（L17–20）与源码实证，`AvoidanceLayoutDag::solve`（L827–1009）已委托给上游 `LayeredAvoidanceSolver::solve`（L960），导致 **`L0–L5` 实际已退化为空壳**：

- **`L3CollapseInfoPanel` 与 `L4HideNavigatorHud` 为死代码**：`solve` 中从未产出这两个枚举值，`info_panel_collapsed` 在 L1006 硬编码为 `false`，`navigator_hud_visible` 仅反映输入是否启用（L998–1000）。
- **`L5MinimalChrome` 仅在零尺寸视口触发**：仅当 `vw <= 0.0 || vh <= 0.0` 时在 L833 早退返回。
- **`L2Compact` 并未执行任何紧凑缩放**：L991–997 仅根据求解后 `overlap_count > 0` 贴上 `L2Compact` 标签（否则有位移贴 `L1MirrorFlip`，无位移贴 `L0Full`）。
- **唯一真正在执行“压缩 → 隐藏”的逻辑在 DAG 之外**：`求解覆盖层布局`（L1085–1127）为左右侧边翻页按钮手写了独立的高度缩减循环（每次 `h = (h * 0.75).max(min_h)` 降至 `侧边翻页按钮最小高度 = 44.0`，若仍与 `基础结果.rects` 冲突则返回 `None` 隐藏）。

### 2.2 同文件并存的 5 套手写避让旁路

除 `AvoidanceLayoutDag` 外，`src/视口公共/避让求解器.rs` 仍保留 5 套未收编进 `LayeredAvoidanceSolver` 的独立几何函数：

1. `计算任务浮窗避让矩形`（L175–211）：右下角锚定 + 纯向上逐障碍滑移（用于主场景 Chrome 层 `TaskHud`）。
2. `计算底部导航条避让偏移`（L277–318）：仅针对单个底部障碍（播控条）计算垂直上移量。
3. `计算导航胶囊临时避让位置`（L331–427）：拖拽中豁免 + 4 步垂直抬升 + 左右/下方试探（被 `src/单图查看视图.rs:6375` 直接调用）。
4. `轴分离绕行移动`（L434–560）：拖拽浮动面板时先 X 后 Y，遇障沿正交轴切线绕行或贴边钳制。
5. `轴分离贴边约束移动`（L564–621）：先 X 后 Y 碰撞检测，撞击轴保持原坐标实现贴边滑动（被 `src/视口公共/画布适配器.rs` 调用）。

### 2.3 固定障碍、排除项与“快捷键速查手写 `底边距 = 72`”的根因

1. **固定障碍与优先级拓扑（`避让求解器.rs:847–946`）**：
   - `PlaybackBar`：`AvoidanceRole::Fixed`，`priority = 100`（唯一固定障碍）；
   - `InfoPanel`：`Movable`，`priority = 80`，首选 `[Left, Down, Up, Right]`；
   - `ShortcutButtons`：`Movable`，`priority = 60`，首选 `[Up, Left, Right, Down]`；
   - `NavigatorHud`：`Movable`，`priority = 50`，期望 Y 预先扣除 `shortcut_h_hint + gap`，首选 `[Left, Up, Right, Down]`；
   - `NavStrip`：`Movable`，`priority = 40`，首选 `[Up, Left, Right, Down]`。
2. **为何显式排除 `ChromeNodeId::ViewerSettingsPopup`（L6、L158–166、L948–958；`dunting` ADR-0049 L10、L18）**：
   - 设置弹窗属于瞬态弹出面板（`ZBand::Popup`），若纳入 `CHROME` 避让层，用户每次点开右上角设置齿轮都会把底层常驻的信息面板、鸟瞰卡和导航条推得四处乱跑甚至触发窄窗降级。
   - 因此 `AvoidanceLayoutDag::solve` 将其放入正交的 `AvoidanceLayerId::POPUP`（L952–958），在汇总结果时跳过非 `CHROME` 节点（L965–967），且 `count_overlaps`（L803–809）显式过滤 `!节点是否参与避让(id)`。
3. **为何快捷键速查被迫手写 `底边距 = 72.0`**：
   - 源码定位：
     - `src/查看器/覆盖层宿主.rs:110–140`（`当前快捷键速查矩形`，L123 `let 底边距 = if 视口高 > 360.0 { 72.0 } else { 12.0 };`）；
     - `src/查看器/设置弹窗.rs:838–847`（`当前设置弹窗矩形`，L842–843 注释明示：“*正常视口底部预留 72dp 安全区避开底部导航浮岛与右下角快捷键按钮；极矮视口（<=360dp）退回 12dp 最小底边距防溢出*”）；
     - `src/查看器/信息面板.rs:868–872`（`悬浮信息底边距`，同为 `72.0 / 12.0`）；
     - `src/查看器/输入隔离.rs:20`（`覆盖层文档舞台底边距 = 72.0`）。
   - **架构根因**：由于 `POPUP` 层与 `CHROME` 层完全正交（互不避让），而右侧 `380dp` 快捷键速查与设置弹窗需要“视觉上盖在画布上、但不压住底部导航浮岛（高 `56dp` + `12dp` 底距）与右下角 `快捷键 ?` 触发按钮（高 `36dp` + `12dp` 底距）以及全宽视频播控条（`72dp`）”。框架缺乏**跨层共享的底部安全区/排除带（SafeAreaInset / ExclusionZone）**，迫使应用在 4 个文件重复硬编码魔数 `72.0`；更糟的是，`src/单图查看视图.rs:6610–6620` 为单图标签页的快捷键速查写了另一套硬编码（`宽 336`、`高 320`、`底距 54.0`），形成双宿主几何分裂。

### 2.4 通用层回流 vs 业务层保留边界

| 能力项 | 建议归属 | 理由 |
| :--- | :--- | :--- |
| 四级退让（滑移换边 → `min_size` 弹性压缩 → 形态降级 → `OverlapFallback`/`Suspend`） | **回流 `unbound-ui`** | 沉浸式画布、媒体查看器、编辑器、多浮岛工作台的共性几何契约 |
| 拖拽中轴分离切线绕行 / 贴边约束（`轴分离绕行移动`、`轴分离贴边约束移动`） | **回流 `unbound-ui`** | 与 `EdgeAnchoredOffset`、`build_draggable_avoidance_item` 同属浮动面板拖拽基础原语 |
| 跨层安全保留带 / 外部排除区（`ExclusionZone` / 动态 `safe_insets`） | **回流 `unbound-ui`** | 根除业务侧 4 处手写 `底边距 = 72.0` 与双宿主几何漂移 |
| `AvoidanceRectAnimator`（位置 + 尺寸平滑插值并接入帧调度） | **回流 `unbound-ui`** | 补齐当前 `AvoidanceOffsetAnimator` 0 调用且不支持尺寸过渡的缺口 |
| 具体节点枚举、优先级权重（`PlaybackBar=100 > InfoPanel=80 > ...`） | **保留 `dunting`** | 产品信息架构与视觉层级决策 |
| 播控条宽视口对称留槽（`vw >= 1080` 扣 `504dp`，`避让求解器.rs:230–234`）、侧边翻页按钮 `0.32 * 可用高` 公式 | **保留 `dunting`** | 查看器专属视觉比例与交互规则 |
| 业务形态内容（信息面板折叠态 UI、画布 `< 760dp` 收起导轨）与 `ViewerSettings`/`CanvasSettings` 持久化 | **保留 `dunting`** | 业务状态与配置落盘策略 |

---

## 三、`OverlayManager` / `OverlayStack` / `place_anchored_popup` 与避让系统的割裂点及防震荡机制

### 3.1 五大架构割裂点（源码实证）

1. **浮层栈与避让求解器完全零耦合**：
   - `OverlayManager`（`crates/unbound-app/src/overlay_manager.rs:16–23`）封装 `OverlayStack`（`crates/unbound-widgets/src/overlay.rs:1219`）与 `OverlayHub`（`overlay.rs:1827`），负责 Z 序、模态焦点陷阱、外部点击轻关闭、`Esc` 过滤退栈与锚点裁剪。
   - **全仓检索证实**：`overlay_manager.rs`、`overlay.rs` 与 `unbound-app/src/lib.rs` 中**没有任何一处引用 `LayeredAvoidanceSolver` 或 `AvoidanceLayerId`**；反之 `LayeredAvoidanceSolver` 是纯无状态几何函数，感知不到任何活跃弹层。
2. **瞬态弹层缺少互斥组（Exclusive Group），导致同位重叠与手工 `Esc` 旁路**：
   - `OverlayManager::open` / `open_declared`（`overlay_manager.rs:88–146`）与 `OverlayStack::push`（`overlay.rs:1236–1246`）仅按 `entry.node` 做同 ID 原地更新，**没有互斥槽/互斥组概念**。
   - 当用户同时触发多个同区瞬态弹层（如 `dunting` 中右侧 `380dp` 的 `设置弹窗` 与 `快捷键速查`）时，两者同时存在于浮层栈并直接叠压；`dunting` 还不得不在 `src/查看器/覆盖层宿主.rs:3447–3469` 维护一套手写 `处理Esc按键` 硬编码退栈链（`设置弹窗 → 快捷键速查 → 边界确认 → 快捷标签 → 快速放大镜 → 关闭覆盖层`），与框架 `OverlayManager::handle_escape` 双轨并行。
3. **`place_anchored_popup` / `place_adaptive_popup` 仅有单点局部视口视野**：
   - `place_anchored_popup_detailed`（`overlay.rs:155–218`）只检查 `(anchor, popup_size, viewport)` 并做主轴单向翻转 + 视口钳制；
   - `place_adaptive_popup`（`overlay.rs:230–330`）虽引入了 `min_size` 与纵轴自适应收缩（选可用空间更大一侧并按 `best_space.min(natural_h)` 展开），但**仅支持垂直方向（水平方向 L255–258 直接退回 `place_anchored_popup_detailed`）**，且两者均**不接收障碍物集合或动态 `safe_insets`**。
   - `ViewBuilder::popover`（`unbound-app/src/lib.rs:8378–8419`）在构建期单次计算 `bounds = desc.rect()` 并静态写入 `OverlayEntry.bounds`，窗口缩放或同屏 Chrome 变化时无法统一重排。
4. **锚点裁剪触发误杀，逼出业务侧“自锚定 Hack”**：
   - `OverlayManager::sync_declared_overlays`（`overlay_manager.rs:357–408`）通过 `seen_keys` / `hit_owners` 裁剪锚点消失的浮层。当触发按钮因自动隐藏淡出、紧凑态折叠或避让重排短暂缺席时，已打开的弹层会被 `prune_anchors` 静默关闭。
   - 实证：`dunting/src/查看器/覆盖层宿主.rs:8515–8517` 不得不将快捷键速查写为 `OverlayEntry::popover(速查层键, 速查层键, 速查矩形)` 自锚定，以绕开 `prune_anchors` 误裁剪。
5. **视图管线与避让动画管线脱节**：
   - `ViewBuilder::overlay_layer`（`unbound-app/src/lib.rs:8187–8254`）与 `finalize_declared_overlays`（`unbound-app/src/lib.rs:19204–19303`）仅完成锚点裁剪与延迟绘制重排，未提供“帧末统一避让求解 → `AvoidanceRectAnimator` 步进 → 回写容器矩形”的运行时挂点，这也是 `AvoidanceOffsetAnimator` 至今 0 调用的直接原因。

### 3.2 窗口缩放与内容动态变高时的防震荡（Hysteresis）关键机制

当引入“**滑移换边 ↔ 弹性压缩 ↔ 形态降级 ↔ 挂起/自动隐藏**”四级退让后，若每帧以无记忆纯函数求解，极易在两类场景产生剧烈乒乓震荡：
- **场景 A（视口缩放临界点）**：用户拖拽窗口边缘在临界宽/高 $\pm 1\text{dp}$ 抖动，导致面板在 `Full ↔ Compact`、`Left ↔ Right` 或 `Visible ↔ Suspended` 之间逐帧闪烁；
- **场景 B（内容动态变高回环）**：面板内容增高 → 触发宽度压缩或换边 → 文本重新折行导致高度再次变化 → 下一帧又满足升级条件而弹回。

建议在框架层引入有状态的 `AvoidanceSession` / `AvoidanceHysteresisState`（与纯函数求解内核解耦），落实五项防震荡不变量：

1. **非对称双阈值滞回带（降级即时、升级带余量）**：
   - 为每个节点记录 `(last_tier, last_side, last_transition_ms)`。
   - **降级即时生效**：只要当前档位无法满足无冲突或安全区约束，立即向更低档位退让（保证零越界/零遮挡）。
   - **升级必须跨过滞回余量**：从 `Suspended → Degraded → Shrunk → Full` 恢复时，要求可用空间额外满足正滞回带宽 `upgrade_margin`（建议 `16dp–24dp`），且满足最小冷却时间（建议 `150ms–250ms`）或在窗口连续 resize 期间锁定“只降不升”，待 resize 停稳后再统一恢复。
2. **单向期望输入，斩断“布局 → 测量 → 布局”回环**：
   - 求解器输入 `desired_rect` 必须始终来源于**未受上帧压缩污染的自然期望尺寸**（及单调非增的形态表 `Full.size >= Compact.size >= Chip.size`），严禁把上帧 `resolved_rect` 回灌为下帧 `desired_rect`。
   - 当面板内部内容动态变高（如搜索过滤结果增减、元数据异步加载）时，面板外框高度先钳制在当前已分配槽位 `resolved_rect.height` 内由内部 `ScrollArea` 消化，仅当自然高度跨越滞回带且外框可安全增长时才重排。
3. **候选位粘性成本（Stickiness Penalty）**：
   - 在 `solve_movable_item` 的打分函数（`avoidance.rs:626–636`）中，对偏离上一帧落位象限/方向的候选位附加等效距离惩罚（如 `+16dp` 平方距离偏置），消除两处等距候选位（如上下对称滑移或左右镜像）在 `1dp` 扰动下的翻边抖动。
4. **挂起态的虚拟恢复探测（Non-Disruptive Probe）**：
   - 延续 ADR-0063 占位稳定性思想：因 `IdleAutoHide` 淡出的节点默认保持占位；因空间不足进入 `Suspended` 的节点不占 `placed` 空间，但每帧以 `desired_size + upgrade_margin` 对当前 `placed` 做**只读无冲突探测**——仅当能无冲突放入且不会迫使更高/同优先级已落位节点降级时，才解除挂起。
5. **动画追踪滞回后目标 + Resize 瞬切模式**：
   - 将 `AvoidanceOffsetAnimator` 升级为 `AvoidanceRectAnimator`（同时插值 `origin` 与 `size`，尊重 `reduced_motion`），**仅追踪经过滞回滤波后的目标矩形**；在活跃窗口拖拽缩放帧中自动降为即时跟随（`dt` 瞬切或跳过缓动），防止滞后动画导致控件短暂飞出窗口安全区。

---

## 四、给后续架构设计（`#1093`）的落地建议

1. **瞬态弹层互斥优先在 `OverlayManager` 侧解决**：为 `OverlayEntry` 增加可选 `exclusive_group: Option<u32>`（例如 `RIGHT_DOCK_POPUP` 组），新条目入栈时自动关闭同组旧瞬态弹层并派发 `OverlayDismissed`，彻底消除 `设置弹窗` 与 `快捷键速查` 同位叠压及业务侧手写 `Esc` 链。
2. **`LayeredAvoidanceSolver` 保持纯内核 + 外包有状态 `AvoidanceSession`**：纯求解器负责确定性四级退让（滑移换边 → `min_size` 压缩 → 形态降级 → `OverlapFallback`/`Suspend`），外层 `AvoidanceSession` 持有滞回状态与 `AvoidanceRectAnimator`，由 `unbound-app` 统一在视口级驱动并向 `place_anchored_popup` / `place_adaptive_popup` 注入动态 `safe_insets`（替代 `底边距 = 72.0`）。
3. **清理 `dunting` 历史债**：待上游能力齐备后，删除 `AvoidanceLayoutDag` 死代码（`L3`/`L4` 假枚举与过时注释），将 5 套手写避让旁路与单图/覆盖层双套快捷键速查几何统一收编至上游原语。
