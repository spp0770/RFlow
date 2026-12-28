//! Run with cargo run --release --example bench
#[path = "../src/test_trace.rs"]
mod test_trace;
use rflow::{Controller, Curve};
use std::{hint::black_box, time::Instant};

fn main() {
    let curve = Curve::preset(0);
    let mut controller = Controller::default();
    let trace: [f32; 120] = std::array::from_fn(|i| test_trace::temperature(i as f32 * 0.5));
    let now = Instant::now();
    for _ in 0..10000 {
        for temp in trace {
            black_box(
                controller
                    .tick(black_box(&curve), black_box(temp), 0.5)
                    .unwrap(),
            );
        }
    }
    println!(
        "{:.1} ns / controller tick (1,200,000 samples, no I/O or GUI)",
        now.elapsed().as_nanos() as f64 / 1_200_000.
    );
}
