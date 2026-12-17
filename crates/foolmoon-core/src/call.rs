//! One word from one FoolMoon app to another: "quit", "show". A named event per app and word, so
//! whoever waits for it waits in Windows and costs nothing, and an installer can say it too.

#[cfg(windows)]
pub use win::*;

/// The event behind a word, as installers spell it.
pub fn name(id: &str, word: &str) -> String {
    format!("Local\\FoolMoon.{id}.{word}")
}

#[cfg(windows)]
mod win {
    use crate::system::wide;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};

    struct Event(HANDLE);
    unsafe impl Send for Event {}
    impl Drop for Event {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Runs `heard` each time somebody says `word` to the app `id`, for as long as the program runs.
    pub fn on(id: &str, word: &str, mut heard: impl FnMut() + Send + 'static) -> std::io::Result<()> {
        let n = wide(&super::name(id, word));
        let h = unsafe { CreateEventW(std::ptr::null(), 0, 0, n.as_ptr()) };
        if h.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let e = Event(h);
        std::thread::Builder::new().name(format!("foolmoon-{word}")).stack_size(64 * 1024).spawn(move || {
            let e = e;
            while unsafe { WaitForSingleObject(e.0, INFINITE) } == WAIT_OBJECT_0 {
                heard();
            }
        })?;
        Ok(())
    }

    /// Says `word` to the app `id`; false when it is not running (or does not listen).
    pub fn tell(id: &str, word: &str) -> bool {
        let n = wide(&super::name(id, word));
        unsafe {
            let h = OpenEventW(EVENT_MODIFY_STATE, 0, n.as_ptr());
            if h.is_null() {
                return false;
            }
            let ok = SetEvent(h) != 0;
            CloseHandle(h);
            ok
        }
    }
}
