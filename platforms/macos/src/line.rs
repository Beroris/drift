//! A safe connection to one address of a website's, for fetch.rs: made by macOS's own Network framework,
//! with the certificates macOS trusts.
//!
//! It goes to an address that has been looked at already, and never to a name, so nothing can lead it
//! elsewhere in between. Nor does it go through a proxy, which would hide where it ends.

use crate::util;
use block2::{Block, DynBlock, RcBlock};
use dispatch2::{DispatchData, DispatchQueue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopRunResult, CFRunLoopSource, CFString};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_security::{SecPolicy, SecTrust};
use std::ffi::{CString, c_char, c_int, c_void};
use std::io::{Error, ErrorKind, Read, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a site may take to be reached, and to send anything more once it is.
const REACHED: Duration = Duration::from_secs(15);
const PATIENCE: Duration = Duration::from_secs(60);
/// The most taken in at once.
const PIECE: u32 = 256 * 1024;

type Thing = *mut AnyObject;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_address(address: *const libc::sockaddr) -> Thing;
    fn nw_endpoint_get_address(endpoint: &AnyObject) -> *const libc::sockaddr;
    fn nw_parameters_create_secure_tcp(tls: &DynBlock<dyn Fn(Thing)>, tcp: &Block<dyn Fn(Thing)>) -> Thing;
    fn nw_parameters_set_prefer_no_proxy(parameters: &AnyObject, on: bool);
    fn nw_tls_copy_sec_protocol_options(options: Thing) -> Thing;
    fn nw_connection_create(endpoint: &AnyObject, parameters: &AnyObject) -> Thing;
    fn nw_connection_set_queue(connection: &AnyObject, queue: &DispatchQueue);
    fn nw_connection_set_state_changed_handler(connection: &AnyObject, handler: &DynBlock<dyn Fn(u32, Thing)>);
    fn nw_connection_start(connection: &AnyObject);
    fn nw_connection_force_cancel(connection: &AnyObject);
    fn nw_connection_copy_current_path(connection: &AnyObject) -> Thing;
    fn nw_path_copy_effective_remote_endpoint(path: &AnyObject) -> Thing;
    fn nw_connection_send(connection: &AnyObject, content: &DispatchData, context: Thing, whole: bool, done: &DynBlock<dyn Fn(Thing)>);
    fn nw_connection_receive(connection: &AnyObject, least: u32, most: u32, done: &DynBlock<dyn Fn(*mut DispatchData, Thing, Bool, Thing)>);
    fn nw_error_get_error_code(error: &AnyObject) -> c_int;
    static _nw_parameters_configure_protocol_default_configuration: &'static Block<dyn Fn(Thing)>;
    static _nw_content_context_default_message: Thing;
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn sec_protocol_options_set_tls_server_name(options: &AnyObject, name: *const c_char);
    fn sec_protocol_options_set_min_tls_protocol_version(options: &AnyObject, version: u16);
    fn sec_protocol_options_add_tls_application_protocol(options: &AnyObject, name: *const c_char);
    fn sec_protocol_options_set_verify_block(options: &AnyObject, verify: &DynBlock<dyn Fn(Thing, Thing, NonNull<Block<dyn Fn(Bool)>>)>, queue: &DispatchQueue);
    fn sec_trust_copy_ref(trust: Thing) -> *mut SecTrust;
}

#[link(name = "CFNetwork", kind = "framework")]
unsafe extern "C" {
    fn CFNetworkCopySystemProxySettings() -> *mut NSDictionary<NSString, AnyObject>;
    fn CFNetworkCopyProxiesForURL(url: &NSURL, settings: &NSDictionary<NSString, AnyObject>) -> *mut Ways;
    fn CFNetworkExecuteProxyAutoConfigurationURL(script: &NSURL, url: &NSURL, done: extern "C-unwind" fn(*mut c_void, *const Ways, *const AnyObject), context: *const Context) -> *mut CFRunLoopSource;
    static kCFProxyTypeKey: &'static NSString;
    static kCFProxyTypeNone: &'static NSString;
    static kCFProxyTypeAutoConfigurationURL: &'static NSString;
    static kCFProxyAutoConfigurationURLKey: &'static NSString;
}

