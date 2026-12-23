// 诊断视图：Overdraw 叠加计数片元着色器（Slang 迁移版）。
//
// 搭配 `ONE / ONE` 加法混合状态运行：每次片元着色向颜色缓冲累加固定微步进，
// 零改常规着色器，直接暴露重叠绘制热点。

import common;

[shader("fragment")]
float4 main() : SV_Target0 {
    // 每次片元覆盖累加固定暖色步进（约 12 层封顶饱和）。
    return float4(0.085, 0.045, 0.015, 0.085);
}
