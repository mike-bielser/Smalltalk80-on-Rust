//! Headless benchmark: runs the Xerox image through a few scenarios and
//! prints speed, sends, method-cache misses, allocations, garbage
//! collections and primitive failures for each. Needs the `stats` feature:
//!
//!     cargo run --release -p st80-vm --features stats --example bench -- path/to/VirtualImage
//!
//! `--generational` turns generational garbage collection on and `--frames`
//! method frames (stack contexts); `--check` checks one young collection in 7
//! with a full reachability scan, which is slow, so leave it off when
//! comparing speed.
//!
//! The path defaults to `$ST80_IMAGE_DIR/VirtualImage`. Numbers vary between
//! runs and machines; compare runs on the same machine.
use st80_vm::{image, Interpreter, Memory, MouseButton};
use std::time::{Duration, Instant};

/// Bytecodes run between checks for idleness.
const CHUNK: u64 = 10_000;
/// Give up waiting for idleness after this many bytecodes.
const IDLE_LIMIT: u64 = 20_000_000;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let generational = args.iter().any(|a| a == "--generational");
    let frames = args.iter().any(|a| a == "--frames");
    let path = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| {
            let dir = std::env::var("ST80_IMAGE_DIR").unwrap_or_else(|_| {
                eprintln!("usage: bench [--generational] [--frames] [--check] path/to/VirtualImage (or set ST80_IMAGE_DIR)");
                std::process::exit(2)
            });
            format!("{dir}/VirtualImage")
        });
    let bytes = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("cannot read {path}: {e}");
        std::process::exit(1)
    });
    let mut mem = Memory::default();
    image::load(&bytes, &mut mem).expect("image loads");
    let mut vm = Interpreter::from_image(mem).expect("interpreter starts");
    vm.set_generational_gc(generational);
    vm.set_stack_contexts(frames).expect("frames switch");
    if check {
        vm.stats.check_young_every = 7;
    }
    println!(
        "st80 bench, image {path}, generational GC {}, method frames {}\n",
        if generational { "on" } else { "off" },
        if frames { "on" } else { "off" }
    );

    scenario(&mut vm, "boot (5M bytecodes)", |vm| run(vm, 5_000_000));
    scenario(&mut vm, "idle desktop (20M bytecodes)", |vm| {
        run(vm, 20_000_000)
    });
    scenario(&mut vm, "bring browser forward, click code pane", |vm| {
        vm.mouse_moved(300, 470);
        run(vm, 2_000_000);
        vm.mouse_moved(450, 330);
        run(vm, 3_000_000);
        vm.mouse_button(MouseButton::Red, true);
        run(vm, 500_000);
        vm.mouse_button(MouseButton::Red, false);
        run(vm, 2_000_000);
    });
    let text = b"Transcript show: 'hello world'. 3 + 4 factorial";
    let mut per_key = Vec::new();
    scenario(&mut vm, "type 47 characters, each until idle", |vm| {
        for &c in text {
            let before = vm.bytecodes_executed;
            vm.type_char(c);
            until_idle(vm);
            per_key.push(vm.bytecodes_executed - before);
        }
    });
    report_spread("bytecodes per keystroke until idle", &per_key);
    let mut per_move = Vec::new();
    scenario(&mut vm, "60 mouse moves, each until idle", |vm| {
        for i in 0..60 {
            let before = vm.bytecodes_executed;
            vm.mouse_moved(200 + i * 3, 300 + i);
            until_idle(vm);
            per_move.push(vm.bytecodes_executed - before);
        }
    });
    report_spread("bytecodes per mouse move until idle", &per_move);
    println!(
        "(the idle test needs 64 mouse polls in a row, a few hundred bytecodes each, \
         so part of each count above is that tail)"
    );
}

fn run(vm: &mut Interpreter, bytecodes: u64) {
    vm.run(Some(bytecodes)).expect("image runs");
}

fn until_idle(vm: &mut Interpreter) {
    let start = vm.bytecodes_executed;
    loop {
        run(vm, CHUNK);
        if vm.is_idle() || vm.bytecodes_executed - start >= IDLE_LIMIT {
            return;
        }
    }
}

fn scenario(vm: &mut Interpreter, name: &str, f: impl FnOnce(&mut Interpreter)) {
    vm.stats.reset_counters();
    let bytecodes = vm.bytecodes_executed;
    let started = Instant::now();
    f(vm);
    report(
        name,
        vm,
        vm.bytecodes_executed - bytecodes,
        started.elapsed(),
    );
}

fn report(name: &str, vm: &Interpreter, bytecodes: u64, elapsed: Duration) {
    let s = &vm.stats;
    let secs = elapsed.as_secs_f64();
    let gc = s.gc_time.as_secs_f64();
    println!("== {name}");
    println!(
        "   {bytecodes} bytecodes in {secs:.3} s = {:.1} M bytecodes/s",
        bytecodes as f64 / secs / 1e6
    );
    println!(
        "   lookups {} (cache misses {}, {:.1}%), allocations {} (contexts {})",
        s.lookups,
        s.cache_misses,
        percent(s.cache_misses, s.lookups),
        s.allocations,
        s.contexts
    );
    let young = s.young_gc_time.as_secs_f64();
    println!(
        "   young GCs {} taking {young:.3} s ({:.0}% of the time, {:.2} ms each); \
         checked {}, missed objects {}",
        s.young_gcs,
        young / secs * 100.0,
        if s.young_gcs > 0 {
            young / s.young_gcs as f64 * 1e3
        } else {
            0.0
        },
        s.young_checks,
        s.young_check_misses
    );
    println!(
        "   full GCs {} taking {gc:.3} s ({:.0}% of the time, {:.2} ms each)",
        s.gcs,
        gc / secs * 100.0,
        if s.gcs > 0 {
            gc / s.gcs as f64 * 1e3
        } else {
            0.0
        }
    );
    let mut failing: Vec<usize> = (0..256).filter(|&i| s.primitive_failures[i] > 0).collect();
    failing.sort_by_key(|&i| std::cmp::Reverse(s.primitive_failures[i]));
    let list: Vec<String> = failing
        .iter()
        .take(12)
        .map(|&i| format!("{i}: {}/{}", s.primitive_failures[i], s.primitive_calls[i]))
        .collect();
    println!("   primitive failures/calls: {}", list.join(", "));
}

fn report_spread(name: &str, v: &[u64]) {
    let mut v = v.to_vec();
    v.sort_unstable();
    if v.is_empty() {
        return;
    }
    println!(
        "   {name}: min {} median {} max {}",
        v[0],
        v[v.len() / 2],
        v[v.len() - 1]
    );
}

fn percent(a: u64, b: u64) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 * 100.0 / b as f64
    }
}
