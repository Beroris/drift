//! The private way between `drift mcp` and the Drift that's running: a socket of the person's own.
//!
//! It's in a folder only this user can open, itself open to this user alone, and at each
//! connection Drift asks macOS who is on the other end: the same user, and a copy of Drift's own
//! program file, so no other program can talk to it directly. Anything else has to start
//! `drift mcp` and be allowed by the owner like any AI tool. The socket exists only while AI tools
//! are turned on in Settings. Each copy of Drift has one of its own, named after its data folder,
//! so a test copy started with `DRIFT_DATA_DIR` has its own and `drift mcp` started with the same
//! folder reaches it and nothing else.
//!
//! One line of JSON each way at a time, as on Windows. The tool's side says who it is first,
//! `{ "hello": { name, title, version } }`, then asks `{ "call": n, "tool", "args" }` and is
//! answered `{ "call": n, "ok" }` or `{ "call": n, "error" }`.

use crate::app::from_worker;
use crate::{agents, log, util};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The longest line the tool's side may send. Nothing it has to say comes near this.
const MOST_IN: usize = 1024 * 1024;
/// The longest a call may take before the tool's side is told so, whatever happens in Drift.
/// Each tool has a shorter limit of its own in Drift; this catches a Drift that has stopped.
const CALL_LIMIT: Duration = Duration::from_secs(150);

/// What every copy of Drift and `drift mcp` agree to call one data folder's socket: the folder's
/// path, folded into a number.
fn key(folder: &Path) -> String {
    // However it's written, a folder is the same folder.
    let folder = std::fs::canonicalize(folder).or_else(|_| std::path::absolute(folder)).unwrap_or_else(|_| folder.to_path_buf());
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in folder.to_string_lossy().trim_end_matches('/').bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The folder the sockets are in, and this copy's among them. In the folder macOS gives each user
/// for what programs keep for themselves, which is far shorter than the 104 bytes a socket's path
/// may be and where files aren't cleared away for being old.
fn place() -> Option<(PathBuf, PathBuf)> {
    let folder = util::own_folder(libc::_CS_DARWIN_USER_CACHE_DIR)?.join("drift-mcp");
    let socket = folder.join(format!("{}.sock", key(&util::data_folder())));
    (socket.as_os_str().len() < 104).then_some((folder, socket))
}

fn me() -> u32 {
    unsafe { libc::geteuid() }
}

/// Why something at a path isn't to be used.
#[derive(Debug, PartialEq)]
enum Wrong {
    /// There's nothing there.
    Missing,
    /// It's someone else's, or a link to somewhere else, or isn't what it should be.
    Strange,
}

/// Whether `folder` is a real folder of this user's that nobody else can open. One of the user's
/// own that others could is shut to them.
fn sound_folder(folder: &Path, make: bool) -> Result<(), Wrong> {
    // Looked at itself, not where it leads.
    let look = || std::fs::symlink_metadata(folder).map_err(|error| if error.kind() == ErrorKind::NotFound { Wrong::Missing } else { Wrong::Strange });
    let mut found = look();
    if make && matches!(found, Err(Wrong::Missing)) {
        // If something got there first, what it is comes out below.
        let _ = std::fs::DirBuilder::new().mode(0o700).create(folder);
        found = look();
    }
    let about = found?;
    if !about.is_dir() || about.uid() != me() {
        return Err(Wrong::Strange);
    }
    if about.mode() & 0o777 != 0o700 {
        if !make {
            return Err(Wrong::Strange);
        }
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).map_err(|_| Wrong::Strange)?;
        let about = look()?;
        if !about.is_dir() || about.uid() != me() || about.mode() & 0o777 != 0o700 {
            return Err(Wrong::Strange);
        }
    }
    Ok(())
}

