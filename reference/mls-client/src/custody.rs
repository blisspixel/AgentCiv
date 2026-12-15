//! Cross-platform secret custody and rollback anchor storage traits for `agentciv-mls`.
//!
//! This module separates secret custody ([`SecretBackend`]) and rollback anchor storage
//! ([`AnchorStore`]) from the state encryption and rollback-guard logic in [`crate::store`]:
//!
//! - On Linux, [`OsKeyringBackend`] talks to the FreeDesktop Secret Service
//!   (`org.freedesktop.secrets`) through pure-Rust `oo7` over `zbus`. On headless hosts without a
//!   running Secret Service daemon it fails closed with [`CustodyError::Unavailable`]; it never
//!   falls back silently to plaintext or disk files.
//! - On macOS, [`OsKeyringBackend`] uses the native user Keychain via
//!   `apple-native-keyring-store`.
//! - On Windows, [`OsKeyringBackend`] uses Windows Credential Manager via
//!   `windows-native-keyring-store`.
//! - [`MemorySecretBackend`] provides a deterministic in-memory backend for unit and integration
//!   tests on headless machines.
//!
//! Storing the rollback anchor in the OS keyring (`--anchor-keyring ACCOUNT`) keeps the anchor
//! off the filesystem holding `state.sealed`, closing the same-filesystem snapshot rollback gap
//! that a sibling `.anchor` file cannot close. Unencrypted `--insecure-plaintext-state` remains
//! unanchored by design.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use zeroize::Zeroizing;

/// Keyring service name used for passphrases stored via `--passphrase-keyring`.
pub const PASSPHRASE_SERVICE: &str = "agentciv-mls-passphrase";
/// Keyring service name used for rollback anchors stored via `--anchor-keyring`.
pub const ANCHOR_SERVICE: &str = "agentciv-mls-anchor";
/// Maximum byte length of a keyring account identifier.
pub const MAX_KEYRING_ACCOUNT_BYTES: usize = 128;
/// Maximum byte length of a secret read from or written to a keyring entry.
pub const MAX_KEYRING_SECRET_BYTES: usize = 8 * 1024;

/// Why a secret backend operation failed. Codes are fixed strings and never carry secrets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustodyError {
    /// The keyring account identifier is empty, too long, or uses disallowed characters.
    InvalidAccount,
    /// The OS keyring or Secret Service daemon is unreachable, locked, or refused access.
    Unavailable,
    /// No secret exists under this service and account.
    NotFound,
    /// The secret exceeds [`MAX_KEYRING_SECRET_BYTES`].
    TooLarge,
}

impl CustodyError {
    /// Stable machine-readable error code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidAccount => "keyring_account_invalid",
            Self::Unavailable => "keyring_unavailable",
            Self::NotFound => "keyring_not_found",
            Self::TooLarge => "keyring_secret_too_large",
        }
    }
}

impl fmt::Display for CustodyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for CustodyError {}

/// Validate a keyring account identifier: 1..=128 ASCII bytes of `[A-Za-z0-9._:@-]`,
/// excluding relative path segments `.` and `..`.
pub fn validate_account(account: &str) -> Result<(), CustodyError> {
    let valid = !account.is_empty()
        && account.len() <= MAX_KEYRING_ACCOUNT_BYTES
        && !matches!(account, "." | "..")
        && account.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':' | b'@')
        });
    if valid {
        Ok(())
    } else {
        Err(CustodyError::InvalidAccount)
    }
}

/// Abstract secret custody backend (OS keyring or in-memory test double).
pub trait SecretBackend: Send + Sync {
    /// Read the secret bytes for `(service, account)`, or `Ok(None)` when absent.
    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CustodyError>;

    /// Store or replace the secret bytes for `(service, account)`.
    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), CustodyError>;

    /// Delete the entry for `(service, account)` if present.
    fn delete_secret(&self, service: &str, account: &str) -> Result<(), CustodyError>;

    /// Short human-readable backend label (never contains secrets).
    fn backend_name(&self) -> &'static str;
}

/// Raw result of reading a rollback anchor from an [`AnchorStore`].
#[derive(Debug)]
pub enum AnchorRaw {
    /// No anchor exists yet.
    Missing,
    /// The stored anchor is unreadable, improperly permissioned, oversized, or unavailable.
    Invalid,
    /// Raw anchor document bytes.
    Found(Vec<u8>),
}

/// Abstract rollback anchor persistence backend (filesystem file or OS keyring entry).
pub trait AnchorStore: Send + Sync {
    /// Read raw anchor bytes without throwing away the distinction between missing and invalid.
    fn read_raw(&self) -> AnchorRaw;

