//! Singularity client core: identities, the encrypted vault, the OS keystore,
//! the server connection and the manager that ties them together.
pub mod conn;
pub mod files;
pub mod identity;
pub(crate) mod kem;
pub mod keystore;
pub mod manager;
pub mod tls;
pub mod vault;
pub mod voice;

#[cfg(test)]
pub(crate) mod test_util;
