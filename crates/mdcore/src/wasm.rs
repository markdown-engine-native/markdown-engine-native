//! Browser build only (`wasm32-unknown-unknown`): what the web shell needs besides the C interface.
//!
//! The web shell calls the same `md_*` functions as the other shells (they are the module's
//! exports); text goes in and out through linear memory, so it needs to reserve and free buffers
//! there. The module imports two functions from `env`: `md_host_now_ms` (`clock.rs`) and
//! `md_host_panic`, which receives the message of an engine panic (a panic stops the call with a
//! trap: there is no unwinding in this build).

use std::alloc::{Layout, alloc, dealloc};

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn md_host_panic(utf8: *const u8, len: usize);
}

/// Sets up the panic message hook; call once after instantiating the module.
#[unsafe(no_mangle)]
pub extern "C" fn md_wasm_init() {
    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        unsafe { md_host_panic(msg.as_ptr(), msg.len()) };
    }));
}

/// Reserves `len` bytes (8-byte aligned) in the module's memory; null for 0 bytes or no memory.
#[unsafe(no_mangle)]
pub extern "C" fn md_alloc(len: usize) -> *mut u8 {
    match Layout::from_size_align(len, 8) {
        Ok(l) if len > 0 => unsafe { alloc(l) },
        _ => std::ptr::null_mut(),
    }
}

/// Frees a buffer from `md_alloc` (same `len`).
///
/// # Safety
/// `p` from `md_alloc(len)`, not freed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_dealloc(p: *mut u8, len: usize) {
    if let (false, Ok(l)) = (p.is_null(), Layout::from_size_align(len, 8)) {
        if len > 0 {
            unsafe { dealloc(p, l) };
        }
    }
}
