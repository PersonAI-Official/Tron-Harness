use std::sync::{Arc, RwLock};

use tokio::sync::broadcast;

use super::{PackSkinProvider, SkinDescriptor, SkinError, SkinStore, is_pack_skin_id};

#[derive(Clone)]
pub struct SkinService {
    store: Arc<dyn SkinStore>,
    pack_provider: Arc<RwLock<Option<Arc<dyn PackSkinProvider>>>>,
    changes: broadcast::Sender<()>,
}

impl SkinService {
    pub fn new(store: Arc<dyn SkinStore>) -> Self {
        Self {
            store,
            pack_provider: Arc::new(RwLock::new(None)),
            changes: broadcast::channel(16).0,
        }
    }

    pub fn bind_pack_provider(&self, provider: Arc<dyn PackSkinProvider>) {
        let changes = self.changes.clone();
        provider.bind_on_change(Arc::new(move || {
            let _ = changes.send(());
        }));
        let mut guard = self
            .pack_provider
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(provider);
        drop(guard);
        let _ = self.changes.send(());
    }

    fn provider(&self) -> Option<Arc<dyn PackSkinProvider>> {
        self.pack_provider
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn list(&self) -> Result<Vec<SkinDescriptor>, SkinError> {
        let mut skins: Vec<SkinDescriptor> = self
            .store
            .list()?
            .into_iter()
            .map(SkinDescriptor::from_local)
            .collect();
        if let Some(provider) = self.provider() {
            skins.extend(provider.list());
        }
        Ok(skins)
    }

    pub fn active(&self) -> Result<SkinDescriptor, SkinError> {
        if let Some(id) = self.store.active_id()? {
            if is_pack_skin_id(&id) {
                if let Some(descriptor) = self.provider().and_then(|provider| provider.get(&id)) {
                    return Ok(descriptor);
                }
                // Do not overwrite active.json when a pack theme is unavailable:
                // during startup reconciliation may not have populated the
                // catalog yet, and disabling a pack falls back cleanly to default.
                return self.store.get("default").map(SkinDescriptor::from_local);
            }
            if let Ok(skin) = self.store.get(&id) {
                return Ok(SkinDescriptor::from_local(skin));
            }
        }
        self.store.active().map(SkinDescriptor::from_local)
    }

    pub fn activate(&self, id: &str) -> Result<SkinDescriptor, SkinError> {
        if is_pack_skin_id(id) {
            let descriptor = self
                .provider()
                .and_then(|provider| provider.get(id))
                .ok_or(SkinError::NotFound)?;
            self.store.set_active_id(id)?;
            let _ = self.changes.send(());
            return Ok(descriptor);
        }
        let skin = self.store.activate(id)?;
        let _ = self.changes.send(());
        Ok(SkinDescriptor::from_local(skin))
    }

    pub fn install(&self, bytes: &[u8]) -> Result<SkinDescriptor, SkinError> {
        let skin = self.store.install(bytes)?;
        let _ = self.changes.send(());
        Ok(SkinDescriptor::from_local(skin))
    }

    pub fn uninstall(&self, id: &str) -> Result<(), SkinError> {
        if is_pack_skin_id(id) {
            return Err(SkinError::Protected);
        }
        self.store.uninstall(id)?;
        let _ = self.changes.send(());
        Ok(())
    }

    pub fn resource(&self, id: &str, path: &str) -> Result<Vec<u8>, SkinError> {
        if is_pack_skin_id(id) {
            return self
                .provider()
                .ok_or(SkinError::NotFound)?
                .resource(id, path);
        }
        self.store.resource(id, path)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<()> {
        self.changes.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::skin::{Skin, SkinResources, SkinVariants};
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    fn sample_skin(id: &str, name: &str) -> Skin {
        let colors = BTreeMap::from([
            ("--color-background".into(), "#ffffff".into()),
            ("--color-on-surface".into(), "#000000".into()),
            ("--color-primary".into(), "#111111".into()),
            ("--color-on-primary".into(), "#ffffff".into()),
        ]);
        Skin {
            id: id.into(),
            name: name.into(),
            version: 3,
            variants: SkinVariants {
                light: colors.clone(),
                dark: colors,
            },
            layout: BTreeMap::new(),
            resources: SkinResources::default(),
        }
    }

    struct MemoryStore {
        active: Mutex<Option<String>>,
    }

    impl SkinStore for MemoryStore {
        fn list(&self) -> Result<Vec<Skin>, SkinError> {
            Ok(vec![sample_skin("default", "Default")])
        }
        fn get(&self, id: &str) -> Result<Skin, SkinError> {
            if id == "default" {
                Ok(sample_skin("default", "Default"))
            } else {
                Err(SkinError::NotFound)
            }
        }
        fn active(&self) -> Result<Skin, SkinError> {
            Ok(sample_skin("default", "Default"))
        }
        fn active_id(&self) -> Result<Option<String>, SkinError> {
            Ok(self.active.lock().unwrap().clone())
        }
        fn set_active_id(&self, id: &str) -> Result<(), SkinError> {
            *self.active.lock().unwrap() = Some(id.into());
            Ok(())
        }
        fn activate(&self, id: &str) -> Result<Skin, SkinError> {
            if id == "default" {
                *self.active.lock().unwrap() = Some(id.into());
                Ok(sample_skin("default", "Default"))
            } else {
                Err(SkinError::NotFound)
            }
        }
        fn install(&self, _bytes: &[u8]) -> Result<Skin, SkinError> {
            Err(SkinError::Invalid)
        }
        fn uninstall(&self, _id: &str) -> Result<(), SkinError> {
            Err(SkinError::Protected)
        }
        fn resource(&self, _id: &str, _path: &str) -> Result<Vec<u8>, SkinError> {
            Err(SkinError::NotFound)
        }
    }

    struct MemoryPackProvider {
        items: Mutex<Vec<SkinDescriptor>>,
    }

    impl PackSkinProvider for MemoryPackProvider {
        fn list(&self) -> Vec<SkinDescriptor> {
            self.items.lock().unwrap().clone()
        }
        fn get(&self, id: &str) -> Option<SkinDescriptor> {
            self.items
                .lock()
                .unwrap()
                .iter()
                .find(|item| item.skin.id == id)
                .cloned()
        }
        fn resource(&self, id: &str, path: &str) -> Result<Vec<u8>, SkinError> {
            if id == "pack:demo.theme:retro" && path == "assets/retro.css" {
                Ok(b"body {}".to_vec())
            } else {
                Err(SkinError::NotFound)
            }
        }
        fn bind_on_change(&self, _callback: Arc<dyn Fn() + Send + Sync>) {}
    }

    #[test]
    fn pack_skin_lifecycle_falls_back_without_clobbering_active_id() {
        let store = Arc::new(MemoryStore {
            active: Mutex::new(Some("pack:demo.theme:retro".into())),
        });
        let service = SkinService::new(store.clone());

        // Before provider binds or while disabled, active() falls back to default
        // without discarding the persisted pack theme ID.
        assert_eq!(service.active().unwrap().skin.id, "default");
        assert_eq!(
            store.active_id().unwrap().as_deref(),
            Some("pack:demo.theme:retro")
        );

        let provider = Arc::new(MemoryPackProvider {
            items: Mutex::new(vec![SkinDescriptor {
                skin: sample_skin("pack:demo.theme:retro", "Retro"),
                source: super::super::SkinSource::Pack,
                provider_id: Some("demo.theme".into()),
                provider_name: Some("Demo Theme".into()),
                revision: Some("0123456789abcdef".into()),
            }]),
        });
        service.bind_pack_provider(provider.clone());

        assert_eq!(service.list().unwrap().len(), 2);
        assert_eq!(service.active().unwrap().skin.id, "pack:demo.theme:retro");
        assert_eq!(
            service
                .resource("pack:demo.theme:retro", "assets/retro.css")
                .unwrap(),
            b"body {}"
        );
        assert!(matches!(
            service.uninstall("pack:demo.theme:retro"),
            Err(SkinError::Protected)
        ));

        // Disabling the pack falls back to default cleanly.
        provider.items.lock().unwrap().clear();
        assert_eq!(service.active().unwrap().skin.id, "default");
    }
}
