# 152. 框架级向内同心圆角架构与容器几何上下文

- **Status**: accepted
- **关联**: 演进补充 ADR-0084（纯外扩同心圆角推导）、ADR-0094（全局 `CornerContext` / `CornerRadiusScale` 与超椭圆曲率）、ADR-0124（外框与焦点度量）、ADR-0147（正交上下文栈范式）、ADR-0149（`InputDropdown` 密度规格）
- **追踪**: Spec `#2345`，子工单 `#2346` / `#2347` / `#2348`

## 背景

浮层容器及其内部选项高亮、选中块等嵌套圆角元素此前普遍硬编码外圆角 `8.0`、内圆角 `4.0`（或 `Segmented` 外槽与内块同为 `4.0` 发生半径碰撞），与实际内边距、各向异性间隙以及全局 `CornerRadiusScale` 缩放脱钩，在角部产生明显的圆心偏移或直角退化（如 `InputDropdown Comfortable` 水平总间隙 `10px > 8px`）。

此外，源码实证 `crates/unbound-gpu/shaders/uber.frag:1610-1637` 中 `SurfaceChrome` 的描边为严格**内描边**：外轮廓位于 `outer_rect` 边缘，圆心在 `(R_outer, R_outer)`。因此由 `(outer_rect, child_rect)` 坐标边差算出的 `gap_h` / `gap_v` **已经包含**描边宽度 `bw`。

## 决策

1. **Layer 1：主题层纯数学原语（`unbound-theme::corner`）**
   - 新增向内同心圆角纯函数：`concentric_inner_radius(outer_radius, total_inset)`、`concentric_inner_radius_from_gap(outer_radius, gap_h, gap_v)` 与逐角接口 `concentric_inner_radii(outer_rect, outer_radii, child_rect, fallback)`。
   - **禁止双扣 `bw`**：基于 `(outer_rect, child_rect)` 坐标边差语义下，公式固定为 `max(0.0, R_outer_scaled - max(gap_h, gap_v))`；仅接收描边内侧净 `inner_pad` 的调用方才传入 `bw + inner_pad`。
   - 统一过滤 `NaN` / `±Inf` 与负值；`CornerPreset::Sharp` 或 `CornerRadiusScale::None` 时强制归 `0.0`（既有 `CornerRole::Pill` 等豁免不变）。

2. **Layer 2：正交容器圆角上下文栈与单点防二次缩放结算（`unbound-widgets` / `unbound-ui`）**
   - 在 `SceneCollector` / `UiCanvas` 维护与 `clip_stack` 正交的轻量 `container_stack`（记录 `outer_rect`、已缩放 `scaled_radii` 与曲率），通过对称 closure（`with_container_corner`）或 RAII guard（`container_corner_guard`）管理生命周期，绝不隐式改写未声明同心语义的子控件。
   - 在 `SceneCollector` 的 `settle_primitives_with_concentric` 单一结算点完成：**先缩放 `R_outer` 一次 → 再扣除逻辑像素 `max(gap_h, gap_v)` → 继承 `CornerContext::settings.effective_n()`**。不复用 `PrimFlags::CORNER_EXEMPT`（避免丢失 `XiaomiAlive` / `IosSquircle` 超椭圆曲率）。
   - `WidgetOutput` 提供 `push_concentric_primitive` / `mark_concentric_primitive` 与显式 `with_concentric_outer(outer_rect, outer_base_radii)`（供未使用 `SurfaceChrome` 的控件如 `Segmented` 复用）。
   - 补齐 `Draw2dCommand::solid_rect_rgba_radii` 等四角独立圆角 `[f32; 4]` 重载。保持 `GpuPrimitiveInstance`（64B）、`GpuClipNode`（80B）与现有着色器零扩容不变。

3. **逐角象限判定与豁免边界**
   - 逐角 `[TL, TR, BR, BL]` 独立判定：仅当 `0.0 <= gap_h < R_outer_scaled && 0.0 <= gap_v < R_outer_scaled` 且子矩形未越界时应用 `max(0.0, R_outer_scaled - max(gap_h, gap_v))`；否则回退至子项自身缩放后的 `fallback` 语义圆角。
   - 确保大内边距容器（`Dialog`、`SettingsCard`）及列表中间项不受误伤，完全独立于模型索引 `is_first` / `is_last`。

4. **Layer 3：首期高频控件迁移与间距治理**
   - 迁移 5 类高频控件：`ComboBox`（间距对称化 `COMBO_PADDING = 4.0`、`COMBO_ROW_INSET = 4.0`）、`InputDropdown`（治理 `Comfortable` `10px > 8px` 退化并保留 ADR-0149 密度区分；`Autocomplete` 通过委托自动受益）、`Menu`（`MENU_PANEL_PADDING = 4.0`）、`Select`（委托 `MenuDesc::new`）、`Segmented`（外槽 `4.0`、`SEGMENT_INSET = 2.0`、回退 `2.0`，消除内外同为 `4.0` 的碰撞）。

## Considered Options

- **方案 B（否决）：公式固定再减 `bw`（`R_outer - bw - gap`）**。`uber.frag` 实证描边为严格内描边，坐标边差已包含 `bw`，再减会导致系统性少 `1px` 圆角。
- **方案 C（否决）：复用 `PrimFlags::CORNER_EXEMPT` 规避二次缩放**。ADR-0094 中 `CORNER_EXEMPT` 同时豁免 `corner_n` 超椭圆替换，会导致子项在 `XiaomiAlive` / `IosSquircle` 下退回 `n=2.0` 圆弧。
- **方案 D（否决）：全自动隐式改写容器内所有子图元**。会误伤对话框、设置卡片内的独立按钮与图标徽标等非贴角元素。
- **方案 E（否决）：按模型索引 `is_first / is_last` 判定首尾项圆角**。在滚动视口、分组标题、Footer 或空态下极易与实际几何失配。
- **方案 F（否决）：保留 `InputDropdown Comfortable` 总水平间隙 `10 > 8` 或 `ComboBox (2, 5)` 不动仅硬套公式**。会导致高频浮层高亮行退化为 `0px` 直角或明显偏硬。

## 后果

- 5 类高频控件在 `Sharp` / `None` / `Compact` / `Standard` / `Generous` 与 `XiaomiAlive` / `IosSquircle` 全档位下均满足严格向内同心几何不变量，零二次缩放、零超椭圆曲率丢失。
- 零 GPU 图元与 ABI 扩容，零 shader 变更。
- 其余低频浮层（`Cascader`、`ColorPicker`、`DatePicker` 等）可按需渐进接入 `with_container_corner` / `push_concentric_primitive`。
