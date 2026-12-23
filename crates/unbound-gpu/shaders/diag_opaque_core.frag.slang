// 诊断视图：OpaqueCore 覆盖着色器（Slang 迁移版）。
//
// 复用常规 `opaque_core.vert` 顶点着色器，解锁管线颜色写掩码后为通过不透明核
// 筛选条件的图元（无裁剪、完全不透明、面积 >= 4096px² 的纯色圆角矩形）输出亮翠绿，
// 直观展示 Early-Z 深度预通所覆盖的像素区域。

import common;

[shader("fragment")]
float4 main() : SV_Target0 {
    return float4(0.08, 0.92, 0.42, 0.88);
}
