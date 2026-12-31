//! Repeat a real deterministic fixture function; compare compile+call vs retained call.
//! No pass/fail speed threshold; numbers are this machine/build only.
use serde_json::json;
use space_browser::html::{self, ScanMode};
use space_browser_js::{DocumentKey, Limits, Origin, Realm, ResultValue};
use std::time::{Duration, Instant};
#[cfg(windows)]
fn thread_cpu_100ns() -> Option<u64> {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Copy, Clone, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn ticks(self) -> u64 {
            (u64::from(self.high) << 32) | u64::from(self.low)
        }
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn GetThreadTimes(
            thread: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut creation, mut exit, mut kernel, mut user) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    // SAFETY: documented current-thread pseudo handle and live writable FILETIME buffers.
    let ok = unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    (ok != 0).then(|| kernel.ticks() + user.ticks())
}
#[cfg(not(windows))]
fn thread_cpu_100ns() -> Option<u64> {
    None
}
fn cpu_ms(start: Option<u64>, end: Option<u64>) -> String {
    start
        .zip(end)
        .and_then(|(a, b)| b.checked_sub(a))
        .map_or_else(
            || "unavailable".into(),
            |ticks| format!("{:.3}", ticks as f64 / 10_000.0),
        )
}
fn main() {
    let iterations = 1000usize;
    let limits = Limits {
        turn: Duration::from_secs(1),
        ..Limits::default()
    };
    let key = DocumentKey::new(1, 1, Origin::fixture("benchmark").unwrap()).unwrap();
    let document = html::parse(
        b"<p id='sample'>Fixture DOM</p>",
        html::Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    let source = "x => { const a = Array.from({length: 32}, (_,i)=>i+x); return a.reduce((s,n)=>s+n,0)+document.getElementById('sample').textContent.length; }";
    let input = json!(3);
    let expected = ResultValue::Json(json!(603));
    let mut cold = Realm::new_fixture(key.clone(), &document, limits).unwrap();
    let cold_cpu_start = thread_cpu_100ns();
    let start = Instant::now();
    let mut cold_heap = 0;
    for _ in 0..iterations {
        let f = cold.prepare_fixture_function(&key, source).unwrap();
        let (result, sample) = cold.invoke_fixture_function(&key, &f, &input).unwrap();
        assert_eq!(result, expected);
        cold_heap = cold_heap.max(sample.engine_heap_after);
        assert!(cold.release_fixture_function(&key, f).unwrap());
    }
    let cold_wall = start.elapsed();
    let cold_cpu = cpu_ms(cold_cpu_start, thread_cpu_100ns());
    let mut retained = Realm::new_fixture(key.clone(), &document, limits).unwrap();
    let retained_cpu_start = thread_cpu_100ns();
    let start = Instant::now();
    let f = retained.prepare_fixture_function(&key, source).unwrap();
    let prepare = f.preparation();
    let mut retained_heap = prepare.engine_heap_after;
    for _ in 0..iterations {
        let (result, sample) = retained.invoke_fixture_function(&key, &f, &input).unwrap();
        assert_eq!(result, expected);
        retained_heap = retained_heap.max(sample.engine_heap_after);
    }
    let retained_wall = start.elapsed();
    let retained_cpu = cpu_ms(retained_cpu_start, thread_cpu_100ns());
    assert!(retained.release_fixture_function(&key, f).unwrap());
    println!(
        "iterations={iterations} exact_result=603 cold_compile_and_call_ms={:.3} retained_prepare_and_call_ms={:.3} preparation_us={:.3} cold_thread_cpu_ms={cold_cpu} retained_thread_cpu_ms={retained_cpu} sampled_engine_heap_max_cold_bytes={cold_heap} sampled_engine_heap_max_retained_bytes={retained_heap}",
        cold_wall.as_secs_f64() * 1000.0,
        retained_wall.as_secs_f64() * 1000.0,
        prepare.wall.as_secs_f64() * 1_000_000.0
    );
}
