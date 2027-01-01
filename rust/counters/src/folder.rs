//! Finds a folder by its number on the disk.

use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdType, GetFinalPathNameByHandleW, OpenFileById,
};

/// Where the folder with this number is now, on the disk of `beside`, such as `C:\`. It has the mark `\\?\` before it.
pub fn folder_with(number: u64, beside: &Path) -> Option<PathBuf> {
    // Windows opens a folder only for who says that it may be one. Reading its content is not asked for.
    let disk = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(beside)
        .ok()?;
    let id = FILE_ID_DESCRIPTOR {
        dwSize: u32::try_from(size_of::<FILE_ID_DESCRIPTOR>()).ok()?,
        Type: FileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 {
            FileId: number.cast_signed(),
        },
    };
    let shared = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: `disk` is open and `id` lives through the call.
    let folder = unsafe {
        OpenFileById(
            HANDLE(disk.as_raw_handle()),
            &raw const id,
            0,
            shared,
            None,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    }
    .ok()?;
    // SAFETY: the handle was just made for this function alone, and the file closes it.
    let folder = unsafe { File::from_raw_handle(folder.0) };
    let mut path = vec![0; 32_768];
    // SAFETY: the handle is open.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(folder.as_raw_handle()),
            &mut path,
            FILE_NAME_NORMALIZED,
        )
    };
    let length = usize::try_from(length)
        .ok()
        .filter(|length| (1..path.len()).contains(length))?;
    Some(std::ffi::OsString::from_wide(&path[..length]).into())
}
