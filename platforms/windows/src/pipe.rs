//! The private way between `drift mcp` and the Drift that's running: a named pipe.
//!
//! Only this Windows user can open it, nobody on the network can, and the browser takes a
//! connection only from a copy of its own program file, so no other program can talk to it
//! directly: anything else has to start `drift mcp` and be allowed by the owner like any AI tool.
//! The pipe exists only while AI tools are turned on in Settings. Each copy of Drift has a pipe of
//! its own, named after its data folder, so a test copy started with `DRIFT_DATA_DIR` has its own
//! and `drift mcp` started with the same folder reaches it and nothing else.
//!
//! One line of JSON each way at a time. The tool's side says who it is first, `{ "hello": { name,
//! title, version } }`, then asks `{ "call": n, "tool", "args" }` and is answered `{ "call": n,
//! "ok" }` or `{ "call": n, "error" }`.

use crate::app::from_worker;
use crate::util::{self, wide};
use crate::{agents, log};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW};
use windows::Win32::Security::{GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
use windows::core::{PCWSTR, PWSTR};

/// The longest line the tool's side may send. Nothing it has to say comes near this.
const MOST_IN: usize = 1024 * 1024;
/// The longest a call may take before the tool's side is told so, whatever happens in Drift.
/// Each tool has a shorter limit of its own in Drift; this catches a Drift that has stopped.
const CALL_LIMIT: Duration = Duration::from_secs(150);

/// What every copy of Drift and `drift mcp` agree to call one data folder's pipe: the folder's
/// path, folded into a number.
fn key() -> String {
    // Written either way round, a folder is the same folder.
    let folder = util::data_folder().to_string_lossy().replace('/', "\\").trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in folder.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn pipe_name() -> String {
    format!(r"\\.\pipe\drift-mcp-{}", key())
}

/// Whether a Drift started from this same file has its window up, so `drift mcp` can tell "not
/// running" from "AI tools are off". Drift itself does nothing for this while they're off.
fn running() -> bool {
    let own = std::env::current_exe().unwrap_or_default();
    let mut last = None;
    while let Ok(window) = unsafe { FindWindowExW(None, last, crate::app::CLASS, None) } {
        last = Some(window);
        let mut process = 0u32;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if program_of(process).is_some_and(|exe| same_file(&exe, &own)) {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Drift's side
// ---------------------------------------------------------------------------------------------

/// The pipe while it's open: the end waiting for the next tool to connect, and each connection's
/// sign to stop, by its number.
struct Open {
    waiting: Option<End>,
    cuts: HashMap<u64, isize>,
}

/// An end of the pipe that nobody has connected to yet. Windows watches it and calls
/// [`connected`] when someone does, so waiting takes no thread.
struct End {
    number: u64,
    pipe: HANDLE,
    ready: HANDLE,
    wait: PTP_WAIT,
    overlapped: Box<OVERLAPPED>,
}

// Whoever takes it out of `OPEN` has it to itself, on whichever thread that is.
unsafe impl Send for End {}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn event() -> Option<HANDLE> {
    unsafe { CreateEventW(None, true, false, PCWSTR::null()).ok() }
}

/// Opens the pipe, unless it's open already.
pub fn open() {
    let mut open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if open.is_some() {
        return;
    }
    let Some(waiting) = listen(true) else { return };
    *open = Some(Open { waiting: Some(waiting), cuts: HashMap::new() });
    log!("ai tools: pipe open");
}

/// Closes the pipe and every connection on it, at once. Calls under way are answered that AI
/// tools were turned off.
pub fn close() {
    // Taken out first: a connection arriving at this moment finds nothing, and leaves it all be.
    let open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    let Some(open) = open else { return };
    unsafe {
        if let Some(end) = open.waiting {
            SetThreadpoolWait(end.wait, None, None);
            WaitForThreadpoolWaitCallbacks(end.wait, true);
            let _ = CancelIoEx(end.pipe, Some(&*end.overlapped));
            let mut got = 0u32;
            let _ = GetOverlappedResult(end.pipe, &*end.overlapped, &mut got, true);
            CloseThreadpoolWait(end.wait);
            let _ = CloseHandle(end.ready);
            let _ = CloseHandle(end.pipe);
        }
        for cut in open.cuts.values() {
            let _ = SetEvent(HANDLE(*cut as *mut _));
        }
    }
    log!("ai tools: pipe closed");
}

/// Ends one connection, as if the tool had gone.
pub fn cut(connection: u64) {
    if let Some(open) = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref()
        && let Some(cut) = open.cuts.get(&connection)
    {
        unsafe {
            let _ = SetEvent(HANDLE(*cut as *mut _));
        }
    }
}

/// Who may open the pipe: this Windows user, and nobody else, not even an administrator.
/// Worked out once and kept for as long as Drift runs: every new end of the pipe is made with it.
fn only_this_user() -> Option<SECURITY_ATTRIBUTES> {
    static RULES: OnceLock<Option<isize>> = OnceLock::new();
    let rules = (*RULES.get_or_init(rules_for_user))?;
    Some(SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: rules as *mut _, bInheritHandle: false.into() })
}

fn rules_for_user() -> Option<isize> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
        let mut buffer = vec![0u8; size as usize];
        let read = GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), size, &mut size);
        let _ = CloseHandle(token);
        read.ok()?;
        let user = &*(buffer.as_ptr() as *const TOKEN_USER);
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut sid).ok()?;
        let sid = sid.to_string().ok()?;
        // Full rights for the user, none for anyone else; the network is turned away besides.
        let rules = wide(&format!("D:P(A;;GA;;;{sid})(D;;GA;;;NU)"));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(rules.as_ptr()), 1, &mut descriptor, None).ok()?;
        Some(descriptor.0 as isize)
    }
}

