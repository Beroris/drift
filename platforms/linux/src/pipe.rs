//! The private way between `drift mcp` and the Drift that's running: a socket in a folder of
//! Drift's own, inside the one the system makes for each person who signs in.
//!
//! Only this user can open it, and the browser takes a connection only from its own program, so no
//! other program can talk to it directly: anything else has to start `drift mcp` and be allowed by
//! the owner like any AI tool. The socket exists only while AI tools are turned on in Settings.
//! Each copy of Drift has a socket of its own, named after its data folder, so a test copy started
//! with `DRIFT_DATA_DIR` has its own, and `drift mcp` started with the same folder reaches it and
//! nothing else.
//!
//! One line of JSON each way at a time. Drift says a word first, `{ "word" }`. The tool's side says
//! who it is, with that word, `{ "hello": { name, title, version }, "word" }`, then asks
//! `{ "call": n, "tool", "args" }` and is answered `{ "call": n, "ok" }` or `{ "call": n, "error" }`.
//!
//! The system says which program opened a connection, but a program can open one, hand it to another
//! and only then turn into Drift. So it also says who sent each part of what comes, and the word has
//! to come back from the very program that was looked at.

use crate::app::from_worker;
use crate::{agents, log, util};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The longest line the tool's side may send. Nothing it has to say comes near this.
const MOST_IN: usize = 1024 * 1024;
/// The longest line Drift may send: a picture, at most.
const MOST_OUT: usize = 256 * 1024 * 1024;
/// The longest a call may take before the tool's side is told so, whatever happens in Drift.
/// Each tool has a shorter limit of its own in Drift; this catches a Drift that has stopped.
const CALL_LIMIT: Duration = Duration::from_secs(150);
/// How long either side has to say what it says first.
const FIRST: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------------------------------------
// Where it is
// ---------------------------------------------------------------------------------------------

/// What every copy of Drift and `drift mcp` agree to call one data folder's socket: the folder's
/// path, folded into a number.
fn name() -> String {
    let folder = util::data_dir();
    let folder = folder.canonicalize().unwrap_or(folder);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in folder.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("mcp-{hash:016x}")
}

fn me() -> u32 {
    // SAFETY: it takes nothing and can't fail.
    unsafe { libc::geteuid() }
}

/// Opens a folder that's this user's alone, or says why it won't do. What's looked at is the folder
/// that was opened, so it can't be swapped for another in between.
fn private_folder(path: &Path) -> Result<OwnedFd, String> {
    let shown = path.display();
    let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| "its name can't be read".to_string())?;
    // SAFETY: the name ends in a nought, and what's opened is owned from here.
    let folder = unsafe {
        let folder = libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        if folder < 0 {
            let error = std::io::Error::last_os_error();
            return Err(match error.raw_os_error() {
                Some(libc::ENOTDIR | libc::ELOOP) => format!("{shown} is a link or a file, not a folder of Drift's own"),
                _ => format!("{shown} can't be opened: {error}"),
            });
        }
        std::fs::File::from_raw_fd(folder)
    };
    let about = folder.metadata().map_err(|error| format!("{shown}: {error}"))?;
    if about.uid() != me() {
        return Err(format!("{shown} belongs to somebody else"));
    }
    if about.mode() & 0o077 != 0 {
        return Err(format!("other people can get into {shown}"));
    }
    Ok(folder.into())
}

/// The folder the socket goes in, `drift` inside the one the system made for this user. `make` is
/// for Drift itself; `drift mcp` only looks.
fn folder(base: Option<PathBuf>, make: bool) -> Result<OwnedFd, String> {
    let base = base.filter(|base| base.is_absolute()).ok_or("the system has made no folder for running programs (XDG_RUNTIME_DIR)")?;
    let held = private_folder(&base)?;
    let own = within(&held, "drift");
    if make {
        use std::os::unix::fs::DirBuilderExt;
        match std::fs::DirBuilder::new().mode(0o700).create(&own) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(format!("{}: {error}", base.join("drift").display())),
            _ => {}
        }
    }
    private_folder(&own).map_err(|why| why.replace(&own.display().to_string(), &base.join("drift").display().to_string()))
}

