use std::path::Path;

use crate::error::WebViewResult;
use crate::types::{
    WebViewCapabilities, WebViewEvent, WebViewFrame, WebViewHostResourceAccessKind,
    WebViewKeyEvent, WebViewLifecycleState, WebViewMouseEvent, WebViewRenderMode, WebViewViewport,
};

pub trait WebViewHost {
    fn capabilities(&self) -> WebViewCapabilities;

    fn render_mode(&self) -> WebViewRenderMode;

    fn lifecycle_state(&self) -> WebViewLifecycleState;

    fn is_private(&self) -> bool;

    fn current_url(&self) -> Option<&str>;

    fn navigate(&mut self, url: &str) -> WebViewResult<()>;

    fn navigate_to_html(&mut self, html: &str) -> WebViewResult<()>;

    fn reload(&mut self) -> WebViewResult<()>;

    fn go_back(&mut self) -> WebViewResult<()>;

    fn go_forward(&mut self) -> WebViewResult<()>;

    fn stop(&mut self) -> WebViewResult<()>;

    fn set_virtual_host_mapping(
        &mut self,
        host_name: &str,
        folder_path: &Path,
        access_kind: WebViewHostResourceAccessKind,
    ) -> WebViewResult<()>;

    fn clear_virtual_host_mapping(&mut self, host_name: &str) -> WebViewResult<()>;

    fn set_render_mode(&mut self, mode: WebViewRenderMode) -> WebViewResult<()>;

    fn resize(&mut self, viewport: WebViewViewport) -> WebViewResult<()>;

    fn set_visible(&mut self, visible: bool) -> WebViewResult<()>;

    fn is_visible(&self) -> bool;

    fn send_mouse_input(&mut self, event: WebViewMouseEvent) -> WebViewResult<()>;

    fn send_key_input(&mut self, event: WebViewKeyEvent) -> WebViewResult<()>;

    fn set_muted(&mut self, muted: bool) -> WebViewResult<()>;

    fn is_muted(&self) -> bool;

    fn try_suspend(&mut self) -> WebViewResult<()>;

    fn resume(&mut self) -> WebViewResult<()>;

    fn take_latest_frame(&mut self) -> Option<WebViewFrame>;

    fn capture_preview_png(&mut self) -> WebViewResult<()>;

    fn drain_events(&mut self) -> Vec<WebViewEvent>;

    fn close(&mut self);
}