/// Makes an end of the pipe and has Windows call [`connected`] once someone is on it.
fn listen(first: bool) -> Option<End> {
    let Some(security) = only_this_user() else {
        log!("ai tools: no way to keep the pipe private, so it stays shut");
        return None;
    };
    let name = wide(&pipe_name());
    let flags = FILE_FLAG_OVERLAPPED | PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { FILE_FLAGS_AND_ATTRIBUTES(0) };
    let ready = event()?;
    unsafe {
        let pipe = CreateNamedPipeW(PCWSTR(name.as_ptr()), flags, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 64 * 1024, 64 * 1024, 0, Some(&security));
        if pipe.is_invalid() {
            // Another program holds the name: it could be pretending to be Drift, so nothing of
            // Drift's goes near it.
            log!("ai tools: can't open the pipe: {:?}", GetLastError());
            let _ = CloseHandle(ready);
            return None;
        }
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut overlapped = Box::new(OVERLAPPED { hEvent: ready, ..Default::default() });
        let started = match ConnectNamedPipe(pipe, Some(&mut *overlapped)) {
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => true,
            // Someone was quicker than the wait: they're on it already.
            Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => {
                overlapped.Internal = 0;
                SetEvent(ready).is_ok()
            }
            other => other.is_ok(),
        };
        let wait = if started { CreateThreadpoolWait(Some(connected), Some(number as usize as *mut _), None).ok() } else { None };
        let Some(wait) = wait else {
            log!("ai tools: can't wait on the pipe");
            let _ = CloseHandle(pipe);
            let _ = CloseHandle(ready);
            // Closing the pipe ends the wait for a connection, but only soon: it's left what it
            // writes to.
            std::mem::forget(overlapped);
            return None;
        };
        SetThreadpoolWait(wait, Some(ready), None);
        Some(End { number, pipe, ready, wait, overlapped })
    }
}