/// Something in a folder that's held open, by a path that goes through the folder that's held.
fn within(folder: &impl AsRawFd, name: &str) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}/{name}", folder.as_raw_fd()))
}

fn runtime() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
}

/// Makes the socket. One left behind by a Drift that was cut short is cleared away first, once
/// nobody has answered on it.
fn bind(folder: &OwnedFd, name: &str) -> Result<UnixListener, String> {
    use std::os::unix::fs::FileTypeExt;
    let path = within(folder, name);
    match std::fs::symlink_metadata(&path) {
        Ok(about) if !about.file_type().is_socket() || about.uid() != me() => return Err("something else is where the socket goes".into()),
        Ok(_) => match UnixStream::connect(&path) {
            Ok(_) => return Err("another program answers on the socket".into()),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => std::fs::remove_file(&path).map_err(|error| error.to_string())?,
            Err(error) => return Err(format!("the old socket: {error}")),
        },
        Err(_) => {}
    }
    let listener = UnixListener::bind(&path).map_err(|error| error.to_string())?;
    // Nobody else gets as far as the folder it's in. This is said besides.
    if let Err(error) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(&path);
        return Err(error.to_string());
    }
    Ok(listener)
}

// ---------------------------------------------------------------------------------------------
// Drift's side
// ---------------------------------------------------------------------------------------------

/// The socket while it's open, and each connection's way to be stopped, by its number.
struct Open {
    folder: OwnedFd,
    name: String,
    listener: UnixListener,
    cuts: HashMap<u64, Cut>,
}

/// How a connection is told to stop: it reads nothing more, and a call it's waiting on is over.
struct Cut {
    stream: UnixStream,
    stopped: Arc<AtomicBool>,
    waiting: Arc<Mutex<Option<Sender<Heard>>>>,
}

impl Cut {
    fn cut(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.stream.shutdown(std::net::Shutdown::Read);
        if let Some(waiting) = locked(&self.waiting).as_ref() {
            let _ = waiting.send(Heard::Cut);
        }
    }
}

/// What a connection that's waiting on a call hears.
enum Heard {
    Answer(Value),
    /// The call was dropped with no answer.
    Nothing,
    Cut,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Why it's shut although AI tools are on, for Settings to say.
static SHUT: Mutex<Option<String>> = Mutex::new(None);

fn locked<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Opens the socket, unless it's open already.
pub fn open() {
    let mut open = locked(&OPEN);
    if open.is_some() {
        return;
    }
    let name = name();
    let made = folder(runtime(), true).and_then(|folder| {
        let listener = bind(&folder, &name)?;
        let ears = listener.try_clone().map_err(|error| error.to_string())?;
        Ok((folder, listener, ears))
    });
    match made {
        Ok((folder, listener, ears)) => {
            *open = Some(Open { folder, name, listener, cuts: HashMap::new() });
            *locked(&SHUT) = None;
            let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || listen(&ears));
            log!("ai tools: socket open");
        }
        Err(why) => {
            log!("ai tools: the socket stays shut: {why}");
            *locked(&SHUT) = Some(why);
        }
    }
}

/// Why no tool can get in although AI tools are on, if that's how it is.
pub fn shut() -> Option<String> {
    locked(&SHUT).clone()
}

/// Closes the socket and every connection on it, at once. Calls under way are answered that AI
/// tools were turned off.
pub fn close() {
    *locked(&SHUT) = None;
    // Taken out first: a connection arriving at this moment finds nothing, and is let go of.
    let Some(open) = locked(&OPEN).take() else { return };
    let _ = std::fs::remove_file(within(&open.folder, &open.name));
    // SAFETY: the socket is still held. This wakes the thread that waits on it.
    unsafe { libc::shutdown(open.listener.as_raw_fd(), libc::SHUT_RDWR) };
    open.cuts.values().for_each(Cut::cut);
    log!("ai tools: socket closed");
}

/// Ends one connection, as if the tool had gone.
pub fn cut(connection: u64) {
    if let Some(open) = locked(&OPEN).as_ref()
        && let Some(cut) = open.cuts.get(&connection)
    {
        cut.cut();
    }
}

