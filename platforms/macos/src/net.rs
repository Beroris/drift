//! Fetching a small file over the network, for search suggestions and extensions.

use crate::app::{Parcel, from_worker};
use crate::util;
use block2::RcBlock;
use objc2_foundation::{NSData, NSError, NSURLResponse, NSURLSession, NSURLSessionConfiguration};

/// Fetches `address`, up to `limit` bytes, and hands the body to `then` on the main thread: None
/// if it couldn't be had, was too big or didn't answer 200.
pub fn get(address: &str, limit: usize, then: impl FnOnce(Option<Vec<u8>>) + 'static) {
    let Some(url) = util::url(address) else { return then(None) };
    let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    config.setTimeoutIntervalForRequest(20.0);
    let session = NSURLSession::sessionWithConfiguration(&config);
    let parcel = std::sync::Mutex::new(Some(Parcel::new(then)));
    let done = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
        let status = unsafe { response.as_ref() }.and_then(|response| response.downcast_ref::<objc2_foundation::NSHTTPURLResponse>()).map_or(0, |http| http.statusCode());
        let body = unsafe { data.as_ref() }.filter(|_| error.is_null() && status == 200).map(|data| data.to_vec()).filter(|body| body.len() <= limit);
        if let Some(then) = parcel.lock().ok().and_then(|mut parcel| parcel.take()) {
            from_worker(move || then.open()(body));
        }
    });
    let task = unsafe { session.dataTaskWithURL_completionHandler(&url, &done) };
    task.resume();
    session.finishTasksAndInvalidate();
}
