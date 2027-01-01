//! Messages for the person who started the program, before or without a window.
//!
//! On Windows `wp-gui.exe` is a window program, so that no console opens beside it. It then has no
//! standard output when it is started from a command prompt. [`attach`] borrows that prompt's
//! console for `--help`, for errors and for the JSON of the test options. Output that goes to a
//! file or a pipe works without it and is left alone.

/// Call before printing; does nothing on systems where every program has its output.
pub fn attach() {
    #[cfg(windows)]
    windows::attach();
}

/// Report an error that ends the program.
pub fn fatal(message: &str) {
    attach();
    eprintln!("error: {message}");
    #[cfg(windows)]
    if !windows::can_be_read() {
        // Started from the desktop: nobody would see the line above.
        windows::message_box(message);
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    type Handle = *mut c_void;

    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const GENERIC_READ_WRITE: u32 = 0xC000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const OPEN_EXISTING: u32 = 3;
    const MB_ICONERROR: u32 = 0x10;

    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(which: u32) -> Handle;
        fn SetStdHandle(which: u32, handle: Handle) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
    }
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(owner: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn missing(handle: Handle) -> bool {
        handle.is_null() || handle as isize == -1
    }

    pub fn can_be_read() -> bool {
        // SAFETY: no pointers are passed.
        unsafe { !missing(GetStdHandle(STD_ERROR_HANDLE)) }
    }

    pub fn attach() {
        let streams = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
        // SAFETY: the strings live through the calls, and the handles are the system's own.
        unsafe {
            let empty = streams.map(|s| missing(GetStdHandle(s)));
            if !empty.contains(&true) || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                return;
            }
            let name = wide("CONOUT$");
            for (stream, _) in streams.iter().zip(empty).filter(|(_, empty)| *empty) {
                let console = CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ_WRITE,
                    FILE_SHARE_READ_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                );
                if !missing(console) {
                    SetStdHandle(*stream, console);
                }
            }
        }
    }

    pub fn message_box(text: &str) {
        let (text, title) = (wide(text), wide("wordexact"));
        // SAFETY: both strings end in 0 and live through the call.
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR);
        }
    }
}
