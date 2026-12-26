#![forbid(unsafe_op_in_unsafe_fn)]

pub mod mica;
pub mod plan;
pub mod rgba_image;
pub mod selection;
pub mod state;
pub mod stats;
pub mod wallpaper;

#[cfg(test)]
mod test_support;

pub use mica::{
    DEFAULT_MAX_WIDTH, DEFAULT_SIGMA, MicaImage, MicaRequest, generate, generate_from_rgba8,
};
pub use plan::{
    ACRYLIC_TINT_PRESETS, AcrylicTintPreset, BackdropCompositeAlpha, BackdropInputs, BackdropPlan,
    DEFAULT_ACRYLIC_TINT_ARGB, DEFAULT_BACKDROP_STRENGTH, DwmMaterial, MATERIAL_REQUEST_TABLE,
    MaterialChannel, MaterialRequest, PixelRect, UvRect, WallpaperTexture, material_channel,
    sample_uv, sanitize_backdrop_strength, system_material_request,
};
pub use rgba_image::{RgbaImage, decode_and_resize_thumbnail_png};
pub use selection::{
    ACCENT_POLICY_ACRYLIC_MIN_BUILD, BackdropCapabilities, BackdropCombination,
    BackdropDegradationReason, BackdropSelection, BackdropSource, FallbackReason,
    IMMERSIVE_BACKDROP_MIN_BUILD, MaterialKind, NATIVE_MICA_MIN_BUILD, SelfDrawnCoverage,
    UnavailableReason, has_self_drawn_variant, is_illegal_combination, native_available,
    required_build, resolve_combination, selectable, self_drawn_coverage, unavailable_reason,
};
pub use state::{BackdropGenerator, MICA_READY_EVENT_ID};
pub use stats::{StatisticsRequest, TextureStatistics, texture_statistics};
pub use wallpaper::{
    DesktopMonitorWallpaper, ResolvedWallpaper, WALLPAPER_ENV_VAR, WallpaperContent,
    WallpaperPosition, WallpaperQuery, WallpaperSourceKind, WallpaperStamp,
    WindowsWallpaperResolutionInput, clear_primary_screen_metrics, clear_wallpaper_cache,
    colorref_to_rgba8, format_guid_braced, load_wallpaper_for_query, primary_screen_logical_size,
    primary_screen_rect, primary_screen_scale, procedural_fallback_wallpaper, resolve_wallpaper,
    resolve_windows_wallpaper_content, set_primary_screen_metrics, wallpaper_path,
    wallpaper_position_from_dwpos, wallpaper_stamp, wallpaper_stamp_for_query,
};