/// Someone has connected to the end numbered `number`, or trying to failed. Another end takes its
/// place, and this one is looked after on a thread of its own until it's done with.
extern "system" fn connected(_: PTP_CALLBACK_INSTANCE, number: *mut core::ffi::c_void, _: PTP_WAIT, _: u32) {
    let number = number as usize as u64;
    let mut open = OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Closed meanwhile: whoever closed it sees to the end too.
    let Some(open) = open.as_mut() else { return };
    let Some(end) = open.waiting.take_if(|end| end.number == number) else { return };
    unsafe {
        let mut got = 0u32;
        let there = GetOverlappedResult(end.pipe, &*end.overlapped, &mut got, false).is_ok();
        CloseThreadpoolWait(end.wait);
        let _ = CloseHandle(end.ready);
        open.waiting = listen(false);
        let Some(cut) = event().filter(|_| there) else {
            let _ = CloseHandle(end.pipe);
            return;
        };
        open.cuts.insert(number, cut.0 as isize);
        let (pipe, cut) = (end.pipe.0 as isize, cut.0 as isize);
        // It waits for most of its life, and never goes deep.
        let started = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || serve(number, HANDLE(pipe as *mut _), HANDLE(cut as *mut _)));
        if started.is_err() {
            open.cuts.remove(&number);
            let _ = CloseHandle(HANDLE(pipe as *mut _));
            let _ = CloseHandle(HANDLE(cut as *mut _));
        }
    }
}

/// Why reading or writing stopped.
#[derive(Debug, PartialEq)]
enum Stopped {
    /// The other side went.
    Gone,
    /// Told to stop.
    Cut,
    /// Nothing came in time.
    Late,
}

/// Reads or writes once on an overlapped handle, giving up if `cut` is set or `limit` passes.
fn io(handle: HANDLE, cut: Option<HANDLE>, limit: Option<Duration>, write: Option<&[u8]>, read: Option<&mut [u8]>) -> Result<usize, Stopped> {
    let ready = event().ok_or(Stopped::Gone)?;
    let mut overlapped = OVERLAPPED { hEvent: ready, ..Default::default() };
    let mut done = 0u32;
    let started = unsafe {
        match (write, read) {
            (Some(bytes), _) => WriteFile(handle, Some(bytes), None, Some(&mut overlapped)),
            (_, Some(buffer)) => ReadFile(handle, Some(buffer), None, Some(&mut overlapped)),
            _ => Ok(()),
        }
    };
    let result = match started {
        Err(error) if error.code() != ERROR_IO_PENDING.to_hresult() => Err(Stopped::Gone),
        _ => {
            let mut signs = vec![ready];
            signs.extend(cut);
            let wait = limit.map_or(INFINITE, |limit| limit.as_millis().min(u128::from(INFINITE - 1)) as u32);
            match unsafe { WaitForMultipleObjects(&signs, false, wait) } {
                WAIT_OBJECT_0 => match unsafe { GetOverlappedResult(handle, &overlapped, &mut done, false) } {
                    Ok(()) => Ok(done as usize),
                    Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => Ok(done as usize),
                    Err(_) => Err(Stopped::Gone),
                },
                other => {
                    unsafe {
                        let _ = CancelIoEx(handle, Some(&overlapped));
                        let _ = GetOverlappedResult(handle, &overlapped, &mut done, true);
                    }
                    Err(if other == WAIT_TIMEOUT { Stopped::Late } else { Stopped::Cut })
                }
            }
        }
    };
    unsafe {
        let _ = CloseHandle(ready);
    }
    result
}

/// Lines read off a pipe.
struct Lines {
    handle: HANDLE,
    have: Vec<u8>,
}

impl Lines {
    /// The next line, without its end. Too long a line is as good as the other side going.
    fn next(&mut self, cut: Option<HANDLE>, limit: Option<Duration>, most: usize) -> Result<String, Stopped> {
        let until = limit.map(|limit| Instant::now() + limit);
        loop {
            if let Some(end) = self.have.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.have.drain(..=end).collect();
                // A picture is megabytes: the room it took isn't kept.
                if self.have.is_empty() {
                    self.have = Vec::new();
                }
                return Ok(String::from_utf8_lossy(&line[..end]).trim_end_matches('\r').to_string());
            }
            if self.have.len() > most {
                return Err(Stopped::Gone);
            }
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                return Err(Stopped::Late);
            }
            // Small while nothing has come: a tool is quiet for most of the time it's connected.
            let mut buffer = vec![0u8; if self.have.is_empty() { 4 * 1024 } else { 64 * 1024 }];
            let got = io(self.handle, cut, left, None, Some(&mut buffer))?;
            if got == 0 {
                continue;
            }
            self.have.extend_from_slice(&buffer[..got]);
        }
    }
}

