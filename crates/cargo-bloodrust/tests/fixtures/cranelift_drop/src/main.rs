use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

static DROPS: AtomicUsize = AtomicUsize::new(0);

struct Guard(&'static str);

impl Drop for Guard {
    fn drop(&mut self) {
        DROPS.fetch_add(1, SeqCst);
        eprintln!("drop:{}", self.0);
    }
}

fn main() {
    let mut failures = 0;

    // 1. Drop on normal scope exit.
    {
        let _g = Guard("scope");
    }
    let scope = DROPS.swap(0, SeqCst);
    println!("scope_exit_drops={scope}");
    if scope != 1 { failures += 1; }

    // 2. Drop inside catch_unwind on the non-panicking path.
    let ok = catch_unwind(|| {
        let _g = Guard("inside_ok");
        42
    });
    let inside_ok = DROPS.swap(0, SeqCst);
    println!("catch_ok={} inside_ok_drops={inside_ok}", matches!(ok, Ok(42)));
    if !matches!(ok, Ok(42)) || inside_ok != 1 { failures += 1; }

    // 3. Panic inside catch_unwind: must return Err, and Drop must run while unwinding.
    let err = catch_unwind(AssertUnwindSafe(|| {
        let _g = Guard("unwind");
        let _h = Guard("unwind2");
        panic!("boom");
    }));
    let unwind = DROPS.swap(0, SeqCst);
    println!("catch_err={} unwind_drops={unwind}", err.is_err());
    if let Err(payload) = &err {
        let msg = payload.downcast_ref::<&str>().copied().unwrap_or("<non-str>");
        println!("catch_err_payload={msg}");
    }
    if err.is_ok() || unwind != 2 { failures += 1; }

    // 4. Panic in a spawned thread: unwinding outside catch_unwind, join reports Err.
    let joined = std::thread::spawn(|| {
        let _g = Guard("thread");
        panic!("thread boom");
    })
    .join();
    let thread = DROPS.swap(0, SeqCst);
    println!("thread_join_err={} thread_unwind_drops={thread}", joined.is_err());
    if joined.is_ok() || thread != 1 { failures += 1; }

    println!("panic_cfg_unwind={}", cfg!(panic = "unwind"));
    if !cfg!(panic = "unwind") { failures += 1; }

    if failures == 0 {
        println!("RESULT=PASS");
    } else {
        println!("RESULT=FAIL failures={failures}");
        std::process::exit(1);
    }
}