    /// Durably write or replace the anchor bytes.
    fn write_raw(&self, bytes: &[u8]) -> Result<(), crate::store::StoreError>;

    /// Short machine-readable kind (`"file"` or `"keyring"`).
    fn kind(&self) -> &'static str;
}

/// Rollback anchor stored in a [`SecretBackend`] under [`ANCHOR_SERVICE`].
pub struct KeyringAnchorStore {
    backend: Arc<dyn SecretBackend>,
    service: String,
    account: String,
}

impl KeyringAnchorStore {
    /// Create a keyring-backed anchor store for `account`, validating the account name first.
    pub fn new(backend: Arc<dyn SecretBackend>, account: &str) -> Result<Self, CustodyError> {
        validate_account(account)?;
        Ok(Self {
            backend,
            service: ANCHOR_SERVICE.to_owned(),
            account: account.to_owned(),
        })
    }
}

impl AnchorStore for KeyringAnchorStore {
    fn read_raw(&self) -> AnchorRaw {
        match self.backend.get_secret(&self.service, &self.account) {
            Ok(None) => AnchorRaw::Missing,
            Ok(Some(bytes)) => {
                if bytes.len() > MAX_KEYRING_SECRET_BYTES {
                    AnchorRaw::Invalid
                } else {
                    AnchorRaw::Found(bytes.to_vec())
                }
            }
            Err(_) => AnchorRaw::Invalid,
        }
    }

    fn write_raw(&self, bytes: &[u8]) -> Result<(), crate::store::StoreError> {
        self.backend
            .set_secret(&self.service, &self.account, bytes)
            .map_err(|_| crate::store::StoreError::WriteFailed)
    }

    fn kind(&self) -> &'static str {
        "keyring"
    }
}

type SecretMap = BTreeMap<(String, String), Zeroizing<Vec<u8>>>;

/// Deterministic in-memory [`SecretBackend`] for tests (supports simulated unavailability).
#[derive(Default)]
pub struct MemorySecretBackend {
    entries: Mutex<SecretMap>,
    unavailable: Mutex<bool>,
}

impl MemorySecretBackend {
    /// Create an empty, available in-memory secret store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an in-memory backend that fails closed with [`CustodyError::Unavailable`],
    /// matching a headless Linux host without a Secret Service daemon.
    pub fn unavailable() -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
            unavailable: Mutex::new(true),
        }
    }

    /// Toggle simulated unavailability.
    pub fn set_unavailable(&self, flag: bool) {
        if let Ok(mut guard) = self.unavailable.lock() {
            *guard = flag;
        }
    }

    fn check_available(&self) -> Result<(), CustodyError> {
        let unavailable = self
            .unavailable
            .lock()
            .map_err(|_| CustodyError::Unavailable)?;
        if *unavailable {
            return Err(CustodyError::Unavailable);
        }
        Ok(())
    }
}

impl SecretBackend for MemorySecretBackend {
    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CustodyError> {
        validate_account(account)?;
        self.check_available()?;
        let guard = self.entries.lock().map_err(|_| CustodyError::Unavailable)?;
        Ok(guard
            .get(&(service.to_owned(), account.to_owned()))
            .cloned())
    }

    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), CustodyError> {
        validate_account(account)?;
        if secret.len() > MAX_KEYRING_SECRET_BYTES {
            return Err(CustodyError::TooLarge);
        }
        self.check_available()?;
        let mut guard = self.entries.lock().map_err(|_| CustodyError::Unavailable)?;
        guard.insert(
            (service.to_owned(), account.to_owned()),
            Zeroizing::new(secret.to_vec()),
        );
        Ok(())
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<(), CustodyError> {
        validate_account(account)?;
        self.check_available()?;
        let mut guard = self.entries.lock().map_err(|_| CustodyError::Unavailable)?;
        guard.remove(&(service.to_owned(), account.to_owned()));
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "memory"
    }
}

/// Native OS keyring backend: FreeDesktop Secret Service on Linux, Keychain on macOS,
/// Credential Manager on Windows. Always fails closed when unavailable.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsKeyringBackend;

impl OsKeyringBackend {
    /// Create a handle to the platform's native keyring backend.
    pub const fn new() -> Self {
        Self
    }
}

