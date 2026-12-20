use super::*;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode, header::RETRY_AFTER, redirect::Policy};
use tokio::{
    sync::{Semaphore, mpsc},
    task::JoinSet,
};

// Bounds apply even while a previous session's media worker is shutting down.
// One decoder limits peak image allocations without serializing the network.
static ACTIVE: Semaphore = Semaphore::const_new(CONCURRENCY);
static DECODE: Semaphore = Semaphore::const_new(1);
type Loaded = (String, Result<ColorImage, Failure>);

// macOS can retain tens of MiB of freed JPEG and resize buffers long after
// their textures have reached the GPU. Coalesce bursts on the media worker.
// Only unused allocator pages are eligible. No live texture is evicted.
#[cfg(target_os = "macos")]
async fn release_after_burst(mut completed: mpsc::Receiver<()>) {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
    }
    while completed.recv().await.is_some() {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), completed.recv()).await {
                Ok(Some(())) => continue,
                Ok(None) => return,
                Err(_) => break,
            }
        }
        // SAFETY: Darwin's malloc/malloc.h defines null as all malloc zones
        // and zero as returning as many unused pages as possible.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
}

// Cards are previews only. Keep their downloads and textures below the
// full gallery budget without modifying the image URL supplied by X.
fn limits(path: &str) -> (usize, u32) {
    if card_path(path) {
        (2 * MIB, 960)
    } else if path.starts_with("/profile_images/") {
        (8 * MIB, 160)
    } else {
        (8 * MIB, 1440)
    }
}

pub(super) struct Loader {
    pub requests: mpsc::Sender<(String, Url)>,
    pub results: mpsc::Receiver<Loaded>,
}

impl Loader {
    pub fn start(ctx: Context) -> Option<Self> {
        let (requests, mut queue) = mpsc::channel::<(String, Url)>(CONCURRENCY);
        let (out, results) = mpsc::channel(CONCURRENCY);
        std::thread::Builder::new()
            .name("zitter-media".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .max_blocking_threads(2)
                    .build()
                else {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                };
                runtime.block_on(async move {
                    let Ok(client) = Client::builder()
                        .user_agent(concat!("Zitter/", env!("CARGO_PKG_VERSION")))
                        .redirect(Policy::none())
                        .connect_timeout(Duration::from_secs(5))
                        .timeout(Duration::from_secs(15))
                        .pool_max_idle_per_host(CONCURRENCY)
                        .build()
                    else {
                        ctx.request_repaint_after(Duration::from_millis(100));
                        return;
                    };
                    #[cfg(target_os = "macos")]
                    let completed = {
                        let (tx, rx) = mpsc::channel(1);
                        tokio::spawn(release_after_burst(rx));
                        tx
                    };
                    let mut jobs = JoinSet::new();
                    while let Some((key, url)) = queue.recv().await {
                        if out.is_closed() {
                            break;
                        }
                        if jobs.len() == CONCURRENCY {
                            jobs.join_next().await;
                        }
                        let (client, ctx, out) = (client.clone(), ctx.clone(), out.clone());
                        #[cfg(target_os = "macos")]
                        let completed = completed.clone();
                        jobs.spawn(async move {
                            let image = tokio::select! {
                                biased;
                                _=out.closed()=>return,
                                result=fetch(client,url)=>result,
                            };
                            #[cfg(target_os = "macos")]
                            if image.as_ref().is_ok_and(|img| img.pixels.len() >= MIB / 4) {
                                let _ = completed.try_send(());
                            }
                            if out.send((key, image)).await.is_ok() {
                                ctx.request_repaint();
                            }
                        });
                    }
                });
            })
            .ok()?;
        Some(Self { requests, results })
    }
}

fn http_failure(status: StatusCode, retry_after: Option<&str>, now: DateTime<Utc>) -> Failure {
    if matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        let seconds = retry_after
            .and_then(|value| {
                value.trim().parse::<u64>().ok().or_else(|| {
                    let time = DateTime::parse_from_rfc2822(value).ok()?.timestamp();
                    u64::try_from(time - now.timestamp()).ok()
                })
            })
            .unwrap_or(60)
            .clamp(30, 86400);
        Failure::Busy(Duration::from_secs(seconds))
    } else if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT {
        Failure::Temporary
    } else {
        // Redirects, unauthorized access and removed files are never followed.
        Failure::Unavailable
    }
}

async fn fetch(client: Client, url: Url) -> Result<ColorImage, Failure> {
    let _permit = ACTIVE.acquire().await.map_err(|_| Failure::Temporary)?;
    let (max_file, edge) = limits(url.path());
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| Failure::Temporary)?;
    if !response.status().is_success() {
        let retry = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|h| h.to_str().ok());
        return Err(http_failure(response.status(), retry, Utc::now()));
    }
    let size = response.content_length().unwrap_or(0);
    if size > max_file as u64 {
        return Err(Failure::Unavailable);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Temporary)? {
        if chunk.len() > max_file - bytes.len() {
            return Err(Failure::Unavailable);
        }
        bytes.extend_from_slice(&chunk);
    }
    let decoder = DECODE.acquire().await.map_err(|_| Failure::Temporary)?;
    tokio::task::spawn_blocking(move || {
        let _permit = decoder;
        decode(&bytes, edge)
    })
    .await
    .map_err(|_| Failure::Temporary)?
    .ok_or(Failure::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_card_thumbnail_budgets_do_not_reduce_photo_quality() {
        for prefix in CARD_PATHS {
            assert_eq!(limits(&format!("{prefix}123/a.jpg")), (2 * MIB, 960));
        }
        assert_eq!(limits("/media/photo"), (8 * MIB, 1440));
        assert_eq!(limits("/profile_images/profile"), (8 * MIB, 160));
    }

    #[test]
    fn status_and_retry_after_are_classified_without_network_calls() {
        let now = "2026-12-15T00:00:00Z".parse().unwrap();
        let busy = |secs| Failure::Busy(Duration::from_secs(secs));
        assert_eq!(
            http_failure(StatusCode::TOO_MANY_REQUESTS, Some("150"), now),
            busy(150)
        );
        assert_eq!(
            http_failure(
                StatusCode::SERVICE_UNAVAILABLE,
                Some("Tue, 15 Dec 2026 00:03:00 GMT"),
                now
            ),
            busy(180)
        );
        assert_eq!(
            http_failure(StatusCode::TOO_MANY_REQUESTS, Some("not a date"), now),
            busy(60)
        );
        assert_eq!(
            http_failure(StatusCode::BAD_GATEWAY, None, now),
            Failure::Temporary
        );
        for status in [
            StatusCode::FOUND,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
        ] {
            assert_eq!(http_failure(status, None, now), Failure::Unavailable);
        }
    }
}
