//! Remembers the vault passphrase in the OS credential store.

use std::sync::Mutex;
use zeroize::Zeroizing;

pub trait Keystore: Send + Sync {
    fn available(&self) -> bool;
    /// `None` on any failure.
    fn get(&self) -> Option<String>;
    fn set(&self, passphrase: &str) -> bool;
    fn clear(&self);
}

pub const KEYSTORE_SERVICE: &str = "org.raumdock.subraum";
pub const KEYSTORE_ACCOUNT: &str = "singularity-vault";

/// Outcome of a read on a credential backend.
#[derive(Debug, PartialEq)]
enum ReadErr {
    NoEntry,
    Other,
}

/// Minimal credential backend, so the probe logic is testable with a fake.
trait Backend: Send + Sync {
    fn read(&self) -> Result<Zeroizing<String>, ReadErr>;
    fn write(&self, value: &str) -> bool;
    fn delete(&self);
}

/// Read-only probe: a stored value or "no entry" both mean the store works.
fn probe(b: &dyn Backend) -> bool {
    matches!(b.read(), Ok(_) | Err(ReadErr::NoEntry))
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod os {
    use super::*;

    pub struct KeyringBackend(pub &'static str);

    impl KeyringBackend {
        fn entry(&self) -> Option<keyring::Entry> {
            keyring::Entry::new(self.0, KEYSTORE_ACCOUNT)
                .map_err(|e| tracing::debug!("keyring entry: {e}"))
                .ok()
        }
    }

    impl Backend for KeyringBackend {
        fn read(&self) -> Result<Zeroizing<String>, ReadErr> {
            let Some(e) = self.entry() else { return Err(ReadErr::Other) };
            match e.get_password() {
                Ok(v) => Ok(Zeroizing::new(v)),
                Err(keyring::Error::NoEntry) => Err(ReadErr::NoEntry),
                Err(e) => {
                    tracing::debug!("keyring read: {e}");
                    Err(ReadErr::Other)
                }
            }
        }
        fn write(&self, value: &str) -> bool {
            let Some(e) = self.entry() else { return false };
            e.set_password(value).map_err(|e| tracing::debug!("keyring write: {e}")).is_ok()
        }
        fn delete(&self) {
            if let Some(e) = self.entry() {
                if let Err(e) = e.delete_credential() {
                    tracing::debug!("keyring delete: {e}");
                }
            }
        }
    }
}

/// Backend for targets without a usable credential store: nothing works.
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod os {
    use super::*;

    pub struct KeyringBackend(#[allow(dead_code)] pub &'static str);

    impl Backend for KeyringBackend {
        fn read(&self) -> Result<Zeroizing<String>, ReadErr> {
            Err(ReadErr::Other)
        }
        fn write(&self, _value: &str) -> bool {
            false
        }
        fn delete(&self) {}
    }
}

/// The platform credential store. Mobile targets: unavailable, all no-ops.
pub struct OsKeystore {
    backend: Box<dyn Backend>,
    available: std::sync::OnceLock<bool>,
}

impl OsKeystore {
    pub fn new() -> OsKeystore {
        Self::for_service(KEYSTORE_SERVICE)
    }

    /// Under another service name: two apps on one machine (the released one
    /// and the beta) must not overwrite each other's passphrase.
    pub fn for_service(service: &'static str) -> OsKeystore {
        OsKeystore { backend: Box::new(os::KeyringBackend(service)), available: std::sync::OnceLock::new() }
    }
}

impl Default for OsKeystore {
    fn default() -> Self {
        Self::new()
    }
}

impl Keystore for OsKeystore {
    fn available(&self) -> bool {
        *self.available.get_or_init(|| probe(self.backend.as_ref()))
    }
    fn get(&self) -> Option<String> {
        if !self.available() {
            return None;
        }
        self.backend.read().ok().map(|v| (*v).clone())
    }
    fn set(&self, passphrase: &str) -> bool {
        self.available() && self.backend.write(passphrase)
    }
    fn clear(&self) {
        if self.available() {
            self.backend.delete();
        }
    }
}

/// In-memory stand-in for the OS keystore, for tests.
pub struct MemKeystore {
    available: bool,
    slot: Mutex<Option<String>>,
}

impl MemKeystore {
    pub fn new(available: bool) -> MemKeystore {
        MemKeystore { available, slot: Mutex::new(None) }
    }
}

impl Keystore for MemKeystore {
    fn available(&self) -> bool {
        self.available
    }
    fn get(&self) -> Option<String> {
        if !self.available {
            return None;
        }
        self.slot.lock().ok()?.clone()
    }
    fn set(&self, passphrase: &str) -> bool {
        if !self.available {
            return false;
        }
        match self.slot.lock() {
            Ok(mut g) => {
                *g = Some(passphrase.to_string());
                true
            }
            Err(_) => false,
        }
    }
    fn clear(&self) {
        if let Ok(mut g) = self.slot.lock() {
            *g = None;
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn mem_keystore_round_trip() {
        let k = MemKeystore::new(true);
        assert!(k.available());
        assert_eq!(k.get(), None);
        assert!(k.set("pw"));
        assert_eq!(k.get(), Some("pw".to_string()));
        assert!(k.set("pw2"));
        assert_eq!(k.get(), Some("pw2".to_string()));
        k.clear();
        assert_eq!(k.get(), None);
    }

    #[test]
    fn unavailable_keystore_stores_nothing() {
        let k = MemKeystore::new(false);
        assert!(!k.available());
        assert!(!k.set("x"));
        assert_eq!(k.get(), None);
    }

    struct Fake {
        value: Mutex<Option<String>>,
        writes: Arc<AtomicUsize>,
        read_err: bool,
    }
    impl Backend for Fake {
        fn read(&self) -> Result<Zeroizing<String>, ReadErr> {
            if self.read_err {
                return Err(ReadErr::Other);
            }
            self.value.lock().unwrap().clone().map(Zeroizing::new).ok_or(ReadErr::NoEntry)
        }
        fn write(&self, v: &str) -> bool {
            self.writes.fetch_add(1, Ordering::SeqCst);
            *self.value.lock().unwrap() = Some(v.to_string());
            true
        }
        fn delete(&self) {
            self.writes.fetch_add(1, Ordering::SeqCst);
            *self.value.lock().unwrap() = None;
        }
    }

    fn fake(value: Option<&str>, read_err: bool) -> (OsKeystore, Arc<AtomicUsize>) {
        let writes = Arc::new(AtomicUsize::new(0));
        let b = Fake { value: Mutex::new(value.map(String::from)), writes: writes.clone(), read_err };
        (OsKeystore { backend: Box::new(b), available: std::sync::OnceLock::new() }, writes)
    }

    #[test]
    fn probe_never_writes() {
        let (k, writes) = fake(Some("secret"), false);
        assert!(k.available());
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert_eq!(k.get(), Some("secret".to_string()));

        let (k, writes) = fake(None, false);
        assert!(k.available());
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert_eq!(k.get(), None);
    }

    #[test]
    fn probe_failure_means_unavailable_and_blocks_everything() {
        let (k, writes) = fake(Some("secret"), true);
        assert!(!k.available());
        assert_eq!(k.get(), None);
        assert!(!k.set("x"));
        k.clear();
        assert_eq!(writes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn os_keystore_set_get_clear_through_backend() {
        let (k, _) = fake(None, false);
        assert!(k.set("pw"));
        assert_eq!(k.get(), Some("pw".to_string()));
        k.clear();
        assert_eq!(k.get(), None);
    }
}
