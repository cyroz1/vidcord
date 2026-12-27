#[cfg(target_os = "windows")]
struct WindowsItemIdList(*mut windows_sys::Win32::UI::Shell::Common::ITEMIDLIST);

#[cfg(target_os = "windows")]
impl Drop for WindowsItemIdList {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::UI::Shell::ILFree(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
struct WindowsComGuard {
    initialized: bool,
}

#[cfg(target_os = "windows")]
impl WindowsComGuard {
    fn initialize() -> Self {
        let initialized =
            unsafe { windows_sys::Win32::System::Com::CoInitialize(std::ptr::null()) >= 0 };
        Self { initialized }
    }
}

#[cfg(target_os = "windows")]
impl Drop for WindowsComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                windows_sys::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn show_files_in_file_explorer_windows(files: &[std::path::PathBuf]) -> Result<(), String> {
    use std::collections::HashMap;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, SHOpenFolderAndSelectItems};

    let _com = WindowsComGuard::initialize();
    let files = files
        .iter()
        .map(|file| normalize_windows_shell_path(file.as_path()))
        .collect::<Vec<_>>();
    let mut grouped = HashMap::<std::path::PathBuf, Vec<&std::path::Path>>::new();
    for file in &files {
        let parent = file.parent().ok_or_else(|| {
            format!(
                "Could not determine the output folder for {}.",
                file.display()
            )
        })?;
        grouped.entry(parent.to_path_buf()).or_default().push(file);
    }

    for (parent, files) in grouped {
        let parent_wide = parent
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let parent_item = unsafe { ILCreateFromPathW(parent_wide.as_ptr()) };
        if parent_item.is_null() {
            return Err(format!(
                "Could not open the output folder {}.",
                parent.display()
            ));
        }
        let _parent_item = WindowsItemIdList(parent_item);

        let mut item_lists = Vec::with_capacity(files.len());
        for file in files {
            let file_wide = file
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            let item = unsafe { ILCreateFromPathW(file_wide.as_ptr()) };
            if item.is_null() {
                return Err(format!(
                    "Could not select the output file {}.",
                    file.display()
                ));
            }
            item_lists.push(WindowsItemIdList(item));
        }
        let item_pointers = item_lists
            .iter()
            .map(|item| item.0 as *const ITEMIDLIST)
            .collect::<Vec<_>>();
        let result = unsafe {
            SHOpenFolderAndSelectItems(
                parent_item as *const ITEMIDLIST,
                item_pointers.len() as u32,
                item_pointers.as_ptr(),
                0,
            )
        };
        if result != 0 {
            return Err(format!(
                "Could not reveal the output files in {} (HRESULT 0x{:08X}).",
                parent.display(),
                result as u32
            ));
        }
    }
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_shell_path(path: &std::path::Path) -> std::path::PathBuf {
    let path = path.to_string_lossy();
    if let Some(unc_path) = path.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{unc_path}"));
    }
    if let Some(path) = path.strip_prefix(r"\\?\") {
        return std::path::PathBuf::from(path);
    }
    path.into_owned().into()
}
