use std::io;

use crate::public_http::{self, Service};

const ROOT: &str = "/OptimumAF/poe2-campaign-overlay/main/route-packs/";

pub fn get(file: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let reply = public_http::get(Service::GuideUpdates, &format!("{ROOT}{file}"), limit)?;
    match reply.status {
        200 => Ok(Some(reply.body)),
        404 => Ok(None),
        status => Err(io::Error::other(format!("GitHub returned HTTP {status}."))),
    }
}
