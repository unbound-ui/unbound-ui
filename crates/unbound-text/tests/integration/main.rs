pub(crate) static ENV_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

mod ansi_and_syntax;
mod atlas_lazy_allocation;
mod backend_matrix;
#[cfg(all(windows, feature = "backend-directwrite"))]
mod color_bitmap_layer;
#[cfg(all(windows, feature = "backend-directwrite"))]
mod color_cluster_directwrite;
mod color_composite;
mod distance_field_console;
mod emoji_settings;
mod mono_silhouette;
mod phase_mode;
mod raster_switching;
mod render_settings;
mod search_matcher;
mod startup_font_sharing;
