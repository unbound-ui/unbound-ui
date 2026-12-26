use std::sync::{Arc, Mutex};
use std::thread;

use crate::mica::{MicaImage, MicaRequest, generate};

pub const MICA_READY_EVENT_ID: u64 = 0xC4A0_0C1A;

type SharedSlot = Arc<Mutex<Option<(u64, Option<MicaImage>)>>>;

#[derive(Debug, Default)]
pub struct BackdropGenerator {
    request: Option<MicaRequest>,
    slot: Option<SharedSlot>,
    generation: u64,
    delivered: bool,
}

impl BackdropGenerator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sync<F>(&mut self, request: MicaRequest, wake: F)
    where
        F: FnOnce() + Send + 'static,
    {
        if let Some(current) = self.request {
            if current.matches(&request) {
                return;
            }
        }
        self.request = Some(request);
        self.generation = self.generation.wrapping_add(1);
        self.delivered = false;

        let generation = self.generation;
        let slot = Arc::new(Mutex::new(None));
        self.slot = Some(Arc::clone(&slot));
        thread::spawn(move || {
            let image =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| generate(&request)))
                    .ok()
                    .flatten();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((generation, image));
            }
            wake();
        });
    }

    pub fn take(&mut self) -> Option<MicaImage> {
        if self.delivered {
            return None;
        }
        let slot = self.slot.as_ref()?;
        let (generation, image) = slot.lock().ok()?.take()?;
        if generation != self.generation {
            return None;
        }
        self.delivered = true;
        image
    }

    #[must_use]
    pub fn has_ready_image(&self) -> bool {
        let Some(slot) = &self.slot else {
            return false;
        };
        match slot.lock() {
            Ok(guard) => matches!(
                guard.as_ref(),
                Some((generation, Some(_))) if *generation == self.generation
            ),
            Err(_) => false,
        }
    }

    #[must_use]
    pub fn has_result(&self) -> bool {
        let Some(slot) = &self.slot else {
            return false;
        };
        match slot.lock() {
            Ok(guard) => matches!(
                guard.as_ref(),
                Some((generation, _)) if *generation == self.generation
            ),
            Err(_) => false,
        }
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.delivered || self.has_result()
    }

    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.request.is_some() && !self.is_settled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_generator_has_nothing_to_deliver() {
        let mut generator = BackdropGenerator::new();
        assert!(!generator.is_pending());
        assert!(generator.take().is_none());
    }

    #[test]
    fn syncing_the_same_request_does_not_start_a_second_generation() {
        let mut generator = BackdropGenerator::new();
        generator.sync(MicaRequest::new(800, 600, true), || {});
        let generation = generator.generation;
        generator.sync(MicaRequest::new(800, 600, true), || {});
        assert_eq!(
            generator.generation, generation,
            "a near-identical request must be reused"
        );
    }

    #[test]
    fn a_theme_change_supersedes_the_previous_generation() {
        let mut generator = BackdropGenerator::new();
        generator.sync(MicaRequest::new(800, 600, true), || {});
        let generation = generator.generation;
        generator.sync(MicaRequest::new(800, 600, false), || {});
        assert_eq!(generator.generation, generation + 1);
        assert!(!generator.delivered);
    }

    #[test]
    fn switching_the_material_starts_a_new_generation() {
        use crate::selection::MaterialKind;

        let mut generator = BackdropGenerator::new();
        let standard = MicaRequest::new(800, 600, true);
        generator.sync(standard, || {});
        let generation = generator.generation;

        generator.sync(standard, || {});
        assert_eq!(generator.generation, generation);

        let mut variant = standard;
        variant.material = MaterialKind::MicaAlt;
        generator.sync(variant, || {});
        assert_eq!(
            generator.generation,
            generation + 1,
            "a material switch must start a new texture generation"
        );
        assert!(!generator.delivered);
        assert!(
            generator
                .request
                .is_some_and(|request| request.material == MaterialKind::MicaAlt),
            "the generator must remember the new material"
        );
    }
}