fn send(handle: HANDLE, cut: Option<HANDLE>, message: &Value) -> Result<(), Stopped> {
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    let mut sent = 0;
    while sent < line.len() {
        sent += io(handle, cut, Some(Duration::from_secs(30)), Some(&line[sent..]), None)?;
    }
    Ok(())
}

/// Looks after one connection until it ends.
fn serve(number: u64, end: HANDLE, cut: HANDLE) {
    let who = client_of(end);
    let mut lines = Lines { handle: end, have: Vec::new() };
    match who {
        Err(why) => {
            log!("ai tools: connection {number} turned away: {why}");
            let _ = send(end, Some(cut), &json!({ "call": 0, "error": why }));
        }
        Ok(mut who) => {
            // Who the tool says it is comes first.
            if let Ok(line) = lines.next(Some(cut), Some(Duration::from_secs(10)), MOST_IN)
                && let Ok(hello) = serde_json::from_str::<Value>(&line)
                && let Some(said) = hello.get("hello")
            {
                who["said"] = said.clone();
                from_worker(move || agents::hello(number, who));
                talk(number, end, cut, &mut lines);
                from_worker(move || agents::gone(number));
            }
        }
    }
    if let Ok(mut open) = OPEN.lock()
        && let Some(open) = open.as_mut()
    {
        open.cuts.remove(&number);
    }
    unsafe {
        let _ = DisconnectNamedPipe(end);
        let _ = CloseHandle(end);
        let _ = CloseHandle(cut);
    }
}

/// How often a tool that waits for a long call is looked at, to see that it's still there.
const GONE_CHECK: Duration = Duration::from_secs(2);

/// Answers calls one at a time until the tool goes or the connection is cut.
fn talk(number: u64, end: HANDLE, cut: HANDLE, lines: &mut Lines) {
    let mut garbage = 0;
    // The program at the other end, to know when it's gone: a connection with something left to read
    // still looks alive.
    let other = other_end(end);
    loop {
        let line = match lines.next(Some(cut), None, MOST_IN) {
            Ok(line) => line,
            Err(_) => return,
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            garbage += 1;
            if send(end, Some(cut), &json!({ "call": 0, "error": "Drift couldn't read that." })).is_err() || garbage >= 3 {
                return;
            }
            continue;
        };
        let call = message.get("call").cloned().unwrap_or(Value::Null);
        let (tell, heard) = std::sync::mpsc::channel::<Value>();
        // Rung when the answer is in, or when the call is dropped without one, so the wait
        // below sleeps until then instead of looking every so often.
        let Some(sign) = event().map(|sign| Arc::new(Sign(sign.0 as isize))) else { return };
        let told = Told { tell: Some(tell), sign: sign.clone() };
        from_worker(move || {
            agents::request(
                number,
                message,
                Box::new(move |answer| {
                    let mut told = told;
                    if let Some(tell) = told.tell.take() {
                        let _ = tell.send(answer);
                    }
                }),
            )
        });
        let until = Instant::now() + CALL_LIMIT;
        let waited = loop {
            let waited = unsafe { WaitForMultipleObjects(&[HANDLE(sign.0 as *mut _), cut], false, GONE_CHECK.as_millis() as u32) };
            if waited != WAIT_TIMEOUT || Instant::now() >= until {
                break waited;
            }
            // Nobody is left to hear the answer to one that takes long, such as a file.
            let left = other.as_ref().is_some_and(|other| unsafe { WaitForSingleObject(HANDLE(other.0 as *mut _), 0) } == WAIT_OBJECT_0);
            if left || unsafe { PeekNamedPipe(end, None, 0, None, None, None) }.is_err() {
                return;
            }
        };
        let answer = if waited == WAIT_OBJECT_0 {
            heard.try_recv().unwrap_or_else(|_| json!({ "error": "Drift couldn't finish that." }))
        } else if waited == WAIT_TIMEOUT {
            json!({ "error": "Drift took too long to answer." })
        } else {
            let _ = send(end, None, &json!({ "call": call, "error": "Drift stopped this tool: AI tools were turned off, or the owner stopped it." }));
            return;
        };
        let mut answer = answer;
        answer["call"] = call;
        if send(end, Some(cut), &answer).is_err() {
            return;
        }
    }
}

