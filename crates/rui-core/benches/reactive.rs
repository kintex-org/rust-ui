//! Dependency-free benchmark for 10,000 signals, reads, writes, and propagation.

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::time::Instant;

use rui_core::reactive::{Owner, batch, effect, signal};

fn main() {
    const COUNT: usize = 10_000;

    let owner = Owner::new();
    let create_start = Instant::now();
    let signals = owner.with(|| {
        (0..COUNT)
            .map(|index| signal(index as u64))
            .collect::<Vec<_>>()
    });
    let create_time = create_start.elapsed();

    let read_start = Instant::now();
    let mut sum = 0_u64;
    for handle in &signals {
        sum += handle.get_untracked();
    }
    black_box(sum);
    let read_time = read_start.elapsed();

    let write_start = Instant::now();
    for handle in &signals {
        handle.update(|value| *value += 1);
    }
    let write_time = write_start.elapsed();

    let total = signal(0_u64);
    let runs = Rc::new(Cell::new(0_u32));
    let effect_signals = signals.clone();
    let effect_runs = runs.clone();
    let _effect = owner.with(|| {
        effect(move || {
            let mut sum = 0_u64;
            for handle in &effect_signals {
                sum += handle.get();
            }
            total.set(sum);
            effect_runs.set(effect_runs.get() + 1);
        })
    });

    let propagate_start = Instant::now();
    batch(|| {
        for handle in &signals {
            handle.update(|value| *value += 1);
        }
    });
    let propagate_time = propagate_start.elapsed();

    println!("reactive benchmark: {COUNT} signals / effects");
    println!("wide effect (1 effect reads {COUNT} signals):");
    println!("  create:    {:?}", create_time);
    println!("  read:      {:?}", read_time);
    println!("  write:     {:?}", write_time);
    println!(
        "  propagate: {:?} (effect runs: {})",
        propagate_time,
        runs.get()
    );
    black_box(total.get());
    owner.dispose();

    let wide_owner = Owner::new();
    let single = signal(0_u64);
    let effect_runs = Rc::new(Cell::new(0_u64));
    let create_start = Instant::now();
    let _effects = wide_owner.with(|| {
        (0..COUNT)
            .map(|_| {
                let runs = effect_runs.clone();
                effect(move || {
                    let _ = single.get();
                    runs.set(runs.get() + 1);
                })
            })
            .collect::<Vec<_>>()
    });
    let fan_in_create = create_start.elapsed();

    let propagate_start = Instant::now();
    single.set(1);
    let fan_in_propagate = propagate_start.elapsed();

    let dispose_start = Instant::now();
    wide_owner.dispose();
    let fan_in_dispose = dispose_start.elapsed();

    println!("many effects ({COUNT} effects read 1 signal):");
    println!("  create:    {:?}", fan_in_create);
    println!(
        "  propagate: {:?} (effect runs: {})",
        fan_in_propagate,
        effect_runs.get()
    );
    println!("  dispose:   {:?}", fan_in_dispose);
}