/// Whether there's a socket of this user's at `path`: which one it is, if so.
fn sound_socket(path: &Path) -> Result<(u64, u64), Wrong> {
    match std::fs::symlink_metadata(path) {
        Ok(about) if about.file_type().is_socket() && about.uid() == me() => Ok((about.dev(), about.ino())),
        Err(error) if error.kind() == ErrorKind::NotFound => Err(Wrong::Missing),
        _ => Err(Wrong::Strange),
    }
}

// ---------------------------------------------------------------------------------------------
// Drift's side
// ---------------------------------------------------------------------------------------------

/// The socket while it's open. Letting go of a [`UnixStream`] here is the sign for whoever holds
/// the other end of the pair to stop.
struct Open {
    number: u64,
    path: PathBuf,
    /// Which file the socket is, so another that took its place is never removed for it.
    file: (u64, u64),
    _stop: UnixStream,
    cuts: HashMap<u64, UnixStream>,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn opened() -> std::sync::MutexGuard<'static, Option<Open>> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Opens the socket, unless it's open already.
pub fn open() {
    let mut open = opened();
    if open.is_some() {
        return;
    }
    let Some((folder, path)) = place() else { return log!("ai tools: no folder for the socket, so it stays shut") };
    match listen(&folder, &path) {
        Ok((listener, file)) => {
            let Ok((stop, stopped)) = UnixStream::pair() else { return };
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let started = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || wait_for_tools(number, listener, stopped));
            if started.is_err() {
                let _ = std::fs::remove_file(&path);
                return;
            }
            *open = Some(Open { number, path, file, _stop: stop, cuts: HashMap::new() });
            log!("ai tools: socket open");
        }
        Err(why) => log!("ai tools: the socket stays shut: {why}"),
    }
}

/// Makes the socket, once it's sure that nothing else is at its path and that nobody else can get
/// to it.
fn listen(folder: &Path, path: &Path) -> Result<(UnixListener, (u64, u64)), String> {
    sound_folder(folder, true).map_err(|why| format!("its folder isn't this user's alone ({why:?})"))?;
    match sound_socket(path) {
        Err(Wrong::Missing) => {}
        Err(Wrong::Strange) => return Err("something else is at its path".into()),
        // Left by a Drift that stopped short, unless somebody answers on it.
        Ok(_) => match UnixStream::connect(path) {
            Ok(_) => return Err("another program is answering on it".into()),
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => std::fs::remove_file(path).map_err(|error| error.to_string())?,
            Err(error) => return Err(format!("can't tell whether anyone answers on it: {error}")),
        },
    }
    let listener = UnixListener::bind(path).map_err(|error| error.to_string())?;
    let set = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).and_then(|()| listener.set_nonblocking(true)).and_then(|()| std::fs::symlink_metadata(path));
    match set {
        Ok(about) if about.file_type().is_socket() && about.uid() == me() && about.mode() & 0o777 == 0o600 => Ok((listener, (about.dev(), about.ino()))),
        _ => {
            let _ = std::fs::remove_file(path);
            Err("it couldn't be kept private".into())
        }
    }
}

/// Closes the socket and every connection on it, at once. Calls under way are answered that AI
/// tools were turned off.
pub fn close() {
    let Some(open) = opened().take() else { return };
    if sound_socket(&open.path) == Ok(open.file) {
        let _ = std::fs::remove_file(&open.path);
    }
    log!("ai tools: socket closed");
}

/// Ends one connection, as if the tool had gone.
pub fn cut(connection: u64) {
    let cut = opened().as_mut().and_then(|open| open.cuts.remove(&connection));
    drop(cut);
}

