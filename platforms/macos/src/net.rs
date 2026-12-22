//! Fetching over the network: search suggestions, extensions, the translator's files, and what
//! the live cards ask of a service. Answers come back on the main thread.

use crate::app::{Parcel, after, from_worker};
use crate::util::{self, ns};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSURLRequest, NSURLResponse, NSURLSession, NSURLSessionConfiguration, NSURLSessionDataTask, NSURLSessionDelegate, NSURLSessionTask, NSURLSessionTaskDelegate};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// What a server said.
#[derive(Default)]
pub struct Reply {
    pub status: isize,
    /// Its `Sync-Revision` header, for settings sync.
    pub revision: String,
    pub location: String,
    pub etag: String,
    pub modified: String,
    pub kind: String,
    pub body: Vec<u8>,
}

define_class!(
    /// Stays where it was sent: a redirect is handed back rather than followed.
    #[unsafe(super(NSObject))]
    #[name = "DriftNoRedirect"]
    struct Stay;

    unsafe impl NSObjectProtocol for Stay {}
    unsafe impl NSURLSessionDelegate for Stay {}
    unsafe impl NSURLSessionTaskDelegate for Stay {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirected(&self, _session: &NSURLSession, _task: &NSURLSessionTask, _response: &NSHTTPURLResponse, _request: &NSURLRequest, answer: &DynBlock<dyn Fn(*mut NSURLRequest)>) {
            answer.call((std::ptr::null_mut(),));
        }
    }
);

fn start(address: &str, headers: &[(&str, String)], follow: bool, limit: usize, then: impl FnOnce(Result<Reply, String>) + 'static) -> Option<Retained<NSURLSessionDataTask>> {
    let parcel = Parcel::new(then);
    send("GET", address, headers, None, follow, limit, move |reply| from_worker(move || parcel.open()(reply)))
}

/// Asks a server for something. `done` is called on a thread of the system's own.
fn send(verb: &str, address: &str, headers: &[(&str, String)], body: Option<&[u8]>, follow: bool, limit: usize, done: impl FnOnce(Result<Reply, String>) + Send + 'static) -> Option<Retained<NSURLSessionDataTask>> {
    let Some(url) = util::url(address) else {
        done(Err("Not a web address.".into()));
        return None;
    };
    let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    config.setTimeoutIntervalForRequest(20.0);
    // Only the cookies it's given go along, and none are kept.
    config.setHTTPShouldSetCookies(false);
    let session = if follow {
        NSURLSession::sessionWithConfiguration(&config)
    } else {
        let stay: Retained<Stay> = unsafe { msg_send![Stay::alloc(), init] };
        unsafe { NSURLSession::sessionWithConfiguration_delegate_delegateQueue(&config, Some(ProtocolObject::from_ref(&*stay)), None) }
    };
    let request = NSMutableURLRequest::requestWithURL(&url);
    request.setHTTPMethod(&ns(verb));
    if let Some(body) = body {
        request.setHTTPBody(Some(&NSData::with_bytes(body)));
    }
    for (name, value) in headers {
        request.setValue_forHTTPHeaderField(Some(&ns(value)), &ns(name));
    }
    let waiting = std::sync::Mutex::new(Some(done));
    let done = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
        let http = unsafe { response.as_ref() }.and_then(|response| response.downcast_ref::<NSHTTPURLResponse>());
        let result = match (http, unsafe { error.as_ref() }) {
            (_, Some(error)) => Err(util::error_text(error)),
            (None, None) => Err("No answer.".to_string()),
            (Some(http), None) => {
                let header = |name: &str| http.valueForHTTPHeaderField(&ns(name)).map(|value| value.to_string()).unwrap_or_default();
                let body = unsafe { data.as_ref() }.map(|data| data.to_vec()).unwrap_or_default();
                if body.len() > limit {
                    Err("The answer is too big.".to_string())
                } else {
                    Ok(Reply { status: http.statusCode(), revision: header("Sync-Revision"), location: header("Location"), etag: header("ETag"), modified: header("Last-Modified"), kind: header("Content-Type"), body })
                }
            }
        };
        if let Some(done) = waiting.lock().ok().and_then(|mut waiting| waiting.take()) {
            done(result);
        }
    });
    let task = unsafe { session.dataTaskWithRequest_completionHandler(&request, &done) };
    task.resume();
    session.finishTasksAndInvalidate();
    Some(task)
}

/// Fetches `address`, up to `limit` bytes, and hands the body to `then` on the main thread: None
/// if it couldn't be had, was too big or didn't answer 200.
pub fn get(address: &str, limit: usize, then: impl FnOnce(Option<Vec<u8>>) + 'static) {
    start(address, &[], true, limit, move |reply| then(reply.ok().filter(|reply| reply.status == 200).map(|reply| reply.body)));
}

/// The same, telling `so_far` how many bytes have come, four times a second.
pub fn get_telling(address: &str, limit: usize, so_far: impl Fn(usize) + 'static, then: impl FnOnce(Option<Vec<u8>>) + 'static) {
    let over = Rc::new(Cell::new(false));
    let ended = over.clone();
    let task = start(address, &[], true, limit, move |reply| {
        ended.set(true);
        then(reply.ok().filter(|reply| reply.status == 200).map(|reply| reply.body));
    });
    fn look(task: Retained<NSURLSessionDataTask>, over: Rc<Cell<bool>>, so_far: impl Fn(usize) + 'static) {
        after(250, move || {
            if !over.get() {
                so_far(task.countOfBytesReceived().max(0) as usize);
                look(task, over, so_far);
            }
        });
    }
    if let Some(task) = task {
        look(task, over, so_far);
    }
}

/// Asks once, with these headers, and hands over what the server said, redirects and all.
pub fn exchange(address: &str, headers: &[(&str, String)], limit: usize, then: impl FnOnce(Result<Reply, String>) + 'static) {
    start(address, headers, false, limit, then);
}

/// How long a whole request may take, for [`request`].
const WHOLE: Duration = Duration::from_secs(60);

/// Asks a server for something and waits for the answer, redirects and all. Never for the main
/// thread.
pub fn request(verb: &str, address: &str, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String> {
    let (tell, heard) = std::sync::mpsc::channel();
    let task = send(verb, address, headers, body, false, limit, move |reply| drop(tell.send(reply)));
    let begun = Instant::now();
    loop {
        match heard.recv_timeout(Duration::from_millis(500)) {
            Ok(reply) => return reply,
            Err(RecvTimeoutError::Disconnected) => return Err("No answer.".into()),
            // A server that goes on and on is hung up on.
            Err(RecvTimeoutError::Timeout) => {
                if let Some(task) = &task
                    && (begun.elapsed() > WHOLE || task.countOfBytesReceived() > limit as i64)
                {
                    task.cancel();
                    return Err("The answer took too long, or is too big.".into());
                }
            }
        }
    }
}
