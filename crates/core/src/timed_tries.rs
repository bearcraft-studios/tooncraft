//! Tests that judge by the clock, on a machine that does other work beside them.

use std::panic::{AssertUnwindSafe, catch_unwind};

/// Runs `check` until it holds, three times at most: a machine busy for a moment fails a time's
/// bound once, code that is slow (or a count that is wrong) fails it every time.
pub(crate) fn in_three_tries(check: impl Fn()) {
    for again in 1..3 {
        if catch_unwind(AssertUnwindSafe(&check)).is_ok() {
            return;
        }
        eprintln!("try {again} of 3 failed; again");
    }
    check();
}

#[test]
fn a_check_failing_once_or_twice_holds_and_one_failing_each_time_fails() {
    use std::cell::Cell;
    let runs = Cell::new(0);
    let holds_from = |n: u32| {
        runs.set(0);
        catch_unwind(AssertUnwindSafe(|| {
            in_three_tries(|| {
                runs.set(runs.get() + 1);
                assert!(runs.get() >= n);
            });
        }))
        .is_ok()
    };
    assert_eq!((holds_from(1), runs.get()), (true, 1));
    assert_eq!((holds_from(3), runs.get()), (true, 3));
    assert_eq!((holds_from(4), runs.get()), (false, 3));
}
