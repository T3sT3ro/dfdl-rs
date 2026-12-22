//! The WebAssembly interface. JavaScript writes a request into the buffer that
//! [`dfdl_input`] returns, calls [`dfdl_run`], and reads the number of bytes of JSON that it
//! returns from [`dfdl_output`]. Rust code here never reads through a raw pointer.

#![allow(unsafe_code)] // only for #[unsafe(no_mangle)]

use crate::{Request, error_json, run};
use std::cell::RefCell;

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Returns a buffer of `len` bytes for the next request.
#[unsafe(no_mangle)]
pub extern "C" fn dfdl_input(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|b| {
        b.clear();
        b.resize(len, 0);
        b.as_mut_ptr()
    })
}

/// Runs the request in the input buffer and returns the length of the JSON result.
#[unsafe(no_mangle)]
pub extern "C" fn dfdl_run() -> usize {
    let json = INPUT.with_borrow(|b| match Request::decode(b) {
        Ok(r) => run(&r),
        Err(m) => error_json(&m),
    });
    OUTPUT.with_borrow_mut(|o| {
        *o = json.into_bytes();
        o.len()
    })
}

/// The JSON result of the last request.
#[unsafe(no_mangle)]
pub extern "C" fn dfdl_output() -> *const u8 {
    OUTPUT.with_borrow(|o| o.as_ptr())
}
