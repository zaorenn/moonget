//! One window per app, the battery being saved, and what a process really uses.

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION};

    /// Text as Windows wants it.
    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Held by the one copy of an app that runs. Gone with the process, however it ends.
    pub struct Only(HANDLE);
    unsafe impl Send for Only {}
    unsafe impl Sync for Only {}
    impl Drop for Only {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    /// `Some` for the first copy of the app in this session; a later copy gets `None` and should ask
    /// the first one, over its pipe, to come forward.
    pub fn only(id: &str) -> Option<Only> {
        let name = wide(&format!("Local\\FoolMoon.only.{id}"));
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            if h.is_null() {
                return None;
            }
            if taken {
                CloseHandle(h);
                return None;
            }
            Some(Only(h))
        }
    }

    /// Whether Windows is saving the battery right now.
    pub fn battery_saver() -> bool {
        let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        unsafe { GetSystemPowerStatus(&mut s) != 0 && s.SystemStatusFlag == 1 }
    }

    type Told = Box<dyn Fn(bool) + Send + Sync>;

    /// Tells, now and whenever it changes, whether the battery is being saved. For as long as the
    /// program runs; it waits in Windows and costs nothing.
    pub fn on_battery_saver(f: impl Fn(bool) + Send + Sync + 'static) {
        // GUID_POWER_SAVING_STATUS
        const SAVING: windows_sys::core::GUID = windows_sys::core::GUID { data1: 0xE00958C0, data2: 0xC213, data3: 0x4ACE, data4: [0xAC, 0x77, 0xFE, 0xCC, 0xED, 0x2E, 0xEE, 0xA5] };
        unsafe extern "system" fn told(ctx: *const c_void, _: u32, setting: *const c_void) -> u32 {
            unsafe {
                let s = &*(setting as *const POWERBROADCAST_SETTING);
                if s.DataLength >= 1 {
                    let f = &*(ctx as *const Told);
                    let on = s.Data[0] != 0;
                    // a panic must not travel into Windows
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(on)));
                }
            }
            0
        }
        let ctx = Box::into_raw(Box::new(Box::new(f) as Told));
        let p = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(told), Context: ctx as *mut c_void };
        let mut h = std::ptr::null_mut();
        const DEVICE_NOTIFY_CALLBACK: u32 = 2;
        unsafe { PowerSettingRegisterNotification(&SAVING, DEVICE_NOTIFY_CALLBACK, &p as *const _ as HANDLE, &mut h) };
    }

    /// Marks this program as one nobody is waiting for: Windows runs it on the frugal cores at a low
    /// clock. For the time a window is hidden. (Emptying the working set, which FoolMoon apps used to
    /// do instead, only made the number in Task Manager smaller and the next click slower.)
    pub fn frugal(on: bool) {
        let s = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 } };
        unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &s as *const _ as *const c_void, size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32) };
    }

    /// The memory only this process uses, as Task Manager counts it. `None` when it is gone or not ours to see.
    pub fn memory(pid: u32) -> Option<u64> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut m: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
            let ok = GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32) != 0;
            if ok {
                CloseHandle(h);
                return Some(m.PrivateWorkingSetSize as u64);
            }
            // before Windows 11 22H2 there is only the larger number, shared pages and all
            let mut m: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            let ok = GetProcessMemoryInfo(h, &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) != 0;
            CloseHandle(h);
            ok.then_some(m.WorkingSetSize as u64)
        }
    }
}

/// Whether Windows speaks Turkish to this user: an app that has only English words of its own gives the family's pages Turkish ones.
pub fn turkish() -> bool {
    #[cfg(windows)]
    {
        // the lower ten bits are the language, the rest its country
        (unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() }) & 0x3ff == 0x1f
    }
    #[cfg(not(windows))]
    {
        std::env::var("LANG").is_ok_and(|l| l.starts_with("tr"))
    }
}