/// Takes connections until the socket is closed. Each is looked after on a thread of its own.
fn listen(listener: &UnixListener) {
    loop {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if matches!(error.raw_os_error(), Some(libc::EINTR | libc::ECONNABORTED)) => continue,
            // Out of files, say: it may pass.
            Err(error) if !matches!(error.raw_os_error(), Some(libc::EINVAL | libc::EBADF)) => {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            Err(_) => return,
        };
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let (stopped, waiting) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let Ok(copy) = stream.try_clone() else { continue };
        {
            let mut open = locked(&OPEN);
            // Closed meanwhile.
            let Some(open) = open.as_mut() else { return };
            open.cuts.insert(number, Cut { stream: copy, stopped: stopped.clone(), waiting: waiting.clone() });
        }
        // It waits for most of its life, and never goes deep.
        let started = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            serve(number, stream, &stopped, &waiting);
            forget(number);
        });
        if started.is_err() {
            forget(number);
        }
    }
}

fn forget(number: u64) {
    if let Some(open) = locked(&OPEN).as_mut() {
        open.cuts.remove(&number);
    }
}

/// Why reading or writing stopped.
#[derive(Debug, PartialEq)]
enum Stopped {
    /// The other side went, or was cut off.
    Gone,
    /// Nothing came in time.
    Late,
    /// It came from another program than the one at the other end.
    Stranger,
}

fn stopped(error: &std::io::Error) -> Stopped {
    if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) { Stopped::Late } else { Stopped::Gone }
}

/// Lines read off a socket.
struct Lines {
    stream: UnixStream,
    have: Vec<u8>,
    /// The only process whose words are taken, on Drift's side.
    only: Option<i32>,
}

impl Lines {
    /// Reads once, and turns away what another process than [`Lines::only`] sent.
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Stopped> {
        let Some(only) = self.only else { return self.stream.read(buffer).map_err(|error| stopped(&error)) };
        // Room for who sent it, lined up as the system writes it.
        let mut room = [0u64; 16];
        let mut part = libc::iovec { iov_base: buffer.as_mut_ptr().cast(), iov_len: buffer.len() };
        // SAFETY: everything the message points at outlives the call, with its true size.
        unsafe {
            let mut message: libc::msghdr = std::mem::zeroed();
            message.msg_iov = &mut part;
            message.msg_iovlen = 1;
            message.msg_control = room.as_mut_ptr().cast();
            message.msg_controllen = size_of_val(&room) as _;
            let got = libc::recvmsg(self.stream.as_raw_fd(), &mut message, libc::MSG_CMSG_CLOEXEC);
            if got < 0 {
                return Err(stopped(&std::io::Error::last_os_error()));
            }
            if got == 0 {
                return Ok(0);
            }
            let mut sender = None;
            let mut each = libc::CMSG_FIRSTHDR(&message);
            while !each.is_null() {
                match ((*each).cmsg_level, (*each).cmsg_type) {
                    (libc::SOL_SOCKET, libc::SCM_CREDENTIALS) => sender = Some(std::ptr::read_unaligned(libc::CMSG_DATA(each).cast::<libc::ucred>())),
                    // Files handed over aren't wanted, and would stay open.
                    (libc::SOL_SOCKET, libc::SCM_RIGHTS) => {
                        let many = ((*each).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / size_of::<i32>();
                        for at in 0..many {
                            libc::close(std::ptr::read_unaligned(libc::CMSG_DATA(each).cast::<i32>().add(at)));
                        }
                    }
                    _ => {}
                }
                each = libc::CMSG_NXTHDR(&message, each);
            }
            if sender.is_none_or(|sender| sender.pid != only || sender.uid != me()) {
                return Err(Stopped::Stranger);
            }
            Ok(got as usize)
        }
    }

    /// The next line, without its end. Too long a line is as good as the other side going.
    fn next(&mut self, limit: Option<Duration>, most: usize) -> Result<String, Stopped> {
        let until = limit.map(|limit| Instant::now() + limit);
        // How far has been looked at already.
        let mut seen = 0;
        loop {
            if let Some(end) = self.have[seen..].iter().position(|byte| *byte == b'\n').map(|at| seen + at) {
                let line: Vec<u8> = self.have.drain(..=end).collect();
                // A picture is megabytes: the room it took isn't kept.
                if self.have.is_empty() {
                    self.have = Vec::new();
                }
                return Ok(String::from_utf8_lossy(&line[..end]).into_owned());
            }
            seen = self.have.len();
            if seen > most {
                return Err(Stopped::Gone);
            }
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                return Err(Stopped::Late);
            }
            let _ = self.stream.set_read_timeout(left);
            // Small while nothing has come: a tool is quiet for most of the time it's connected.
            let mut buffer = vec![0u8; if self.have.is_empty() { 4 * 1024 } else { 64 * 1024 }];
            let got = self.read(&mut buffer)?;
            if got == 0 {
                return Err(Stopped::Gone);
            }
            self.have.extend_from_slice(&buffer[..got]);
        }
    }