/// The ways there are to an address: straight, by a proxy, or as a script says.
type Ways = NSArray<NSDictionary<NSString, AnyObject>>;

/// What the framework hands on to the one it answers, as it lays it out itself.
#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    describe: *const c_void,
}

const TLS_1_2: u16 = 0x0303;
// What the framework calls how a connection is.
const READY: u32 = 3;
const PREPARING: u32 = 2;
/// The site has gone without saying that it's done, as plenty do at the end of a file.
const LEFT_UNSAID: c_int = -9816;

/// Whether this Mac goes straight to an address, and not through a proxy. It may have to ask a script on the
/// network, so it's not for the main thread.
pub fn straight(address: &str) -> bool {
    let Some(url) = util::url(address) else { return false };
    // SAFETY: both give what's then the caller's, and take what they were made from.
    unsafe {
        let Some(settings) = Retained::from_raw(CFNetworkCopySystemProxySettings()) else { return true };
        let Some(ways) = Retained::from_raw(CFNetworkCopyProxiesForURL(&url, &settings)) else { return false };
        ways.iter().all(|way| is_kind(&way, kCFProxyTypeNone) || scripted(&way).is_some_and(|script| no_proxy_by(&script, &url)))
    }
}

fn is_kind(way: &NSDictionary<NSString, AnyObject>, kind: &NSString) -> bool {
    // SAFETY: it's the framework's own name.
    way.objectForKey(unsafe { kCFProxyTypeKey }).and_then(|found| found.downcast::<NSString>().ok()).is_some_and(|found| found.isEqualToString(kind))
}

/// Where the script is that says which way to go, if it's one that does. With "Auto Proxy Discovery" on there's
/// always one of these, whether or not the network has a script.
fn scripted(way: &NSDictionary<NSString, AnyObject>) -> Option<Retained<NSURL>> {
    // SAFETY: they're the framework's own names.
    unsafe { is_kind(way, kCFProxyTypeAutoConfigurationURL).then(|| way.objectForKey(kCFProxyAutoConfigurationURLKey)).flatten()?.downcast::<NSURL>().ok() }
}

/// Whether a script leaves an address without a proxy. One that can't be had names none: macOS goes straight
/// then too.
fn no_proxy_by(script: &NSURL, url: &NSURL) -> bool {
    /// What came of it: nothing yet, or whether there's no proxy.
    type Said = std::cell::Cell<Option<bool>>;
    extern "C-unwind" fn done(said: *mut c_void, ways: *const Ways, _: *const AnyObject) {
        // SAFETY: it's what was handed over below, which waits for this, and there are ways or an error.
        unsafe {
            let straight = ways.as_ref().is_none_or(|ways| ways.iter().all(|way| is_kind(&way, kCFProxyTypeNone)));
            (*said.cast::<Said>()).set(Some(straight));
        }
    }
    // One script at a time: the framework isn't said to run several at once safely.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|broken| broken.into_inner());
    let said = Said::new(None);
    let context = Context { version: 0, info: (&raw const said).cast_mut().cast(), retain: std::ptr::null(), release: std::ptr::null(), describe: std::ptr::null() };
    // A mode of its own, so that nothing else is run meanwhile.
    let mode = CFString::from_static_str("app.drift.proxy");
    // SAFETY: the source is this one's to let go of, and once it's done with nobody is answered any more.
    unsafe {
        let Some(source) = NonNull::new(CFNetworkExecuteProxyAutoConfigurationURL(script, url, done, &context)).map(|source| CFRetained::from_raw(source)) else { return false };
        let Some(round) = CFRunLoop::current() else { return false };
        round.add_source(Some(&source), Some(&mode));
        let until = Instant::now() + REACHED;
        while said.get().is_none() && Instant::now() < until {
            if CFRunLoop::run_in_mode(Some(&mode), until.saturating_duration_since(Instant::now()).as_secs_f64(), true) == CFRunLoopRunResult::Finished {
                break;
            }
        }
        source.invalidate();
    }
    // One that never answers might have named one.
    said.get().unwrap_or(false)
}

/// A connection, for the few things that may be done to one from another thread.
struct Held(Retained<AnyObject>);

