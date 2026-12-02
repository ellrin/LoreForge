//! lore-know's hub, opened lazily on first use and kept (the hub builds its own index once;
//! `query_relevant` is Top-K on it).

use super::paths::HubSpec;
use lore_know::hub::Hub;
use std::sync::Mutex;

enum Slot {
    Closed,
    Open(Hub),
    Failed,
}

pub struct HubCell {
    spec: Option<HubSpec>,
    slot: Mutex<Slot>,
}

impl HubCell {
    pub fn new(spec: Option<HubSpec>) -> HubCell {
        HubCell { spec, slot: Mutex::new(Slot::Closed) }
    }

    /// Runs `f` on the hub; `None` when there is no hub or it did not open.
    pub fn with<R>(&self, f: impl FnOnce(&Hub) -> R) -> Option<R> {
        let spec = self.spec.as_ref()?;
        let mut g = self.slot.lock().ok()?;
        if matches!(*g, Slot::Closed) {
            *g = match Hub::open(spec.dir.clone(), &lore_know::reader::builtin_manifests(), &spec.app_dirs, &spec.flow_dirs) {
                Ok(h) => Slot::Open(h),
                Err(_) => Slot::Failed,
            };
        }
        match &*g {
            Slot::Open(h) => Some(f(h)),
            _ => None,
        }
    }
}