fn other_end(end: HANDLE) -> Option<Sign> {
    let mut process = 0u32;
    unsafe {
        GetNamedPipeClientProcessId(end, &mut process).ok()?;
        OpenProcess(PROCESS_SYNCHRONIZE, false, process).ok().map(|handle| Sign(handle.0 as isize))
    }
}

/// An event, or a program, that's closed when the last holder lets go of it.
struct Sign(isize);

impl Drop for Sign {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(HANDLE(self.0 as *mut _));
        }
    }
}

/// Hands a call's answer back to the thread waiting for it, and rings its sign either way.
struct Told {
    tell: Option<std::sync::mpsc::Sender<Value>>,
    sign: Arc<Sign>,
}

impl Drop for Told {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.sign.0 as *mut _));
        }
    }
}

/// Who connected: it must be a copy of Drift's own program, which is `drift mcp`, and what's
/// told about it is the program that started that.
fn client_of(end: HANDLE) -> Result<Value, String> {
    let mut process = 0u32;
    unsafe { GetNamedPipeClientProcessId(end, &mut process) }.map_err(|_| "Drift can't tell who's asking.".to_string())?;
    let exe = program_of(process).ok_or("Drift can't tell who's asking.")?;
    let own = std::env::current_exe().unwrap_or_default();
    // One that was started before Drift was updated runs from the file that was moved aside.
    if !same_file(&exe, &own) && !crate::update::replaced(&exe, &own) {
        return Err("Only Drift's own program can connect: run \"Drift.exe mcp\" from the copy of Drift that's running.".into());
    }
    let (path, name) = starter(process).unwrap_or_default();
    Ok(json!({ "program": name, "path": path }))
}

fn same_file(a: &Path, b: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    plain(a) == plain(b)
}

fn program_of(process: u32) -> Option<PathBuf> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut path = [0u16; 1024];
        let mut size = path.len() as u32;
        let read = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut size);
        let _ = CloseHandle(handle);
        read.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&path[..size as usize])))
    }
}

fn started_at(process: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let (mut made, mut ended, mut kernel, mut user) = Default::default();
        let read = GetProcessTimes(handle, &mut made, &mut ended, &mut kernel, &mut user);
        let _ = CloseHandle(handle);
        read.ok()?;
        Some(u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime))
    }
}

/// Every process running now, with the one that started it.
fn parents() -> HashMap<u32, u32> {
    let mut parents = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return parents };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    parents
}