/// Takes connections until the socket is closed, each looked after on a thread of its own.
fn wait_for_tools(mine: u64, listener: UnixListener, stopped: UnixStream) {
    loop {
        if ready(listener.as_raw_fd(), libc::POLLIN, Some(stopped.as_raw_fd()), None).is_err() {
            return;
        }
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => continue,
            // Out of file handles, say: it's tried again, but not as fast as it can be.
            Err(_) => {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        let Ok((cut, told)) = UnixStream::pair() else { continue };
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        {
            let mut open = opened();
            // Closed meanwhile, or closed and opened again.
            let Some(open) = open.as_mut().filter(|open| open.number == mine) else { return };
            open.cuts.insert(number, cut);
        }
        // It waits for most of its life, and never goes deep.
        let started = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || serve(number, stream, told));
        if started.is_err() {
            self::cut(number);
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

/// Waits until `file` can be read or written (`what`), giving up if the other end of `cut` is let
/// go of or `limit` passes.
fn ready(file: RawFd, what: i16, cut: Option<RawFd>, limit: Option<Duration>) -> Result<(), Stopped> {
    let until = limit.map(|limit| Instant::now() + limit);
    loop {
        let mut files = [libc::pollfd { fd: cut.unwrap_or(-1), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: file, events: what, revents: 0 }];
        // Rounded up, so the last look isn't a run of looks that don't wait at all.
        let wait = until.map_or(-1, |until| until.saturating_duration_since(Instant::now()).as_millis().saturating_add(1).min(i32::MAX as u128) as i32);
        let found = unsafe { libc::poll(files.as_mut_ptr(), files.len() as libc::nfds_t, wait) };
        if found < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(Stopped::Gone);
        }
        if files[0].revents != 0 {
            return Err(Stopped::Cut);
        }
        if files[1].revents & libc::POLLNVAL != 0 {
            return Err(Stopped::Gone);
        }
        // What's left to read is read before a hang-up is believed.
        if files[1].revents != 0 {
            return Ok(());
        }
        if until.is_some_and(|until| Instant::now() >= until) {
            return Err(Stopped::Late);
        }
    }
}

/// Lines read off a socket.
struct Lines {
    stream: UnixStream,
    have: Vec<u8>,
}

impl Lines {
    fn new(stream: UnixStream) -> std::io::Result<Lines> {
        stream.set_nonblocking(true)?;
        Ok(Lines { stream, have: Vec::new() })
    }

    /// Whether the other side has gone, even if it left something unread.
    fn left(&self) -> bool {
        // macOS only says so to who asks for it.
        let mut look = libc::pollfd { fd: self.stream.as_raw_fd(), events: libc::POLLHUP, revents: 0 };
        // SAFETY: there's one of them, and it outlives the call.
        let found = unsafe { libc::poll(&mut look, 1, 0) };
        found > 0 && look.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
    }

    /// The next line, without its end. Too long a line is as good as the other side going.
    fn next(&mut self, cut: Option<RawFd>, limit: Option<Duration>, most: usize) -> Result<String, Stopped> {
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
            ready(self.stream.as_raw_fd(), libc::POLLIN, cut, left)?;
            // Small while nothing has come: a tool is quiet for most of the time it's connected.
            let mut buffer = vec![0u8; if self.have.is_empty() { 4 * 1024 } else { 64 * 1024 }];
            match self.stream.read(&mut buffer) {
                Ok(0) => return Err(Stopped::Gone),
                Ok(got) => self.have.extend_from_slice(&buffer[..got]),
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(_) => return Err(Stopped::Gone),
            }
        }
    }
}

fn send(mut stream: &UnixStream, cut: Option<RawFd>, message: &Value) -> Result<(), Stopped> {
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    let mut sent = 0;
    while sent < line.len() {
        match stream.write(&line[sent..]) {
            Ok(0) => return Err(Stopped::Gone),
            Ok(wrote) => sent += wrote,
            Err(error) if error.kind() == ErrorKind::WouldBlock => ready(stream.as_raw_fd(), libc::POLLOUT, cut, Some(Duration::from_secs(30)))?,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(Stopped::Gone),
        }
    }
    Ok(())
}

/// Looks after one connection until it ends.
fn serve(number: u64, stream: UnixStream, cut: UnixStream) {
    let stop = Some(cut.as_raw_fd());
    if let Ok(mut lines) = Lines::new(stream) {
        match client_of(&lines.stream) {
            Err(why) => {
                log!("ai tools: connection {number} turned away: {why}");
                let _ = send(&lines.stream, stop, &json!({ "call": 0, "error": why }));
            }
            Ok(process) => {
                // Who the tool says it is comes first.
                if let Ok(line) = lines.next(stop, Some(Duration::from_secs(10)), MOST_IN)
                    && let Ok(hello) = serde_json::from_str::<Value>(&line)
                    && let Some(said) = hello.get("hello")
                    && still(number, &lines.stream)
                {
                    let (path, name) = starter(process).unwrap_or_default();
                    let who = json!({ "program": name, "path": path, "said": said });
                    from_worker(move || agents::hello(number, who));
                    talk(number, &cut, &mut lines);
                    from_worker(move || agents::gone(number));
                }
            }
        }
    }
    self::cut(number);
}

/// Whether what has just been read came from Drift's own program too: a socket can be handed on,
/// and macOS names whichever program used it last.
fn still(number: u64, stream: &UnixStream) -> bool {
    match client_of(stream) {
        Ok(_) => true,
        Err(why) => {
            log!("ai tools: connection {number} cut off: {why}");
            let _ = send(stream, None, &json!({ "call": 0, "error": why }));
            false
        }
    }
}

/// How often a tool that waits for a long call is looked at, to see that it's still there.
const GONE_CHECK: Duration = Duration::from_secs(2);

/// Answers calls one at a time until the tool goes or the connection is cut.
fn talk(number: u64, cut: &UnixStream, lines: &mut Lines) {
    let stop = cut.as_raw_fd();
    let mut garbage = 0;
    loop {
        let Ok(line) = lines.next(Some(stop), None, MOST_IN) else { return };
        if line.trim().is_empty() {
            continue;
        }
        if !still(number, &lines.stream) {
            return;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            garbage += 1;
            if send(&lines.stream, Some(stop), &json!({ "call": 0, "error": "Drift couldn't read that." })).is_err() || garbage >= 3 {
                return;
            }
            continue;
        };
        let call = message.get("call").cloned().unwrap_or(Value::Null);
        let (tell, heard) = std::sync::mpsc::channel::<Value>();
        // Let go of when the answer is in, or when the call is dropped without one, so the wait
        // below sleeps until then instead of looking every so often.
        let Ok((sign, rung)) = UnixStream::pair() else { return };
        from_worker(move || {
            agents::request(
                number,
                message,
                Box::new(move |answer| {
                    let _ = tell.send(answer);
                    drop(sign);
                }),
            )
        });
        let until = Instant::now() + CALL_LIMIT;
        let came = loop {
            let came = ready(rung.as_raw_fd(), libc::POLLIN, Some(stop), Some(GONE_CHECK));
            if came != Err(Stopped::Late) || Instant::now() >= until {
                break came;
            }
            // Nobody is left to hear the answer to one that takes long, such as a file.
            if lines.left() {
                return;
            }
        };
        let mut answer = match came {
            Err(Stopped::Cut) => {
                let _ = send(&lines.stream, None, &json!({ "call": call, "error": "Drift stopped this tool: AI tools were turned off, or the owner stopped it." }));
                return;
            }
            Err(Stopped::Late) => json!({ "error": "Drift took too long to answer." }),
            _ => heard.try_recv().unwrap_or_else(|_| json!({ "error": "Drift couldn't finish that." })),
        };
        answer["call"] = call;
        if send(&lines.stream, Some(stop), &answer).is_err() {
            return;
        }
    }
}

/// Who is on the other end: the user, and the process that used it last.
fn peer(stream: &UnixStream) -> Option<(u32, i32)> {
    let (mut user, mut group) = (u32::MAX, u32::MAX);
    let mut process: libc::pid_t = 0;
    let mut size = size_of::<libc::pid_t>() as libc::socklen_t;
    unsafe {
        if libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) != 0 {
            return None;
        }
        if libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut process).cast(), &mut size) != 0 {
            return None;
        }
    }
    (process > 0).then_some((user, process))
}