// SAFETY: the framework's connections may be used from any thread.
unsafe impl Send for Held {}

/// Calls off what's under way, from another thread.
#[derive(Default)]
pub struct Stop(Mutex<(bool, Option<Held>)>);

impl Stop {
    pub fn call(&self) {
        if let Ok(mut held) = self.0.lock() {
            held.0 = true;
            if let Some(held) = held.1.take() {
                // SAFETY: it's a connection.
                unsafe { nw_connection_force_cancel(&held.0) };
            }
        }
    }

    pub fn called(&self) -> bool {
        self.0.lock().is_ok_and(|held| held.0)
    }

    /// Has it call off `connection`. False if it has been called already.
    fn hold(&self, connection: &Retained<AnyObject>) -> bool {
        self.0.lock().is_ok_and(|mut held| {
            held.1 = Some(Held(connection.clone()));
            !held.0
        })
    }
}

/// Why there's no connection.
#[derive(Debug, PartialEq)]
pub enum Wrong {
    Unreached,
    /// Nobody macOS trusts vouches for the site's certificate.
    Untrusted,
}

type Piece = (Vec<u8>, bool, Option<c_int>);

/// A connection to a website, that what it says can be read from.
pub struct Line {
    connection: Retained<AnyObject>,
    /// What it's connected to, if the system says.
    pub address: Option<IpAddr>,
    tell: Sender<Piece>,
    heard: Receiver<Piece>,
    left: Vec<u8>,
    at: usize,
    over: bool,
    broke: bool,
}

impl Drop for Line {
    fn drop(&mut self) {
        // SAFETY: it's a connection.
        unsafe { nw_connection_force_cancel(&self.connection) };
    }
}

