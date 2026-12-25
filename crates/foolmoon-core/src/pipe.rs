//! One app asking another: a line of text goes to a named pipe, a line comes back.
//!
//! Both sides give up after a while, so an app that hangs never takes the one that asked it along.
//! Only programs of the same user can connect, only from this PC, and the first to take a pipe's name
//! keeps it: a second program cannot quietly sit down beside the real one and answer in its place.

#[cfg(windows)]
pub use win::*;

/// Where the launcher says whether words left in the shared folder's `phone-out.json` are its own ("yes" to a word exactly as it was
/// written). Every program of the user can write that file; only the launcher's own program is asked here ([`ask_of`]). Copies that
/// use another shared folder have another name.
pub fn said_name() -> String {
    let dir = crate::shared::dir().to_string_lossy().to_lowercase();
    let h = dir.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!(r"\\.\pipe\FoolMoon.said.{h:016x}")
}

/// The most one question or answer may weigh.
pub const MOST: usize = 4 * 1024 * 1024;

#[cfg(windows)]
mod win {
    use super::MOST;
    use crate::system::wide;
    use std::io::{self, ErrorKind};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};
    use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, SetEvent, WaitForMultipleObjects, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    struct Handle(HANDLE);
    unsafe impl Send for Handle {}
    unsafe impl Sync for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    fn event() -> io::Result<Handle> {
        let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
    }

    /// Runs one overlapped call to its end, to `until`, or until `stop` is set, whichever is first.
    fn run(h: &Handle, ev: &Handle, stop: Option<&Handle>, until: Option<Instant>, call: impl FnOnce(*mut OVERLAPPED) -> i32) -> io::Result<usize> {
        let mut o: OVERLAPPED = unsafe { std::mem::zeroed() };
        o.hEvent = ev.0;
        let mut n = 0u32;
        unsafe {
            if call(&mut o) == 0 {
                match GetLastError() {
                    ERROR_IO_PENDING => {}
                    ERROR_PIPE_CONNECTED => return Ok(0),
                    e => return Err(io::Error::from_raw_os_error(e as i32)),
                }
                let hs = [ev.0, stop.map_or(ev.0, |s| s.0)];
                let ms = until.map_or(INFINITE, |t| t.saturating_duration_since(Instant::now()).as_millis().min(u32::MAX as u128 - 1) as u32);
                let r = WaitForMultipleObjects(if stop.is_some() { 2 } else { 1 }, hs.as_ptr(), 0, ms);
                if r != WAIT_OBJECT_0 {
                    CancelIoEx(h.0, &o);
                    // Windows still writes into `o` and the buffer until this returns
                    let done = GetOverlappedResult(h.0, &o, &mut n, 1) != 0;
                    if !done {
                        return Err(if r == WAIT_TIMEOUT { ErrorKind::TimedOut } else { ErrorKind::Interrupted }.into());
                    }
                    return Ok(n as usize);
                }
            }
            if GetOverlappedResult(h.0, &o, &mut n, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(n as usize)
    }

    fn read_line(h: &Handle, ev: &Handle, stop: Option<&Handle>, until: Instant) -> io::Result<String> {
        let mut got = Vec::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = run(h, ev, stop, Some(until), |o| unsafe { ReadFile(h.0, buf.as_mut_ptr(), buf.len() as u32, std::ptr::null_mut(), o) })?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let end = buf[..n].iter().position(|b| *b == b'\n');
            got.extend_from_slice(&buf[..end.unwrap_or(n)]);
            if end.is_some() {
                return Ok(String::from_utf8_lossy(&got).trim_end_matches('\r').to_owned());
            }
            if got.len() > MOST {
                return Err(ErrorKind::InvalidData.into());
            }
        }
    }

    fn write_line(h: &Handle, ev: &Handle, stop: Option<&Handle>, until: Instant, line: &str) -> io::Result<()> {
        // a line is a line: what would end it early becomes a space
        let mut b: Vec<u8> = line.bytes().map(|c| if c == b'\n' { b' ' } else { c }).collect();
        b.push(b'\n');
        let mut at = 0;
        while at < b.len() {
            at += run(h, ev, stop, Some(until), |o| unsafe { WriteFile(h.0, b[at..].as_ptr(), (b.len() - at) as u32, std::ptr::null_mut(), o) })?;
        }
        Ok(())
    }

    /// The program that answers this pipe.
    fn answerer(h: &Handle) -> Option<std::path::PathBuf> {
        unsafe {
            let mut pid = 0;
            if GetNamedPipeServerProcessId(h.0, &mut pid) == 0 {
                return None;
            }
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if p.is_null() {
                return None;
            }
            let p = Handle(p);
            let mut buf = vec![0u16; 32_768];
            let mut n = buf.len() as u32;
            (QueryFullProcessImageNameW(p.0, 0, buf.as_mut_ptr(), &mut n) != 0).then(|| String::from_utf16_lossy(&buf[..n as usize]).into())
        }
    }

    /// Asks the app behind `name` (`\\.\pipe\…`) and waits for its answer, `patience` at most. An app
    /// that is not running is told apart at once, with `NotFound`.
    pub fn ask(name: &str, line: &str, patience: Duration) -> io::Result<String> {
        ask_of(name, None, line, patience)
    }

    /// [`ask`], but only when the program that answers there is `exe`: `PermissionDenied` when another one took the name.
    pub fn ask_of(name: &str, exe: Option<&std::path::Path>, line: &str, patience: Duration) -> io::Result<String> {
        let until = Instant::now() + patience;
        let w = wide(name);
        let h = loop {
            // the other side may learn who asks, not act as them
            let h = unsafe { CreateFileW(w.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, std::ptr::null_mut()) };
            if h != INVALID_HANDLE_VALUE {
                break Handle(h);
            }
            let e = io::Error::last_os_error();
            let left = until.saturating_duration_since(Instant::now());
            if e.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) || left.is_zero() {
                return Err(e);
            }
            unsafe { WaitNamedPipeW(w.as_ptr(), left.as_millis().clamp(1, 1000) as u32) };
        };
        if let Some(exe) = exe {
            let same = |a: &std::path::Path, b: &std::path::Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
            if !answerer(&h).is_some_and(|p| same(&p, exe)) {
                return Err(ErrorKind::PermissionDenied.into());
            }
        }
        let ev = event()?;
        write_line(&h, &ev, None, until, line)?;
        read_line(&h, &ev, None, until)
    }

    /// Answers a pipe until dropped.
    pub struct Server {
        stop: Arc<Handle>,
        over: Arc<AtomicBool>,
    }
    impl Drop for Server {
        fn drop(&mut self) {
            self.over.store(true, Ordering::Release);
            unsafe { SetEvent(self.stop.0) };
        }
    }

    /// Who may connect: this user, and Windows itself. The low label lets a normal FoolMoon app talk to
    /// one that was started as administrator.
    struct Guard(SECURITY_ATTRIBUTES);
    unsafe impl Send for Guard {}
    unsafe impl Sync for Guard {}
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe { LocalFree(self.0.lpSecurityDescriptor) };
        }
    }
    fn guard() -> io::Result<Guard> {
        unsafe {
            let mut t = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 {
                return Err(io::Error::last_os_error());
            }
            let t = Handle(t);
            let mut buf = [0u64; 32];
            let mut n = 0;
            if GetTokenInformation(t.0, TokenUser, buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, &mut n) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut s = std::ptr::null_mut();
            if ConvertSidToStringSidW((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s) == 0 {
                return Err(io::Error::last_os_error());
            }
            let len = (0..).take_while(|i| *s.add(*i) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(s, len));
            LocalFree(s.cast());
            let sddl = wide(&format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)S:(ML;;NW;;;ME)"));
            let mut sd = std::ptr::null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Guard(SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 }))
        }
    }

    fn open(name: &[u16], g: &Guard, first: bool) -> io::Result<Handle> {
        let h = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 }, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 64 * 1024, 16 * 1024, 0, &g.0) };
        if h == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
    }

    /// Answers `name` with `reply`, `hands` questions at a time. Fails when another program already
    /// answers that name. A client that connects and then says nothing is let go after two seconds.
    pub fn serve(name: &str, hands: usize, reply: impl Fn(&str) -> String + Send + Sync + 'static) -> io::Result<Server> {
        let w = Arc::new(wide(name));
        let g = Arc::new(guard()?);
        let (stop, over) = (Arc::new(event()?), Arc::new(AtomicBool::new(false)));
        let reply = Arc::new(reply);
        for i in 0..hands.max(1) {
            let h = open(&w, &g, i == 0)?;
            let (stop, over, reply) = (stop.clone(), over.clone(), reply.clone());
            let g = g.clone();
            std::thread::Builder::new().name("foolmoon-pipe".into()).spawn(move || {
                let _g = g;
                let Ok(ev) = event() else { return };
                while !over.load(Ordering::Acquire) {
                    let met = run(&h, &ev, Some(&stop), None, |o| unsafe { ConnectNamedPipe(h.0, o) });
                    if met.is_ok() {
                        let until = Instant::now() + Duration::from_secs(2);
                        if let Ok(q) = read_line(&h, &ev, Some(&stop), until) {
                            let a = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reply(&q))).unwrap_or_default();
                            let until = Instant::now() + Duration::from_secs(2);
                            if write_line(&h, &ev, Some(&stop), until, &a).is_ok() {
                                // it hangs up once it has read the answer; until then the pipe holds it
                                let mut b = [0u8; 1];
                                let _ = run(&h, &ev, Some(&stop), Some(until), |o| unsafe { ReadFile(h.0, b.as_mut_ptr(), 1, std::ptr::null_mut(), o) });
                            }
                        }
                    } else if !over.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    unsafe { DisconnectNamedPipe(h.0) };
                }
            })?;
        }
        Ok(Server { stop, over })
    }
}