/// Makes sure of who is on the other end: this user, with this copy of Drift's own program. For
/// Drift that's `drift mcp`, and for `drift mcp` it's Drift. Gives its process.
fn client_of(stream: &UnixStream) -> Result<i32, String> {
    let (user, process) = peer(stream).ok_or("Drift can't tell who's asking.")?;
    if user != me() {
        return Err("Only the person using this Mac now can connect.".into());
    }
    let exe = program_of(process).ok_or("Drift can't tell who's asking.")?;
    let own = own_program().ok_or("Drift can't tell which program it is itself.")?;
    if exe != own {
        return Err("Only Drift's own program can connect: run \"Drift.app/Contents/MacOS/drift mcp\" from the copy of Drift that's running. If Drift has just been updated, start this tool again.".into());
    }
    Ok(process)
}

/// The file Drift's own program was started from, as macOS writes it for every other program.
fn own_program() -> Option<PathBuf> {
    program_of(std::process::id() as i32)
}

fn program_of(process: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe { libc::proc_pidpath(process, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(PathBuf::from(std::ffi::OsString::from_vec(path)))
}

/// The process that started another, and when that other began.
fn begun(process: i32) -> Option<(i32, (u64, u64))> {
    let mut about: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let got = unsafe { libc::proc_pidinfo(process, libc::PROC_PIDTBSDINFO, 0, (&raw mut about).cast(), size) };
    (got == size).then_some((about.pbi_ppid as i32, (about.pbi_start_tvsec, about.pbi_start_tvusec)))
}

/// The program that started `process`, passing over shells that only ran a command for it: what
/// the owner's yes to it is kept under, and what it's called.
fn starter(process: i32) -> Option<(String, String)> {
    const SHELLS: [&str; 8] = ["sh", "bash", "zsh", "dash", "fish", "ksh", "tcsh", "csh"];
    let mut child = process;
    for _ in 0..4 {
        let (parent, since) = begun(child)?;
        // The first process of all takes in whoever has lost its own parent.
        if parent <= 1 {
            return None;
        }
        // A number macOS has given again since: the real parent has gone.
        if begun(parent)?.1 > since {
            return None;
        }
        let path = program_of(parent)?;
        let name = path.file_name()?.to_string_lossy().to_string();
        if !SHELLS.contains(&name.as_str()) {
            return Some(called(&path));
        }
        child = parent;
    }
    None
}

/// Whether a part of a path is only a version, such as `2.1.0` or `v22.3.0_1`.
fn is_version(part: &str) -> bool {
    let part = part.strip_prefix('v').unwrap_or(part);
    part.contains('.') && part.starts_with(|first: char| first.is_ascii_digit()) && part.chars().all(|each| each.is_ascii_digit() || each == '.' || each == '_')
}

/// What a program is known by: its path, with the versions in it left open so that an update to it
/// isn't a new program, and a name to show. That's the app's, for one inside an app, and for a
/// file that's only named after its version, its folder's.
fn called(path: &Path) -> (String, String) {
    let parts: Vec<String> = path.components().map(|part| part.as_os_str().to_string_lossy().to_string()).collect();
    let known: PathBuf = parts.iter().map(|part| if is_version(part) { "*" } else { part }).collect();
    let app = parts.iter().find_map(|part| part.strip_suffix(".app")).filter(|name| !name.is_empty());
    let file = parts.iter().rev().find(|part| !is_version(part) && !matches!(part.as_str(), "versions" | "bin" | "current"));
    let name = app.map(str::to_string).or(file.cloned()).unwrap_or_default();
    (known.to_string_lossy().to_string(), name)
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

/// Why there's nobody to talk to, as well as can be told from here.
fn nobody() -> String {
    if !crate::private::main_running() {
        return "Drift isn't running. Ask the owner to start Drift, then try again.".into();
    }
    if crate::bridge::stored("settings").get("aiTools").and_then(Value::as_bool).unwrap_or(false) {
        return "Drift's window is closed, or still opening. Ask the owner to open it, then try again.".into();
    }
    "Drift is running, but AI tools are turned off. The owner can turn them on in Drift: Settings, AI tools.".into()
}

impl Link {
    pub fn new() -> Self {
        Link { lines: None, calls: 0 }
    }

    fn connect(&mut self, hello: &Value) -> Result<(), String> {
        let (folder, path) = place().ok_or("Drift has no folder for this on this Mac.")?;
        // What isn't this user's own could be another program pretending to be Drift.
        for found in [sound_folder(&folder, false), sound_socket(&path).map(drop)] {
            match found {
                Ok(()) => {}
                Err(Wrong::Missing) => return Err(nobody()),
                Err(Wrong::Strange) => return Err("Something that isn't Drift's is where Drift listens, so nothing was sent to it.".into()),
            }
        }
        let stream = match UnixStream::connect(&path) {
            Ok(stream) => stream,
            Err(error) if matches!(error.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => return Err(nobody()),
            Err(_) => return Err("Drift refused the connection.".into()),
        };
        // Nor is anything said to another program that got there first.
        client_of(&stream)?;
        let lines = Lines::new(stream).map_err(|_| "Drift closed the connection.".to_string())?;
        send(&lines.stream, None, &json!({ "hello": hello })).map_err(|_| "Drift closed the connection.".to_string())?;
        self.lines = Some(lines);
        Ok(())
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
        // What Drift said since the last call was that the line is ending, or it has ended.
        let broken = self.lines.as_ref().is_none_or(|lines| ready(lines.stream.as_raw_fd(), libc::POLLIN, None, Some(Duration::ZERO)).is_ok() || send(&lines.stream, None, &message).is_err());
        if broken {
            // The line broke while nothing was being asked, as when Drift restarted or the owner
            // stopped this tool. The call never got there, so it's sent once more on a new line.
            self.lines = None;
            self.connect(hello)?;
            if self.lines.as_ref().is_none_or(|lines| send(&lines.stream, None, &message).is_err()) {
                self.lines = None;
                return Err("Drift closed before it could answer. If it's running again, try again.".into());
            }
        }
        let lines = self.lines.as_mut().ok_or("Drift isn't connected.")?;
        loop {
            let line = match lines.next(None, Some(CALL_LIMIT + Duration::from_secs(10)), 256 * 1024 * 1024) {
                Ok(line) => line,
                Err(Stopped::Late) => {
                    self.lines = None;
                    return Err("Drift didn't answer in time.".into());
                }
                Err(_) => {
                    self.lines = None;
                    return Err("Drift closed before it could answer. If it's running again, try again.".into());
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
/// shows nothing in the Dock, and never hands anything to the running Drift but the tool's calls.
pub fn mcp() {
    let input = std::io::stdin().lock();
    let output = std::io::stdout().lock();
    let _ = drift_mcp::serve(Link::new(), input, output);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("drift-pipe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_path_is_short_and_each_folder_has_its_own() {
        let (folder, socket) = place().unwrap();
        assert!(socket.starts_with(&folder) && socket.as_os_str().len() < 104);
        assert_eq!(key(Path::new("/nowhere/a")), key(Path::new("/nowhere/a/")));
        assert_ne!(key(Path::new("/nowhere/a")), key(Path::new("/nowhere/b")));
    }

    #[test]
    fn who_has_gone_is_noticed() {
        let (one, mut other) = UnixStream::pair().unwrap();
        let lines = Lines::new(one).unwrap();
        assert!(!lines.left());
        other.write_all(b"unread").unwrap();
        assert!(!lines.left());
        drop(other);
        assert!(lines.left());
    }

    #[test]
    fn a_folder_others_can_open_is_shut_or_refused() {
        let base = scratch("folder");
        let folder = base.join("own");
        assert_eq!(sound_folder(&folder, false), Err(Wrong::Missing));
        assert_eq!(sound_folder(&folder, true), Ok(()));
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(sound_folder(&folder, false), Err(Wrong::Strange));
        assert_eq!(sound_folder(&folder, true), Ok(()));
        assert_eq!(std::fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        // A link to a good folder, a file, and a folder that's someone else's.
        std::os::unix::fs::symlink(&folder, base.join("link")).unwrap();
        std::fs::write(base.join("file"), b"").unwrap();
        for bad in [base.join("link"), base.join("file"), PathBuf::from("/usr")] {
            assert_eq!(sound_folder(&bad, true), Err(Wrong::Strange), "{bad:?}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_a_dead_socket_is_cleared_away() {
        let base = scratch("socket");
        let folder = base.join("own");
        let path = folder.join("a.sock");
        let (listener, file) = listen(&folder, &path).unwrap();
        assert_eq!(sound_socket(&path), Ok(file));
        assert_eq!(std::fs::symlink_metadata(&path).unwrap().mode() & 0o777, 0o600);
        // Somebody answers on it.
        assert!(listen(&folder, &path).is_err());
        assert_eq!(sound_socket(&path), Ok(file));
        // Nobody does.
        drop(listener);
        let (_again, other) = listen(&folder, &path).unwrap();
        assert_ne!(file, other);
        // A file, and a link to a socket, are left as they are.
        let (plain, link) = (folder.join("b.sock"), folder.join("c.sock"));
        std::fs::write(&plain, b"mine").unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(listen(&folder, &plain).is_err() && listen(&folder, &link).is_err());
        assert_eq!(std::fs::read(&plain).unwrap(), b"mine");
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn programs_by_name() {
        let named = |path: &str| called(Path::new(path));
        assert_eq!(named("/Users/x/.local/share/tool/versions/2.1.0"), ("/Users/x/.local/share/tool/versions/*".into(), "tool".into()));
        assert_eq!(named("/Applications/Some Tool.app/Contents/MacOS/helper").1, "Some Tool");
        assert_eq!(named("/opt/homebrew/Cellar/node/22.3.0_1/bin/node"), ("/opt/homebrew/Cellar/node/*/bin/node".into(), "node".into()));
        assert_eq!(named("/usr/bin/python3"), ("/usr/bin/python3".into(), "python3".into()));
    }

    #[test]
    fn waiting_stops_when_told_to() {
        let (here, there) = UnixStream::pair().unwrap();
        let (cut, told) = UnixStream::pair().unwrap();
        let mut lines = Lines::new(there).unwrap();
        assert_eq!(lines.next(Some(told.as_raw_fd()), Some(Duration::from_millis(30)), 100), Err(Stopped::Late));
        send(&here, None, &json!({ "a": 1 })).unwrap();
        assert_eq!(lines.next(Some(told.as_raw_fd()), None, 100).as_deref(), Ok("{\"a\":1}"));
        drop(cut);
        assert_eq!(lines.next(Some(told.as_raw_fd()), None, 100), Err(Stopped::Cut));
        drop(here);
        assert_eq!(lines.next(None, None, 100), Err(Stopped::Gone));
    }

    #[test]
    fn this_program_knows_itself_and_its_starter() {
        let own = own_program().unwrap();
        assert_eq!(own, std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap());
        let (a, _b) = UnixStream::pair().unwrap();
        assert_eq!(peer(&a), Some((me(), std::process::id() as i32)));
        assert_eq!(client_of(&a), Ok(std::process::id() as i32));
    }
}
