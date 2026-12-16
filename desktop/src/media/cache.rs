//! Distinct memory budgets prevent a few large photos, or many broken
//! links, from evicting frequently reused profile pictures.
use super::*;

struct Entry {
    texture: TextureHandle,
    used: u64,
}

#[derive(Default)]
pub(super) struct Textures<const ENTRIES: usize, const BYTES: usize> {
    values: HashMap<String, Entry>,
    bytes: usize,
    tick: u64,
}

impl<const ENTRIES: usize, const BYTES: usize> Textures<ENTRIES, BYTES> {
    pub fn get(&mut self, key: &str) -> Option<TextureHandle> {
        let entry = self.values.get_mut(key)?;
        self.tick += 1;
        entry.used = self.tick;
        Some(entry.texture.clone())
    }

    pub fn insert(&mut self, key: String, texture: TextureHandle) {
        let size = texture.byte_size();
        if size > BYTES {
            return;
        }
        if let Some(old) = self.values.remove(&key) {
            self.bytes -= old.texture.byte_size();
        }
        while self.bytes + size > BYTES || self.values.len() >= ENTRIES {
            let Some((old, _)) = self.values.iter().min_by_key(|(_, e)| e.used) else {
                break;
            };
            self.bytes -= self
                .values
                .remove(&old.clone())
                .unwrap()
                .texture
                .byte_size();
        }
        self.tick += 1;
        self.values.insert(
            key,
            Entry {
                texture,
                used: self.tick,
            },
        );
        self.bytes += size;
    }
}

const MAX_FAILURES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    Temporary,
    Unavailable,
    Busy(Duration),
}

#[derive(Default)]
pub(super) struct Backoff {
    missed: HashMap<String, (u8, Instant)>,
    consecutive: u8,
    paused: Option<Instant>,
}

impl Backoff {
    pub fn clear_session(&mut self) {
        // The server pause is shared across the sole allowed image origin.
        self.missed.clear();
        self.consecutive = 0;
    }

    pub fn wait(&self, key: &str, now: Instant) -> Option<Duration> {
        self.missed
            .get(key)
            .map(|(_, t)| *t)
            .max(self.paused)
            .filter(|until| *until > now)
            .map(|until| until - now)
    }

    pub fn succeeded(&mut self, key: &str) {
        self.missed.remove(key);
        self.consecutive = 0;
        // A concurrent success must not cancel a server-requested pause.
    }

    pub fn pause(&mut self, now: Instant, delay: Duration) {
        self.paused = self.paused.max(Some(now + delay));
    }

    pub fn failed(&mut self, key: String, reason: Failure, now: Instant) {
        let failures = self.missed.get(&key).map_or(0, |(n, _)| (*n + 1).min(5));
        let per_key = Duration::from_secs((30 << failures).min(600));
        let delay = match reason {
            Failure::Temporary => {
                self.consecutive = self.consecutive.saturating_add(1);
                if self.consecutive >= CONCURRENCY as u8 {
                    let shift = (self.consecutive - CONCURRENCY as u8).min(4);
                    self.pause(now, Duration::from_secs(15 << shift));
                }
                per_key
            }
            Failure::Unavailable => Duration::from_secs(30 * 60),
            Failure::Busy(delay) => {
                self.pause(now, delay);
                per_key.max(delay)
            }
        };
        self.missed.insert(key, (failures, now + delay));
        if self.missed.len() > MAX_FAILURES
            && let Some((old, _)) = self.missed.iter().min_by_key(|(_, (_, when))| *when)
        {
            self.missed.remove(&old.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recency_and_bytes_are_bounded_even_when_replacing_keys() {
        let ctx = Context::default();
        let upload = |side| {
            ctx.load_texture(
                "test",
                ColorImage::filled([side, side], eframe::egui::Color32::BLACK),
                TextureOptions::LINEAR,
            )
        };
        let mut cache = Textures::<3, 64>::default();
        for key in ["a", "b", "c"] {
            cache.insert(key.into(), upload(2));
        }
        assert_eq!(cache.bytes, 48);
        cache.get("a");
        cache.insert("d".into(), upload(2));
        assert!(cache.get("b").is_none() && cache.get("a").is_some());
        cache.insert("a".into(), upload(1));
        assert_eq!(cache.bytes, 36);
        cache.insert("x".into(), upload(5));
        assert_eq!(cache.bytes, 36);
        cache.insert("y".into(), upload(4));
        assert_eq!(cache.bytes, 64);
        assert_eq!(cache.values.len(), 1);
    }

    #[test]
    fn backoff_escalates_is_bounded_and_honors_server_pause() {
        let mut cache = Backoff::default();
        let mut now = Instant::now();
        for wait in [30, 60, 120, 240, 480, 600, 600] {
            cache.failed("a".into(), Failure::Temporary, now);
            assert_eq!(cache.wait("a", now), Some(Duration::from_secs(wait)));
            now += Duration::from_secs(wait);
            assert_eq!(cache.wait("a", now), None);
        }
        cache.succeeded("a");
        cache.failed("a".into(), Failure::Temporary, now);
        assert_eq!(cache.wait("a", now), Some(Duration::from_secs(30)));
        cache.failed("rate".into(), Failure::Busy(Duration::from_secs(75)), now);
        cache.succeeded("a");
        assert_eq!(cache.wait("unrelated", now), Some(Duration::from_secs(75)));
        for i in 0..400 {
            cache.failed(i.to_string(), Failure::Unavailable, now);
        }
        assert_eq!(cache.missed.len(), MAX_FAILURES);
        assert_eq!(cache.wait("unrelated", now + Duration::from_secs(75)), None);
    }

    #[test]
    fn offline_burst_pauses_new_requests_for_other_images() {
        let now = Instant::now();
        let mut delay = Backoff::default();
        for i in 0..CONCURRENCY {
            delay.failed(i.to_string(), Failure::Temporary, now);
        }
        assert_eq!(delay.wait("different", now), Some(Duration::from_secs(15)));
    }
}
