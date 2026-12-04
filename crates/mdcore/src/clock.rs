//! A monotonic clock that also works in the browser.
//!
//! `std::time::Instant::now()` panics on `wasm32-unknown-unknown` (no clock there). In that build
//! the web shell provides `md_host_now_ms` (the page's `performance.now()`) as an import, and
//! `Instant` here is a thin wrapper over it. Everywhere else it is the standard `Instant`.

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;

#[cfg(target_arch = "wasm32")]
mod web {
    use std::time::Duration;

    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        /// Milliseconds from an arbitrary start, never going backwards (`performance.now()`).
        fn md_host_now_ms() -> f64;
    }

    #[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
    pub struct Instant(f64);

    impl Instant {
        pub fn now() -> Self {
            Instant(unsafe { md_host_now_ms() })
        }

        pub fn duration_since(&self, earlier: Instant) -> Duration {
            Duration::from_secs_f64(((self.0 - earlier.0) / 1000.0).max(0.0))
        }

        pub fn elapsed(&self) -> Duration {
            Instant::now().duration_since(*self)
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::Instant;
