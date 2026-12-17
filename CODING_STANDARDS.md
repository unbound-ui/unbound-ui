# 编码与代码审查清单（Coding Standards）

本文件收录 `unbound-ui` 在图形渲染、离屏快照与跨窗 GPU 资源生命周期方面的关键代码审查红线。

## 离屏快照与外部纹理生命周期（Review Checklist）

- **离屏透明快照禁止二次圆角裁切**：经透明清屏渲染产出的离屏 UI 子树快照在通过 `PrimType::Image` 绘制时，必须保持默认 `corner_radius = 0.0`（源子树本身已完成圆角与抗锯齿裁切），避免二次圆角过裁导致边角缺损。
- **外部纹理槽位释放必须同步延后回收 `Arc`**：每次通过 `release_external_texture` 释放外部纹理槽位时，必须同步将对应的 `Arc<SharedSnapshotTexture>` 移交 `Renderer::retire_shared_snapshot_arc`（严禁在解除绑定前直接 `Drop`），防止 GPU 仍在引用该纹理时被过早销毁。
