//! CPU-only replay of synthetic account snapshots. No session, HTTP or actual posts.
//! Run with cargo run --release --locked --offline -p zitter-api --example bench_timeline
use serde_json::json;
use std::{hint::black_box, time::Instant};
use zitter_api::account::parse_snapshot;

const ROWS: usize = 24;
const SAMPLES: usize = 1000;

fn sample() -> String {
    let rows:Vec<_>=(0..ROWS).map(|n|{
        json!({
          "id":(2_006_696_907_371_447_506u64+n as u64).to_string(),
          "created_at":"2026-01-01T10:00:00Z",
          "author":{"handle":format!("writer{n}"),"name":"Fixture author",
          "avatar":format!("https://pbs.twimg.com/profile_images/{n}/small.jpg")},
          "text":"Local data for a synthetic, reproducible reading benchmark. ".repeat(4),
          "likes":"16.4K likes","reposts":"150 reposts","replies":4,"views":53265,
          "liked":false,"reposted":false,"bookmarked":n%3==0,
          "photos":[format!("https://pbs.twimg.com/media/example{n}?format=jpg&name=small")],
          "quote": (n%4==0).then(||json!({"id":"101","author":{"handle":"source"},"text":"Quoted context"}))
        })
    }).collect();
    json!({"account":{"handle":"reader","id":"42"},"path":"/home","home_tab":"Following","posts":rows}).to_string()
}

fn main() {
    let input = sample();
    let data = parse_snapshot(&input).expect("valid offline example");
    assert_eq!(data.posts.len(), ROWS);
    assert_eq!(data.posts.iter().filter(|p| p.quote.is_some()).count(), 6);
    let mut times = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        let parsed = parse_snapshot(black_box(&input)).unwrap();
        black_box(parsed);
        times.push(start.elapsed());
    }
    times.sort_unstable();
    println!(
        "Parsed {ROWS} posts, 24 photo references and 6 quote cards ({0} bytes), {SAMPLES} runs",
        input.len()
    );
    println!(
        "Median {:?}   p95 {:?}   p99 {:?}",
        times[SAMPLES / 2],
        times[SAMPLES * 95 / 100],
        times[SAMPLES * 99 / 100]
    );
    println!("Parser only. Rendering, WebKit and network time are excluded.");
}
