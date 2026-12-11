//! 跨平台 `WebViewHost` 核心抽象 trait。

use crate::error::WebViewResult;
use crate::types::{
    WebViewCapabilities, WebViewEvent, WebViewFrame, WebViewLifecycleState, WebViewMouseEvent,
    WebViewPreviewPng, WebViewRenderMode, WebViewViewport,
};

/// 跨平台 WebView 宿主契约。
///
/// 统一覆盖导航、双模式热切（`EmbeddedTexture` / `ChildWindow`）、鼠标输入转发、
/// 静音控制、`CapturePreview(PNG)` 静态截屏、`TrySuspend` 后台休眠与崩溃熔断事件派发。
pub trait WebViewHost {
    /// 返回当前宿主声明式能力集合。
    fn capabilities(&self) -> WebViewCapabilities;

    /// 返回当前生效的渲染模式。
    fn render_mode(&self) -> WebViewRenderMode;

    /// 返回当前宿主生命周期状态。
    fn lifecycle_state(&self) -> WebViewLifecycleState;

    /// 返回当前实例是否以隐私模式（`InPrivate`）创建。
    fn is_private(&self) -> bool;

    /// 返回当前页面 URL（若尚未发起过导航则为 `None`）。
    fn current_url(&self) -> Option<&str>;

    /// 导航至目标 URL。
    ///
    /// # Errors
    /// 当 URL 非法、宿主已关闭或已触发崩溃熔断时返回对应 [`crate::WebViewError`]。
    fn navigate(&mut self, url: &str) -> WebViewResult<()>;

    /// 重新加载当前页面。
    ///
    /// # Errors
    /// 当尚未存在当前 URL、宿主已关闭或已触发崩溃熔断时返回错误。
    fn reload(&mut self) -> WebViewResult<()>;

    /// 在 `EmbeddedTexture` 与 `ChildWindow` 之间执行实时热切。
    ///
    /// 契约要求：
    /// - 切换成功后应保留页面 DOM、滚动位置与媒体播放进度；
    /// - 若热切失败，必须安全回滚至切换前模式，发射回滚事件并返回 `RenderModeSwitchFailed`。
    ///
    /// # Errors
    /// 当目标模式不受支持、不支持实时热切、热切失败回滚或宿主不可用时返回错误。
    fn set_render_mode(&mut self, mode: WebViewRenderMode) -> WebViewResult<()>;

    /// 更新 WebView 视口尺寸与缩放因子。
    ///
    /// # Errors
    /// 当视口尺寸非法或宿主不可用时返回错误。
    fn resize(&mut self, viewport: WebViewViewport) -> WebViewResult<()>;

    /// 控制宿主可见性（例如子窗口直显模式下遇遮罩或切换页面时隐藏避让）。
    ///
    /// # Errors
    /// 当宿主已关闭或已熔断时返回错误。
    fn set_visible(&mut self, visible: bool) -> WebViewResult<()>;

    /// 返回当前宿主是否可见。
    fn is_visible(&self) -> bool;

    /// 向离屏 WebView 转发鼠标或滚轮输入事件（对应 `SendMouseInput`）。
    ///
    /// # Errors
    /// 当宿主已关闭、处于休眠态或已熔断时返回错误。
    fn send_mouse_input(&mut self, event: WebViewMouseEvent) -> WebViewResult<()>;

    /// 设置网页音频静音状态。
    ///
    /// # Errors
    /// 当宿主已关闭或已熔断时返回错误。
    fn set_muted(&mut self, muted: bool) -> WebViewResult<()>;

    /// 返回当前网页音频是否静音。
    fn is_muted(&self) -> bool;

    /// 尝试挂起 WebView 进入后台休眠态（对应 `TrySuspend`）。
    ///
    /// 成功进入休眠后必须同步停止离屏帧捕获，返回 `Ok(true)`；
    /// 若底层当前拒绝挂起（例如页面正在阻止挂起），返回 `Ok(false)` 并保持活跃态。
    ///
    /// # Errors
    /// 当宿主不支持休眠能力、休眠调用失败或宿主不可用时返回错误。
    fn try_suspend(&mut self) -> WebViewResult<bool>;

    /// 从休眠态恢复至活跃态，并按当前模式恢复必要的离屏抓帧。
    ///
    /// # Errors
    /// 当宿主已关闭或已熔断时返回错误。
    fn resume(&mut self) -> WebViewResult<()>;

    /// 取出最新一帧离屏 RGBA8 纹理帧（若暂无新帧或处于休眠/子窗口模式则返回 `None`）。
    fn take_latest_frame(&mut self) -> Option<WebViewFrame>;

    /// 捕获当前页面的 PNG 静态预览图（对应 `CapturePreview(PNG)`）。
    ///
    /// # Errors
    /// 当截屏失败、宿主已关闭或已熔断时返回错误。
    fn capture_preview_png(&mut self) -> WebViewResult<WebViewPreviewPng>;

    /// 拉取并清空待处理的宿主事件队列。
    fn drain_events(&mut self) -> Vec<WebViewEvent>;

    /// 显式关闭并销毁宿主实例。
    fn close(&mut self);
}