    /// Whether the other side has gone, even if it left something unread.
    fn left(&self) -> bool {
        let mut look = libc::pollfd { fd: self.stream.as_raw_fd(), events: libc::POLLRDHUP, revents: 0 };
        // SAFETY: there's one of them, and it outlives the call.
        let found = unsafe { libc::poll(&mut look, 1, 0) };
        found > 0 && look.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
    }

    fn send(&mut self, message: &Value) -> Result<(), Stopped> {
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        let _ = self.stream.set_write_timeout(Some(Duration::from_secs(30)));
        // The standard library asks for no signal when the other side has gone.
        self.stream.write_all(&line).map_err(|error| stopped(&error))
    }
}

/// Looks after one connection until it ends.
fn serve(number: u64, stream: UnixStream, cut: &AtomicBool, waiting: &Mutex<Option<Sender<Heard>>>) {
    let mut lines = Lines { stream, have: Vec::new(), only: None };
    let (process, mut who) = match client_of(&lines.stream) {
        Ok(who) => who,
        Err(why) => {
            log!("ai tools: connection {number} turned away: {why}");
            let _ = lines.send(&json!({ "call": 0, "error": why }));
            return;
        }
    };
    lines.only = Some(process);
    let word = util::word();
    if lines.send(&json!({ "word": word })).is_err() {
        return;
    }
    // Who the tool says it is comes first, with the word, from the program that was looked at.
    let hello = match lines.next(Some(FIRST), MOST_IN) {
        Ok(line) => serde_json::from_str::<Value>(&line).unwrap_or_default(),
        Err(why) => return log!("ai tools: connection {number} said nothing it could go by: {why:?}"),
    };
    let Some(said) = hello.get("hello").filter(|_| hello["word"] == word.as_str() && is_drift(process)) else {
        log!("ai tools: connection {number} turned away: no word");
        let _ = lines.send(&json!({ "call": 0, "error": ONLY }));
        return;
    };
    who["said"] = said.clone();
    from_worker(move || agents::hello(number, who));
    talk(number, &mut lines, cut, waiting);
    from_worker(move || agents::gone(number));
}

/// How often a tool that waits for a long call is looked at, to see that it's still there.
const GONE_CHECK: Duration = Duration::from_secs(2);

