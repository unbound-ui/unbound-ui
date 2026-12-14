#version 460
#extension GL_GOOGLE_include_directive : require

// 诊断视图：Overdraw 叠加计数片元着色器。
//
// 搭配 `ONE / ONE` 加法混合状态运行：每次片元着色向颜色缓冲累加固定微步进，
// 零改常规 19 个着色器，直接暴露重叠绘制热点。

layout(location = 0) out vec4 out_color;

void main() {
    // 每次片元覆盖累加固定暖色步进（约 12 层封顶饱和）。
    out_color = vec4(0.085, 0.045, 0.015, 0.085);
}
