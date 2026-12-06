use super::{Arc, GPU_PIPELINES_PENDING, Mutex, PoisonError, UploadBudget, Weak};

/// A replacement compositor on the same device must wait for an old worker's final fence.
pub(in super::super) struct WarmSlot {
    pub(super) device: wgpu::Device,
    // A worker holds its lease through the fence; a queued result holds its budget through publication
    reservations: Mutex<Vec<(Weak<UploadBudget>, Weak<()>)>>,
}

impl WarmSlot {
    pub(in super::super) fn for_device(device: &wgpu::Device) -> Arc<Self> {
        static SLOTS: Mutex<Vec<Weak<WarmSlot>>> = Mutex::new(Vec::new());
        let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|slot| slot.strong_count() > 0);
        if let Some(slot) = slots.iter().filter_map(Weak::upgrade).find(|slot| slot.device == *device) {
            return slot;
        }

        let slot = Arc::new(Self { device: device.clone(), reservations: Mutex::default() });
        slots.push(Arc::downgrade(&slot));
        slot
    }

    pub(super) fn reserve(&self, mut available: u64, resident_headroom: u64) -> Result<(Arc<UploadBudget>, Arc<()>), String> {
        let mut reservations = self.reservations.lock().unwrap_or_else(PoisonError::into_inner);
        reservations.retain(|(budget, worker)| budget.strong_count() > 0 || worker.strong_count() > 0);
        for (budget, worker) in reservations.iter() {
            if worker.strong_count() > 0 {
                return Err(GPU_PIPELINES_PENDING.into());
            }

            if let Some(budget) = budget.upgrade() {
                available = available.saturating_sub(budget.bytes());
            }
        }

        let budget = Arc::new(UploadBudget::new(available, resident_headroom));
        let worker = Arc::new(());
        reservations.push((Arc::downgrade(&budget), Arc::downgrade(&worker)));
        Ok((budget, worker))
    }

    pub(in super::super) fn busy(&self) -> bool {
        self.reservations.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|(_, worker)| worker.strong_count() > 0)
    }

    pub(in super::super) fn bytes(&self) -> u64 {
        self.reservations.lock().unwrap_or_else(PoisonError::into_inner).iter().filter_map(|(budget, _)| budget.upgrade()).map(|budget| budget.bytes()).sum()
    }
}