/// Answers calls one at a time until the tool goes or the connection is cut.
fn talk(number: u64, lines: &mut Lines, cut: &AtomicBool, waiting: &Mutex<Option<Sender<Heard>>>) {
    let mut garbage = 0;
    while let Ok(line) = lines.next(None, MOST_IN) {
        if cut.load(Ordering::SeqCst) {
            return;
        }
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            garbage += 1;
            if lines.send(&json!({ "call": 0, "error": "Drift couldn't read that." })).is_err() || garbage >= 3 {
                return;
            }
            continue;
        };
        let call = message.get("call").cloned().unwrap_or(Value::Null);
        let (tell, heard) = channel();
        *locked(waiting) = Some(tell.clone());
        // Cut before there was anything to tell.
        if cut.load(Ordering::SeqCst) {
            let _ = tell.send(Heard::Cut);
        }
        let told = Told(Some(tell));
        from_worker(move || {
            let mut told = told;
            agents::request(
                number,
                message,
                Box::new(move |answer| {
                    if let Some(tell) = told.0.take() {
                        let _ = tell.send(Heard::Answer(answer));
                    }
                }),
            );
        });
        let until = Instant::now() + CALL_LIMIT;
        let came = loop {
            let came = heard.recv_timeout(GONE_CHECK);
            if !matches!(came, Err(RecvTimeoutError::Timeout)) || Instant::now() >= until {
                break came;
            }
            // Nobody is left to hear the answer to one that takes long, such as a file.
            if lines.left() {
                *locked(waiting) = None;
                return;
            }
        };
        *locked(waiting) = None;
        let mut answer = match came {
            Ok(Heard::Answer(_)) if cut.load(Ordering::SeqCst) => STOPPED(),
            Ok(Heard::Answer(answer)) => answer,
            Ok(Heard::Nothing) | Err(RecvTimeoutError::Disconnected) => json!({ "error": "Drift couldn't finish that." }),
            Ok(Heard::Cut) => STOPPED(),
            Err(RecvTimeoutError::Timeout) => json!({ "error": "Drift took too long to answer." }),
        };
        answer["call"] = call;
        if lines.send(&answer).is_err() || cut.load(Ordering::SeqCst) {
            return;
        }
    }
}

#[allow(non_upper_case_globals)]
const STOPPED: fn() -> Value = || json!({ "error": "Drift stopped this tool: AI tools were turned off, or the owner stopped it." });

/// Hands a call's answer back to the thread waiting for it, or says there won't be one.
struct Told(Option<Sender<Heard>>);

impl Drop for Told {
    fn drop(&mut self) {
        if let Some(tell) = self.0.take() {
            let _ = tell.send(Heard::Nothing);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Who's at the other end
// ---------------------------------------------------------------------------------------------

const ONLY: &str = "Only Drift's own program can connect: run \"drift mcp\" from the copy of Drift that's running. If Drift has just been updated, start the AI tool again.";

/// Who connected: it must be this user, running Drift's own program, which is `drift mcp`. What's
/// told about it is the program that started that. Gives its process number too.
fn client_of(stream: &UnixStream) -> Result<(i32, Value), String> {
    let mut who = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    let on: libc::c_int = 1;
    // SAFETY: both calls are given a place of the size they're told.
    let known = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut who).cast(), &mut size) == 0
            && libc::setsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PASSCRED, (&raw const on).cast(), size_of::<libc::c_int>() as libc::socklen_t) == 0
    };
    if !known || who.pid <= 0 || who.uid != me() {
        return Err("Drift can't tell who's asking.".into());
    }
    if !is_drift(who.pid) {
        return Err(ONLY.into());
    }
    let (path, name) = starter(who.pid).unwrap_or_default();
    Ok((who.pid, json!({ "program": name, "path": path })))
}

/// Whether a process runs Drift's own program: the very file this Drift runs, the one that's in its
/// place since an update, or the one an update took away.
fn is_drift(process: i32) -> bool {
    let place = PathBuf::from(format!("/proc/{process}/exe"));
    let Ok(theirs) = std::fs::metadata(&place) else { return false };
    let same = |other: &Path| std::fs::metadata(other).is_ok_and(|other| (other.dev(), other.ino()) == (theirs.dev(), theirs.ino()));
    let own = util::exe();
    if same(Path::new("/proc/self/exe")) || same(&own) {
        return true;
    }
    // The system names a file that's gone by where it was. A process can see other files there than
    // Drift does, so its word for it only counts if it sees the same ones.
    let sees = |process: &str| std::fs::read_link(format!("/proc/{process}/ns/mnt")).ok();
    let there = sees("self");
    let was = std::fs::read_link(&place).unwrap_or_default();
    theirs.nlink() == 0 && there.is_some() && there == sees(&process.to_string()) && was.to_str().and_then(|was| was.strip_suffix(" (deleted)")).is_some_and(|was| Path::new(was) == own)
}