#[cfg(target_os = "linux")]
impl OsKeyringBackend {
    fn run_async<T, F>(&self, fut: F) -> Result<T, CustodyError>
    where
        T: Send,
        F: std::future::Future<Output = Result<T, CustodyError>> + Send,
    {
        let drive = move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| CustodyError::Unavailable)?;
            rt.block_on(fut)
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            std::thread::scope(|scope| {
                scope
                    .spawn(drive)
                    .join()
                    .map_err(|_| CustodyError::Unavailable)?
            })
        } else {
            drive()
        }
    }
}

#[cfg(target_os = "linux")]
impl SecretBackend for OsKeyringBackend {
    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CustodyError> {
        validate_account(account)?;
        let service = service.to_owned();
        let account = account.to_owned();
        self.run_async(async move {
            let svc = oo7::dbus::Service::new()
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let collection = svc
                .default_collection()
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let attrs = [("service", service.as_str()), ("account", account.as_str())];
            let items = collection
                .search_items(&attrs)
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let Some(item) = items.first() else {
                return Ok(None);
            };
            let secret = item.secret().await.map_err(|_| CustodyError::Unavailable)?;
            let bytes = secret.as_bytes();
            if bytes.len() > MAX_KEYRING_SECRET_BYTES {
                return Err(CustodyError::TooLarge);
            }
            Ok(Some(Zeroizing::new(bytes.to_vec())))
        })
    }

    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), CustodyError> {
        validate_account(account)?;
        if secret.len() > MAX_KEYRING_SECRET_BYTES {
            return Err(CustodyError::TooLarge);
        }
        let service = service.to_owned();
        let account = account.to_owned();
        let secret = Zeroizing::new(secret.to_vec());
        self.run_async(async move {
            let svc = oo7::dbus::Service::new()
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let collection = svc
                .default_collection()
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let label = format!("{service}:{account}");
            let attrs = [("service", service.as_str()), ("account", account.as_str())];
            collection
                .create_item(
                    &label,
                    &attrs,
                    oo7::Secret::blob(secret.as_slice()),
                    true,
                    None,
                )
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            Ok(())
        })
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<(), CustodyError> {
        validate_account(account)?;
        let service = service.to_owned();
        let account = account.to_owned();
        self.run_async(async move {
            let svc = oo7::dbus::Service::new()
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let collection = svc
                .default_collection()
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            let attrs = [("service", service.as_str()), ("account", account.as_str())];
            let items = collection
                .search_items(&attrs)
                .await
                .map_err(|_| CustodyError::Unavailable)?;
            for item in items {
                item.delete(None)
                    .await
                    .map_err(|_| CustodyError::Unavailable)?;
            }
            Ok(())
        })
    }

    fn backend_name(&self) -> &'static str {
        "linux_secret_service"
    }
}

#[cfg(target_os = "macos")]
impl OsKeyringBackend {
    fn entry(service: &str, account: &str) -> Result<keyring_core::Entry, CustodyError> {
        use keyring_core::api::CredentialStoreApi as _;
        validate_account(account)?;
        let store = apple_native_keyring_store::keychain::Store::new()
            .map_err(|_| CustodyError::Unavailable)?;
        store
            .build(service, account, None)
            .map_err(|_| CustodyError::Unavailable)
    }
}

#[cfg(target_os = "windows")]
impl OsKeyringBackend {
    fn entry(service: &str, account: &str) -> Result<keyring_core::Entry, CustodyError> {
        use keyring_core::api::CredentialStoreApi as _;
        validate_account(account)?;
        let store =
            windows_native_keyring_store::Store::new().map_err(|_| CustodyError::Unavailable)?;
        store
            .build(service, account, None)
            .map_err(|_| CustodyError::Unavailable)
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl SecretBackend for OsKeyringBackend {
    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CustodyError> {
        let entry = Self::entry(service, account)?;
        match entry.get_secret() {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                if bytes.len() > MAX_KEYRING_SECRET_BYTES {
                    return Err(CustodyError::TooLarge);
                }
                Ok(Some(bytes))
            }
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(_) => Err(CustodyError::Unavailable),
        }
    }

    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), CustodyError> {
        if secret.len() > MAX_KEYRING_SECRET_BYTES {
            return Err(CustodyError::TooLarge);
        }
        let entry = Self::entry(service, account)?;
        entry
            .set_secret(secret)
            .map_err(|_| CustodyError::Unavailable)
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<(), CustodyError> {
        let entry = Self::entry(service, account)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(_) => Err(CustodyError::Unavailable),
        }
    }