impl Line {
    /// Connects to `at`, where `host` is. Nothing is said to it but what makes the connection safe.
    pub fn open(at: SocketAddr, host: &str, stop: &Stop) -> std::result::Result<Line, Wrong> {
        #[cfg(feature = "trial")]
        let (asked, at) = (at, crate::trial::way(at));
        let queue = DispatchQueue::new("app.drift.fetch", None);
        let name = CString::new(host).map_err(|_| Wrong::Unreached)?;
        let doubted = Arc::new(AtomicBool::new(false));
        let connection = {
            let (host, queue, doubted) = (host.to_string(), queue.clone(), doubted.clone());
            let tls = RcBlock::new(move |options: Thing| {
                let (host, doubted) = (host.clone(), doubted.clone());
                let verify = RcBlock::new(move |_: Thing, trust: Thing, done: NonNull<Block<dyn Fn(Bool)>>| {
                    // SAFETY: what's copied is this one's to let go of.
                    let good = NonNull::new(unsafe { sec_trust_copy_ref(trust) }).is_some_and(|trust| trusted(&*unsafe { CFRetained::from_raw(trust) }, &host));
                    doubted.fetch_or(!good, Ordering::SeqCst);
                    // SAFETY: it's there until it has been answered.
                    unsafe { done.as_ref() }.call((Bool::new(good),));
                });
                // SAFETY: these are the options of a safe connection, and the names end in a zero.
                unsafe {
                    let Some(options) = Retained::from_raw(nw_tls_copy_sec_protocol_options(options)) else { return };
                    sec_protocol_options_set_tls_server_name(&options, name.as_ptr());
                    sec_protocol_options_set_min_tls_protocol_version(&options, TLS_1_2);
                    sec_protocol_options_add_tls_application_protocol(&options, c"http/1.1".as_ptr());
                    sec_protocol_options_set_verify_block(&options, &verify, &queue);
                }
            });
            // SAFETY: each gives what's then the caller's, and copies what it's given.
            unsafe {
                let endpoint = with_sockaddr(at, |at| Retained::from_raw(nw_endpoint_create_address(at))).ok_or(Wrong::Unreached)?;
                let parameters = Retained::from_raw(nw_parameters_create_secure_tcp(&tls, _nw_parameters_configure_protocol_default_configuration)).ok_or(Wrong::Unreached)?;
                nw_parameters_set_prefer_no_proxy(&parameters, true);
                Retained::from_raw(nw_connection_create(&endpoint, &parameters)).ok_or(Wrong::Unreached)?
            }
        };
        let (say, heard) = channel();
        let changed = RcBlock::new(move |now: u32, _: Thing| {
            let _ = say.send(now);
        });
        // SAFETY: it's a connection that hasn't started.
        unsafe {
            nw_connection_set_queue(&connection, &queue);
            nw_connection_set_state_changed_handler(&connection, &changed);
        }
        drop(changed);
        let (tell, pieces) = channel();
        // From here on it's let go of whatever happens.
        let mut line = Line { connection, address: None, tell, heard: pieces, left: Vec::new(), at: 0, over: false, broke: false };
        if !stop.hold(&line.connection) {
            return Err(Wrong::Unreached);
        }
        // SAFETY: it has its queue.
        unsafe { nw_connection_start(&line.connection) };
        let until = Instant::now() + REACHED;
        loop {
            match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(READY) => break,
                Ok(PREPARING) => {}
                // One that can't be reached now is waited for by the framework, and not here.
                _ => return Err(if doubted.load(Ordering::SeqCst) { Wrong::Untrusted } else { Wrong::Unreached }),
            }
        }
        // SAFETY: each gives what's then the caller's, and the address is there as long as its endpoint.
        line.address = unsafe {
            Retained::from_raw(nw_connection_copy_current_path(&line.connection)).and_then(|path| Retained::from_raw(nw_path_copy_effective_remote_endpoint(&path))).and_then(|end| from_sockaddr(nw_endpoint_get_address(&end)))
        };
        #[cfg(feature = "trial")]
        if line.address == Some(at.ip()) {
            line.address = Some(asked.ip());
        }
        Ok(line)
    }

    pub fn say(&self, words: &[u8]) -> Result<()> {
        let (tell, heard) = channel();
        let done = RcBlock::new(move |error: Thing| {
            let _ = tell.send(error.is_null());
        });
        // SAFETY: the connection is ready.
        unsafe { nw_connection_send(&self.connection, &DispatchData::from_bytes(words), _nw_content_context_default_message, true, &done) };
        drop(done);
        match heard.recv_timeout(PATIENCE) {
            Ok(true) => Ok(()),
            Ok(false) => Err(ErrorKind::BrokenPipe.into()),
            Err(_) => Err(ErrorKind::TimedOut.into()),
        }
    }

    /// Waits for more to come.
    fn more(&mut self) -> Result<()> {
        let tell = self.tell.clone();
        let done = RcBlock::new(move |content: *mut DispatchData, _: Thing, whole: Bool, error: Thing| {
            // SAFETY: both are there while this runs, if they're there at all.
            let (content, error) = unsafe { (content.as_ref(), error.as_ref()) };
            let _ = tell.send((content.map(DispatchData::to_vec).unwrap_or_default(), whole.as_bool(), error.map(|error| unsafe { nw_error_get_error_code(error) })));
        });
        // SAFETY: the connection is ready, or has ended, which it then says.
        unsafe { nw_connection_receive(&self.connection, 1, PIECE, &done) };
        drop(done);
        let (bytes, whole, error) = self.heard.recv_timeout(PATIENCE).map_err(|_| Error::from(ErrorKind::TimedOut))?;
        (self.left, self.at) = (bytes, 0);
        self.over = whole || error == Some(LEFT_UNSAID);
        self.broke = error.is_some_and(|code| code != LEFT_UNSAID);
        Ok(())
    }
}

impl Read for Line {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        while self.at == self.left.len() {
            if self.broke {
                return Err(ErrorKind::ConnectionReset.into());
            }
            if self.over || into.is_empty() {
                return Ok(0);
            }
            self.more()?;
        }
        let size = into.len().min(self.left.len() - self.at);
        into[..size].copy_from_slice(&self.left[self.at..self.at + size]);
        self.at += size;
        Ok(size)
    }
}

