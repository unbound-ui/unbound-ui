use unbound_gpu::device::{gpu_test_guard, try_headless_gpu};

#[test]
fn report_vulkan_capabilities() {
    let _guard = gpu_test_guard();
    let Some(gpu) = try_headless_gpu(8 << 20, 1 << 20) else {
        return;
    };
    let (major, minor, patch) = gpu.api_version();
    println!(
        "selected device: {} (type={:?}, api={}.{}.{}, software={})",
        gpu.device_name(),
        gpu.device_type(),
        major,
        minor,
        patch,
        gpu.is_software_rasterizer()
    );
    assert!(
        gpu.features.missing_required().is_empty(),
        "missing required features: {:?}",
        gpu.features.missing_required()
    );
    gpu.destroy();
}