/// Ends every `drift mcp` running from `exe`, or from what an update moved aside for it: Drift is
/// being uninstalled, and they hold the file. `but` are the browser's own processes, left alone.
pub fn end_helpers(exe: &Path, but: &[u32]) {
    for process in parents().into_keys().filter(|process| *process != std::process::id() && !but.contains(process)) {
        if !program_of(process).is_some_and(|path| same_file(&path, exe) || crate::update::replaced(&path, exe)) {
            continue;
        }
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, process) {
                let _ = TerminateProcess(handle, 0);
                WaitForSingleObject(handle, 2_000);
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// The program that started `process`, passing over shells that only ran a command for it: its
/// path and its file's name.
fn starter(process: u32) -> Option<(String, String)> {
    const SHELLS: [&str; 6] = ["cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe", "bash.exe", "sh.exe"];
    let parents = parents();
    let mut child = process;
    for _ in 0..4 {
        let parent = *parents.get(&child)?;
        // A number Windows has given again since: the real parent has gone.
        if started_at(parent)? > started_at(child)? {
            return None;
        }
        let path = program_of(parent)?;
        let name = path.file_name()?.to_string_lossy().to_string();
        if !SHELLS.contains(&name.to_lowercase().as_str()) {
            return Some((path.to_string_lossy().to_string(), name));
        }
        child = parent;
    }
    None
}

// ---------------------------------------------------------------------------------------------
// The tool's side: `drift mcp`
// ---------------------------------------------------------------------------------------------

/// The way to the Drift that's running, from `drift mcp`. It connects when it's first needed, and
/// again after Drift has closed and started again.
pub struct Link {
    lines: Option<Lines>,
    calls: u64,
}

impl Link {
    pub fn new() -> Self {
        Link { lines: None, calls: 0 }
    }

    fn connect(&mut self, hello: &Value) -> Result<(), String> {
        let name = wide(&pipe_name());
        for _ in 0..3 {
            let opened = unsafe { CreateFileW(PCWSTR(name.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_MODE(0), None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None) };
            match opened {
                Ok(handle) => {
                    let lines = Lines { handle, have: Vec::new() };
                    send(handle, None, &json!({ "hello": hello })).map_err(|_| "Drift closed the connection.".to_string())?;
                    self.lines = Some(lines);
                    return Ok(());
                }
                Err(error) if error.code() == ERROR_PIPE_BUSY.to_hresult() => unsafe {
                    let _ = WaitNamedPipeW(PCWSTR(name.as_ptr()), 2_000);
                },
                Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                    return Err(if running() {
                        "Drift is running, but AI tools are turned off. The owner can turn them on in Drift: Settings, AI tools.".into()
                    } else {
                        "Drift isn't running. Ask the owner to start Drift, then try again.".into()
                    });
                }
                Err(_) => return Err("Drift refused the connection.".into()),
            }
        }
        Err("Drift is busy. Try again in a moment.".into())
    }

    fn drop_line(&mut self) {
        if let Some(lines) = self.lines.take() {
            unsafe {
                let _ = CloseHandle(lines.handle);
            }
        }
    }
}

impl drift_mcp::Link for Link {
    fn call(&mut self, hello: &Value, request: &Value) -> Result<Value, String> {
        if self.lines.is_none() {
            self.connect(hello)?;
        }
        self.calls += 1;
        let mut message = request.clone();
        message["call"] = json!(self.calls);
        let mut handle = self.lines.as_ref().ok_or("Drift isn't connected.")?.handle;
        if send(handle, None, &message).is_err() {
            // The line broke while nothing was being asked, as when Drift restarted or the owner
            // stopped this tool. The call never got there, so it's sent once more on a new line.
            self.drop_line();
            self.connect(hello)?;
            handle = self.lines.as_ref().ok_or("Drift isn't connected.")?.handle;
            if send(handle, None, &message).is_err() {
                self.drop_line();
                return Err("Drift closed before it could answer. If it's running again, try again.".into());
            }
        }
        let lines = self.lines.as_mut().ok_or("Drift isn't connected.")?;
        loop {
            let line = match lines.next(None, Some(CALL_LIMIT + Duration::from_secs(10)), 256 * 1024 * 1024) {
                Ok(line) => line,
                Err(Stopped::Late) => {
                    self.drop_line();
                    return Err("Drift didn't answer in time.".into());
                }
                Err(_) => {
                    self.drop_line();
                    return Err("Drift closed before it could answer. If it's running again, try again.".into());
                }
            };
            let Ok(answer) = serde_json::from_str::<Value>(&line) else { continue };
            // A word from Drift about the connection itself, such as why it's turned away.
            if answer.get("call") == Some(&json!(0)) {
                if let Some(why) = answer.get("error").and_then(Value::as_str) {
                    self.drop_line();
                    return Err(why.to_string());
                }
                continue;
            }
            if answer.get("call") != Some(&json!(self.calls)) {
                continue;
            }
            return match answer.get("error").and_then(Value::as_str) {
                Some(why) => {
                    // Drift cut this tool off: the next call connects again.
                    if why.starts_with("Drift stopped this tool") {
                        self.drop_line();
                    }
                    Err(why.to_string())
                }
                None => Ok(answer.get("ok").cloned().unwrap_or(Value::Null)),
            };
        }
    }
}

/// `drift mcp`: serves an AI tool on standard input and output until it goes. Opens no window,
/// and never hands anything to the running Drift but the tool's calls.
pub fn mcp() {
    let input = std::io::stdin().lock();
    let output = std::io::stdout().lock();
    let _ = drift_mcp::serve(Link::new(), input, output);
}
