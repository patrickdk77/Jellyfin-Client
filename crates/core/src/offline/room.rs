use std::path::Path;

/// How many bytes the user can still write to the disk that a folder is on, also before the folder exists.
pub fn free_room(dir: &Path) -> Option<u64> {
    let dir = dir.ancestors().find(|dir| dir.is_dir())?;
    #[cfg(unix)]
    {
        let disk = rustix::fs::statvfs(dir).ok()?;
        Some(disk.f_bavail * disk.f_frsize)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        let is_known = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                name.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (is_known != 0).then_some(free)
    }
}
