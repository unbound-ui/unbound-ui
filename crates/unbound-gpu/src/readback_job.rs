//! 异步离屏采样 Blit 读回任务句柄与资源清理逻辑。

use ash::vk;

use crate::device::{Buffer, DeviceLifetime};

/// 计算 RGBA8 回读目标缓冲区的字节长度（饱和乘法防溢出）。
#[must_use]
pub(crate) const fn readback_byte_len(width: u32, height: u32) -> usize {
    (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4)
}

/// 异步离屏采样 Blit 读回任务句柄（持有独立围栏与临时 Vulkan 资源，支持非阻塞轮询）。
pub struct TextureReadbackJob {
    pub(crate) lifetime: DeviceLifetime,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) color_image: vk::Image,
    pub(crate) color_memory: vk::DeviceMemory,
    pub(crate) color_view: vk::ImageView,
    pub(crate) depth_image: vk::Image,
    pub(crate) depth_memory: vk::DeviceMemory,
    pub(crate) depth_view: vk::ImageView,
    pub(crate) staging_buffer: Buffer,
    pub(crate) uniform_buffer: Buffer,
    pub(crate) descriptor_pool: vk::DescriptorPool,
    pub(crate) command_pool: vk::CommandPool,
    pub(crate) fence: vk::Fence,
    pub(crate) completed: bool,
}

impl core::fmt::Debug for TextureReadbackJob {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TextureReadbackJob")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("completed", &self.completed)
            .finish_non_exhaustive()
    }
}

impl TextureReadbackJob {
    /// 返回本任务是否已完成并释放了临时 Vulkan 资源。
    #[must_use]
    pub(crate) const fn is_completed(&self) -> bool {
        self.completed
    }

    /// 返回 RGBA8 读回结果的预期字节长度。
    #[must_use]
    pub(crate) const fn byte_len(&self) -> usize {
        readback_byte_len(self.width, self.height)
    }

    /// 销毁所有临时 Vulkan 对象（幂等）。
    ///
    /// # Safety
    /// 调用方必须确保本任务的独立围栏已就绪（或已完成等待），GPU 不再引用以下临时句柄。
    pub(crate) unsafe fn destroy_resources(&mut self) {
        if self.completed || !self.lifetime.is_alive() {
            self.completed = true;
            return;
        }
        let device = self.lifetime.device();
        // SAFETY: 调用方已确认围栏就绪或主动等待围栏完成，GPU 不再引用以下临时句柄。
        unsafe {
            device.destroy_fence(self.fence, None);
            device.destroy_command_pool(self.command_pool, None);
            device.destroy_descriptor_pool(self.descriptor_pool, None);
            device.destroy_buffer(self.uniform_buffer.raw, None);
            device.free_memory(self.uniform_buffer.memory, None);
            device.destroy_buffer(self.staging_buffer.raw, None);
            device.free_memory(self.staging_buffer.memory, None);
            device.destroy_image_view(self.depth_view, None);
            device.destroy_image(self.depth_image, None);
            device.free_memory(self.depth_memory, None);
            device.destroy_image_view(self.color_view, None);
            device.destroy_image(self.color_image, None);
            device.free_memory(self.color_memory, None);
        }
        self.completed = true;
    }
}

impl Drop for TextureReadbackJob {
    fn drop(&mut self) {
        if self.completed || !self.lifetime.is_alive() {
            return;
        }
        let device = self.lifetime.device();
        // SAFETY: 若任务尚未轮询完成即被丢弃，先等待独立围栏退役再销毁全部临时资源。
        unsafe {
            let _ = device.wait_for_fences(&[self.fence], true, u64::MAX);
            self.destroy_resources();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::readback_byte_len;

    #[test]
    fn readback_byte_len_computes_rgba8_size_and_saturates() {
        assert_eq!(readback_byte_len(0, 128), 0);
        assert_eq!(readback_byte_len(64, 32), 64 * 32 * 4);
        assert_eq!(readback_byte_len(u32::MAX, u32::MAX), usize::MAX);
    }
}
