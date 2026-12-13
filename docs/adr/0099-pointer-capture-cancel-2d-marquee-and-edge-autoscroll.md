# 0099 — 指针捕获取消闭环、通用 2D 框选会话与边缘自动滚动唤醒

**Status**: accepted

我们决定在框架层统一补齐指针捕获取消与实时修饰键通道、提供容器无关的二维内容坐标 `MarqueeSession` 与 2D 边缘自动滚动运行时唤醒，并将 `ActiveDragKind::MarqueeSelect` 纳入进程级拖拽仲裁器。此前 `WM_CAPTURECHANGED` 与 `cancel_pointer()` 会静默丢弃捕获丢失信号、`AppContext` 不暴露实时修饰键、`WaitUntil` 循环在指针悬停边缘时休眠停滚，且旧版框选原语仅支持单轴且无取消态，导致上层容器无法可靠构建不卡框、不漂移的框选交互。

## Considered Options

- **方案 A（采纳）：框架层根治底层捕获/唤醒断链并下沉通用 2D 框选原语**。平台层将 `WM_CAPTURECHANGED` 与失焦转为正式取消链路并派发 `AppEvent::PointerCancel`，`AppContext` 暴露只读实时 `modifiers` 与受控捕获请求，`AppRuntime::next_wake_in()` 纳入边缘自滚 8ms 短唤醒，`unbound-widgets` 提供容器无关的 2D `MarqueeSession`、四向缓入加速曲线与标准 Fluent 选框原语，`unbound-workspace` 在 `ActiveDragKind` 中增补 `MarqueeSelect`。
- **方案 B（否决）：由各应用自行用定时器与按键缓存绕过**。应用层无法感知系统级 `WM_CAPTURECHANGED` 捕获抢占，失焦后修饰键极易失同步，且各容器重复造轮子无法复用进程级拖拽互斥保护。

## Consequences

- `AppEvent` 新增指针取消/捕获丢失通知变体，现有应用 match 分支需显式处理或忽略，但能彻底根治窗口失焦或系统弹窗导致的卡框与幽灵拖拽。
- `ActiveDragKind::MarqueeSelect` 激活期间自动静音文件投放区、工作区停靠预览与中键自动滚动，并由统一看门狗兜底中断回滚。
- 四层测试体系（`HeadlessTestHarness` / `VirtualDesktopHarness` / `OffscreenTestHarness`）必须在指针悬停边缘时断言 `next_wake_in()` 激活，并覆盖 `WM_CAPTURECHANGED` 与失焦中断注入，杜绝仅靠手工步进掩盖唤醒缺失的假绿。
