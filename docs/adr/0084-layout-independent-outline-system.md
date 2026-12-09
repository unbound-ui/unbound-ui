# 脱离布局的框架级外框系统（Layout-Independent Outline System）

Status: accepted

## 决策

在 `unbound-ui` 的 `RawNodeDesc` 中新增框架级一等公民 `outline`（`outline_color`、`outline_width`、`outline_offset`、`outline_z_offset`），完全脱离 `unbound-layout`（Taffy）布局计算，在 `container_dyn` 遍历子节点且闭合节点自身 `ClipScopeEnd` 之后、祖先 `ScrollView` / 面板 `ClipScope` 之内发射复用 `PrimType::Stroke` 的 `WidgetSpec::BoxOutline` 图元，并在 `ZBand::Flow`（`0..=999`）内分配局部前景提权带（常规/悬停 `z_base + 500`、选中/聚焦 `z_base + 520`）。

## 几何与裁剪契约

- **纯外扩（Outset）**：以节点外边界向外偏移 `outline_offset` 后再向外扩展 `outline_width`，绝不侵占节点内容区与子元素像素。
- **同心圆角**：当节点 `radius > 0` 时，外框外圆角取 `r_outer = r + offset + width` 以保持内外同心；当 `radius == 0` 时，`r_outer = 0` 保持锐利直角。
- **裁剪边界**：位于节点自身 `ClipScopeEnd` 之后（外扩部分不被自身 `NodeFlags::CLIP` 裁掉），且仍位于祖先 `ScrollView` 与面板裁剪作用域之内（滚出视口时自动裁剪，绝不溢出到工具栏或邻接窗格）。
- **层级秩序**：`+500 / +520` 严格高于任意深度的普通容器及其子节点（`+80..=480`），同时严格低于内部交互控件（`+700..=720`）、滚动条（`+740`）、框选叠加层（`950`）及 Portal / WindowOverlay / Popup / Modal / TopMost（`1000+`）。

## Considered Options

- **继续复用 `border_width` 并预留占位**：`border_width` 参与 Taffy 盒模型计算且在子节点之前绘制，导致 0 间隙时出现假缝隙，且子元素（图片/遮罩）会压住边框，已否决。
- **在业务层单独维护选中叠加层**：各视图需维护双份几何与圆角同步，且无法复用到按钮、输入框、画布节点等框架控件，已否决。

## Consequences

- 零额外 Taffy 节点、零布局重算、零额外 DrawCall/Pass（复用现有 `PrimType::Stroke` 实例化批处理）。
- 在 0 间隙相邻排布下，选中态（`+520`）外框完整压在相邻未选中项（`<= 480`）及悬停项（`+500`）之上，层级确定且不越权。