/// The process that started another, and when that other one started, in the system's own count.
fn parent(process: i32) -> Option<(i32, u64)> {
    let about = std::fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
    // The program's name is in brackets, and may have anything in it.
    let mut rest = about.rsplit_once(')')?.1.split_whitespace();
    Some((rest.nth(1)?.parse().ok()?, rest.nth(17)?.parse().ok()?))
}

/// The program that started `process`, passing over shells that only ran a command for it: its
/// path and its file's name.
fn starter(process: i32) -> Option<(String, String)> {
    const SHELLS: [&str; 8] = ["sh", "bash", "dash", "zsh", "fish", "ksh", "busybox", "env"];
    let mut child = process;
    for _ in 0..4 {
        let (above, born) = parent(child)?;
        // A number the system has given again since: the real parent has gone.
        if above <= 1 || parent(above)?.1 > born {
            return None;
        }
        let path = std::fs::read_link(format!("/proc/{above}/exe")).ok()?;
        let path = path.to_string_lossy().trim_end_matches(" (deleted)").to_string();
        let name = path.rsplit('/').next()?.to_string();
        if !SHELLS.contains(&name.as_str()) {
            return Some((path, name));
        }
        child = above;
    }
    None
}

// ---------------------------------------------------------------------------------------------
// The tool's side: `drift mcp`
// ---------------------------------------------------------------------------------------------

/// The way to the Drift that's running, from `drift mcp`. It connects when it's first needed, and
/// again after Drift has closed and started again.
struct Link {
    lines: Option<Lines>,
    calls: u64,
}

const OFF: &str = "Drift is running, but AI tools are turned off. The owner can turn them on in Drift: Settings, AI tools.";
const AWAY: &str = "Drift isn't running. Ask the owner to start Drift, then try again.";
const CLOSED: &str = "Drift closed before it could answer. If it's running again, try again.";

impl Link {
    fn connect(&mut self, hello: &Value) -> Result<(), String> {
        let away = || if crate::running() { OFF } else { AWAY }.to_string();
        let folder = folder(runtime(), false).map_err(|why| if crate::running() { format!("Drift is running, but it can't be reached: AI tools are turned off, or {why}.") } else { AWAY.into() })?;
        let stream = UnixStream::connect(within(&folder, &name())).map_err(|_| away())?;
        let mut lines = Lines { stream, have: Vec::new(), only: None };
        let first = lines.next(Some(FIRST), MOST_IN).map_err(|_| "Drift closed the connection.".to_string())?;
        let first: Value = serde_json::from_str(&first).unwrap_or_default();
        if let Some(why) = first.get("error").and_then(Value::as_str) {
            return Err(why.to_string());
        }
        lines.send(&json!({ "hello": hello, "word": first["word"] })).map_err(|_| "Drift closed the connection.".to_string())?;
        self.lines = Some(lines);
        Ok(())
    }

    fn send(&mut self, message: &Value) -> Result<(), Stopped> {
        self.lines.as_mut().map_or(Err(Stopped::Gone), |lines| lines.send(message))
    }

    /// Whether Drift has closed the connection since the last call, which a write alone needn't show.
    fn broken(&self) -> bool {
        let mut byte = [0u8; 1];
        // SAFETY: it looks at one byte, without waiting and without taking it.
        self.lines.as_ref().is_some_and(|lines| unsafe { libc::recv(lines.stream.as_raw_fd(), byte.as_mut_ptr().cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) } == 0)
    }
}

