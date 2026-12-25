//! Finds the WebView2 of Windows. The small library of Microsoft that does it is inside this program and is
//! written into the folder of the pages when the first one opens, so that no second file has to lie beside
//! the program, and a computer without it starts the program all the same.

use std::path::Path;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler, ICoreWebView2EnvironmentOptions,
};
use windows::Win32::Foundation::{ERROR_INVALID_FUNCTION, HANDLE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{Error, HRESULT, HSTRING, Interface, PCWSTR, Result, s};

const LOADER: &[u8] = include_bytes!("../loader/WebView2Loader.dll");

type Create = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut core::ffi::c_void, *mut core::ffi::c_void) -> HRESULT;

/// Writes the library if it is not there exactly as it is in this program.
fn write_down(folder: &Path) -> std::io::Result<std::path::PathBuf> {
    let file = folder.join("WebView2Loader.dll");
    if std::fs::read(&file).is_ok_and(|there| there == LOADER) {
        return Ok(file);
    }
    std::fs::create_dir_all(folder)?;
    let new = folder.join(format!("WebView2Loader-{}.new", std::process::id()));
    std::fs::write(&new, LOADER)?;
    std::fs::rename(&new, &file)?;
    Ok(file)
}

/// # Safety
/// Only on the thread of the windows, which has a message loop.
pub unsafe fn create_environment(
    folder: &Path,
    options: &ICoreWebView2EnvironmentOptions,
    ready: &ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler,
) -> Result<()> {
    // Windows wants whole paths here.
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    let file = write_down(&folder).map_err(Error::from)?;
    // SAFETY: the library is the one of Microsoft that is inside this program, and the function has this
    // signature in it. It stays loaded until the program ends.
    unsafe {
        let how = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let library = LoadLibraryExW(&HSTRING::from(file.as_path()), None::<HANDLE>, how)?;
        let Some(create) = GetProcAddress(library, s!("CreateCoreWebView2EnvironmentWithOptions")) else {
            return Err(Error::from_hresult(ERROR_INVALID_FUNCTION.to_hresult()));
        };
        let create: Create = std::mem::transmute(create);
        let data = HSTRING::from(folder.join("data").as_path());
        create(PCWSTR::null(), PCWSTR(data.as_ptr()), options.as_raw(), ready.as_raw()).ok()
    }
}
