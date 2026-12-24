use std::env;
use std::hint::black_box;
use std::path::Path;
use std::process::Command;
use std::sync::{Barrier, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use criterion::{Criterion, SamplingMode, Throughput};
use ustr::Ustr;

const SCOPED: &str = "asylum_scoped";
const GLOBAL: &str = "asylum_global";
const PREVIOUS: &str = "asylum_0.3.0";
const USTR: &str = "ustr";
const STRING: &str = "string";
const IMPLEMENTATIONS: [&str; 5] = [SCOPED, GLOBAL, PREVIOUS, USTR, STRING];

const CONTENTION_WORDS: usize = 512;
const CONTENTION_THREADS: usize = 4;
const COLD_SAMPLE: &str = "--cold-sample";
const HOT_SAMPLE: &str = "--hot-sample";

fn words(size: &str) -> Vec<String> {
    match size {
        "small" => include_str!("english.txt")
            .lines()
            .map(str::to_owned)
            .collect(),
        "long" => (0..512)
            .map(|index| {
                let len = 128 + index % 129;
                let mut word = format!("{index:04x}_");
                word.extend((word.len()..len).map(|offset| char::from(b'a' + (offset % 26) as u8)));
                word
            })
            .collect(),
        _ => panic!("unknown string workload {size}"),
    }
}

fn intern_words<T>(words: &[String], mut intern: impl FnMut(&str) -> T) -> Vec<T> {
    words
        .iter()
        .map(|word| intern(black_box(word.as_str())))
        .collect()
}

fn time_insertions<T>(words: &[String], intern: impl FnMut(&str) -> T) -> Duration {
    let start = Instant::now();
    let outputs = intern_words(words, intern);
    let elapsed = start.elapsed();
    black_box(outputs);
    elapsed
}

fn cold_sample(implementation: &str, size: &str) {
    let words = words(size);
    let elapsed = match implementation {
        SCOPED => asylum::with(|interner| time_insertions(&words, |word| interner.intern(word))),
        GLOBAL => {
            assert_eq!(asylum::size(), 0);
            time_insertions(&words, asylum::intern)
        }
        PREVIOUS => {
            assert_eq!(asylum_previous::size(), 0);
            time_insertions(&words, asylum_previous::intern)
        }
        USTR => {
            assert_eq!(ustr::num_entries(), 0);
            time_insertions(&words, Ustr::from)
        }
        STRING => time_insertions(&words, str::to_owned),
        _ => panic!("unknown benchmark implementation {implementation}"),
    };
    println!("{}", elapsed.as_nanos());
}

fn sample_duration(command: &mut Command) -> Duration {
    let output = command.output().expect("start benchmark sample process");
    assert!(
        output.status.success(),
        "benchmark sample process exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let nanos = std::str::from_utf8(&output.stdout)
        .expect("benchmark sample output is UTF-8")
        .trim()
        .parse()
        .expect("benchmark sample returns an elapsed time in nanoseconds");
    Duration::from_nanos(nanos)
}

fn bench_cold(c: &mut Criterion, executable: &Path, size: &str, word_count: usize) {
    let mut group = c.benchmark_group(format!("cold_{size}"));
    group.throughput(Throughput::Elements(word_count as u64));
    group.sampling_mode(SamplingMode::Flat);

    for implementation in IMPLEMENTATIONS {
        let mut command = Command::new(executable);
        command.args([COLD_SAMPLE, implementation, size]);

        group.bench_function(implementation, |b| {
            // Starting a new process resets the process-lifetime interners.
            b.iter_custom(|iters| (0..iters).map(|_| sample_duration(&mut command)).sum());
        });
    }
    group.finish();
}

fn time_parallel<T>(
    iters: u64,
    words: &[String],
    threads: usize,
    intern: &(impl Fn(&str) -> T + Sync),
) -> Duration {
    let proceed = OnceLock::new();
    let ready = Barrier::new(threads + 1);
    let start = Barrier::new(threads + 1);
    let mut finish_times = vec![Instant::now(); threads];

    let started_at = thread::scope(|scope| {
        for finished_at in &mut finish_times {
            if let Err(error) = thread::Builder::new().spawn_scoped(scope, || {
                if *proceed.wait() {
                    ready.wait();
                    start.wait();
                    for _ in 0..iters {
                        black_box(intern_words(words, intern));
                    }
                    *finished_at = Instant::now();
                }
            }) {
                // Release the workers already started so the scope can join them.
                proceed.set(false).unwrap();
                panic!("could not start contention benchmark worker: {error}");
            }
        }

        proceed.set(true).unwrap();
        ready.wait();
        let started_at = Instant::now();
        start.wait();
        started_at
    });
    // Measure through the last worker's final batch, excluding teardown and joins.
    finish_times.into_iter().max().unwrap() - started_at
}

fn time_hot<T>(
    iters: u64,
    words: &[String],
    threads: usize,
    prepopulate: bool,
    intern: impl Fn(&str) -> T + Sync,
) -> Duration {
    if prepopulate {
        black_box(intern_words(words, &intern));
    }

    if threads == 1 {
        let start = Instant::now();
        for _ in 0..iters {
            black_box(intern_words(words, &intern));
        }
        start.elapsed()
    } else {
        time_parallel(iters, words, threads, &intern)
    }
}

fn hot_workload(case: &str) -> (Vec<String>, usize) {
    match case {
        "hot_small" => (words("small"), 1),
        "hot_long" => (words("long"), 1),
        "hot_contention" => {
            let mut words = words("small");
            words.truncate(CONTENTION_WORDS);
            (words, CONTENTION_THREADS)
        }
        _ => panic!("unknown hot benchmark case {case}"),
    }
}

fn hot_sample(implementation: &str, case: &str, iters: u64) {
    let (words, threads) = hot_workload(case);
    let elapsed = match implementation {
        SCOPED => asylum::with(|interner| {
            time_hot(iters, &words, threads, true, |word| interner.intern(word))
        }),
        GLOBAL => time_hot(iters, &words, threads, true, asylum::intern),
        PREVIOUS => time_hot(iters, &words, threads, true, asylum_previous::intern),
        USTR => time_hot(iters, &words, threads, true, Ustr::from),
        STRING => time_hot(iters, &words, threads, false, str::to_owned),
        _ => panic!("unknown benchmark implementation {implementation}"),
    };
    println!("{}", elapsed.as_nanos());
}

fn bench_hot(c: &mut Criterion, executable: &Path, case: &str) {
    let (words, threads) = hot_workload(case);
    let mut group = c.benchmark_group(case);
    group.throughput(Throughput::Elements((words.len() * threads) as u64));
    group.sampling_mode(SamplingMode::Flat);

    for implementation in IMPLEMENTATIONS {
        group.bench_function(implementation, |b| {
            // Each process prepopulates its cache with only this workload.
            b.iter_custom(|iters| {
                sample_duration(
                    Command::new(executable)
                        .args([HOT_SAMPLE, implementation, case])
                        .arg(iters.to_string()),
                )
            });
        });
    }
    group.finish();
}

fn main() {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some(COLD_SAMPLE) => {
            let implementation = args.next().expect("cold benchmark implementation");
            let size = args.next().expect("cold benchmark string size");
            cold_sample(&implementation, &size);
            return;
        }
        Some(HOT_SAMPLE) => {
            let implementation = args.next().expect("hot benchmark implementation");
            let case = args.next().expect("hot benchmark case");
            let iters = args
                .next()
                .expect("hot benchmark iteration count")
                .parse()
                .expect("iteration count is an integer");
            hot_sample(&implementation, &case, iters);
            return;
        }
        _ => {}
    }

    let mut criterion = Criterion::default()
        .warm_up_time(Duration::from_millis(150))
        .measurement_time(Duration::from_millis(350))
        .sample_size(15)
        .nresamples(10_000)
        .configure_from_args();

    let executable = env::current_exe().expect("find benchmark executable");
    for size in ["small", "long"] {
        bench_cold(&mut criterion, &executable, size, words(size).len());
    }
    for case in ["hot_small", "hot_long", "hot_contention"] {
        bench_hot(&mut criterion, &executable, case);
    }
    criterion.final_summary();
}