/// Whether macOS trusts a certificate for `host`. It goes by what it has: a certificate can name an address
/// to fetch another from, which could be anywhere, home too.
fn trusted(trust: &SecTrust, host: &str) -> bool {
    // SAFETY: it's this thread's alone, and there's no error to fill in.
    unsafe {
        let policy = SecPolicy::new_ssl(true, Some(&CFString::from_str(host)));
        #[cfg(feature = "trial")]
        crate::trial::vouch(trust);
        trust.set_policies(policy.as_ref()) == 0 && trust.set_network_fetch_allowed(false) == 0 && trust.evaluate_with_error(std::ptr::null_mut())
    }
}

/// Has `act` have an address the way the system writes it.
fn with_sockaddr<T>(at: SocketAddr, act: impl FnOnce(*const libc::sockaddr) -> T) -> T {
    match at {
        SocketAddr::V4(at) => {
            let written = libc::sockaddr_in { sin_len: size_of::<libc::sockaddr_in>() as u8, sin_family: libc::AF_INET as u8, sin_port: at.port().to_be(), sin_addr: libc::in_addr { s_addr: u32::from_ne_bytes(at.ip().octets()) }, sin_zero: [0; 8] };
            act((&raw const written).cast())
        }
        SocketAddr::V6(at) => {
            let written = libc::sockaddr_in6 { sin6_len: size_of::<libc::sockaddr_in6>() as u8, sin6_family: libc::AF_INET6 as u8, sin6_port: at.port().to_be(), sin6_flowinfo: 0, sin6_addr: libc::in6_addr { s6_addr: at.ip().octets() }, sin6_scope_id: at.scope_id() };
            act((&raw const written).cast())
        }
    }
}

/// Reads one, if there is one, and it's of a kind there is on the internet.
unsafe fn from_sockaddr(written: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: the system's own, whose kind says how long it is.
    unsafe {
        match i32::from(written.as_ref()?.sa_family) {
            libc::AF_INET => Some(IpAddr::V4(Ipv4Addr::from((*written.cast::<libc::sockaddr_in>()).sin_addr.s_addr.to_ne_bytes()))),
            libc::AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from((*written.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_written_as_the_system_does() {
        for at in ["1.2.3.4:443", "[2606:4700::1111]:443"] {
            let at: SocketAddr = at.parse().unwrap();
            assert_eq!(with_sockaddr(at, |written| unsafe { from_sockaddr(written) }), Some(at.ip()));
        }
        assert_eq!(unsafe { from_sockaddr(std::ptr::null()) }, None);
    }

    #[test]
    fn a_script_says_which_way() {
        // Served from here, as a network's own would be.
        let says = |words: &'static str| {
            let ear = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let at = format!("http://{}/wpad.dat", ear.local_addr().unwrap());
            std::thread::spawn(move || {
                use std::io::Write;
                for mut each in ear.incoming().flatten() {
                    let _ = each.read(&mut [0; 4096]);
                    let _ = write!(each, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{words}", words.len());
                }
            });
            no_proxy_by(&util::url(&at).unwrap(), &util::url("https://example.com/model.stl").unwrap())
        };
        assert!(says("function FindProxyForURL(url, host) { return 'DIRECT'; }"));
        assert!(!says("function FindProxyForURL(url, host) { return 'PROXY 192.0.2.1:3128'; }"));
        assert!(!says("function FindProxyForURL(url, host) { return 'PROXY 192.0.2.1:3128; DIRECT'; }"));
        // Nobody has one there.
        let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(no_proxy_by(&util::url(&format!("http://{at}/wpad.dat")).unwrap(), &util::url("https://example.com/").unwrap()));
    }

    #[test]
    fn nobody_there_and_called_off() {
        // A port that was free a moment ago.
        let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(Line::open(at, "example.com", &Stop::default()).err(), Some(Wrong::Unreached));
        let stop = Stop::default();
        stop.call();
        assert!(stop.called());
        assert_eq!(Line::open(at, "example.com", &stop).err(), Some(Wrong::Unreached));
    }

    #[test]
    fn what_never_answers_can_be_called_off() {
        let quiet = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, stop) = (quiet.local_addr().unwrap(), Arc::new(Stop::default()));
        let (theirs, since) = (stop.clone(), Instant::now());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            theirs.call();
        });
        assert_eq!(Line::open(at, "example.com", &stop).err(), Some(Wrong::Unreached));
        assert!(since.elapsed() < Duration::from_secs(5));
    }
}