    fn backend_name(&self) -> &'static str {
        #[cfg(target_os = "macos")]
        {
            "macos_keychain"
        }
        #[cfg(target_os = "windows")]
        {
            "windows_credential_manager"
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
impl SecretBackend for OsKeyringBackend {
    fn get_secret(
        &self,
        _service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CustodyError> {
        validate_account(account)?;
        Err(CustodyError::Unavailable)
    }

    fn set_secret(&self, _service: &str, account: &str, secret: &[u8]) -> Result<(), CustodyError> {
        validate_account(account)?;
        if secret.len() > MAX_KEYRING_SECRET_BYTES {
            return Err(CustodyError::TooLarge);
        }
        Err(CustodyError::Unavailable)
    }

    fn delete_secret(&self, _service: &str, account: &str) -> Result<(), CustodyError> {
        validate_account(account)?;
        Err(CustodyError::Unavailable)
    }

    fn backend_name(&self) -> &'static str {
        "unsupported"
    }
}

/// Read a passphrase from `backend` under [`PASSPHRASE_SERVICE`] and `account`.
pub fn load_passphrase(
    backend: &dyn SecretBackend,
    account: &str,
) -> Result<crate::store::Passphrase, CustodyError> {
    let bytes = backend
        .get_secret(PASSPHRASE_SERVICE, account)?
        .ok_or(CustodyError::NotFound)?;
    crate::store::Passphrase::new(bytes.to_vec()).map_err(|_| CustodyError::Unavailable)
}

/// Store a passphrase in `backend` under [`PASSPHRASE_SERVICE`] and `account`.
pub fn store_passphrase(
    backend: &dyn SecretBackend,
    account: &str,
    passphrase: &[u8],
) -> Result<(), CustodyError> {
    backend.set_secret(PASSPHRASE_SERVICE, account, passphrase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_validation_refuses_bad_and_relative_names() {
        for ok in ["alice", "alice@example", "agent:01", "room-a_b.c"] {
            assert!(validate_account(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a b",
            "a\nb",
            "a#b",
            &"x".repeat(MAX_KEYRING_ACCOUNT_BYTES + 1),
        ] {
            assert_eq!(validate_account(bad), Err(CustodyError::InvalidAccount));
        }
    }

    #[test]
    fn memory_backend_round_trips_and_fails_closed_when_unavailable() {
        let backend = Arc::new(MemorySecretBackend::new());
        assert_eq!(backend.backend_name(), "memory");
        assert!(
            backend
                .get_secret(PASSPHRASE_SERVICE, "alice")
                .unwrap()
                .is_none()
        );
        store_passphrase(backend.as_ref(), "alice", b"correct horse battery staple")
            .expect("store");
        assert!(load_passphrase(backend.as_ref(), "alice").is_ok());
        assert_eq!(
            backend.set_secret(
                PASSPHRASE_SERVICE,
                "alice",
                &vec![b'x'; MAX_KEYRING_SECRET_BYTES + 1]
            ),
            Err(CustodyError::TooLarge)
        );
        let anchor =
            KeyringAnchorStore::new(Arc::clone(&backend) as Arc<dyn SecretBackend>, "alice")
                .expect("anchor");
        assert_eq!(anchor.kind(), "keyring");
        assert!(matches!(anchor.read_raw(), AnchorRaw::Missing));
        anchor.write_raw(b"{\"format\":\"ok\"}").expect("write");
        assert!(matches!(anchor.read_raw(), AnchorRaw::Found(b) if b == b"{\"format\":\"ok\"}"));

        backend.set_unavailable(true);
        assert_eq!(
            backend.get_secret(PASSPHRASE_SERVICE, "alice"),
            Err(CustodyError::Unavailable)
        );
        assert!(matches!(anchor.read_raw(), AnchorRaw::Invalid));
        assert!(anchor.write_raw(b"{}").is_err());

        backend.set_unavailable(false);
        backend
            .delete_secret(PASSPHRASE_SERVICE, "alice")
            .expect("delete");
        assert_eq!(
            load_passphrase(backend.as_ref(), "alice").err(),
            Some(CustodyError::NotFound)
        );
    }

    #[test]
    fn custody_error_codes_are_stable() {
        assert_eq!(
            CustodyError::InvalidAccount.code(),
            "keyring_account_invalid"
        );
        assert_eq!(CustodyError::Unavailable.code(), "keyring_unavailable");
        assert_eq!(CustodyError::NotFound.code(), "keyring_not_found");
        assert_eq!(CustodyError::TooLarge.code(), "keyring_secret_too_large");
        assert_eq!(CustodyError::Unavailable.to_string(), "keyring_unavailable");
    }
}
