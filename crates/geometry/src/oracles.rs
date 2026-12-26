//! Whether this program holds what the core works out by a shortcut to the whole computation, its twin.
//!
//! The twins are built only for tests (`cfg(any(test, feature = "oracles"))`): a program that ships has none of them. Every local
//! build has them, so that the tests and the applications share one build of each crate, and an application lets go of them at
//! its start ([`let_go`]). Written so: `#[cfg(any(test, feature = "oracles"))] if crate::oracles::held() { … }`.

#[cfg(any(test, feature = "oracles"))]
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether a shortcut is held to its twin now.
#[inline]
pub fn held() -> bool {
    #[cfg(any(test, feature = "oracles"))]
    return HELD.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(any(test, feature = "oracles")))]
    false
}

/// From here on this program works as the one that ships, without the twins. An application's `main` says so first.
pub fn let_go() {
    #[cfg(any(test, feature = "oracles"))]
    HELD.store(false, std::sync::atomic::Ordering::Relaxed);
}