impl drift_mcp::Link for Link {
    fn call(&mut self, hello: &Value, request: &Value) -> Result<Value, String> {
        if self.lines.is_none() || self.broken() {
            self.lines = None;
            self.connect(hello)?;
        }
        self.calls += 1;
        let mut message = request.clone();
        message["call"] = json!(self.calls);
        if self.send(&message).is_err() {
            // The line broke while nothing was being asked, as when Drift restarted or the owner
            // stopped this tool. The call never got there, so it's sent once more on a new line.
            self.lines = None;
            self.connect(hello)?;
            if self.send(&message).is_err() {
                self.lines = None;
                return Err(CLOSED.into());
            }
        }
        loop {
            let line = match self.lines.as_mut().ok_or(CLOSED)?.next(Some(CALL_LIMIT + Duration::from_secs(10)), MOST_OUT) {
                Ok(line) => line,
                Err(why) => {
                    self.lines = None;
                    return Err(if why == Stopped::Late { "Drift didn't answer in time." } else { CLOSED }.into());
                }
            };
            let Ok(answer) = serde_json::from_str::<Value>(&line) else { continue };
            // A word from Drift about the connection itself, such as why it's turned away.
            if answer.get("call") == Some(&json!(0)) {
                if let Some(why) = answer.get("error").and_then(Value::as_str) {
                    self.lines = None;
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
                        self.lines = None;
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
    let _ = drift_mcp::serve(Link { lines: None, calls: 0 }, std::io::stdin().lock(), std::io::stdout().lock());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("drift-pipe-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        folder
    }

    #[test]
    fn only_a_folder_of_ones_own_will_do() {
        assert!(folder(None, true).is_err());
        assert!(folder(Some("run".into()), true).is_err());
        let base = scratch("folder");
        // `drift mcp` makes nothing.
        assert!(folder(Some(base.clone()), false).is_err());
        assert!(!base.join("drift").exists());
        assert!(folder(Some(base.clone()), true).is_ok());
        assert_eq!(std::fs::metadata(base.join("drift")).unwrap().mode() & 0o777, 0o700);
        // Others can get in.
        std::fs::set_permissions(base.join("drift"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(folder(Some(base.clone()), true).unwrap_err().contains("get into"));
        // A link to somewhere else, even to a good folder.
        std::fs::remove_dir(base.join("drift")).unwrap();
        std::fs::create_dir(base.join("good")).unwrap();
        std::fs::set_permissions(base.join("good"), std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(base.join("good"), base.join("drift")).unwrap();
        assert!(folder(Some(base.clone()), true).is_err());
        // Somebody else's.
        assert!(private_folder(Path::new("/")).unwrap_err().contains("somebody else") || me() == 0);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_socket_is_only_cleared_away_when_nobody_answers() {
        let base = scratch("socket");
        let held = folder(Some(base.clone()), true).unwrap();
        let path = base.join("drift/one");
        let first = bind(&held, "one").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert!(bind(&held, "one").unwrap_err().contains("answers"));
        // Its file stays behind when the program that made it is cut short.
        drop(first);
        assert!(path.exists() && bind(&held, "one").is_ok());
        std::fs::write(base.join("drift/two"), "").unwrap();
        assert!(bind(&held, "two").is_err() && base.join("drift/two").exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_connection_is_known_by_its_program() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        // The program at the other end is this one.
        let (process, _) = client_of(&ours).unwrap();
        assert_eq!(process, std::process::id() as i32);
        let mut lines = Lines { stream: ours, have: Vec::new(), only: Some(process) };
        (&theirs).write_all(b"one\ntwo\n").unwrap();
        assert_eq!((lines.next(None, 99).unwrap(), lines.next(None, 99).unwrap()), ("one".into(), "two".into()));
        // Another program that was handed the connection isn't heard, though it's the same socket.
        let mut child = std::process::Command::new("sh").args(["-c", "echo three"]).stdout(OwnedFd::from(theirs)).spawn().unwrap();
        assert_eq!(lines.next(Some(Duration::from_secs(10)), 99), Err(Stopped::Stranger));
        child.wait().unwrap();
        let mut other = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!is_drift(other.id() as i32) && is_drift(std::process::id() as i32) && !is_drift(1));
        assert_eq!(parent(other.id() as i32).unwrap().0, std::process::id() as i32);
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn a_line_that_is_too_long_ends_it() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut lines = Lines { stream: ours, have: Vec::new(), only: None };
        (&theirs).write_all(&[b'x'; 5000]).unwrap();
        assert_eq!(lines.next(None, 1000), Err(Stopped::Gone));
        assert_eq!(lines.next(Some(Duration::from_millis(50)), 10_000), Err(Stopped::Late));
    }
}
